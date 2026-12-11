use super::codec::{self, Enc};
use super::*;
use crate::builtins::arraybuffer::{create_bytes, ViewData};
use crate::builtins::typedarray::Kind;
use crate::convert::{to_int32_f64, to_uint32_f64};
use crate::native::arg;
use crate::object::FuncKind;
use crate::property::{PropKey, Slot};
use num_bigint::BigInt as Big;
use num_traits::ToPrimitive;

const MAX_SAFE: f64 = 9007199254740991.0;

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "buffer.init" => (init, 1, "init"),
        "buffer.alloc" => (alloc, 3, "alloc"),
        "buffer.allocUnsafe" => (alloc_unsafe, 1, "allocUnsafe"),
        "buffer.allocUnsafeSlow" => (alloc_unsafe_slow, 1, "allocUnsafeSlow"),
        "buffer.from" => (from, 3, "from"),
        "buffer.isBuffer" => (is_buffer, 1, "isBuffer"),
        "buffer.isEncoding" => (is_encoding, 1, "isEncoding"),
        "buffer.byteLength" => (byte_length, 2, "byteLength"),
        "buffer.compareStatic" => (compare_static, 2, "compare"),
        "buffer.concat" => (concat, 2, "concat"),
        "buffer.toString" => (to_string, 3, "toString"),
        "buffer.equals" => (equals, 1, "equals"),
        "buffer.compare" => (compare, 5, "compare"),
        "buffer.copy" => (copy, 4, "copy"),
        "buffer.slice" => (subarray, 2, "slice"),
        "buffer.subarray" => (subarray, 2, "subarray"),
        "buffer.fill" => (fill, 4, "fill"),
        "buffer.indexOf" => (index_of, 3, "indexOf"),
        "buffer.lastIndexOf" => (last_index_of, 3, "lastIndexOf"),
        "buffer.includes" => (includes, 3, "includes"),
        "buffer.write" => (write, 4, "write"),
        "buffer.toJSON" => (to_json, 0, "toJSON"),
        "buffer.swap16" => (swap16, 0, "swap16"),
        "buffer.swap32" => (swap32, 0, "swap32"),
        "buffer.swap64" => (swap64, 0, "swap64"),
        "buffer.isUtf8" => (is_utf8, 1, "isUtf8"),
        "buffer.isAscii" => (is_ascii, 1, "isAscii"),
        "buffer.transcode" => (transcode, 3, "transcode"),
        "buffer.markUntransferable" => (mark_untransferable, 1, "markUntransferable"),
        "buffer.transferable" => (transferable, 2, "transferable"),
        _ => return None,
    })
}

fn mark_untransferable(_: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let Some(o) = arg(args, 0).as_object().cloned() else { return Ok(Value::Bool(false)) };
    let r = crate::builtins::arraybuffer::with_buffer(&o, |b| {
        if b.shared {
            return false;
        }
        b.untransferable = true;
        true
    });
    Ok(Value::Bool(r.unwrap_or(false)))
}

fn transferable(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let a = arg(args, 0);
    let Some(o) = a.as_object().cloned() else { return Ok(Value::int(0)) };
    let st = crate::builtins::arraybuffer::with_buffer(&o, |b| {
        if b.shared {
            0
        } else if b.untransferable {
            3
        } else if b.detached || b.immutable || b.foreign {
            2
        } else {
            1
        }
    });
    let st = st.unwrap_or(0);
    if st == 1 && arg(args, 1).to_boolean() {
        crate::builtins::arraybuffer::detach(vm, &a)?;
    }
    Ok(Value::int(st))
}

#[derive(Clone, Copy)]
enum NK {
    U,
    I,
    F,
    BigU,
    BigI,
}

#[derive(Clone, Copy)]
struct Spec {
    size: usize,
    le: bool,
    kind: NK,
}

fn parse_spec(t: &str) -> Option<Spec> {
    let (kind, rest) = if let Some(r) = t.strip_prefix("BigUInt").or_else(|| t.strip_prefix("BigUint")) {
        (NK::BigU, r)
    } else if let Some(r) = t.strip_prefix("BigInt") {
        (NK::BigI, r)
    } else if let Some(r) = t.strip_prefix("UInt").or_else(|| t.strip_prefix("Uint")) {
        (NK::U, r)
    } else if let Some(r) = t.strip_prefix("Int") {
        (NK::I, r)
    } else {
        return None;
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let bits: usize = digits.parse().ok()?;
    let suffix = &rest[digits.len()..];
    let le = match suffix {
        "LE" => true,
        "BE" => false,
        "" if bits == 8 => true,
        _ => return None,
    };
    Some(Spec { size: bits / 8, le, kind })
}

pub fn make(vm: &mut Vm, name: &str) -> Option<Obj> {
    let (family, rest) = name.strip_prefix("buffer.")?.split_once(':')?;
    match family {
        "rd" => {
            let (sp, js) = float_spec(rest)?;
            let o = vm.native_fn(&format!("read{js}"), 1, move |vm, this, args, _| read_num(vm, this, args, sp));
            if let Some(id) = intr_for_name(&format!("read{js}")) {
                set_intr(&o, id);
            }
            Some(o)
        }
        "wr" => {
            let (sp, js) = float_spec(rest)?;
            let o = vm.native_fn(&format!("write{js}"), 2, move |vm, this, args, _| write_num(vm, this, args, sp));
            if let Some(id) = intr_for_name(&format!("write{js}")) {
                set_intr(&o, id);
            }
            Some(o)
        }
        "rdv" => {
            let (le, signed) = (rest.starts_with("LE"), rest.ends_with('s'));
            Some(vm.native_fn(if le { if signed { "readIntLE" } else { "readUIntLE" } } else if signed { "readIntBE" } else { "readUIntBE" }, 2, move |vm, this, args, _| read_var(vm, this, args, le, signed)))
        }
        "wrv" => {
            let (le, signed) = (rest.starts_with("LE"), rest.ends_with('s'));
            Some(vm.native_fn(if le { if signed { "writeIntLE" } else { "writeUIntLE" } } else if signed { "writeIntBE" } else { "writeUIntBE" }, 3, move |vm, this, args, _| write_var(vm, this, args, le, signed)))
        }
        "sl" => {
            let enc = codec::enc_from_units(&rest.encode_utf16().collect::<Vec<_>>())?;
            Some(vm.native_fn(&format!("{rest}Slice"), 2, move |vm, this, args, _| slice_enc(vm, this, args, enc)))
        }
        "wt" => {
            let enc = codec::enc_from_units(&rest.encode_utf16().collect::<Vec<_>>())?;
            Some(vm.native_fn(&format!("{rest}Write"), 3, move |vm, this, args, _| write_enc(vm, this, args, enc)))
        }
        _ => None,
    }
}

fn set_intr(o: &Obj, id: u8) {
    if let Class::Function(k) = &o.borrow().class {
        if let FuncKind::Native(n) = &**k {
            n.intr.set(id);
        }
    }
}

pub const INTR_BASE: u8 = 128;

pub fn intr_for_name(name: &str) -> Option<u8> {
    let (write, rest) = if let Some(r) = name.strip_prefix("read") {
        (false, r)
    } else if let Some(r) = name.strip_prefix("write") {
        (true, r)
    } else {
        return None;
    };
    let (sp, _) = float_spec(rest)?;
    let ends = rest.ends_with("LE") || rest.ends_with("BE");
    let (kind, sidx) = match (sp.kind, sp.size) {
        (NK::U, 1) | (NK::U, 2) | (NK::U, 4) => (0u8, (sp.size.trailing_zeros()) as u8),
        (NK::I, 1) | (NK::I, 2) | (NK::I, 4) => (1u8, (sp.size.trailing_zeros()) as u8),
        (NK::F, 4) | (NK::F, 8) if ends => (2u8, (sp.size.trailing_zeros()) as u8),
        _ => return None,
    };
    if sp.size > 1 && !ends {
        return None;
    }
    Some(INTR_BASE + (write as u8) * 32 + (kind * 4 + sidx) * 2 + (!sp.le) as u8)
}

pub struct BufIntr {
    pub write: bool,
    pub size: usize,
    pub kind: u8,
    pub be: bool,
}

pub fn intr_info(id: u8) -> Option<BufIntr> {
    if id < INTR_BASE || id >= INTR_BASE + 64 {
        return None;
    }
    let v = id - INTR_BASE;
    let write = v >= 32;
    let v = v % 32;
    let be = v & 1 == 1;
    let ks = v >> 1;
    Some(BufIntr { write, size: 1usize << (ks % 4), kind: ks / 4, be })
}

fn float_spec(t: &str) -> Option<(Spec, String)> {
    let sp = if let Some(r) = t.strip_prefix("Float") {
        let le = r == "LE";
        Spec { size: 4, le, kind: NK::F }
    } else if let Some(r) = t.strip_prefix("Double") {
        let le = r == "LE";
        Spec { size: 8, le, kind: NK::F }
    } else {
        parse_spec(t)?
    };
    Some((sp, t.to_string()))
}

fn buf_proto(vm: &Vm) -> Obj {
    match &vm.intr.buffer_proto {
        Some(p) => p.clone(),
        None => uint8_proto(vm),
    }
}

pub fn new_buffer(vm: &mut Vm, bytes: Vec<u8>) -> Value {
    let p = buf_proto(vm);
    wrap_buffer(vm, bytes, p)
}

const DEFAULT_POOL_SIZE: f64 = 65536.0;

thread_local! {
    static POOL: std::cell::Cell<(Option<Obj>, usize, usize)> = const { std::cell::Cell::new((None, 0, 0)) };
    static POOL_KEY: PropKey = PropKey::name("poolSize");
}

fn pool_size_prop(vm: &Vm) -> f64 {
    let Some(b) = vm.intr.protos.get("Buffer") else { return DEFAULT_POOL_SIZE };
    match POOL_KEY.with(|k| b.get_own(k)).map(|p| p.into_slot()) {
        Some(Slot::Data(v)) => v.as_num().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

fn pool_threshold(vm: &Vm) -> usize {
    (to_uint32_f64(pool_size_prop(vm)) >> 1) as usize
}

fn pool_bytes(ab: &Obj, len: usize) -> Option<*mut u8> {
    let d = unsafe { &*ab.0.data.as_ptr() };
    match &d.class {
        Class::ArrayBuffer(b) if !b.detached && !b.immutable && b.bytes.len() == len => Some(b.bytes.as_ptr() as *mut u8),
        _ => None,
    }
}

fn pool_reserve(vm: &mut Vm, max: usize) -> JsResult<Option<(Obj, usize, *mut u8)>> {
    let (ab, off, len) = POOL.with(|p| p.get());
    if let Some(ab) = ab {
        if vm.intr.protos.get("Buffer.pool").is_some_and(|r| r.ptr_eq(&ab)) {
            if let Some(ptr) = pool_bytes(&ab, len) {
                if max <= len - off.min(len) {
                    return Ok(Some((ab, off, unsafe { ptr.add(off) })));
                }
            }
        }
    }
    let size = pool_size_prop(vm);
    let size = if size.is_nan() { 0.0 } else { size.trunc() };
    if !(size >= max as f64) || size > crate::builtins::arraybuffer::MAX_BYTE_LENGTH as f64 {
        return Ok(None);
    }
    let size = size as usize;
    let bytes = create_bytes(vm, size)?;
    let ptr = bytes.as_ptr() as *mut u8;
    let ab_proto = crate::builtins::arraybuffer::buffer_proto(vm);
    let data = BufferData { bytes, max: None, detached: false, shared: false, immutable: false, foreign: false, untransferable: true };
    let ab = Obj::new(Some(ab_proto), Class::ArrayBuffer(Box::new(data)));
    vm.intr.protos.insert("Buffer.pool", ab);
    POOL.with(|p| p.set((Some(ab), 0, size)));
    Ok(Some((ab, 0, ptr)))
}

fn own_buffer(vm: &mut Vm, n: usize, fill: impl FnOnce(&mut [u8]) -> usize) -> JsResult<Value> {
    let mut bytes = create_bytes(vm, n)?;
    let used = fill(&mut bytes);
    if used == n {
        return Ok(new_buffer(vm, bytes));
    }
    let proto = buf_proto(vm);
    let ab_proto = crate::builtins::arraybuffer::buffer_proto(vm);
    let data = BufferData { bytes, max: None, detached: false, shared: false, immutable: false, foreign: false, untransferable: false };
    let ab = Obj::new(Some(ab_proto), Class::ArrayBuffer(Box::new(data)));
    Ok(Value::Obj(make_typed(proto, ViewData::new(Kind::Uint8, ab, 0, Some(used)))))
}

pub fn alloc_with(vm: &mut Vm, n: usize, fill: impl FnOnce(&mut [u8]) -> usize) -> JsResult<Value> {
    if n == 0 || n >= pool_threshold(vm) {
        return own_buffer(vm, n, fill);
    }
    let Some((ab, off, ptr)) = pool_reserve(vm, n)? else { return own_buffer(vm, n, fill) };
    let proto = buf_proto(vm);
    let used = fill(unsafe { std::slice::from_raw_parts_mut(ptr, n) });
    POOL.with(|p| {
        let (a, _, len) = p.get();
        p.set((a, (off + used + 7) & !7, len));
    });
    Ok(Value::Obj(make_typed(proto, ViewData::new(Kind::Uint8, ab, off, Some(used)))))
}

pub fn new_view(vm: &mut Vm, of: &Value, offset: usize, len: usize) -> Value {
    let p = buf_proto(vm);
    let vw = typed_view(of).map(|v| v.buffer);
    let buffer = match vw {
        Some(b) => b,
        None => match of.as_object() {
            Some(o) => *o,
            None => return Value::Undefined,
        },
    };
    let base = typed_view(of).map_or(0, |v| v.offset);
    Value::Obj(make_typed(p, ViewData::new(Kind::Uint8, buffer, base + offset, Some(len))))
}

fn init(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    if let Some(p) = arg(args, 0).as_object() {
        vm.intr.protos.insert("Buffer.prototype", *p);
        vm.intr.buffer_proto = Some(*p);
    }
    if let Some(c) = arg(args, 1).as_object() {
        vm.intr.protos.insert("Buffer", *c);
    }
    Ok(Value::Undefined)
}

fn this_bytes<'a>(vm: &mut Vm, this: &Value) -> JsResult<&'a mut [u8]> {
    match typed_view(this) {
        Some(v) => Ok(view_bytes(v).unwrap_or(&mut [])),
        None => invalid_arg_type(vm, "buffer", "an instance of Buffer, TypedArray, or DataView", this),
    }
}

fn uint8_arg<'a>(vm: &mut Vm, v: &Value, name: &str) -> JsResult<&'a mut [u8]> {
    if is_uint8(v) {
        if let Some(vw) = typed_view(v) {
            return Ok(view_bytes(vw).unwrap_or(&mut []));
        }
    }
    invalid_arg_type(vm, name, "an instance of Buffer or Uint8Array", v)
}


pub fn parse_enc(vm: &mut Vm, v: &Value) -> JsResult<Enc> {
    match v.view() {
        View::Undefined | View::Null | View::Empty => Ok(Enc::Utf8),
        View::Str(s) => match codec::enc_from_units(&s.units()) {
            Some(e) => Ok(e),
            None => unknown_encoding(vm, &s.to_rust()),
        },
        _ => {
            let s = vm.to_string(v)?;
            match codec::enc_from_units(&s.units()) {
                Some(e) => Ok(e),
                None => unknown_encoding(vm, &s.to_rust()),
            }
        }
    }
}

fn unknown_encoding<T>(vm: &mut Vm, name: &str) -> JsResult<T> {
    throw_code(vm, ErrorKind::Type, "ERR_UNKNOWN_ENCODING", &format!("Unknown encoding: {name}"))
}

fn out_of_bounds<T>(vm: &mut Vm) -> JsResult<T> {
    throw_code(vm, ErrorKind::Range, "ERR_BUFFER_OUT_OF_BOUNDS", "Attempt to access memory outside buffer bounds")
}

fn size_arg(vm: &mut Vm, v: &Value) -> JsResult<usize> {
    let n = num_arg(vm, v, "size")?;
    if !(0.0..=MAX_SAFE).contains(&n) {
        return out_of_range(vm, "size", ">= 0 && <= 9007199254740991", v);
    }
    Ok(n as usize)
}

fn alloc(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let size = size_arg(vm, &arg(args, 0))?;
    let bytes = create_bytes(vm, size)?;
    let b = new_buffer(vm, bytes);
    let f = arg(args, 1);
    if size > 0 && !f.is_undefined() && f.as_num() != Some(0.0) {
        let b = crate::gc::root::Rooted::new(b);
        if let Some(buf) = bytes_of(&b) {
            fill_impl(vm, buf, &f, &Value::Num(0.0), &Value::Num(size as f64), &arg(args, 2))?;
        }
        return Ok(b.into_inner());
    }
    Ok(b)
}

fn alloc_unsafe(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let size = size_arg(vm, &arg(args, 0))?;
    alloc_with(vm, size, |d| d.len())
}

fn alloc_unsafe_slow(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let size = size_arg(vm, &arg(args, 0))?;
    let bytes = create_bytes(vm, size)?;
    Ok(new_buffer(vm, bytes))
}

fn to_u8(n: f64) -> u8 {
    if n >= 0.0 && n < 256.0 {
        n as u8
    } else {
        to_int32_f64(n) as u8
    }
}

fn from_array_like(vm: &mut Vm, o: &Obj) -> JsResult<Value> {
    {
        let d = o.borrow();
        if matches!(d.class, Class::Array) && !d.props.is_sparse() && d.props.array_plain() {
            let e = d.props.elems();
            let n = e.len();
            if (0..n).all(|i| e.get(i).is_some_and(|v| v.as_num().is_some())) {
                drop(d);
                let o = *o;
                return alloc_with(vm, n, |dst| {
                    let d = o.borrow();
                    let e = d.props.elems();
                    for (i, b) in dst.iter_mut().enumerate() {
                        *b = to_u8(e.get(i).and_then(|v| v.as_num()).unwrap_or(0.0));
                    }
                    n
                });
            }
        }
    }
    if let Some(vw) = typed_view(&Value::Obj(*o)) {
        let vw = vw.clone();
        let n = vw.length_or_zero();
        if matches!(vw.kind, Kind::Uint8 | Kind::Uint8C | Kind::Int8) {
            return copy_bytes(vm, &vw);
        }
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let v = crate::builtins::typedarray::read(&vw, i);
            match v.as_num() {
                Some(x) => out.push(to_u8(x)),
                None => out.push(to_u8(vm.to_number(&v).unwrap_or(0.0))),
            }
        }
        return alloc_with(vm, out.len(), |d| {
            d.copy_from_slice(&out);
            out.len()
        });
    }
    let lv = vm.get_str(o, "length")?;
    let n = match lv.as_num() {
        Some(n) => n,
        None => return Ok(new_buffer(vm, Vec::new())),
    };
    let n = if n.is_nan() || n <= 0.0 { 0 } else { n.min(4294967295.0) as usize };
    let mut out = Vec::with_capacity(n.min(1 << 20));
    for i in 0..n {
        let v = vm.get(o, &PropKey::Index(i as u32))?;
        let x = match v.as_num() {
            Some(x) => x,
            None => vm.to_number(&v)?,
        };
        out.push(to_u8(x));
    }
    alloc_with(vm, out.len(), |d| {
        d.copy_from_slice(&out);
        out.len()
    })
}

fn copy_bytes(vm: &mut Vm, vw: &ViewData) -> JsResult<Value> {
    let n = view_bytes(vw).map_or(0, |s| s.len());
    let src = view_bytes(vw).map_or(std::ptr::null(), |s| s.as_ptr());
    alloc_with(vm, n, |d| {
        if n > 0 {
            unsafe { std::ptr::copy(src, d.as_mut_ptr(), n) };
        }
        n
    })
}

fn from_string(vm: &mut Vm, s: &JsStr, enc: &Value) -> JsResult<Value> {
    let e = match enc.as_str() {
        Some(e) if !e.is_empty() => match codec::enc_from_units(&e.units()) {
            Some(x) => x,
            None => return unknown_encoding(vm, &e.to_rust()),
        },
        _ => Enc::Utf8,
    };
    let u = &*s.units();
    let thr = pool_threshold(vm);
    if u.len() >= thr {
        return own_buffer(vm, codec::byte_length(u, e), |d| codec::write_into(u, e, d));
    }
    let n = if u.len() * 4 < thr { u.len() * 4 } else { codec::byte_length(u, e) };
    alloc_with(vm, n, |d| codec::write_into(u, e, d))
}

fn is_any_array_buffer(v: &Value) -> bool {
    v.as_object().is_some_and(|o| matches!(unsafe { &(*o.0.data.as_ptr()).class }, Class::ArrayBuffer(_)))
}

fn from_array_buffer(vm: &mut Vm, v: &Value, off: &Value, len: &Value) -> JsResult<Value> {
    let o = *v.as_object().unwrap_or_else(|| unreachable!());
    let total = crate::builtins::arraybuffer::byte_length(&o).unwrap_or(0);
    let offset = if off.is_undefined() { 0.0 } else { vm.to_number(off)? };
    let offset = if offset.is_nan() { 0.0 } else { offset.trunc() };
    if offset < 0.0 || offset > total as f64 {
        return throw_code(vm, ErrorKind::Range, "ERR_BUFFER_OUT_OF_BOUNDS", "\"offset\" is outside of buffer bounds");
    }
    let offset = offset as usize;
    let n = if len.is_undefined() {
        total - offset
    } else {
        let l = vm.to_number(len)?;
        let l = if l.is_nan() || l < 0.0 { 0.0 } else { l.trunc() };
        if offset as f64 + l > total as f64 {
            return throw_code(vm, ErrorKind::Range, "ERR_BUFFER_OUT_OF_BOUNDS", "\"length\" is outside of buffer bounds");
        }
        l as usize
    };
    let p = buf_proto(vm);
    Ok(Value::Obj(make_typed(p, ViewData::new(Kind::Uint8, o, offset, Some(n)))))
}

fn from(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let value = arg(args, 0);
    match value.view() {
        View::Str(s) => return from_string(vm, s, &arg(args, 1)),
        View::Obj(o) => {
            let o = *o;
            if is_any_array_buffer(&value) {
                return from_array_buffer(vm, &value, &arg(args, 1), &arg(args, 2));
            }
            if let Some(vw) = typed_view(&value) {
                if matches!(vw.kind, Kind::Uint8 | Kind::Uint8C | Kind::Int8) {
                    let vw = vw.clone();
                    return copy_bytes(vm, &vw);
                }
                return from_array_like(vm, &o);
            }
            if matches!(o.borrow().class, Class::Array) {
                return from_array_like(vm, &o);
            }
            let vo = vm.get_str(&o, "valueOf")?;
            if vo.is_callable() {
                let prim = vm.call(&vo, &value, &[])?;
                if !crate::convert::strict_equals(&prim, &value) && (prim.as_str().is_some() || prim.is_object()) {
                    let next = [prim, arg(args, 1), arg(args, 2)];
                    let _root = crate::gc::root::ArgsRoot::args(&next);
                    return from(vm, &Value::Undefined, &next, None);
                }
            }
            let lv = vm.get_str(&o, "length")?;
            if !lv.is_undefined() || is_any_array_buffer(&vm.get_str(&o, "buffer")?) {
                if lv.as_num().is_none() {
                    return Ok(new_buffer(vm, Vec::new()));
                }
                return from_array_like(vm, &o);
            }
            let ty = vm.get_str(&o, "type")?;
            if ty.as_str().is_some_and(|s| s.to_rust() == "Buffer") {
                let data = crate::gc::root::Rooted::new(vm.get_str(&o, "data")?);
                if let Some(d) = data.as_object().copied() {
                    if matches!(d.borrow().class, Class::Array) {
                        return from_array_like(vm, &d);
                    }
                }
            }
            let tp = vm.get_v(&value, &PropKey::Sym(vm.sym.to_primitive.clone()))?;
            if tp.is_callable() {
                let p = vm.call(&tp, &value, &[Value::str("string")])?;
                if let Some(s) = p.as_str() {
                    return from_string(vm, &s.clone(), &arg(args, 1));
                }
            }
        }
        _ => {}
    }
    invalid_arg_type(
        vm,
        "first argument",
        "of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object",
        &value,
    )
}

fn is_instance(vm: &Vm, v: &Value) -> bool {
    let Some(o) = v.as_object() else { return false };
    let want = buf_proto(vm);
    let mut cur = unsafe { (*o.0.data.as_ptr()).proto };
    let mut guard = 0;
    while let Some(p) = cur {
        if p.ptr_eq(&want) {
            return true;
        }
        cur = unsafe { (*p.0.data.as_ptr()).proto };
        guard += 1;
        if guard > 64 {
            break;
        }
    }
    false
}

fn is_buffer(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    Ok(Value::Bool(is_instance(vm, &arg(args, 0))))
}

fn is_encoding(_: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    Ok(Value::Bool(arg(args, 0).as_str().is_some_and(|s| codec::enc_from_units(&s.units()).is_some())))
}

fn byte_length(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let v = arg(args, 0);
    if let Some(s) = v.as_str() {
        let enc = match arg(args, 1).as_str() {
            Some(e) => codec::enc_from_units(&e.units()).unwrap_or(Enc::Utf8),
            None => Enc::Utf8,
        };
        return Ok(Value::Num(codec::byte_length(&s.units(), enc) as f64));
    }
    if let Some(o) = v.as_object() {
        if let Some(b) = bytes_of(&v) {
            let _ = o;
            return Ok(Value::Num(b.len() as f64));
        }
    }
    invalid_arg_type(vm, "string", "of type string or an instance of Buffer or ArrayBuffer", &v)
}

fn cmp(a: &[u8], b: &[u8]) -> f64 {
    match a.cmp(b) {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    }
}

fn compare_static(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let a = uint8_arg(vm, &arg(args, 0), "buf1")?;
    let b = uint8_arg(vm, &arg(args, 1), "buf2")?;
    Ok(Value::Num(cmp(a, b)))
}

fn equals(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let a = this_bytes(vm, this)?;
    let b = uint8_arg(vm, &arg(args, 0), "otherBuffer")?;
    Ok(Value::Bool(a == b))
}

fn validate_offset(vm: &mut Vm, v: &Value, name: &str, min: f64, max: f64) -> JsResult<f64> {
    let n = num_arg(vm, v, name)?;
    if n.fract() != 0.0 || n.is_nan() {
        return out_of_range(vm, name, "an integer", v);
    }
    if n < min || n > max {
        let r = format!(">= {} && <= {}", min, crate::convert::number_to_jsstr(max).to_rust());
        return out_of_range(vm, name, &r, v);
    }
    Ok(n)
}

fn compare(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let src = this_bytes(vm, this)?;
    let target = uint8_arg(vm, &arg(args, 0), "target")?;
    let tl = target.len();
    let sl = src.len();
    let ts = match arg(args, 1) {
        v if v.is_undefined() => 0.0,
        v => validate_offset(vm, &v, "targetStart", 0.0, MAX_SAFE)?,
    };
    let te = match arg(args, 2) {
        v if v.is_undefined() => tl as f64,
        v => validate_offset(vm, &v, "targetEnd", 0.0, tl as f64)?,
    };
    let ss = match arg(args, 3) {
        v if v.is_undefined() => 0.0,
        v => validate_offset(vm, &v, "sourceStart", 0.0, MAX_SAFE)?,
    };
    let se = match arg(args, 4) {
        v if v.is_undefined() => sl as f64,
        v => validate_offset(vm, &v, "sourceEnd", 0.0, sl as f64)?,
    };
    if ss >= se {
        return Ok(Value::Num(if ts >= te { 0.0 } else { -1.0 }));
    }
    if ts >= te {
        return Ok(Value::Num(1.0));
    }
    let a = &src[(ss as usize).min(sl)..(se as usize).min(sl)];
    let b = &target[(ts as usize).min(tl)..(te as usize).min(tl)];
    Ok(Value::Num(cmp(a, b)))
}

fn concat(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let list = arg(args, 0);
    let Some(lo) = list.as_object().copied().filter(|o| matches!(o.borrow().class, Class::Array)) else {
        return invalid_arg_type(vm, "list", "an instance of Array", &list);
    };
    let n = vm.array_len(&lo) as usize;
    if n == 0 {
        return Ok(new_buffer(vm, Vec::new()));
    }
    let len_arg = arg(args, 1);
    let given = if len_arg.is_undefined() { None } else { Some(validate_offset(vm, &len_arg, "length", 0.0, MAX_SAFE)? as usize) };
    let mut vals = crate::gc::root::Rooted::new(Vec::<Value>::with_capacity(n));
    let mut sum = 0usize;
    for i in 0..n {
        let it = vm.get(&lo, &PropKey::Index(i as u32))?;
        sum += uint8_arg(vm, &it, &format!("list[{i}]"))?.len();
        vals.push(it);
    }
    let total = given.unwrap_or(sum);
    let plain = lo.borrow().props.array_plain();
    if plain {
        return alloc_with(vm, total, |out| {
            let mut pos = 0usize;
            for v in vals.iter() {
                let b = typed_view(v).and_then(view_bytes).unwrap_or(&mut []);
                let k = b.len().min(total - pos);
                if k > 0 {
                    unsafe { std::ptr::copy(b.as_ptr(), out.as_mut_ptr().add(pos), k) };
                    pos += k;
                }
            }
            out[pos..].fill(0);
            total
        });
    }
    let out = crate::gc::root::Rooted::new(alloc_with(vm, total, |_| total)?);
    for i in 0..vals.len() {
        let v = vm.get(&lo, &PropKey::Index(i as u32))?;
        vals[i] = v;
    }
    let dst = bytes_of(&out).unwrap_or(&mut []);
    let mut pos = 0usize;
    for v in vals.iter() {
        let b = typed_view(v).and_then(view_bytes).unwrap_or(&mut []);
        let k = b.len().min(dst.len() - pos);
        if k > 0 {
            unsafe { std::ptr::copy(b.as_ptr(), dst.as_mut_ptr().add(pos), k) };
            pos += k;
        }
    }
    dst[pos..].fill(0);
    Ok(out.into_inner())
}

fn num_or(vm: &mut Vm, v: &Value, default: f64) -> JsResult<f64> {
    if v.is_undefined() {
        return Ok(default);
    }
    let n = match v.as_num() {
        Some(n) => n,
        None => vm.to_number(v)?,
    };
    Ok(n)
}

fn to_string(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let buf = this_bytes(vm, this)?;
    if args.is_empty() {
        return Ok(Value::Str(codec::utf8_decode(buf)));
    }
    let len = buf.len() as f64;
    let sv = arg(args, 1);
    let s = if sv.is_undefined() { 0.0 } else { num_or(vm, &sv, 0.0)? };
    let s = if s <= 0.0 || s.is_nan() {
        0.0
    } else if s >= len {
        return Ok(Value::Str(JsStr::empty()));
    } else {
        s.trunc()
    };
    let ev = arg(args, 2);
    let e = if ev.is_undefined() { len } else { num_or(vm, &ev, len)? };
    let e = if e > len { len } else if e.is_nan() { 0.0 } else { e.trunc() };
    if e <= s {
        return Ok(Value::Str(JsStr::empty()));
    }
    let ev = arg(args, 0);
    let enc = if ev.is_undefined() {
        Enc::Utf8
    } else {
        let name = match ev.as_str() {
            Some(n) => n.clone(),
            None => vm.to_string(&ev)?,
        };
        match codec::enc_from_units(&name.units()) {
            Some(e) => e,
            None => return unknown_encoding(vm, &name.to_rust()),
        }
    };
    let buf = this_bytes(vm, this)?;
    let (s, e) = ((s as usize).min(buf.len()), (e as usize).min(buf.len()));
    if e <= s {
        return Ok(Value::Str(JsStr::empty()));
    }
    Ok(Value::Str(codec::decode(&buf[s..e], enc)))
}

fn slice_enc(vm: &mut Vm, this: &Value, args: &[Value], enc: Enc) -> JsResult<Value> {
    let buf = this_bytes(vm, this)?;
    let len = buf.len() as f64;
    let s = num_or(vm, &arg(args, 0), 0.0)?;
    let s = if s.is_nan() || s < 0.0 { 0.0 } else { s.min(len).trunc() };
    let e = num_or(vm, &arg(args, 1), len)?;
    let e = if e.is_nan() { 0.0 } else if e > len { len } else if e < 0.0 { 0.0 } else { e.trunc() };
    if e <= s {
        return Ok(Value::Str(JsStr::empty()));
    }
    Ok(Value::Str(codec::decode(&buf[s as usize..e as usize], enc)))
}

fn rel_index(vm: &mut Vm, v: &Value, len: usize, default: usize) -> JsResult<usize> {
    if v.is_undefined() {
        return Ok(default);
    }
    let n = match v.as_num() {
        Some(n) => {
            if n.is_nan() {
                0.0
            } else {
                n.trunc()
            }
        }
        None => vm.to_integer_or_infinity(v)?,
    };
    let l = len as f64;
    Ok(if n < 0.0 { (l + n).max(0.0) as usize } else { n.min(l) as usize })
}

fn subarray(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let Some(vw) = typed_view(this) else {
        return invalid_arg_type(vm, "buffer", "an instance of Buffer, TypedArray, or DataView", this);
    };
    let len = view_bytes(vw).map_or(0, |b| b.len());
    let start = rel_index(vm, &arg(args, 0), len, 0)?;
    let end = rel_index(vm, &arg(args, 1), len, len)?;
    let end = end.max(start);
    Ok(new_view(vm, this, start, end - start))
}

fn opt_int(vm: &mut Vm, v: &Value, default: f64) -> JsResult<f64> {
    if v.is_undefined() {
        return Ok(default);
    }
    let n = match v.as_num() {
        Some(n) => n,
        None => vm.to_number(v)?,
    };
    Ok(if n.is_nan() { default } else { n.trunc() })
}

fn copy(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let src = this_bytes(vm, this)?;
    let target = uint8_arg(vm, &arg(args, 0), "target")?;
    let ts = opt_int(vm, &arg(args, 1), 0.0)?;
    if ts < 0.0 {
        return out_of_range(vm, "targetStart", ">= 0", &Value::Num(ts));
    }
    let ss = opt_int(vm, &arg(args, 2), 0.0)?;
    if ss < 0.0 || ss > src.len() as f64 {
        let r = format!(">= 0 && <= {}", src.len());
        return out_of_range(vm, "sourceStart", &r, &Value::Num(ss));
    }
    let se = opt_int(vm, &arg(args, 3), src.len() as f64)?;
    if se < 0.0 {
        return out_of_range(vm, "sourceEnd", ">= 0", &Value::Num(se));
    }
    if ts >= target.len() as f64 || ss >= se {
        return Ok(Value::Num(0.0));
    }
    let (ts, ss) = (ts as usize, ss as usize);
    let mut se = (se.min(src.len() as f64)) as usize;
    if se - ss > target.len() - ts {
        se = ss + target.len() - ts;
    }
    let n = se - ss;
    unsafe { std::ptr::copy(src.as_ptr().add(ss), target.as_mut_ptr().add(ts), n) };
    Ok(Value::Num(n as f64))
}

fn fill_pattern(buf: &mut [u8], pat: &[u8]) {
    if pat.len() == 1 {
        buf.fill(pat[0]);
        return;
    }
    let mut i = 0;
    while i < buf.len() {
        let k = pat.len().min(buf.len() - i);
        buf[i..i + k].copy_from_slice(&pat[..k]);
        i += k;
    }
}

fn fill_impl(vm: &mut Vm, buf: &mut [u8], value: &Value, offset: &Value, end: &Value, encoding: &Value) -> JsResult<()> {
    let (mut offset, mut end, mut enc) = (offset.clone(), end.clone(), encoding.clone());
    let is_str = value.as_str().is_some();
    let mut str_enc = Enc::Utf8;
    if is_str {
        if offset.is_undefined() || offset.as_str().is_some() {
            enc = offset.clone();
            offset = Value::Undefined;
            end = Value::Undefined;
        } else if end.as_str().is_some() {
            enc = end.clone();
            end = Value::Undefined;
        }
        str_enc = match enc.view() {
            View::Undefined | View::Null => Enc::Utf8,
            View::Str(s) => match codec::enc_from_units(&s.units()) {
                Some(e) => e,
                None => return unknown_encoding(vm, &s.to_rust()),
            },
            _ => return invalid_arg_type(vm, "encoding", "of type string", &enc),
        };
    }
    let len = buf.len();
    let (from, to) = if offset.is_undefined() {
        (0usize, len)
    } else {
        let o = validate_offset(vm, &offset, "offset", 0.0, MAX_SAFE)?;
        let e = if end.is_undefined() { len as f64 } else { validate_offset(vm, &end, "end", 0.0, len as f64)? };
        if o >= e {
            return Ok(());
        }
        (o as usize, e as usize)
    };
    if from >= to {
        return Ok(());
    }
    let dst = &mut buf[from..to];
    match value.view() {
        View::Str(s) => {
            let e = str_enc;
            if s.is_empty() {
                dst.fill(0);
                return Ok(());
            }
            if s.len() == 1 && s.units()[0] < 128 && matches!(e, Enc::Utf8 | Enc::Latin1 | Enc::Ascii) {
                dst.fill(s.units()[0] as u8);
                return Ok(());
            }
            let pat = codec::encode(&s.units(), e);
            if pat.is_empty() {
                let d = crate::builtins::inspect(vm, value);
                return throw_code(vm, ErrorKind::Type, "ERR_INVALID_ARG_VALUE", &format!("The argument 'value' is invalid. Received {d}"));
            }
            fill_pattern(dst, &pat);
        }
        View::Num(n) => dst.fill(to_u8(n)),
        View::Bool(b) => dst.fill(*b as u8),
        View::Obj(_) => {
            if let Some(vw) = typed_view(value) {
                let pat = view_bytes(vw).unwrap_or(&mut []);
                if pat.is_empty() {
                    let d = crate::builtins::inspect(vm, value);
                    return throw_code(vm, ErrorKind::Type, "ERR_INVALID_ARG_VALUE", &format!("The argument 'value' is invalid. Received {d}"));
                }
                let pat = pat.to_vec();
                fill_pattern(dst, &pat);
            } else {
                let n = vm.to_number(value)?;
                dst.fill(to_u8(n));
            }
        }
        _ => {
            let n = vm.to_number(value)?;
            dst.fill(to_u8(n));
        }
    }
    Ok(())
}

fn fill(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let buf = this_bytes(vm, this)?;
    fill_impl(vm, buf, &arg(args, 0), &arg(args, 1), &arg(args, 2), &arg(args, 3))?;
    Ok(this.clone())
}

fn index_of_offset(len: i64, off: i64, nlen: i64, forward: bool) -> i64 {
    if off < 0 {
        if off + len >= 0 {
            len + off
        } else if forward || nlen == 0 {
            0
        } else {
            -1
        }
    } else if off + nlen <= len {
        off
    } else if nlen == 0 {
        len
    } else if forward {
        -1
    } else {
        len - 1
    }
}

fn search(hay: &[u8], needle: &[u8], off: i64, forward: bool) -> i64 {
    let len = hay.len() as i64;
    let nlen = needle.len() as i64;
    let start = index_of_offset(len, off, nlen, forward);
    if nlen == 0 {
        return start;
    }
    if hay.is_empty() || start <= -1 {
        return -1;
    }
    if (forward && nlen + start > len) || nlen > len {
        return -1;
    }
    if forward {
        let s = start as usize;
        let found = if needle.len() == 1 { memchr::memchr(needle[0], &hay[s..]) } else { memchr::memmem::find(&hay[s..], needle) };
        found.map_or(-1, |i| (i + s) as i64)
    } else {
        let end = ((start + nlen).min(len)) as usize;
        let found = if needle.len() == 1 { memchr::memrchr(needle[0], &hay[..end]) } else { memchr::memmem::rfind(&hay[..end], needle) };
        found.map_or(-1, |i| i as i64)
    }
}

fn index_impl(vm: &mut Vm, this: &Value, args: &[Value], forward: bool) -> JsResult<i64> {
    let buf = this_bytes(vm, this)?;
    let val = arg(args, 0);
    let mut off = arg(args, 1);
    let mut enc = arg(args, 2);
    if off.as_str().is_some() {
        enc = off.clone();
        off = Value::Undefined;
    }
    let mut o = match off.as_num() {
        Some(n) => n,
        None => vm.to_number(&off)?,
    };
    o = o.clamp(-2147483648.0, 2147483647.0);
    if o.is_nan() {
        o = if forward { 0.0 } else { buf.len() as f64 };
    }
    let o = o.trunc() as i64;
    if let Some(n) = val.as_num() {
        let b = to_uint32_f64(n) as u8;
        return Ok(search(buf, &[b], o, forward));
    }
    if let Some(s) = val.as_str() {
        let e = parse_enc(vm, &enc)?;
        let u = &*s.units();
        if codec::max_bytes(u.len(), e) <= 256 {
            let mut tmp = [0u8; 256];
            let n = codec::write_into(u, e, &mut tmp);
            return Ok(search(buf, &tmp[..n], o, forward));
        }
        let needle = codec::encode(u, e);
        return Ok(search(buf, &needle, o, forward));
    }
    if is_uint8(&val) {
        let needle = bytes_of(&val).unwrap_or(&mut []).to_vec();
        if !enc.is_undefined() {
            parse_enc(vm, &enc)?;
        }
        return Ok(search(buf, &needle, o, forward));
    }
    invalid_arg_type(vm, "value", "one of type number or string or an instance of Buffer or Uint8Array", &val)
}

fn index_of(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    Ok(Value::Num(index_impl(vm, this, args, true)? as f64))
}

fn last_index_of(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    Ok(Value::Num(index_impl(vm, this, args, false)? as f64))
}

fn includes(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    Ok(Value::Bool(index_impl(vm, this, args, true)? != -1))
}

fn write_core(vm: &mut Vm, buf: &mut [u8], s: &JsStr, offset: &Value, length: &Value, enc: Enc) -> JsResult<Value> {
    let len = buf.len();
    let off = if offset.is_undefined() { 0.0 } else { validate_offset(vm, offset, "offset", 0.0, len as f64)? } as usize;
    let remaining = len - off;
    let max = if length.is_undefined() {
        remaining
    } else {
        let l = validate_offset(vm, length, "length", 0.0, len as f64)? as usize;
        l.min(remaining)
    };
    let dst = &mut buf[off..off + max];
    Ok(Value::Num(codec::write_into(&s.units(), enc, dst) as f64))
}

fn write_str(vm: &mut Vm, v: &Value) -> JsResult<JsStr> {
    match v.as_str() {
        Some(s) => Ok(s.clone()),
        None => throw_code(vm, ErrorKind::Type, "ERR_INVALID_ARG_TYPE", "argument must be a string"),
    }
}

fn write(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let buf = this_bytes(vm, this)?;
    let s = write_str(vm, &arg(args, 0))?;
    let (mut offset, mut length, mut enc) = (arg(args, 1), arg(args, 2), arg(args, 3));
    if offset.as_str().is_some() {
        enc = offset;
        offset = Value::Undefined;
        length = Value::Undefined;
    } else if length.as_str().is_some() {
        enc = length;
        length = Value::Undefined;
    }
    let e = parse_enc(vm, &enc)?;
    write_core(vm, buf, &s, &offset, &length, e)
}

fn write_enc(vm: &mut Vm, this: &Value, args: &[Value], enc: Enc) -> JsResult<Value> {
    let buf = this_bytes(vm, this)?;
    let s = write_str(vm, &arg(args, 0))?;
    write_core(vm, buf, &s, &arg(args, 1), &arg(args, 2), enc)
}

fn to_json(vm: &mut Vm, this: &Value, _: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let buf = this_bytes(vm, this)?;
    let data: Vec<Value> = buf.iter().map(|&b| Value::Num(b as f64)).collect();
    let arr = vm.new_array(data);
    let o = vm.new_object();
    o.set_raw("type", Value::str("Buffer"), ALL);
    o.set_raw("data", Value::Obj(arr), ALL);
    Ok(Value::Obj(o))
}

fn swap_n(vm: &mut Vm, this: &Value, n: usize, bits: u32) -> JsResult<Value> {
    let buf = this_bytes(vm, this)?;
    if buf.len() % n != 0 {
        return throw_code(vm, ErrorKind::Range, "ERR_INVALID_BUFFER_SIZE", &format!("Buffer size must be a multiple of {bits}-bits"));
    }
    for c in buf.chunks_exact_mut(n) {
        c.reverse();
    }
    Ok(this.clone())
}

fn swap16(vm: &mut Vm, this: &Value, _: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    swap_n(vm, this, 2, 16)
}

fn swap32(vm: &mut Vm, this: &Value, _: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    swap_n(vm, this, 4, 32)
}

fn swap64(vm: &mut Vm, this: &Value, _: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    swap_n(vm, this, 8, 64)
}

fn view_arg<'a>(vm: &mut Vm, v: &Value) -> JsResult<&'a mut [u8]> {
    match bytes_of(v) {
        Some(b) => Ok(b),
        None => invalid_arg_type(vm, "input", "an instance of ArrayBuffer, Buffer, or TypedArray", v),
    }
}

fn is_utf8(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let b = view_arg(vm, &arg(args, 0))?;
    Ok(Value::Bool(codec::utf8_valid(b)))
}

fn is_ascii(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let b = view_arg(vm, &arg(args, 0))?;
    Ok(Value::Bool(b.is_ascii()))
}

fn transcode(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let src = uint8_arg(vm, &arg(args, 0), "source")?;
    let from_e = parse_enc(vm, &arg(args, 1))?;
    let to_e = parse_enc(vm, &arg(args, 2))?;
    let s = codec::decode(src, from_e);
    Ok(new_buffer(vm, codec::encode(&s.units(), to_e)))
}

fn offset_error<T>(vm: &mut Vm, off: &Value, n: f64, len: usize, size: usize) -> JsResult<T> {
    if n.fract() != 0.0 || n.is_nan() {
        return out_of_range(vm, "offset", "an integer", off);
    }
    if len < size {
        return out_of_bounds(vm);
    }
    let r = format!(">= 0 and <= {}", len - size);
    out_of_range(vm, "offset", &r, off)
}

fn get_offset(vm: &mut Vm, v: &Value) -> JsResult<f64> {
    match v.as_num() {
        Some(n) => Ok(n),
        None if v.is_undefined() => Ok(0.0),
        None => invalid_arg_type(vm, "offset", "of type number", v),
    }
}

fn prime(this: &Value) {
    if let Some(o) = this.as_object() {
        crate::builtins::typedarray::direct::prime(o);
    }
}

fn read_num(vm: &mut Vm, this: &Value, args: &[Value], sp: Spec) -> JsResult<Value> {
    prime(this);
    let buf = this_bytes(vm, this)?;
    let offv = arg(args, 0);
    let off = get_offset(vm, &offv)?;
    let len = buf.len();
    if !(off >= 0.0) || off.fract() != 0.0 || len < sp.size || off > (len - sp.size) as f64 {
        return offset_error(vm, &offv, off, len, sp.size);
    }
    let o = off as usize;
    let s = &buf[o..o + sp.size];
    Ok(match (sp.kind, sp.size) {
        (NK::U, 1) => Value::Num(s[0] as f64),
        (NK::I, 1) => Value::Num(s[0] as i8 as f64),
        (NK::U, 2) => Value::Num(if sp.le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) } as f64),
        (NK::I, 2) => Value::Num(if sp.le { i16::from_le_bytes([s[0], s[1]]) } else { i16::from_be_bytes([s[0], s[1]]) } as f64),
        (NK::U, 4) => {
            let a = [s[0], s[1], s[2], s[3]];
            Value::Num(if sp.le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) } as f64)
        }
        (NK::I, 4) => {
            let a = [s[0], s[1], s[2], s[3]];
            Value::Num(if sp.le { i32::from_le_bytes(a) } else { i32::from_be_bytes(a) } as f64)
        }
        (NK::F, 4) => {
            let a = [s[0], s[1], s[2], s[3]];
            Value::Num(if sp.le { f32::from_le_bytes(a) } else { f32::from_be_bytes(a) } as f64)
        }
        (NK::F, 8) => {
            let a: [u8; 8] = s.try_into().unwrap_or([0; 8]);
            Value::Num(if sp.le { f64::from_le_bytes(a) } else { f64::from_be_bytes(a) })
        }
        (NK::BigU, _) => {
            let a: [u8; 8] = s.try_into().unwrap_or([0; 8]);
            Value::BigInt(crate::bigint::BigRef::new(Big::from(if sp.le { u64::from_le_bytes(a) } else { u64::from_be_bytes(a) })))
        }
        (NK::BigI, _) => {
            let a: [u8; 8] = s.try_into().unwrap_or([0; 8]);
            Value::BigInt(crate::bigint::BigRef::new(Big::from(if sp.le { i64::from_le_bytes(a) } else { i64::from_be_bytes(a) })))
        }
        _ => Value::Undefined,
    })
}

fn int_bounds(size: usize, signed: bool) -> (f64, f64) {
    let bits = (size * 8) as i32;
    if signed {
        (-(2f64.powi(bits - 1)), 2f64.powi(bits - 1) - 1.0)
    } else {
        (0.0, 2f64.powi(bits) - 1.0)
    }
}

fn write_num(vm: &mut Vm, this: &Value, args: &[Value], sp: Spec) -> JsResult<Value> {
    prime(this);
    let buf = this_bytes(vm, this)?;
    let valv = arg(args, 0);
    let offv = arg(args, 1);
    let len = buf.len();
    match sp.kind {
        NK::BigU | NK::BigI => {
            let Some(b) = valv.as_bigint() else {
                if valv.as_num().is_some() || valv.as_str().is_some() {
                    return vm.type_error("Cannot mix BigInt and other types, use explicit conversions");
                }
                return invalid_arg_type(vm, "value", "of type bigint", &valv);
            };
            let off = get_offset(vm, &offv)?;
            let signed = matches!(sp.kind, NK::BigI);
            let (lo, hi) = if signed { (Big::from(i64::MIN), Big::from(i64::MAX)) } else { (Big::from(0u8), Big::from(u64::MAX)) };
            if *b < lo || *b > hi {
                let r = if signed { ">= -(2n ** 63n) and < 2n ** 63n" } else { ">= 0n and < 2n ** 64n" };
                return out_of_range(vm, "value", r, &valv);
            }
            if !(off >= 0.0) || off.fract() != 0.0 || len < 8 || off > (len - 8) as f64 {
                return offset_error(vm, &offv, off, len, 8);
            }
            let bits: u64 = if signed { b.to_i64().unwrap_or(0) as u64 } else { b.to_u64().unwrap_or(0) };
            let o = off as usize;
            buf[o..o + 8].copy_from_slice(&if sp.le { bits.to_le_bytes() } else { bits.to_be_bytes() });
            return Ok(Value::Num((o + 8) as f64));
        }
        _ => {}
    }
    let v = match valv.as_num() {
        Some(n) => n,
        None => vm.to_number(&valv)?,
    };
    if matches!(sp.kind, NK::U | NK::I) {
        let (lo, hi) = int_bounds(sp.size, matches!(sp.kind, NK::I));
        if v > hi || v < lo {
            let r = format!(">= {} and <= {}", crate::convert::number_to_jsstr(lo).to_rust(), crate::convert::number_to_jsstr(hi).to_rust());
            return out_of_range(vm, "value", &r, &valv);
        }
    }
    let off = get_offset(vm, &offv)?;
    if !(off >= 0.0) || off.fract() != 0.0 || len < sp.size || off > (len - sp.size) as f64 {
        return offset_error(vm, &offv, off, len, sp.size);
    }
    let o = off as usize;
    let d = &mut buf[o..o + sp.size];
    match (sp.kind, sp.size) {
        (NK::U | NK::I, 1) => d[0] = v as i64 as u8,
        (NK::U | NK::I, 2) => {
            let x = v as i64 as u16;
            d.copy_from_slice(&if sp.le { x.to_le_bytes() } else { x.to_be_bytes() });
        }
        (NK::U | NK::I, 4) => {
            let x = v as i64 as u32;
            d.copy_from_slice(&if sp.le { x.to_le_bytes() } else { x.to_be_bytes() });
        }
        (NK::F, 4) => {
            let x = v as f32;
            d.copy_from_slice(&if sp.le { x.to_le_bytes() } else { x.to_be_bytes() });
        }
        (NK::F, 8) => d.copy_from_slice(&if sp.le { v.to_le_bytes() } else { v.to_be_bytes() }),
        _ => {}
    }
    Ok(Value::Num((o + sp.size) as f64))
}

fn byte_length_arg(vm: &mut Vm, v: &Value) -> JsResult<usize> {
    let n = num_arg(vm, v, "byteLength")?;
    if n.fract() != 0.0 || n.is_nan() {
        return out_of_range(vm, "byteLength", "an integer", v);
    }
    if !(1.0..=6.0).contains(&n) {
        return out_of_range(vm, "byteLength", ">= 1 and <= 6", v);
    }
    Ok(n as usize)
}

fn read_var(vm: &mut Vm, this: &Value, args: &[Value], le: bool, signed: bool) -> JsResult<Value> {
    let buf = this_bytes(vm, this)?;
    let offv = arg(args, 0);
    if offv.is_undefined() {
        return invalid_arg_type(vm, "offset", "of type number", &offv);
    }
    let bl = byte_length_arg(vm, &arg(args, 1))?;
    let off = get_offset(vm, &offv)?;
    let len = buf.len();
    if !(off >= 0.0) || off.fract() != 0.0 || len < bl || off > (len - bl) as f64 {
        return offset_error(vm, &offv, off, len, bl);
    }
    let o = off as usize;
    let s = &buf[o..o + bl];
    let mut v = 0f64;
    if le {
        for &b in s.iter().rev() {
            v = v * 256.0 + b as f64;
        }
    } else {
        for &b in s {
            v = v * 256.0 + b as f64;
        }
    }
    if signed && v >= 2f64.powi((bl * 8 - 1) as i32) {
        v -= 2f64.powi((bl * 8) as i32);
    }
    Ok(Value::Num(v))
}

fn write_var(vm: &mut Vm, this: &Value, args: &[Value], le: bool, signed: bool) -> JsResult<Value> {
    let buf = this_bytes(vm, this)?;
    let valv = arg(args, 0);
    let offv = arg(args, 1);
    if offv.is_undefined() {
        return invalid_arg_type(vm, "offset", "of type number", &offv);
    }
    let bl = byte_length_arg(vm, &arg(args, 2))?;
    let v = match valv.as_num() {
        Some(n) => n,
        None => vm.to_number(&valv)?,
    };
    let (lo, hi) = int_bounds(bl, signed);
    if v > hi || v < lo {
        let r = if bl > 4 {
            if signed {
                format!(">= -(2 ** {}) and < 2 ** {}", bl * 8 - 1, bl * 8 - 1)
            } else {
                format!(">= 0 and < 2 ** {}", bl * 8)
            }
        } else {
            format!(">= {} and <= {}", crate::convert::number_to_jsstr(lo).to_rust(), crate::convert::number_to_jsstr(hi).to_rust())
        };
        return out_of_range(vm, "value", &r, &valv);
    }
    let off = get_offset(vm, &offv)?;
    let len = buf.len();
    if !(off >= 0.0) || off.fract() != 0.0 || len < bl || off > (len - bl) as f64 {
        return offset_error(vm, &offv, off, len, bl);
    }
    let o = off as usize;
    let mut x = v.trunc();
    if x < 0.0 {
        x += 2f64.powi((bl * 8) as i32);
    }
    let d = &mut buf[o..o + bl];
    for i in 0..bl {
        let byte = (x % 256.0) as u8;
        x = (x / 256.0).floor();
        if le {
            d[i] = byte;
        } else {
            d[bl - 1 - i] = byte;
        }
    }
    Ok(Value::Num((o + bl) as f64))
}
