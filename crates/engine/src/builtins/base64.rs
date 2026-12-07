use crate::value::View;
use super::install_global;
use crate::native::arg;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::property::HIDDEN;
use crate::vm::{ErrorKind, Vm};

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn sextet(u: u16) -> Option<u32> {
    match u {
        0x41..=0x5A => Some(u as u32 - 0x41),
        0x61..=0x7A => Some(u as u32 - 0x61 + 26),
        0x30..=0x39 => Some(u as u32 - 0x30 + 52),
        0x2B => Some(62),
        0x2F => Some(63),
        _ => None,
    }
}

fn encode(units: &[u16]) -> Option<Vec<u16>> {
    if units.iter().any(|u| *u > 0xFF) {
        return None;
    }
    let mut out = Vec::with_capacity(units.len().div_ceil(3) * 4);
    for chunk in units.chunks(3) {
        let b = [chunk[0] as u32, chunk.get(1).copied().unwrap_or(0) as u32, chunk.get(2).copied().unwrap_or(0) as u32];
        let n = b[0] << 16 | b[1] << 8 | b[2];
        out.push(ALPHABET[(n >> 18) as usize & 63] as u16);
        out.push(ALPHABET[(n >> 12) as usize & 63] as u16);
        out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as u16 } else { b'=' as u16 });
        out.push(if chunk.len() > 2 { ALPHABET[n as usize & 63] as u16 } else { b'=' as u16 });
    }
    Some(out)
}

fn decode(units: &[u16]) -> Option<Vec<u16>> {
    let mut data: Vec<u16> = units.iter().copied().filter(|u| !matches!(*u, 0x09 | 0x0A | 0x0C | 0x0D | 0x20)).collect();
    if data.len() % 4 == 0 {
        for _ in 0..2 {
            if data.last() == Some(&(b'=' as u16)) {
                data.pop();
            }
        }
    }
    if data.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() * 3 / 4);
    for chunk in data.chunks(4) {
        let mut n = 0u32;
        for u in chunk {
            n = n << 6 | sextet(*u)?;
        }
        n <<= 6 * (4 - chunk.len()) as u32;
        let bytes = [(n >> 16) as u16 & 0xFF, (n >> 8) as u16 & 0xFF, n as u16 & 0xFF];
        out.extend_from_slice(&bytes[..chunk.len() - 1]);
    }
    Some(out)
}

fn invalid(vm: &mut Vm, msg: &str) -> JsResult<Value> {
    let e = vm.make_error(ErrorKind::Error, msg);
    if let View::Obj(o) = (&e).view() {
        o.set_raw("name", Value::str("InvalidCharacterError"), HIDDEN);
    }
    Err(e)
}

pub fn init(vm: &mut Vm) {
    let btoa = vm.native_fn("btoa", 1, |vm, _, args, _| {
        let s = vm.to_string(&arg(args, 0))?;
        match encode(s.units()) {
            Some(v) => Ok(Value::Str(JsStr::new(v))),
            None => invalid(vm, "The string to be encoded contains characters outside of the Latin1 range."),
        }
    });
    install_global(vm, "btoa", Value::Obj(btoa));
    let atob = vm.native_fn("atob", 1, |vm, _, args, _| {
        let s = vm.to_string(&arg(args, 0))?;
        match decode(s.units()) {
            Some(v) => Ok(Value::Str(JsStr::new(v))),
            None => invalid(vm, "The string to be decoded is not correctly encoded."),
        }
    });
    install_global(vm, "atob", Value::Obj(atob));
}
