use super::install_global;
use crate::native::arg;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

const UNRESERVED_MARKS: &str = "-_.!~*'()";
const RESERVED: &str = ";/?:@&=+$,";

fn is_alnum(u: u16) -> bool {
    u < 128 && (u as u8).is_ascii_alphanumeric()
}

fn in_set(u: u16, set: &str) -> bool {
    u < 128 && set.as_bytes().contains(&(u as u8))
}

fn encode(vm: &mut Vm, s: &[u16], keep: &str) -> JsResult<Value> {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let u = s[i];
        if is_alnum(u) || in_set(u, keep) {
            out.push(u as u8 as char);
            i += 1;
            continue;
        }
        let cp = if (0xDC00..=0xDFFF).contains(&u) {
            return vm.throw(crate::vm::ErrorKind::Uri, "URI malformed");
        } else if (0xD800..=0xDBFF).contains(&u) {
            match s.get(i + 1) {
                Some(&lo) if (0xDC00..=0xDFFF).contains(&lo) => {
                    i += 1;
                    0x10000 + (((u as u32) - 0xD800) << 10) + (lo as u32 - 0xDC00)
                }
                _ => return vm.throw(crate::vm::ErrorKind::Uri, "URI malformed"),
            }
        } else {
            u as u32
        };
        let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
        let mut buf = [0u8; 4];
        for b in ch.encode_utf8(&mut buf).bytes() {
            out.push_str(&format!("%{b:02X}"));
        }
        i += 1;
    }
    Ok(Value::Str(JsStr::from(out)))
}

fn hex(u: u16) -> Option<u8> {
    char::from_u32(u as u32).and_then(|c| c.to_digit(16)).map(|d| d as u8)
}

fn decode(vm: &mut Vm, s: &[u16], reserved: &str) -> JsResult<Value> {
    let mut out: Vec<u16> = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let u = s[i];
        if u != b'%' as u16 {
            out.push(u);
            i += 1;
            continue;
        }
        let start = i;
        let byte_at = |at: usize| -> Option<u8> {
            if s.get(at) != Some(&(b'%' as u16)) {
                return None;
            }
            Some(hex(*s.get(at + 1)?)? << 4 | hex(*s.get(at + 2)?)?)
        };
        let Some(b) = byte_at(i) else {
            return vm.throw(crate::vm::ErrorKind::Uri, "URI malformed");
        };
        i += 3;
        if b < 0x80 {
            if in_set(b as u16, reserved) {
                out.extend_from_slice(&s[start..i]);
            } else {
                out.push(b as u16);
            }
            continue;
        }
        let n = match b {
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => return vm.throw(crate::vm::ErrorKind::Uri, "URI malformed"),
        };
        let mut bytes = vec![b];
        for _ in 1..n {
            match byte_at(i) {
                Some(c) if c & 0xC0 == 0x80 => {
                    bytes.push(c);
                    i += 3;
                }
                _ => return vm.throw(crate::vm::ErrorKind::Uri, "URI malformed"),
            }
        }
        match std::str::from_utf8(&bytes) {
            Ok(text) => out.extend(text.encode_utf16()),
            Err(_) => return vm.throw(crate::vm::ErrorKind::Uri, "URI malformed"),
        }
    }
    Ok(Value::Str(JsStr::new(out)))
}

fn escape(s: &[u16]) -> Value {
    let mut out = String::new();
    for &u in s {
        if is_alnum(u) || in_set(u, "@*_+-./") {
            out.push(u as u8 as char);
        } else if u < 256 {
            out.push_str(&format!("%{u:02X}"));
        } else {
            out.push_str(&format!("%u{u:04X}"));
        }
    }
    Value::Str(JsStr::from(out))
}

fn unescape(s: &[u16]) -> Value {
    let mut out: Vec<u16> = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'%' as u16 {
            if s.get(i + 1) == Some(&(b'u' as u16)) && i + 6 <= s.len() {
                let digits: Option<Vec<u8>> = s[i + 2..i + 6].iter().map(|&d| hex(d)).collect();
                if let Some(d) = digits {
                    out.push(d.iter().fold(0u16, |a, x| a << 4 | *x as u16));
                    i += 6;
                    continue;
                }
            } else if i + 3 <= s.len() {
                if let (Some(h), Some(l)) = (hex(s[i + 1]), hex(s[i + 2])) {
                    out.push((h << 4 | l) as u16);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(s[i]);
        i += 1;
    }
    Value::Str(JsStr::new(out))
}

pub fn init(vm: &mut Vm) {
    let uri_keep = UNRESERVED_MARKS.to_string();
    let full_keep = format!("{UNRESERVED_MARKS}{RESERVED}#");
    let reserved_hash = format!("{RESERVED}#");
    let defs: [(&str, Box<dyn Fn(&mut Vm, &[u16]) -> JsResult<Value>>); 6] = [
        ("encodeURIComponent", Box::new(move |vm, s| encode(vm, s, &uri_keep))),
        ("encodeURI", Box::new(move |vm, s| encode(vm, s, &full_keep))),
        ("decodeURIComponent", Box::new(|vm, s| decode(vm, s, ""))),
        ("decodeURI", Box::new(move |vm, s| decode(vm, s, &reserved_hash))),
        ("escape", Box::new(|_, s| Ok(escape(s)))),
        ("unescape", Box::new(|_, s| Ok(unescape(s)))),
    ];
    for (name, f) in defs {
        let func = vm.native_fn(name, 1, move |vm, _, args, _| {
            let s = vm.to_string(&arg(args, 0))?;
            f(vm, &s.units())
        });
        install_global(vm, name, Value::Obj(func));
    }
}
