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

const BAD: u8 = 0xFF;

const TABLE: [u8; 128] = {
    let mut t = [BAD; 128];
    let mut i = 0;
    while i < 64 {
        t[ALPHABET[i] as usize] = i as u8;
        i += 1;
    }
    t
};

fn decode_fast(units: &[u16]) -> Option<JsStr> {
    let n = units.len();
    if n == 0 || n % 4 != 0 {
        return None;
    }
    let pad = if units[n - 1] == b'=' as u16 { if units[n - 2] == b'=' as u16 { 2 } else { 1 } } else { 0 };
    let body = &units[..n - pad];
    for &u in body {
        if u >= 128 || TABLE[u as usize] == BAD {
            return None;
        }
    }
    let out_len = n / 4 * 3 - pad;
    Some(JsStr::build(out_len, |d| {
        let mut o = 0;
        for chunk in body.chunks(4) {
            let mut v = 0u32;
            for &u in chunk {
                v = v << 6 | TABLE[u as usize] as u32;
            }
            v <<= 6 * (4 - chunk.len()) as u32;
            let bytes = [(v >> 16) as u16 & 0xFF, (v >> 8) as u16 & 0xFF, v as u16 & 0xFF];
            let k = (chunk.len() - 1).min(out_len - o);
            d[o..o + k].copy_from_slice(&bytes[..k]);
            o += k;
        }
    }))
}

enum DecodeError {
    Char,
    Length,
}

fn decode(units: &[u16]) -> Result<Vec<u16>, DecodeError> {
    let mut count = 0usize;
    let mut eq = 0usize;
    for &u in units {
        if matches!(u, 0x09 | 0x0A | 0x0C | 0x0D | 0x20) {
            continue;
        }
        if u == b'=' as u16 {
            count += 1;
            eq += 1;
            if eq > 2 {
                return Err(DecodeError::Char);
            }
            continue;
        }
        if sextet(u).is_none() || eq > 0 {
            return Err(DecodeError::Char);
        }
        count += 1;
    }
    let mut rem = count % 4;
    if rem == 0 {
        rem = (count - eq) % 4;
    } else if eq > 0 {
        return Err(DecodeError::Char);
    }
    if rem == 1 {
        return Err(DecodeError::Length);
    }
    let data: Vec<u16> = units.iter().copied().filter(|u| !matches!(*u, 0x09 | 0x0A | 0x0C | 0x0D | 0x20 | 0x3D)).collect();
    let mut out = Vec::with_capacity(data.len() * 3 / 4);
    for chunk in data.chunks(4) {
        let mut n = 0u32;
        for u in chunk {
            n = n << 6 | sextet(*u).unwrap_or(0);
        }
        n <<= 6 * (4 - chunk.len()) as u32;
        let bytes = [(n >> 16) as u16 & 0xFF, (n >> 8) as u16 & 0xFF, n as u16 & 0xFF];
        out.extend_from_slice(&bytes[..chunk.len() - 1]);
    }
    Ok(out)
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
        match encode(&s.units()) {
            Some(v) => Ok(Value::Str(JsStr::new(v))),
            None => invalid(vm, "Invalid character"),
        }
    });
    install_global(vm, "btoa", Value::Obj(btoa));
    let atob = vm.native_fn("atob", 1, |vm, _, args, _| {
        let s = vm.to_string(&arg(args, 0))?;
        if let Some(r) = decode_fast(&s.units()) {
            return Ok(Value::Str(r));
        }
        match decode(&s.units()) {
            Ok(v) => Ok(Value::Str(JsStr::new(v))),
            Err(DecodeError::Char) => invalid(vm, "Invalid character"),
            Err(DecodeError::Length) => invalid(vm, "The string to be decoded is not correctly encoded."),
        }
    });
    install_global(vm, "atob", Value::Obj(atob));
}
