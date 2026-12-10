use super::*;
use ::url::{quirks, Url};

fn usv(vm: &mut Vm, v: &Value) -> JsResult<String> {
    match v.view() {
        View::Str(s) => Ok(units_to_string(s.units())),
        _ => {
            let s = vm.to_string(v)?;
            Ok(units_to_string(s.units()))
        }
    }
}

fn units_to_string(u: &[u16]) -> String {
    if u.iter().all(|&c| c < 128) {
        let mut s = String::with_capacity(u.len());
        s.extend(u.iter().map(|&c| c as u8 as char));
        return s;
    }
    String::from_utf16_lossy(u)
}

fn js(s: &str) -> Value {
    Value::Str(super::codec::str_to_js(s))
}

type Fix = Option<(String, String)>;

thread_local! {
    static BASE: std::cell::RefCell<Option<(Vec<u16>, Url, Fix)>> = const { std::cell::RefCell::new(None) };
}

fn js_str(vm: &mut Vm, v: &Value) -> JsResult<JsStr> {
    match v.view() {
        View::Str(s) => Ok(s.clone()),
        _ => vm.to_string(v),
    }
}

fn host_span(t: &str) -> Option<(usize, usize)> {
    let colon = t.find(':')?;
    let start = colon + 1 + t[colon + 1..].bytes().take_while(|&b| b == b'/' || b == b'\\').count();
    if start < colon + 3 {
        return None;
    }
    let end = t[start..].find(['/', '\\', '?', '#']).map_or(t.len(), |i| start + i);
    let at = t[start..end].rfind('@').map_or(start, |i| start + i + 1);
    if t[at..end].starts_with('[') {
        return None;
    }
    let he = t[at..end].find(':').map_or(end, |i| at + i);
    Some((at, he))
}

fn xn_host(host: &str) -> Option<(String, String)> {
    if !host.is_ascii() {
        return None;
    }
    let low = host.to_ascii_lowercase();
    if !low.contains("xn--") || low.contains("xo--") {
        return None;
    }
    Some((low.replace("xn--", "xo--"), low))
}

fn parse_fixed(t: &str, base: Option<&Url>) -> Option<(Url, Fix)> {
    let go = |s: &str| match base {
        Some(b) => b.join(s).ok(),
        None => Url::parse(s).ok(),
    };
    if let Some(u) = go(t) {
        return Some((u, None));
    }
    let (a, b) = host_span(t)?;
    let (sub, low) = xn_host(&t[a..b])?;
    let u = go(&format!("{}{}{}", &t[..a], sub, &t[b..]))?;
    (u.host_str() == Some(sub.as_str())).then_some((u, Some((sub, low))))
}

fn fixed_href<'a>(u: &'a Url, fix: &Fix) -> std::borrow::Cow<'a, str> {
    use ::url::Position as P;
    let raw = u.as_str();
    match fix {
        Some((sub, real)) if u.host_str() == Some(sub.as_str()) => {
            let (a, b) = (u[..P::BeforeHost].len(), u[..P::AfterHost].len());
            std::borrow::Cow::Owned(format!("{}{}{}", &raw[..a], real, &raw[b..]))
        }
        _ => std::borrow::Cow::Borrowed(raw),
    }
}

fn parse_url(vm: &mut Vm, args: &[Value]) -> JsResult<(Option<(Url, Fix)>, JsStr)> {
    let input = js_str(vm, &args.first().cloned().unwrap_or(Value::Undefined))?;
    let text = units_to_string(input.units());
    let base = args.get(1).cloned().unwrap_or(Value::Undefined);
    if base.is_undefined() {
        return Ok((parse_fixed(&text, None), input));
    }
    let base = js_str(vm, &base)?;
    let r = BASE.with(|c| {
        let mut c = c.borrow_mut();
        if !matches!(c.as_ref(), Some((k, _, _)) if k.as_slice() == base.units()) {
            let (b, f) = parse_fixed(&units_to_string(base.units()), None)?;
            *c = Some((base.units().to_vec(), b, f));
        }
        let (_, b, bf) = c.as_ref()?;
        let (u, f) = parse_fixed(&text, Some(b))?;
        let f = f.or_else(|| bf.clone().filter(|(sub, _)| u.host_str() == Some(sub.as_str()) && !text.to_ascii_lowercase().contains("xo--")));
        Some((u, f))
    });
    Ok((r, input))
}

fn same(i: &[u16], s: &str) -> bool {
    i.len() == s.len() && i.iter().zip(s.bytes()).all(|(&a, b)| a == b as u16)
}

fn parts(vm: &mut Vm, u: &Url, fix: &Fix, input: Option<&JsStr>) -> Value {
    use ::url::Position as P;
    let fixed = fixed_href(u, fix);
    let s: &str = &fixed;
    let href = match input {
        Some(i) if same(i.units(), s) => Value::Str(i.clone()),
        _ => js(s),
    };
    let ascii = s.is_ascii();
    let at = |p: P| -> Value {
        let b = u[..p].len();
        Value::Num(if ascii { b } else { s[..b].encode_utf16().count() } as f64)
    };
    let user = u[..P::BeforeUsername].len();
    let pass = u[..P::BeforePassword].len();
    let span = |b: usize, n: usize| -> (Value, Value) {
        let (b, e) = if ascii { (b, b + n) } else { (s[..b].encode_utf16().count(), s[..b + n].encode_utf16().count()) };
        (Value::Num(b as f64), Value::Num(e as f64))
    };
    let (ub, ue) = span(user, u.username().len());
    let (pb, pe) = span(pass, u.password().map_or(0, |p| p.len()));
    let items = vec![
        href,
        at(P::AfterScheme),
        ub,
        ue,
        pb,
        pe,
        at(P::BeforeHost),
        at(P::AfterHost),
        at(P::BeforePort),
        at(P::AfterPort),
        at(P::BeforePath),
        at(P::AfterPath),
        at(P::AfterQuery),
    ];
    Value::Obj(vm.new_array(items))
}

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "url.parse" => (parse, 2, "parse"),
        "url.canParse" => (can_parse, 2, "canParse"),
        "url.update" => (update, 3, "update"),
        "url.origin" => (origin, 1, "origin"),
        "url.domainToASCII" => (domain_to_ascii, 1, "domainToASCII"),
        "url.domainToUnicode" => (domain_to_unicode, 1, "domainToUnicode"),
        "url.spParse" => (sp_parse, 1, "parseParams"),
        "url.spSerialize" => (sp_serialize, 1, "serializeParams"),
        "url.spRecord" => (sp_record, 1, "recordParams"),
        "url.filePath" => (file_path, 3, "filePath"),
        _ => return None,
    })
}

fn parse(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    match parse_url(vm, args)? {
        (Some((u, fix)), input) => Ok(parts(vm, &u, &fix, Some(&input))),
        (None, _) => Ok(Value::Null),
    }
}

fn can_parse(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    Ok(Value::Bool(parse_url(vm, args)?.0.is_some()))
}

fn update(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let href = usv(vm, &args.first().cloned().unwrap_or(Value::Undefined))?;
    let kind = args.get(1).and_then(|v| v.as_num()).unwrap_or(-1.0) as i32;
    let value = usv(vm, &args.get(2).cloned().unwrap_or(Value::Undefined))?;
    let Some((mut u, mut fix)) = parse_fixed(&href, None) else { return Ok(Value::Null) };
    let mut set_host = |u: &mut Url, f: fn(&mut Url, &str) -> Result<(), ()>| -> bool {
        if f(u, &value).is_ok() {
            fix = fix.take().filter(|(sub, _)| u.host_str() == Some(sub.as_str()));
            return true;
        }
        let end = value.find(['/', '\\', '?', '#', ':']).unwrap_or(value.len());
        let Some((sub, low)) = xn_host(&value[..end]) else { return false };
        if f(u, &format!("{}{}", sub, &value[end..])).is_err() || u.host_str() != Some(sub.as_str()) {
            return false;
        }
        fix = Some((sub, low));
        true
    };
    let ok = match kind {
        0 => quirks::set_href(&mut u, &value).is_ok(),
        1 => quirks::set_protocol(&mut u, &value).is_ok(),
        2 => quirks::set_username(&mut u, &value).is_ok(),
        3 => quirks::set_password(&mut u, &value).is_ok(),
        4 => set_host(&mut u, quirks::set_host),
        5 => set_host(&mut u, quirks::set_hostname),
        6 => quirks::set_port(&mut u, &value).is_ok(),
        7 => {
            quirks::set_pathname(&mut u, &value);
            true
        }
        8 => {
            quirks::set_search(&mut u, &value);
            true
        }
        9 => {
            quirks::set_hash(&mut u, &value);
            true
        }
        _ => false,
    };
    if !ok || fixed_href(&u, &fix) == href {
        return Ok(Value::Null);
    }
    Ok(parts(vm, &u, &fix, None))
}

fn origin(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let href = usv(vm, &args.first().cloned().unwrap_or(Value::Undefined))?;
    match Url::parse(&href) {
        Ok(u) => Ok(js(&quirks::origin(&u))),
        Err(_) => Ok(js("null")),
    }
}

fn domain_to_ascii(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let d = usv(vm, &args.first().cloned().unwrap_or(Value::Undefined))?;
    let r = quirks::domain_to_ascii(&d);
    if !r.is_empty() {
        return Ok(js(&r));
    }
    match xn_host(&d) {
        Some((sub, low)) if quirks::domain_to_ascii(&sub) == sub => Ok(js(&low)),
        _ => Ok(js(&r)),
    }
}

fn to_unicode(d: &str) -> String {
    let r = quirks::domain_to_unicode(d);
    if !r.is_empty() {
        return r;
    }
    let Some((sub, low)) = xn_host(d) else { return r };
    if quirks::domain_to_ascii(&sub) != sub {
        return r;
    }
    low.split('.')
        .map(|l| {
            if l.starts_with("xn--") {
                let u = quirks::domain_to_unicode(l);
                if u.is_empty() { l.to_string() } else { u }
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

fn domain_to_unicode(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let d = usv(vm, &args.first().cloned().unwrap_or(Value::Undefined))?;
    Ok(js(&to_unicode(&d)))
}

fn hexval(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'F' => Some(b - b'A' + 10),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

fn decode_form(bytes: &[u8]) -> Value {
    let plain = bytes.iter().all(|&b| b < 128 && b != b'+' && b != b'%');
    if plain {
        return Value::Str(JsStr::from_latin1(bytes));
    }
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'+' {
            out.push(b' ');
        } else if b == b'%' && i + 2 < bytes.len() {
            match (hexval(bytes[i + 1]), hexval(bytes[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h << 4 | l);
                    i += 3;
                    continue;
                }
                _ => out.push(b),
            }
        } else {
            out.push(b);
        }
        i += 1;
    }
    Value::Str(codec::utf8_decode(&out))
}

fn sp_parse(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let s = usv(vm, &args.first().cloned().unwrap_or(Value::Undefined))?;
    let mut b = s.as_bytes();
    if b.first() == Some(&b'?') {
        b = &b[1..];
    }
    let mut items: Vec<Value> = Vec::new();
    for seq in b.split(|&c| c == b'&') {
        if seq.is_empty() {
            continue;
        }
        let (k, v) = match seq.iter().position(|&c| c == b'=') {
            Some(p) => (&seq[..p], &seq[p + 1..]),
            None => (seq, &seq[seq.len()..]),
        };
        items.push(decode_form(k));
        items.push(decode_form(v));
    }
    Ok(Value::Obj(vm.new_array(items)))
}

const HEX_UP: &[u8; 16] = b"0123456789ABCDEF";

fn form_byte(out: &mut Vec<u16>, b: u8) {
    if b.is_ascii_alphanumeric() || matches!(b, b'*' | b'-' | b'.' | b'_') {
        out.push(b as u16);
    } else if b == b' ' {
        out.push(b'+' as u16);
    } else {
        out.push(b'%' as u16);
        out.push(HEX_UP[(b >> 4) as usize] as u16);
        out.push(HEX_UP[(b & 15) as usize] as u16);
    }
}

pub fn form_encode(s: &[u16], out: &mut Vec<u16>) {
    let mut i = 0;
    while i < s.len() {
        let c = s[i] as u32;
        if c < 0x80 {
            form_byte(out, c as u8);
            i += 1;
            continue;
        }
        let cp = if (0xD800..0xDC00).contains(&c) && i + 1 < s.len() && (0xDC00..0xE000).contains(&(s[i + 1] as u32)) {
            i += 1;
            0x10000 + ((c - 0xD800) << 10) + (s[i] as u32 - 0xDC00)
        } else if (0xD800..0xE000).contains(&c) {
            0xFFFD
        } else {
            c
        };
        let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
        let mut buf = [0u8; 4];
        for &b in ch.encode_utf8(&mut buf).as_bytes() {
            form_byte(out, b);
        }
        i += 1;
    }
}

fn sp_serialize(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let Some(list) = args.first().and_then(|v| v.as_object()).cloned() else { return Ok(Value::Str(JsStr::empty())) };
    let fast: Option<Vec<Value>> = {
        let b = list.borrow();
        let e = b.props.elems();
        if b.props.array_plain() && (0..e.len()).all(|i| e.get(i).is_some()) {
            Some((0..e.len()).map(|i| e.get(i).unwrap_or(Value::Undefined)).collect())
        } else {
            None
        }
    };
    let items = match fast {
        Some(v) => v,
        None => {
            let lenv = vm.get_str(&list, "length")?;
            let n = vm.to_length(&lenv)? as u64;
            let mut v = crate::gc::root::Rooted::new(Vec::with_capacity(n as usize));
            for i in 0..n {
                v.push(vm.get(&list, &crate::property::PropKey::Index(i as u32))?);
            }
            v.into_inner()
        }
    };
    let items = crate::gc::root::Rooted::new(items);
    let mut out: Vec<u16> = Vec::new();
    let mut i = 0;
    while i + 1 < items.len() {
        if i > 0 {
            out.push(b'&' as u16);
        }
        for (j, v) in [&items[i], &items[i + 1]].into_iter().enumerate() {
            if j == 1 {
                out.push(b'=' as u16);
            }
            match v.view() {
                View::Str(s) => form_encode(s.units(), &mut out),
                _ => {
                    let s = vm.to_string(v)?;
                    form_encode(s.units(), &mut out)
                }
            }
        }
        i += 2;
    }
    Ok(Value::Str(JsStr::new(out)))
}

fn well_formed(s: JsStr) -> JsStr {
    let u = s.units();
    let bad = |i: usize| -> bool {
        let c = u[i];
        if (0xD800..0xDC00).contains(&c) {
            !(i + 1 < u.len() && (0xDC00..0xE000).contains(&u[i + 1]))
        } else if (0xDC00..0xE000).contains(&c) {
            !(i > 0 && (0xD800..0xDC00).contains(&u[i - 1]))
        } else {
            false
        }
    };
    if !(0..u.len()).any(bad) {
        return s;
    }
    let out: Vec<u16> = (0..u.len()).map(|i| if bad(i) { 0xFFFD } else { u[i] }).collect();
    JsStr::new(out)
}

fn sp_record(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let Some(o) = args.first().and_then(|v| v.as_object()).cloned() else { return Ok(Value::Obj(vm.new_array(Vec::new()))) };
    let mut items: Vec<Value> = Vec::new();
    let mut seen: rustc_hash::FxHashMap<Vec<u16>, usize> = Default::default();
    for key in vm.own_keys(&o)? {
        let Some(p) = vm.get_own_property(&o, &key)? else { continue };
        if !p.enumerable() {
            continue;
        }
        let k = match key.as_jsstr() {
            Some(s) => well_formed(s),
            None => match &key {
                crate::property::PropKey::Index(i) => JsStr::from(i.to_string()),
                _ => return vm.type_error("Cannot convert a Symbol value to a string"),
            },
        };
        let v = vm.get(&o, &key)?;
        let v = well_formed(vm.to_string(&v)?);
        match seen.get(k.units()) {
            Some(&at) => items[at] = Value::Str(v),
            None => {
                seen.insert(k.units().to_vec(), items.len() + 1);
                items.push(Value::Str(k));
                items.push(Value::Str(v));
            }
        }
    }
    Ok(Value::Obj(vm.new_array(items)))
}

const SLASH: u16 = b'/' as u16;
const BACKSLASH: u16 = b'\\' as u16;

fn file_path(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let pathname = vm.to_string(&args.first().cloned().unwrap_or(Value::Undefined))?;
    let hostname = vm.to_string(&args.get(1).cloned().unwrap_or(Value::Undefined))?;
    let windows = args.get(2).is_some_and(|v| v.to_boolean());
    let p = pathname.units();
    if !windows && !hostname.is_empty() {
        let platform = match std::env::consts::OS {
            "windows" => "win32",
            "macos" => "darwin",
            os => os,
        };
        let msg = format!("File URL host must be \"localhost\" or empty on {platform}");
        return throw_code(vm, ErrorKind::Type, "ERR_INVALID_FILE_URL_HOST", &msg);
    }
    let encoded_msg = if windows { "File URL path must not include encoded \\ or / characters" } else { "File URL path must not include encoded / characters" };
    for n in 0..p.len() {
        if p[n] == b'%' as u16 {
            let second = p.get(n + 1).copied().unwrap_or(0);
            let third = p.get(n + 2).copied().unwrap_or(0) | 0x20;
            if (second == b'2' as u16 && third == b'f' as u16) || (windows && second == b'5' as u16 && third == b'c' as u16) {
                return throw_code(vm, ErrorKind::Type, "ERR_INVALID_FILE_URL_PATH", encoded_msg);
            }
        }
    }
    let src: Vec<u16> = if windows { p.iter().map(|&c| if c == SLASH { BACKSLASH } else { c }).collect() } else { p.to_vec() };
    let Some(decoded) = super::qs::decode_component(&src) else {
        return vm.throw(ErrorKind::Uri, "URI malformed");
    };
    if !windows {
        return Ok(Value::Str(JsStr::new(decoded)));
    }
    if !hostname.is_empty() {
        let host = to_unicode(&units_to_string(hostname.units()));
        let mut out: Vec<u16> = vec![BACKSLASH, BACKSLASH];
        out.extend(host.encode_utf16());
        out.extend_from_slice(&decoded);
        return Ok(Value::Str(JsStr::new(out)));
    }
    let letter = decoded.get(1).copied().unwrap_or(0) | 0x20;
    if !(b'a' as u16..=b'z' as u16).contains(&letter) || decoded.get(2) != Some(&(b':' as u16)) {
        return throw_code(vm, ErrorKind::Type, "ERR_INVALID_FILE_URL_PATH", "File URL path must be absolute");
    }
    Ok(Value::Str(JsStr::from_slice(&decoded[1..])))
}
