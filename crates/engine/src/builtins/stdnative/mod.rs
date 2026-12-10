pub mod als;
pub mod buffer;
pub mod clone;
pub mod codec;
pub mod crypto;
pub mod deep;
pub mod events;
pub mod http;
pub mod path;
pub mod qs;
pub mod text;
pub mod types;
pub mod url;
pub mod whatwg;

use crate::builtins::arraybuffer::{BufferData, ViewData};
use crate::builtins::typedarray::{make_typed, Kind};
use crate::object::{Class, Obj};
use crate::property::ALL;
use crate::string::JsStr;
use crate::value::{JsResult, Value, View};
use crate::vm::{ErrorKind, Vm};

pub type Native = fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value>;

pub fn make(vm: &mut Vm, name: &str) -> Option<Obj> {
    if let Some((f, len, short)) = plain(name) {
        return Some(vm.native_fn(short, len, f));
    }
    buffer::make(vm, name).or_else(|| url::make(vm, name)).or_else(|| text::make(vm, name)).or_else(|| events::make(vm, name))
}

fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    match name {
        "util.format" => return Some((crate::builtins::util_format, 0, "format")),
        "util.inspectPrim" => return Some((crate::builtins::util_inspect_prim, 1, "inspect")),
        "util.inspectHidden" => return Some((crate::builtins::util_inspect_hidden, 4, "inspect")),
        _ => {}
    }
    buffer::plain(name).or_else(|| text::plain(name)).or_else(|| events::plain(name)).or_else(|| qs::plain(name)).or_else(|| url::plain(name)).or_else(|| deep::plain(name)).or_else(|| crypto::plain(name)).or_else(|| als::plain(name)).or_else(|| path::plain(name)).or_else(|| types::plain(name)).or_else(|| http::plain(name)).or_else(|| clone::plain(name))
}

pub fn view_bytes<'a>(v: &ViewData) -> Option<&'a mut [u8]> {
    if v.fast_epoch == crate::builtins::typedarray::direct::TA_EPOCH.load(std::sync::atomic::Ordering::Relaxed) {
        return unsafe { Some(std::slice::from_raw_parts_mut(v.fast_ptr as *mut u8, v.fast_len * v.kind.size())) };
    }
    let bd = unsafe { &*v.buffer.0.data.as_ptr() };
    let Class::ArrayBuffer(b) = &bd.class else { return None };
    if b.detached {
        return Some(&mut []);
    }
    let size = v.kind.size();
    let buf_len = b.bytes.len();
    let n = match v.length {
        None if v.offset > buf_len => return Some(&mut []),
        None => (buf_len - v.offset) / size,
        Some(n) if v.offset + n * size > buf_len => return Some(&mut []),
        Some(n) => n,
    };
    unsafe {
        let vp = v as *const ViewData as *mut ViewData;
        (*vp).fast_ptr = b.bytes.as_ptr() as usize + v.offset;
        (*vp).fast_len = n;
        (*vp).fast_w = !b.immutable;
        (*vp).fast_epoch = crate::builtins::typedarray::direct::TA_EPOCH.load(std::sync::atomic::Ordering::Acquire);
        Some(std::slice::from_raw_parts_mut((b.bytes.as_ptr() as *mut u8).add(v.offset), n * size))
    }
}

pub fn bytes_of<'a>(v: &Value) -> Option<&'a mut [u8]> {
    let o = v.as_object()?;
    let d = unsafe { &*o.0.data.as_ptr() };
    match &d.class {
        Class::TypedArray(vw) | Class::DataView(vw) => view_bytes(vw),
        Class::ArrayBuffer(b) => {
            if b.detached {
                return Some(&mut []);
            }
            unsafe { Some(std::slice::from_raw_parts_mut(b.bytes.as_ptr() as *mut u8, b.bytes.len())) }
        }
        _ => None,
    }
}

pub fn typed_view<'a>(v: &Value) -> Option<&'a ViewData> {
    let o = v.as_object()?;
    let d = unsafe { &*o.0.data.as_ptr() };
    match &d.class {
        Class::TypedArray(vw) => Some(vw),
        _ => None,
    }
}

pub fn is_uint8(v: &Value) -> bool {
    typed_view(v).is_some_and(|vw| matches!(vw.kind, Kind::Uint8 | Kind::Uint8C))
}

pub fn wrap_buffer(vm: &mut Vm, bytes: Vec<u8>, proto: Obj) -> Value {
    let len = bytes.len();
    let ab_proto = crate::builtins::arraybuffer::buffer_proto(vm);
    let data = BufferData { bytes, max: None, detached: false, shared: false, immutable: false, foreign: false, untransferable: false };
    let ab = Obj::new(Some(ab_proto), Class::ArrayBuffer(Box::new(data)));
    Value::Obj(make_typed(proto, ViewData::new(Kind::Uint8, ab, 0, Some(len))))
}

pub fn uint8_proto(vm: &Vm) -> Obj {
    crate::builtins::typedarray::proto_for(vm, Kind::Uint8)
}

pub fn throw_code<T>(vm: &mut Vm, kind: ErrorKind, code: &str, msg: &str) -> JsResult<T> {
    let e = vm.make_error(kind, msg);
    if let Some(o) = e.as_object().filter(|_| !code.is_empty()) {
        o.set_raw("code", Value::str(code), ALL);
    }
    Err(e)
}

pub fn describe(vm: &mut Vm, v: &Value) -> String {
    match v.view() {
        View::Undefined | View::Empty => "undefined".into(),
        View::Null => "null".into(),
        View::Bool(b) => format!("type boolean ({b})"),
        View::Num(n) => format!("type number ({})", crate::convert::number_to_jsstr(n)),
        View::BigInt(b) => format!("type bigint ({b}n)"),
        View::Sym(y) => format!("type symbol (Symbol({}))", y.description.as_ref().map(|d| d.to_rust()).unwrap_or_default()),
        View::Str(s) => {
            let t = s.to_rust();
            if t.chars().count() > 28 {
                let cut: String = t.chars().take(25).collect();
                format!("type string ('{cut}...')")
            } else {
                format!("type string ('{t}')")
            }
        }
        View::Obj(o) => {
            if v.is_callable() {
                let n = vm.get_str(o, "name").ok().and_then(|n| n.as_str().map(|s| s.to_rust())).unwrap_or_default();
                return if n.is_empty() { "function ".into() } else { format!("function {n}") };
            }
            let ctor = vm.get_str(o, "constructor").unwrap_or(Value::Undefined);
            if let Some(c) = ctor.as_object() {
                if let Ok(n) = vm.get_str(c, "name") {
                    if let Some(s) = n.as_str() {
                        if !s.is_empty() {
                            return format!("an instance of {}", s.to_rust());
                        }
                    }
                }
            }
            crate::builtins::inspect(vm, v)
        }
    }
}

pub fn invalid_arg_type<T>(vm: &mut Vm, name: &str, expected: &str, v: &Value) -> JsResult<T> {
    let got = describe(vm, v);
    let subject = if name.ends_with(" argument") { format!("The {name}") } else { format!("The \"{name}\" argument") };
    throw_code(vm, ErrorKind::Type, "ERR_INVALID_ARG_TYPE", &format!("{subject} must be {expected}. Received {got}"))
}

pub fn separators(s: &str) -> String {
    let (sign, digits) = match s.strip_prefix('-') {
        Some(d) => ("-", d),
        None => ("", s),
    };
    let mut out = String::new();
    let n = digits.len();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push('_');
        }
        out.push(c);
    }
    format!("{sign}{out}")
}

pub fn received_range(vm: &mut Vm, v: &Value) -> String {
    match v.view() {
        View::Num(n) => {
            let s = crate::convert::number_to_jsstr(n).to_rust();
            if n.fract() == 0.0 && n.abs() > 4294967296.0 && n.is_finite() && !s.contains('e') {
                separators(&s)
            } else {
                s
            }
        }
        View::BigInt(b) => format!("{}n", separators(&b.to_string())),
        View::Str(s) => format!("'{}'", s.to_rust()),
        View::Undefined | View::Empty => "undefined".into(),
        View::Null => "null".into(),
        View::Bool(b) => b.to_string(),
        _ => crate::builtins::inspect(vm, v),
    }
}

pub fn out_of_range<T>(vm: &mut Vm, name: &str, range: &str, v: &Value) -> JsResult<T> {
    let got = received_range(vm, v);
    throw_code(vm, ErrorKind::Range, "ERR_OUT_OF_RANGE", &format!("The value of \"{name}\" is out of range. It must be {range}. Received {got}"))
}

pub fn num_arg(vm: &mut Vm, v: &Value, name: &str) -> JsResult<f64> {
    match v.as_num() {
        Some(n) => Ok(n),
        None => invalid_arg_type(vm, name, "of type number", v),
    }
}

pub fn str_units(v: &Value) -> Option<std::borrow::Cow<'_, [u16]>> {
    v.as_str().map(|s| s.units())
}

pub fn jsstr_value(s: JsStr) -> Value {
    Value::Str(s)
}
