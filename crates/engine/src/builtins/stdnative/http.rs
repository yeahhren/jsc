use super::*;
use crate::property::{PropKey, PropRef, SlotRef};
use std::cell::RefCell;

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "http.parseHead" => (parse_head, 2, "parseHead"),
        "http.badName" => (bad_name, 1, "badName"),
        "http.badValue" => (bad_value, 1, "badValue"),
        "http.utf8len" => (utf8_len, 1, "utf8len"),
        "http.snapHeaders" => (snap_headers, 1, "snapHeaders"),
        "net.tryRead" => (crate::host::try_read_native, 2, "tryRead"),
        "net.tryWrite" => (crate::host::try_write_native, 2, "tryWrite"),
        _ => return None,
    })
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undefined)
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t')
}

fn trim(s: &[u8]) -> &[u8] {
    let mut a = 0;
    let mut b = s.len();
    while a < b && is_space(s[a]) {
        a += 1;
    }
    while b > a && is_space(s[b - 1]) {
        b -= 1;
    }
    &s[a..b]
}

fn contains_ci(hay: &[u8], needle: &[u8]) -> bool {
    hay.len() >= needle.len() && hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

fn digit(c: u8) -> Option<u32> {
    if c.is_ascii_digit() {
        Some((c - b'0') as u32)
    } else {
        None
    }
}

fn lat(b: &[u8]) -> Value {
    Value::Str(JsStr::from_latin1(b))
}

fn parse_request_line(l: &[u8]) -> Option<(&[u8], &[u8], u32, u32)> {
    let sp = l.iter().position(|&c| c == b' ')?;
    let method = &l[..sp];
    if method.is_empty() || !method[0].is_ascii_uppercase() || !method.iter().all(|&c| c.is_ascii_uppercase() || c == b'-') {
        return None;
    }
    let rest = &l[sp + 1..];
    let sp2 = rest.iter().position(|&c| c == b' ')?;
    let url = &rest[..sp2];
    if url.is_empty() || url.iter().any(|&c| c.is_ascii_whitespace()) {
        return None;
    }
    let ver = &rest[sp2 + 1..];
    if ver.len() != 8 || &ver[..5] != b"HTTP/" || ver[6] != b'.' {
        return None;
    }
    Some((method, url, digit(ver[5])?, digit(ver[7])?))
}

fn parse_status_line(l: &[u8]) -> Option<(u32, &[u8], u32, u32)> {
    if l.len() < 12 || &l[..5] != b"HTTP/" || l[6] != b'.' || l[8] != b' ' {
        return None;
    }
    let major = digit(l[5])?;
    let minor = digit(l[7])?;
    let status = digit(l[9])? * 100 + digit(l[10])? * 10 + digit(l[11])?;
    let text: &[u8] = if l.len() == 12 {
        &[]
    } else if l[12] == b' ' {
        &l[13..]
    } else {
        return None;
    };
    Some((status, text, major, minor))
}

struct NameCache {
    names: Vec<(Box<[u8]>, Value, Value)>,
    methods: Vec<(Box<[u8]>, Value)>,
}

thread_local! {
    static CACHE: RefCell<NameCache> = const { RefCell::new(NameCache { names: Vec::new(), methods: Vec::new() }) };
}

fn name_pair(name: &[u8]) -> (Value, Value) {
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((_, n, l)) = c.names.iter().find(|(k, _, _)| &**k == name) {
            return (n.clone(), l.clone());
        }
        let n = lat(name);
        let l = if name.iter().any(|b| b.is_ascii_uppercase()) { lat(&name.to_ascii_lowercase()) } else { n.clone() };
        if c.names.len() < 64 {
            crate::gc::root::perm(n.to_bits());
            crate::gc::root::perm(l.to_bits());
            c.names.push((name.into(), n.clone(), l.clone()));
        }
        (n, l)
    })
}

fn method_str(m: &[u8]) -> Value {
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((_, v)) = c.methods.iter().find(|(k, _)| &**k == m) {
            return v.clone();
        }
        let v = lat(m);
        if c.methods.len() < 16 {
            crate::gc::root::perm(v.to_bits());
            c.methods.push((m.into(), v.clone()));
        }
        v
    })
}

fn code(s: &str) -> Value {
    Value::Str(JsStr::from(s))
}

fn parse_head(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let input = arg(args, 0);
    let Some(b) = bytes_of(&input) else {
        return throw_code(vm, ErrorKind::Type, "", "expected a string or byte array argument");
    };
    let request = arg(args, 1).to_boolean();
    let Some(end) = b.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Ok(Value::Num(-1.0));
    };
    let head = &b[..end];
    let mut lines = head.split(|&c| c == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l));
    let first = lines.next().unwrap_or(&[]);
    let mut headers = Vec::new();
    let mut lower = Vec::new();
    let mut cl = -1.0f64;
    let mut chunked = false;
    let mut upgrade = false;
    let mut conn_upgrade = false;
    for l in lines {
        let Some(c) = l.iter().position(|&c| c == b':') else {
            return Ok(code("HPE_INVALID_HEADER_TOKEN"));
        };
        if c == 0 {
            return Ok(code("HPE_INVALID_HEADER_TOKEN"));
        }
        let name = trim(&l[..c]);
        let value = trim(&l[c + 1..]);
        if name.eq_ignore_ascii_case(b"content-length") {
            let n = value.iter().take_while(|c| c.is_ascii_digit()).count();
            cl = if n == 0 { -1.0 } else { std::str::from_utf8(&value[..n]).ok().and_then(|d| d.parse::<f64>().ok()).unwrap_or(-1.0) };
        } else if name.eq_ignore_ascii_case(b"transfer-encoding") {
            if contains_ci(value, b"chunked") {
                chunked = true;
            }
        } else if name.eq_ignore_ascii_case(b"upgrade") {
            upgrade = true;
        } else if name.eq_ignore_ascii_case(b"connection") && contains_ci(value, b"upgrade") {
            conn_upgrade = true;
        }
        let (n, lo) = name_pair(name);
        lower.push(lo);
        headers.push(n);
        headers.push(lat(value));
    }
    let (x, y, major, minor) = if request {
        match parse_request_line(first) {
            Some((m, u, a, b)) => (method_str(m), lat(u), a, b),
            None => return Ok(code("HPE_INVALID_METHOD")),
        }
    } else {
        match parse_status_line(first) {
            Some((s, t, a, b)) => (Value::Num(s as f64), lat(t), a, b),
            None => return Ok(code("HPE_INVALID_CONSTANT")),
        }
    };
    let headers = Value::Obj(vm.new_array(headers));
    let lower = Value::Obj(vm.new_array(lower));
    Ok(Value::Obj(vm.new_array(vec![
        Value::Num((end + 4) as f64),
        x,
        y,
        Value::Num(major as f64),
        Value::Num(minor as f64),
        headers,
        Value::Num(cl),
        Value::Bool(chunked),
        Value::Bool(upgrade && conn_upgrade),
        lower,
    ])))
}

fn units_of(vm: &mut Vm, v: &Value) -> JsResult<JsStr> {
    match v.view() {
        View::Str(s) => Ok(s.clone()),
        _ => vm.to_string(v),
    }
}

fn bad_name(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let s = units_of(vm, &arg(args, 0))?;
    Ok(Value::Bool(!token_ok(&s.units())))
}

fn bad_value(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let s = units_of(vm, &arg(args, 0))?;
    Ok(Value::Bool(!value_ok(&s.units())))
}

fn utf8_len(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let s = units_of(vm, &arg(args, 0))?;
    Ok(Value::Num(codec::utf8_len(&s.units()) as f64))
}

fn eq_ascii(u: &[u16], s: &str) -> bool {
    u.len() == s.len() && u.iter().zip(s.bytes()).all(|(&a, b)| a == b as u16)
}

fn token_ok(u: &[u16]) -> bool {
    !u.is_empty() && u.iter().all(|&c| c < 0x80 && ((c as u8).is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&(c as u8))))
}

fn value_ok(u: &[u16]) -> bool {
    u.iter().all(|&c| c == 0x09 || (0x20..=0x7e).contains(&c) || (0x80..=0xff).contains(&c))
}

fn push_line(out: &mut Vec<u16>, name: &[u16], value: &[u16]) {
    out.extend_from_slice(name);
    out.extend_from_slice(&[b':' as u16, b' ' as u16]);
    out.extend_from_slice(value);
    out.extend_from_slice(&[b'\r' as u16, b'\n' as u16]);
}

fn snap_headers(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let v = arg(args, 0);
    let Some(o) = v.as_object() else { return Ok(Value::Undefined) };
    if o.is_proxy() {
        return Ok(Value::Undefined);
    }
    let entries = {
        let d = o.borrow();
        if !matches!(d.class, Class::Ordinary) || d.props.is_sparse() || d.props.elems().len() != 0 {
            return Ok(Value::Undefined);
        }
        let mut out: Vec<(JsStr, Value)> = Vec::new();
        for k in d.props.named_keys() {
            let Some(PropRef::Stored(p)) = d.props.get(k) else { return Ok(Value::Undefined) };
            let SlotRef::Data(val) = p.slot() else { return Ok(Value::Undefined) };
            if !p.enumerable() {
                continue;
            }
            match k {
                PropKey::Str(s) => out.push((s.clone(), val.clone())),
                PropKey::Sym(_) => continue,
                PropKey::Index(_) => return Ok(Value::Undefined),
            }
        }
        out
    };
    let mut lines: Vec<u16> = Vec::new();
    let mut flags = 0u32;
    let mut snap: Vec<Value> = Vec::with_capacity(entries.len() * 3);
    let mut seen: Vec<Vec<u16>> = Vec::with_capacity(entries.len());
    for (name, val) in entries {
        let nu = &*name.units();
        if !token_ok(nu) {
            return Ok(Value::Undefined);
        }
        let lo: Vec<u16> = nu.iter().map(|&c| if (b'A' as u16..=b'Z' as u16).contains(&c) { c + 32 } else { c }).collect();
        if seen.iter().any(|s| *s == lo) {
            return Ok(Value::Undefined);
        }
        match val.view() {
            View::Str(s) => {
                if !value_ok(&s.units()) {
                    return Ok(Value::Undefined);
                }
                push_line(&mut lines, nu, &s.units());
            }
            View::Num(_) => {
                let s = vm.to_string(&val)?;
                push_line(&mut lines, nu, &s.units());
            }
            View::Obj(a) => {
                let items: Vec<JsStr> = {
                    let d = a.borrow();
                    if !matches!(d.class, Class::Array) || d.props.is_sparse() {
                        return Ok(Value::Undefined);
                    }
                    let e = d.props.elems();
                    let mut items = Vec::with_capacity(e.len());
                    for i in 0..e.len() {
                        match e.get(i).as_ref().map(|x| x.view()) {
                            Some(View::Str(s)) if value_ok(&s.units()) => items.push(s.clone()),
                            _ => return Ok(Value::Undefined),
                        }
                    }
                    items
                };
                for it in &items {
                    push_line(&mut lines, nu, &it.units());
                }
            }
            _ => return Ok(Value::Undefined),
        }
        flags |= if eq_ascii(&lo, "content-length") {
            1
        } else if eq_ascii(&lo, "transfer-encoding") {
            2
        } else if eq_ascii(&lo, "connection") {
            4
        } else if eq_ascii(&lo, "date") {
            8
        } else {
            0
        };
        let lov = Value::Str(JsStr::from_slice(&lo));
        seen.push(lo);
        snap.push(Value::Str(name));
        snap.push(lov);
        snap.push(val);
    }
    let snap = Value::Obj(vm.new_array(snap));
    Ok(Value::Obj(vm.new_array(vec![Value::Str(JsStr::from_slice(&lines)), Value::Num(flags as f64), snap])))
}
