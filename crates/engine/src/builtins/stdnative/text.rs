use super::*;
use crate::property::Prop;

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "text.decode" => (decode, 2, "decode"),
        "text.decodeStream" => (decode_stream, 4, "decodeStream"),
        "text.encode" => (encode, 0, "encode"),
        "text.encodeInto" => (encode_into, 2, "encodeInto"),
        _ => return None,
    })
}

pub fn make(_vm: &mut Vm, _name: &str) -> Option<Obj> {
    None
}

const CP1252: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

fn input_bytes<'a>(vm: &mut Vm, v: &Value) -> JsResult<&'a [u8]> {
    if v.is_undefined() {
        return Ok(&[]);
    }
    match bytes_of(v) {
        Some(b) => Ok(b),
        None => throw_code(vm, ErrorKind::Type, "ERR_INVALID_ARG_TYPE", "The \"list\" argument must be an instance of SharedArrayBuffer, ArrayBuffer or ArrayBufferView."),
    }
}

fn invalid<T>(vm: &mut Vm, enc: &str) -> JsResult<T> {
    let msg = format!("The encoded data was not valid for encoding {enc}");
    throw_code(vm, ErrorKind::Type, "ERR_ENCODING_INVALID_ENCODED_DATA", &msg)
}

fn utf8(vm: &mut Vm, b: &[u8], fatal: bool, stream: bool, out: &mut Vec<u16>) -> JsResult<usize> {
    let mut rest = b;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                push_str(out, s);
                return Ok(0);
            }
            Err(e) => {
                let good = e.valid_up_to();
                push_str(out, unsafe { std::str::from_utf8_unchecked(&rest[..good]) });
                match e.error_len() {
                    None => {
                        if stream {
                            return Ok(rest.len() - good);
                        }
                        if fatal {
                            return invalid(vm, "utf-8");
                        }
                        out.push(0xFFFD);
                        return Ok(0);
                    }
                    Some(n) => {
                        if fatal {
                            return invalid(vm, "utf-8");
                        }
                        out.push(0xFFFD);
                        rest = &rest[good + n..];
                    }
                }
            }
        }
    }
}

fn push_str(out: &mut Vec<u16>, s: &str) {
    if s.is_ascii() {
        out.extend(s.bytes().map(|b| b as u16));
    } else {
        out.extend(s.encode_utf16());
    }
}

fn utf16le(vm: &mut Vm, b: &[u8], fatal: bool, stream: bool, out: &mut Vec<u16>) -> JsResult<usize> {
    let n = b.len() / 2;
    let mut i = 0;
    while i < n {
        let u = u16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
        if (0xD800..0xDC00).contains(&u) {
            if i + 1 < n {
                let lo = u16::from_le_bytes([b[2 * i + 2], b[2 * i + 3]]);
                if (0xDC00..0xE000).contains(&lo) {
                    out.push(u);
                    out.push(lo);
                    i += 2;
                    continue;
                }
            } else if stream {
                return Ok(b.len() - 2 * i);
            }
            if fatal {
                return invalid(vm, "utf-16le");
            }
            out.push(0xFFFD);
        } else if (0xDC00..0xE000).contains(&u) {
            if fatal {
                return invalid(vm, "utf-16le");
            }
            out.push(0xFFFD);
        } else {
            out.push(u);
        }
        i += 1;
    }
    if b.len() % 2 == 1 {
        if stream {
            return Ok(1);
        }
        if fatal {
            return invalid(vm, "utf-16le");
        }
        out.push(0xFFFD);
    }
    Ok(0)
}

fn run(vm: &mut Vm, b: &[u8], kind: u32, fatal: bool, ignore_bom: bool, stream: bool) -> JsResult<(Value, usize)> {
    let mut out: Vec<u16> = Vec::new();
    let keep = match kind {
        0 => {
            let b = if !ignore_bom && b.starts_with(&[0xEF, 0xBB, 0xBF]) { &b[3..] } else { b };
            if !stream {
                if b.is_ascii() {
                    return Ok((Value::Str(JsStr::from_latin1(b)), 0));
                }
                if let Ok(s) = std::str::from_utf8(b) {
                    return Ok((Value::Str(codec::str_to_js(s)), 0));
                }
            }
            out.reserve(b.len());
            utf8(vm, b, fatal, stream, &mut out)?
        }
        1 => {
            let b = if !ignore_bom && b.starts_with(&[0xFF, 0xFE]) { &b[2..] } else { b };
            out.reserve(b.len() / 2 + 1);
            utf16le(vm, b, fatal, stream, &mut out)?
        }
        _ => {
            if b.iter().all(|&x| !(0x80..0xA0).contains(&x)) {
                return Ok((Value::Str(JsStr::from_latin1(b)), 0));
            }
            out.extend(b.iter().map(|&x| if (0x80..0xA0).contains(&x) { CP1252[(x - 0x80) as usize] } else { x as u16 }));
            0
        }
    };
    Ok((Value::Str(JsStr::new(out)), keep))
}

fn mode(args: &[Value], i: usize) -> (u32, bool, bool) {
    let m = args.get(i).and_then(|v| v.as_num()).unwrap_or(0.0) as u32;
    (m & 3, m & 4 != 0, m & 8 != 0)
}

fn decode(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let input = args.first().cloned().unwrap_or(Value::Undefined);
    let b = input_bytes(vm, &input)?;
    let (kind, fatal, ignore_bom) = mode(args, 1);
    Ok(run(vm, b, kind, fatal, ignore_bom, false)?.0)
}

fn decode_stream(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let input = args.first().cloned().unwrap_or(Value::Undefined);
    let b = input_bytes(vm, &input)?;
    let (kind, fatal, ignore_bom) = mode(args, 1);
    let stream = args.get(2).is_some_and(|v| v.to_boolean());
    let pending = args.get(3).and_then(bytes_of).map(|p| p.to_vec()).unwrap_or_default();
    let mut all = pending;
    all.extend_from_slice(b);
    let (s, keep) = run(vm, &all, kind, fatal, ignore_bom, stream)?;
    let rest = if keep > 0 {
        let proto = uint8_proto(vm);
        wrap_buffer(vm, all[all.len() - keep..].to_vec(), proto)
    } else {
        Value::Null
    };
    let consumed = Value::Bool(all.len() > keep);
    Ok(Value::Obj(vm.new_array(vec![s, rest, consumed])))
}

fn encode(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let v = args.first().cloned().unwrap_or(Value::Undefined);
    let s = match v.view() {
        View::Str(s) => s.clone(),
        View::Undefined => JsStr::empty(),
        _ => vm.to_string(&v)?,
    };
    let u = &*s.units();
    let mut bytes = crate::builtins::arraybuffer::create_bytes(vm, codec::utf8_len(u))?;
    codec::utf8_write(u, &mut bytes);
    let proto = uint8_proto(vm);
    Ok(wrap_buffer(vm, bytes, proto))
}

thread_local! {
    static RESULT_SHAPE: &'static crate::shape::Shape = crate::shape::Shape::root().add_always(&crate::property::PropKey::name("read")).add_always(&crate::property::PropKey::name("written"));
}

fn encode_into(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let v = args.first().cloned().unwrap_or(Value::Undefined);
    let s = match v.view() {
        View::Str(s) => s.clone(),
        _ => return invalid_arg_type(vm, "src", "of type string", &v),
    };
    let dest = args.get(1).cloned().unwrap_or(Value::Undefined);
    if !is_uint8(&dest) {
        return invalid_arg_type(vm, "dest", "an instance of Uint8Array", &dest);
    }
    let dst = bytes_of(&dest).unwrap_or(&mut []);
    let (read, written) = codec::utf8_write(&s.units(), dst);
    let o = vm.new_object();
    RESULT_SHAPE.with(|sh| {
        o.borrow_mut().props.init_shaped(*sh, [Prop::data(Value::Num(read as f64), crate::property::ALL), Prop::data(Value::Num(written as f64), crate::property::ALL)])
    });
    Ok(Value::Obj(o))
}
