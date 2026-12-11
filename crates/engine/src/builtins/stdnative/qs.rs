use super::*;
use crate::property::PropKey;

const HEX_UP: &[u8; 16] = b"0123456789ABCDEF";

fn qs_keep(u: u16) -> bool {
    u < 128 && {
        let b = u as u8;
        b.is_ascii_alphanumeric() || matches!(b, b'!' | b'\'' | b'(' | b')' | b'*' | b'-' | b'.' | b'_' | b'~')
    }
}

fn push_pct(out: &mut Vec<u16>, b: u32) {
    out.push(b'%' as u16);
    out.push(HEX_UP[(b >> 4) as usize & 15] as u16);
    out.push(HEX_UP[b as usize & 15] as u16);
}

pub fn encode_str(s: &[u16], keep: impl Fn(u16) -> bool) -> Option<Vec<u16>> {
    let mut i = 0;
    while i < s.len() && keep(s[i]) {
        i += 1;
    }
    let mut out: Vec<u16> = Vec::with_capacity(s.len() + 16);
    out.extend_from_slice(&s[..i]);
    while i < s.len() {
        let c = s[i] as u32;
        if c < 0x80 {
            if keep(c as u16) {
                out.push(c as u16);
            } else {
                push_pct(&mut out, c);
            }
        } else if c < 0x800 {
            push_pct(&mut out, 0xC0 | (c >> 6));
            push_pct(&mut out, 0x80 | (c & 0x3F));
        } else if !(0xD800..0xE000).contains(&c) {
            push_pct(&mut out, 0xE0 | (c >> 12));
            push_pct(&mut out, 0x80 | ((c >> 6) & 0x3F));
            push_pct(&mut out, 0x80 | (c & 0x3F));
        } else {
            i += 1;
            if i >= s.len() {
                return None;
            }
            let c2 = s[i] as u32 & 0x3FF;
            let cp = 0x10000 + (((c & 0x3FF) << 10) | c2);
            push_pct(&mut out, 0xF0 | (cp >> 18));
            push_pct(&mut out, 0x80 | ((cp >> 12) & 0x3F));
            push_pct(&mut out, 0x80 | ((cp >> 6) & 0x3F));
            push_pct(&mut out, 0x80 | (cp & 0x3F));
        }
        i += 1;
    }
    Some(out)
}

fn hexval(u: u16) -> Option<u32> {
    match u {
        48..=57 => Some(u as u32 - 48),
        65..=70 => Some(u as u32 - 55),
        97..=102 => Some(u as u32 - 87),
        _ => None,
    }
}

pub fn decode_component(s: &[u16]) -> Option<Vec<u16>> {
    let Some(first) = s.iter().position(|&u| u == b'%' as u16) else { return Some(s.to_vec()) };
    let mut out: Vec<u16> = Vec::with_capacity(s.len());
    out.extend_from_slice(&s[..first]);
    let mut i = first;
    let byte_at = |at: usize| -> Option<u32> {
        if s.get(at) != Some(&(b'%' as u16)) {
            return None;
        }
        Some(hexval(*s.get(at + 1)?)? << 4 | hexval(*s.get(at + 2)?)?)
    };
    while i < s.len() {
        let u = s[i];
        if u != b'%' as u16 {
            out.push(u);
            i += 1;
            continue;
        }
        let b = byte_at(i)?;
        i += 3;
        if b < 0x80 {
            out.push(b as u16);
            continue;
        }
        let n = match b {
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => return None,
        };
        let mut bytes = [b as u8, 0, 0, 0];
        for k in 1..n {
            match byte_at(i) {
                Some(c) if c & 0xC0 == 0x80 => {
                    bytes[k] = c as u8;
                    i += 3;
                }
                _ => return None,
            }
        }
        let text = std::str::from_utf8(&bytes[..n]).ok()?;
        out.extend(text.encode_utf16());
    }
    Some(out)
}

fn unescape_buffer(s: &[u16], decode_spaces: bool) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let max = s.len() as isize - 2;
    let mut i = 0usize;
    while i < s.len() {
        let mut c = s[i] as u32;
        if c == 43 && decode_spaces {
            out.push(32);
            i += 1;
            continue;
        }
        if c == 37 && (i as isize) < max {
            i += 1;
            c = s[i] as u32;
            match hexval(c as u16) {
                None => {
                    out.push(37);
                    continue;
                }
                Some(h) => {
                    i += 1;
                    match hexval(s[i]) {
                        None => {
                            out.push(37);
                            i -= 1;
                        }
                        Some(l) => c = h * 16 + l,
                    }
                }
            }
        }
        out.push(c as u8);
        i += 1;
    }
    out
}

pub fn unescape_units(s: &[u16], decode_spaces: bool) -> JsStr {
    match decode_component(s) {
        Some(v) => JsStr::new(v),
        None => codec::utf8_decode(&unescape_buffer(s, decode_spaces)),
    }
}

fn str_value(units: Vec<u16>) -> Value {
    Value::Str(JsStr::new(units))
}

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "qs.escape" => (escape, 1, "qsEscape"),
        "qs.unescape" => (unescape, 2, "qsUnescape"),
        "qs.parse" => (parse, 6, "parse"),
        "qs.stringify" => (stringify, 3, "stringify"),
        _ => return None,
    })
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undefined)
}

fn escape(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let v = arg(args, 0);
    let s = match v.view() {
        View::Str(s) => s.clone(),
        _ => vm.to_string(&v)?,
    };
    match encode_str(&s.units(), qs_keep) {
        Some(u) if u.len() == s.len() => Ok(Value::Str(s)),
        Some(u) => Ok(str_value(u)),
        None => throw_code(vm, ErrorKind::Uri, "ERR_INVALID_URI", "URI malformed"),
    }
}

fn unescape(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let v = arg(args, 0);
    let s = match v.view() {
        View::Str(s) => s.clone(),
        _ => vm.to_string(&v)?,
    };
    if !s.units().contains(&(b'%' as u16)) {
        return Ok(Value::Str(s));
    }
    Ok(Value::Str(unescape_units(&s.units(), arg(args, 1).to_boolean())))
}

fn decode_str(vm: &mut Vm, s: Vec<u16>, decode: &Value, fallback: &Value) -> JsResult<Value> {
    if decode.is_undefined() {
        return Ok(Value::Str(unescape_units(&s, false)));
    }
    let sv = str_value(s);
    match vm.call(decode, &Value::Undefined, &[sv.clone()]) {
        Ok(v) => Ok(v),
        Err(_) => vm.call(fallback, &Value::Undefined, &[sv, Value::Bool(true)]),
    }
}

fn add_key_val(vm: &mut Vm, obj: &Obj, key: Vec<u16>, value: Vec<u16>, key_enc: bool, val_enc: bool, decode: &Value, fallback: &Value) -> JsResult<()> {
    let k = if !key.is_empty() && key_enc { decode_str(vm, key, decode, fallback)? } else { str_value(key) };
    let v = if !value.is_empty() && val_enc { decode_str(vm, value, decode, fallback)? } else { str_value(value) };
    let pk = match k.view() {
        View::Str(s) => PropKey::from_jsstr(s.clone()),
        _ => vm.to_property_key(&k)?,
    };
    let cur = vm.get(obj, &pk)?;
    if cur.is_undefined() {
        vm.define_value_prop(obj, &pk, v)?;
        return Ok(());
    }
    if let Some(co) = cur.as_object() {
        if co.is_array() {
            let ok = co.borrow_mut().props.array_push(v.clone());
            if !ok {
                let len = vm.get_str(co, "length")?;
                let n = vm.to_number(&len)?;
                let key = PropKey::from_jsstr(crate::convert::number_to_jsstr(n));
                crate::exec::put_value(vm, &cur, &key, v, true)?;
            }
            return Ok(());
        }
    }
    let arr = vm.new_array(vec![cur, v]);
    crate::exec::put_value(vm, &Value::Obj(obj.clone()), &pk, Value::Obj(arr), true)
}

fn parse(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let obj = Obj::new(None, Class::Ordinary);
    let qsv = arg(args, 0);
    let Some(qs) = qsv.as_str().cloned() else { return Ok(Value::Obj(obj)) };
    let sepv = arg(args, 1);
    let eqv = arg(args, 2);
    let sep: Vec<u16> = sepv.as_str().map(|s| s.units().to_vec()).unwrap_or_else(|| vec![b'&' as u16]);
    let eq: Vec<u16> = eqv.as_str().map(|s| s.units().to_vec()).unwrap_or_else(|| vec![b'=' as u16]);
    let mut pairs: f64 = arg(args, 3).as_num().unwrap_or(1000.0);
    let decode = arg(args, 4);
    let fallback = arg(args, 5);
    let custom = !decode.is_undefined();
    let q = qs.units();
    if q.is_empty() {
        return Ok(Value::Obj(obj));
    }
    let (sep_len, eq_len) = (sep.len(), eq.len());
    let mut last = 0usize;
    let mut sep_idx = 0usize;
    let mut eq_idx = 0usize;
    let mut key: Vec<u16> = Vec::new();
    let mut value: Vec<u16> = Vec::new();
    let mut key_enc = custom;
    let mut val_enc = custom;
    let plus: &[u16] = if custom { &[37, 50, 48] } else { &[32] };
    let mut check = 0u32;
    let is_hex = |c: u16| hexval(c).is_some();
    let mut i = 0usize;
    while i < q.len() {
        let code = q[i];
        if sep.get(sep_idx) == Some(&code) {
            sep_idx += 1;
            if sep_idx == sep_len {
                let end = i + 1 - sep_idx;
                if eq_idx < eq_len {
                    if last < end {
                        key.extend_from_slice(&q[last..end]);
                    } else if key.is_empty() {
                        pairs -= 1.0;
                        if pairs == 0.0 {
                            return Ok(Value::Obj(obj));
                        }
                        last = i + 1;
                        sep_idx = 0;
                        eq_idx = 0;
                        i += 1;
                        continue;
                    }
                } else if last < end {
                    value.extend_from_slice(&q[last..end]);
                }
                add_key_val(vm, &obj, std::mem::take(&mut key), std::mem::take(&mut value), key_enc, val_enc, &decode, &fallback)?;
                pairs -= 1.0;
                if pairs == 0.0 {
                    return Ok(Value::Obj(obj));
                }
                key_enc = custom;
                val_enc = custom;
                check = 0;
                last = i + 1;
                sep_idx = 0;
                eq_idx = 0;
            }
        } else {
            sep_idx = 0;
            if eq_idx < eq_len {
                if eq.get(eq_idx) == Some(&code) {
                    eq_idx += 1;
                    if eq_idx == eq_len {
                        let end = i + 1 - eq_idx;
                        if last < end {
                            key.extend_from_slice(&q[last..end]);
                        }
                        check = 0;
                        last = i + 1;
                    }
                    i += 1;
                    continue;
                } else {
                    eq_idx = 0;
                    if !key_enc {
                        if code == 37 {
                            check = 1;
                            i += 1;
                            continue;
                        } else if check > 0 {
                            if is_hex(code) {
                                check += 1;
                                if check == 3 {
                                    key_enc = true;
                                }
                                i += 1;
                                continue;
                            } else {
                                check = 0;
                            }
                        }
                    }
                }
                if code == 43 {
                    if last < i {
                        key.extend_from_slice(&q[last..i]);
                    }
                    key.extend_from_slice(plus);
                    last = i + 1;
                    i += 1;
                    continue;
                }
            }
            if code == 43 {
                if last < i {
                    value.extend_from_slice(&q[last..i]);
                }
                value.extend_from_slice(plus);
                last = i + 1;
            } else if !val_enc {
                if code == 37 {
                    check = 1;
                } else if check > 0 {
                    if is_hex(code) {
                        check += 1;
                        if check == 3 {
                            val_enc = true;
                        }
                    } else {
                        check = 0;
                    }
                }
            }
        }
        i += 1;
    }
    if last < q.len() {
        if eq_idx < eq_len {
            key.extend_from_slice(&q[last..]);
        } else if sep_idx < sep_len {
            value.extend_from_slice(&q[last..]);
        }
    } else if eq_idx == 0 && key.is_empty() {
        return Ok(Value::Obj(obj));
    }
    add_key_val(vm, &obj, key, value, key_enc, val_enc, &decode, &fallback)?;
    Ok(Value::Obj(obj))
}

fn encode_stringified(vm: &mut Vm, v: &Value, out: &mut Vec<u16>) -> JsResult<()> {
    match v.view() {
        View::Str(s) => {
            if !s.is_empty() {
                match encode_str(&s.units(), qs_keep) {
                    Some(u) => out.extend_from_slice(&u),
                    None => return throw_code(vm, ErrorKind::Uri, "ERR_INVALID_URI", "URI malformed"),
                }
            }
        }
        View::Num(n) if n.is_finite() => {
            let s = crate::convert::number_to_jsstr(n);
            if n.abs() < 1e21 {
                out.extend_from_slice(&s.units());
            } else {
                out.extend_from_slice(&encode_str(&s.units(), qs_keep).unwrap_or_default());
            }
        }
        View::BigInt(_) => {
            let s = vm.to_string(v)?;
            out.extend_from_slice(&s.units());
        }
        View::Bool(b) => out.extend(if *b { "true" } else { "false" }.encode_utf16()),
        _ => {}
    }
    Ok(())
}

fn stringify(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let objv = arg(args, 0);
    let Some(obj) = objv.as_object().cloned() else { return Ok(Value::Str(JsStr::empty())) };
    if objv.is_callable() {
        return Ok(Value::Str(JsStr::empty()));
    }
    let sep: Vec<u16> = arg(args, 1).as_str().map(|s| s.units().to_vec()).unwrap_or_else(|| vec![b'&' as u16]);
    let eq: Vec<u16> = arg(args, 2).as_str().map(|s| s.units().to_vec()).unwrap_or_else(|| vec![b'=' as u16]);
    let mut keys = crate::gc::root::Rooted::new(Vec::<PropKey>::new());
    for key in vm.own_keys(&obj)? {
        if key.is_symbol() {
            continue;
        }
        let Some(p) = vm.get_own_property(&obj, &key)? else { continue };
        if p.enumerable() {
            keys.push(key);
        }
    }
    let mut out: Vec<u16> = Vec::new();
    let mut ks: Vec<u16> = Vec::new();
    for k in keys {
        let v = vm.get(&obj, &k)?;
        ks.clear();
        encode_stringified(vm, &k.to_value(), &mut ks)?;
        ks.extend_from_slice(&eq);
        if crate::builtins::array::is_array(vm, &v)? {
            let Some(arr) = v.as_object().cloned() else { continue };
            let lenv = vm.get_str(&arr, "length")?;
            let vlen = vm.to_length(&lenv)? as u64;
            if vlen == 0 {
                continue;
            }
            if !out.is_empty() {
                out.extend_from_slice(&sep);
            }
            for j in 0..vlen {
                if j > 0 {
                    out.extend_from_slice(&sep);
                }
                out.extend_from_slice(&ks);
                let x = vm.get(&arr, &PropKey::Index(j as u32))?;
                encode_stringified(vm, &x, &mut out)?;
            }
        } else {
            if !out.is_empty() {
                out.extend_from_slice(&sep);
            }
            out.extend_from_slice(&ks);
            encode_stringified(vm, &v, &mut out)?;
        }
    }
    Ok(str_value(out))
}
