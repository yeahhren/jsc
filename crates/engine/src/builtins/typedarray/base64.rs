use crate::value::View;
use super::{allocate_typed, proto_for, view_of, Kind};
use crate::builtins::arraybuffer::{read_bytes, write_bytes, ViewData};
use crate::native::arg;
use crate::object::Obj;
use crate::property::ALL;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

#[derive(Clone, Copy, PartialEq, Eq)]
enum LastChunk {
    Loose,
    Strict,
    StopBeforePartial,
}

pub struct Decoded {
    pub read: usize,
    pub bytes: Vec<u8>,
    pub error: bool,
}

pub fn validate_uint8(vm: &mut Vm, this: &Value, method: &str) -> JsResult<(Obj, ViewData)> {
    if let View::Obj(o) = this.view() {
        if let Some(v) = view_of(o) {
            if v.kind == Kind::Uint8 {
                return Ok((o.clone(), v));
            }
        }
    }
    vm.type_error(&format!("Method Uint8Array.prototype.{method} called on incompatible receiver"))
}

pub fn input_string(vm: &mut Vm, v: &Value) -> JsResult<JsStr> {
    match v.view() {
        View::Str(s) => Ok(s.clone()),
        _ => vm.type_error("input must be a string"),
    }
}

fn options_object(vm: &mut Vm, v: &Value) -> JsResult<Option<Obj>> {
    match v.view() {
        View::Undefined => Ok(None),
        View::Obj(o) => Ok(Some(o.clone())),
        _ => vm.type_error("options must be an object"),
    }
}

fn string_option(vm: &mut Vm, opts: &Option<Obj>, name: &str, allowed: &[&str]) -> JsResult<usize> {
    let Some(o) = opts else {
        return Ok(0);
    };
    let v = vm.get_str(o, name)?;
    if v.is_undefined() {
        return Ok(0);
    }
    if let View::Str(s) = (&v).view() {
        let text = s.to_rust();
        if let Some(i) = allowed.iter().position(|a| *a == text) {
            return Ok(i);
        }
    }
    vm.type_error(&format!("invalid {name} option"))
}

fn alphabet_option(vm: &mut Vm, opts: &Option<Obj>) -> JsResult<bool> {
    Ok(string_option(vm, opts, "alphabet", &["base64", "base64url"])? == 1)
}

fn last_chunk_option(vm: &mut Vm, opts: &Option<Obj>) -> JsResult<LastChunk> {
    Ok(match string_option(vm, opts, "lastChunkHandling", &["loose", "strict", "stop-before-partial"])? {
        1 => LastChunk::Strict,
        2 => LastChunk::StopBeforePartial,
        _ => LastChunk::Loose,
    })
}

fn is_ascii_whitespace(u: u16) -> bool {
    matches!(u, 0x09 | 0x0A | 0x0C | 0x0D | 0x20)
}

fn skip_whitespace(s: &[u16], mut i: usize) -> usize {
    while i < s.len() && is_ascii_whitespace(s[i]) {
        i += 1;
    }
    i
}

fn sextet(c: u8) -> u32 {
    STANDARD.iter().position(|&x| x == c).unwrap_or(0) as u32
}

fn decode_chunk(chunk: &[u8], strict: bool) -> Option<Vec<u8>> {
    let len = chunk.len();
    let mut n = 0u32;
    for i in 0..4 {
        n = (n << 6) | chunk.get(i).map_or(0, |&c| sextet(c));
    }
    let b = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
    match len {
        2 if strict && b[1] != 0 => None,
        2 => Some(vec![b[0]]),
        3 if strict && b[2] != 0 => None,
        3 => Some(vec![b[0], b[1]]),
        _ => Some(b.to_vec()),
    }
}

fn from_base64(s: &[u16], url: bool, last: LastChunk, max: usize) -> Decoded {
    let mut out = Decoded { read: 0, bytes: Vec::new(), error: false };
    if max == 0 {
        return out;
    }
    let mut chunk: Vec<u8> = Vec::new();
    let mut index = 0;
    let len = s.len();
    let fail = |mut d: Decoded| {
        d.error = true;
        d
    };
    loop {
        index = skip_whitespace(s, index);
        if index == len {
            if !chunk.is_empty() {
                match last {
                    LastChunk::StopBeforePartial => return out,
                    LastChunk::Loose if chunk.len() > 1 => match decode_chunk(&chunk, false) {
                        Some(b) => out.bytes.extend(b),
                        None => return fail(out),
                    },
                    _ => return fail(out),
                }
            }
            out.read = len;
            return out;
        }
        let mut c = s[index];
        index += 1;
        if c == b'=' as u16 {
            if chunk.len() < 2 {
                return fail(out);
            }
            index = skip_whitespace(s, index);
            if chunk.len() == 2 {
                if index == len {
                    if last == LastChunk::StopBeforePartial {
                        return out;
                    }
                    return fail(out);
                }
                if s[index] == b'=' as u16 {
                    index = skip_whitespace(s, index + 1);
                }
            }
            if index < len {
                return fail(out);
            }
            match decode_chunk(&chunk, last == LastChunk::Strict) {
                Some(b) => out.bytes.extend(b),
                None => return fail(out),
            }
            out.read = len;
            return out;
        }
        if url {
            if c == b'+' as u16 || c == b'/' as u16 {
                return fail(out);
            }
            if c == b'-' as u16 {
                c = b'+' as u16;
            } else if c == b'_' as u16 {
                c = b'/' as u16;
            }
        }
        if c > 0x7f || !STANDARD.contains(&(c as u8)) {
            return fail(out);
        }
        let remaining = max - out.bytes.len();
        if (remaining == 1 && chunk.len() == 2) || (remaining == 2 && chunk.len() == 3) {
            return out;
        }
        chunk.push(c as u8);
        if chunk.len() == 4 {
            out.bytes.extend(decode_chunk(&chunk, false).unwrap_or_default());
            chunk.clear();
            out.read = index;
            if out.bytes.len() == max {
                return out;
            }
        }
    }
}

fn to_base64(bytes: &[u8], url: bool, omit_padding: bool) -> String {
    let table = if url { URL } else { STANDARD };
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n =
            (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        let chars = chunk.len() + 1;
        for i in 0..4 {
            if i < chars {
                out.push(table[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else if !omit_padding {
                out.push('=');
            }
        }
    }
    out
}

pub fn result_object(vm: &mut Vm, read: usize, written: usize) -> Value {
    let o = vm.new_object();
    o.set_raw("read", Value::Num(read as f64), ALL);
    o.set_raw("written", Value::Num(written as f64), ALL);
    Value::Obj(o)
}

pub fn new_uint8(vm: &mut Vm, bytes: &[u8]) -> JsResult<Value> {
    let proto = proto_for(vm, Kind::Uint8);
    let (o, view) = allocate_typed(vm, Kind::Uint8, proto, bytes.len())?;
    write_bytes(&view.buffer, 0, bytes);
    Ok(Value::Obj(o))
}

pub fn uint8_bytes(vm: &mut Vm, v: &ViewData) -> JsResult<Vec<u8>> {
    let len = super::validate_view(vm, v)?;
    Ok(read_bytes(&v.buffer, v.offset, len))
}

fn from_base64_static(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let s = input_string(vm, &arg(args, 0))?;
    let opts = options_object(vm, &arg(args, 1))?;
    let url = alphabet_option(vm, &opts)?;
    let last = last_chunk_option(vm, &opts)?;
    let r = from_base64(&s.units(), url, last, usize::MAX);
    if r.error {
        return vm.syntax_error("Invalid base64 string");
    }
    new_uint8(vm, &r.bytes)
}

fn set_from_base64(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, v) = validate_uint8(vm, this, "setFromBase64")?;
    super::check_mutable(vm, &v)?;
    let s = input_string(vm, &arg(args, 0))?;
    let opts = options_object(vm, &arg(args, 1))?;
    let url = alphabet_option(vm, &opts)?;
    let last = last_chunk_option(vm, &opts)?;
    let len = super::validate_view(vm, &v)?;
    let r = from_base64(&s.units(), url, last, len);
    write_bytes(&v.buffer, v.offset, &r.bytes);
    if r.error {
        return vm.syntax_error("Invalid base64 string");
    }
    Ok(result_object(vm, r.read, r.bytes.len()))
}

fn to_base64_method(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, v) = validate_uint8(vm, this, "toBase64")?;
    let opts = options_object(vm, &arg(args, 0))?;
    let url = alphabet_option(vm, &opts)?;
    let omit = match &opts {
        Some(o) => vm.get_str(o, "omitPadding")?.to_boolean(),
        None => false,
    };
    let bytes = uint8_bytes(vm, &v)?;
    Ok(Value::str(&to_base64(&bytes, url, omit)))
}

pub fn init(vm: &mut Vm, ctor: &Obj, proto: &Obj) {
    gate!("Uint8Array__fromBase64", vm, ctor, vm.def_fn(ctor, "fromBase64", 1, |vm, _, args, _| from_base64_static(vm, args)));
    gate!("Uint8Array_prototype__setFromBase64", vm, proto, vm.def_fn(proto, "setFromBase64", 1, |vm, this, args, _| set_from_base64(vm, this, args)));
    gate!("Uint8Array_prototype__toBase64", vm, proto, vm.def_fn(proto, "toBase64", 0, |vm, this, args, _| to_base64_method(vm, this, args)));
}
