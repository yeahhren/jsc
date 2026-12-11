use super::*;
use ::url::quirks;
use super::whatwg as W;
use crate::native::arg;

fn usv(vm: &mut Vm, v: &Value) -> JsResult<String> {
    match v.view() {
        View::Str(s) => Ok(units_to_string(&*s.units())),
        _ => {
            let s = vm.to_string(v)?;
            Ok(units_to_string(&*s.units()))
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

thread_local! {
    static BASE: std::cell::RefCell<BaseCache> = const { std::cell::RefCell::new(BaseCache { key: Vec::new(), href: Vec::new(), ok: false, o: None }) };
    static OUT: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct BaseCache {
    key: Vec<u16>,
    href: Vec<u8>,
    ok: bool,
    o: Option<(W::Offs, W::Sch)>,
}

fn js_str(vm: &mut Vm, v: &Value) -> JsResult<JsStr> {
    match v.view() {
        View::Str(s) => Ok(s.clone()),
        _ => vm.to_string(v),
    }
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

fn same(i: &[u16], s: &[u8]) -> bool {
    i.len() == s.len() && i.iter().zip(s).all(|(&a, &b)| a == b as u16)
}

fn input_base(vm: &mut Vm, args: &[Value]) -> JsResult<(JsStr, Option<JsStr>)> {
    let input = js_str(vm, &arg(args, 0))?;
    let base = match arg(args, 1) {
        b if b.is_undefined() => None,
        b => Some(js_str(vm, &b)?),
    };
    Ok((input, base))
}

fn parse(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let (input, base) = input_base(vm, args)?;
    Ok(parse_str(&input, base.as_ref()).map_or(Value::Null, Value::Str))
}

fn can_parse(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let (input, base) = input_base(vm, args)?;
    Ok(Value::Bool(parse_str(&input, base.as_ref()).is_some()))
}

fn href_bytes(s: &JsStr) -> Vec<u8> {
    s.units().iter().map(|&c| c as u8).collect()
}

fn update(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let href = js_str(vm, &arg(args, 0))?;
    let kind = arg(args, 1).as_num().unwrap_or(-1.0) as i32;
    let value = js_str(vm, &arg(args, 2))?;
    match W::update(&href_bytes(&href), kind, &*value.units()) {
        Some(h) => Ok(Value::Str(JsStr::from_latin1(&h))),
        None => Ok(Value::Null),
    }
}

fn origin_of(h: &[u16]) -> Option<JsStr> {
    let o = W::scan(h);
    let scheme: Vec<u8> = h[..o.scheme_end].iter().map(|&c| c as u8).collect();
    let sch = W::Sch::of(&scheme);
    if sch.special() && sch != W::Sch::File {
        let mut v: Vec<u16> = h[..o.scheme_end].to_vec();
        v.extend(b"://".iter().map(|&b| b as u16));
        v.extend_from_slice(&h[o.host_start..o.port_end]);
        return Some(JsStr::new(v));
    }
    if scheme == b"blob" && o.path_end > o.path_start {
        let mut out = Vec::new();
        if W::parse(&h[o.path_start..o.path_end], None, &mut out) {
            let inner: Vec<u16> = out.iter().map(|&b| b as u16).collect();
            let io = W::scan(&inner);
            if matches!(W::Sch::of(&out[..io.scheme_end]), W::Sch::Http | W::Sch::Https) {
                return origin_of(&inner);
            }
        }
    }
    None
}

fn part(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let href = js_str(vm, &arg(args, 0))?;
    let kind = arg(args, 1).as_num().unwrap_or(-1.0) as i32;
    Ok(part_of(&href, kind))
}

fn part_of(href: &JsStr, kind: i32) -> Value {
    part_with(href, &W::scan(&*href.units()), kind)
}

fn part_with(href: &JsStr, o: &W::Offs, kind: i32) -> Value {
    let h = &*href.units();
    let sl = |a: usize, b: usize| -> Value { Value::Str(if a >= b { JsStr::empty() } else { href.slice(a, b) }) };
    match kind {
        1 => sl(0, o.scheme_end + 1),
        2 => sl(o.user.0, o.user.1),
        3 => sl(o.pass.0, o.pass.1),
        4 => sl(o.host_start, o.port_end),
        5 => sl(o.host_start, o.host_end),
        6 => sl(o.host_end + 1, o.port_end),
        7 => sl(o.path_start, o.path_end),
        8 => {
            if o.query_end > o.path_end + 1 {
                sl(o.path_end, o.query_end)
            } else {
                sl(0, 0)
            }
        }
        9 => {
            if o.len > o.query_end + 1 {
                sl(o.query_end, o.len)
            } else {
                sl(0, 0)
            }
        }
        10 => Value::Str(origin_of(h).unwrap_or_else(|| JsStr::from("null"))),
        _ => Value::Undefined,
    }
}

pub struct UrlData {
    href: JsStr,
    o: Option<W::Offs>,
    sp: Value,
    dirty: bool,
}

impl UrlData {
    fn offs(&mut self) -> &W::Offs {
        if self.o.is_none() {
            self.o = Some(W::scan(&*self.href.units()));
        }
        self.o.as_ref().unwrap()
    }

    fn set(&mut self, h: JsStr) {
        self.href = h;
        self.o = None;
        self.dirty = false;
    }
}

impl crate::gc::trace::Trace for UrlData {
    fn trace(&self, t: &mut dyn crate::gc::trace::Tracer) {
        self.sp.trace(t);
        self.href.trace(t);
    }
}
crate::host_traced!(UrlData);

fn with_url<R>(vm: &mut Vm, this: &Value, label: &str, f: impl FnOnce(&mut UrlData) -> R) -> JsResult<R> {
    if let Some(o) = this.as_object() {
        if let Class::Host(h) = &mut o.borrow_mut().class {
            if let Some(d) = h.downcast_mut::<UrlData>() {
                return Ok(f(d));
            }
        }
    }
    let read = if label.is_empty() { "URL" } else { label };
    if this.is_undefined() {
        return vm.type_error(&format!("Cannot read properties of undefined (reading '{read}')"));
    }
    if this.is_null() {
        return vm.type_error(&format!("Cannot read properties of null (reading '{read}')"));
    }
    if label.is_empty() {
        return vm.type_error("Receiver must be an instance of class URL");
    }
    vm.type_error(&format!("Cannot read private member {label} from an object whose class did not declare it"))
}

fn new_url(vm: &mut Vm, proto: Option<Obj>, href: JsStr) -> Value {
    let proto = proto.or_else(|| vm.intr.protos.get("URL.prototype").cloned()).unwrap_or_else(|| vm.intr.object_proto.clone());
    Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(UrlData { href, o: None, sp: Value::Undefined, dirty: false }))))
}

fn url_str(vm: &mut Vm, v: &Value) -> JsResult<JsStr> {
    if let Some(o) = v.as_object() {
        if let Class::Host(h) = &o.borrow().class {
            if let Some(d) = h.downcast_ref::<UrlData>() {
                if !d.dirty {
                    return Ok(d.href.clone());
                }
            }
        }
    }
    js_str(vm, v)
}

fn invalid_url(vm: &mut Vm, input: &JsStr, base: Option<&JsStr>) -> Value {
    let e = vm.make_error(ErrorKind::Type, "Invalid URL");
    if let Some(o) = e.as_object() {
        o.set_raw("code", Value::str("ERR_INVALID_URL"), ALL);
        o.set_raw("input", Value::Str(input.clone()), ALL);
        if let Some(b) = base {
            o.set_raw("base", Value::Str(b.clone()), ALL);
        }
    }
    e
}

fn parse_str(input: &JsStr, base: Option<&JsStr>) -> Option<JsStr> {
    let u = &*input.units();
    if W::canonical(u) {
        return Some(input.clone());
    }
    OUT.with(|o| {
        let mut out = o.borrow_mut();
        let ok = match base {
            None => W::parse(u, None, &mut out),
            Some(b) => BASE.with(|c| {
                let mut c = c.borrow_mut();
                if c.key.as_slice() != &*b.units() {
                    c.key.clear();
                    c.key.extend_from_slice(&*b.units());
                    let mut bo = std::mem::take(&mut c.href);
                    bo.clear();
                    c.ok = W::parse(&*b.units(), None, &mut bo);
                    c.href = bo;
                    c.o = None;
                }
                if !c.ok {
                    return false;
                }
                if c.o.is_none() {
                    let b = W::Base::new(&c.href);
                    let v = (b.o, b.sch);
                    c.o = Some(v);
                }
                let (bo, sch) = c.o.unwrap();
                let base = W::Base { s: &c.href, o: bo, sch };
                W::simple_rel(u, &base, &mut out) || W::parse(u, Some(&base), &mut out)
            }),
        };
        if !ok {
            return None;
        }
        Some(if same(&*input.units(), &out) { input.clone() } else { JsStr::from_latin1(&out) })
    })
}

fn url_ctor(vm: &mut Vm, _: &Value, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt.cloned() else { return vm.type_error("Class constructor URL cannot be invoked without 'new'") };
    if args.is_empty() {
        return throw_code(vm, ErrorKind::Type, "ERR_MISSING_ARGS", "The \"url\" argument must be specified");
    }
    let input = js_str(vm, &args[0])?;
    let base = match args.get(1) {
        None => None,
        Some(b) if b.is_undefined() => None,
        Some(b) => Some(url_str(vm, b)?),
    };
    let proto = if vm.intr.protos.get("URL").is_some_and(|c| c.ptr_eq(&nt)) {
        None
    } else {
        let nt = crate::gc::root::Rooted::new(nt);
        let p = vm.get_str(&nt, "prototype")?;
        p.as_object().cloned()
    };
    match parse_str(&input, base.as_ref()) {
        Some(h) => Ok(new_url(vm, proto, h)),
        None => Err(invalid_url(vm, &input, base.as_ref())),
    }
}

fn url_init(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    if let (Some(c), Some(p)) = (arg(args, 0).as_object().cloned(), arg(args, 1).as_object().cloned()) {
        vm.intr.protos.insert("URL", c);
        vm.intr.protos.insert("URL.prototype", p);
    }
    if let Some(p) = arg(args, 2).as_object().cloned() {
        vm.intr.protos.insert("URLSearchParams.prototype", p);
    }
    if let Some(f) = arg(args, 3).as_object().cloned() {
        vm.intr.protos.insert("URL.flush", f);
    }
    Ok(Value::Undefined)
}

fn url_kind(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    Ok(Value::int(arg(args, 0).as_object().map_or(0, |o| kind_of(vm, o))))
}

pub fn kind_of(vm: &Vm, o: &Obj) -> i32 {
    if let Class::Host(h) = &o.borrow().class {
        if h.is::<UrlData>() {
            return 1;
        }
    }
    let Some(sp) = vm.intr.protos.get("URLSearchParams.prototype") else { return 0 };
    let mut cur = o.borrow().proto.clone();
    let mut n = 0;
    while let Some(p) = cur {
        if p.ptr_eq(sp) {
            return 2;
        }
        if p.is_proxy() || n > 64 {
            break;
        }
        n += 1;
        cur = p.borrow().proto.clone();
    }
    0
}

fn url_wrap(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let h = js_str(vm, &arg(args, 0))?;
    Ok(new_url(vm, None, h))
}

fn url_new(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let input = js_str(vm, &arg(args, 0))?;
    let base = match arg(args, 1) {
        b if b.is_undefined() => None,
        b => Some(url_str(vm, &b)?),
    };
    Ok(match parse_str(&input, base.as_ref()) {
        Some(h) => new_url(vm, None, h),
        None => Value::Null,
    })
}

fn url_get(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let kind = arg(args, 1).as_num().unwrap_or(-1.0) as i32;
    getter(vm, &arg(args, 0), kind)
}

fn getter(vm: &mut Vm, this: &Value, kind: i32) -> JsResult<Value> {
    let label = if kind == 0 || kind == 8 { "" } else { "#context" };
    let r = with_url(vm, this, label, |d| {
        if d.dirty && (kind == 0 || kind == 8) {
            return Value::Null;
        }
        if kind == 0 {
            return Value::Str(d.href.clone());
        }
        let h = d.href.clone();
        part_with(&h, d.offs(), kind)
    })?;
    if !r.is_null() {
        return Ok(r);
    }
    if let Some(f) = vm.intr.protos.get("URL.flush").cloned() {
        vm.call_obj(&f, &Value::Undefined, std::slice::from_ref(this))?;
    }
    with_url(vm, this, label, |d| {
        if kind == 0 {
            return Value::Str(d.href.clone());
        }
        let h = d.href.clone();
        part_with(&h, d.offs(), kind)
    })
}

fn url_set(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let kind = arg(args, 1).as_num().unwrap_or(-1.0) as i32;
    let value = js_str(vm, &arg(args, 2))?;
    with_url(vm, &arg(args, 0), "#context", |d| {
        if kind == 0 {
            return match parse_str(&value, None) {
                Some(h) => {
                    d.set(h);
                    Value::int(if d.sp.is_undefined() { 1 } else { 2 })
                }
                None => Value::Null,
            };
        }
        match W::update(&href_bytes(&d.href), kind, &*value.units()) {
            Some(h) => {
                let old = part_of(&d.href, 8);
                let nh = JsStr::from_latin1(&h);
                let changed = !d.sp.is_undefined() && !crate::convert::strict_equals(&old, &part_of(&nh, 8));
                d.set(nh);
                Value::int(if changed { 2 } else { 1 })
            }
            None => {
                d.dirty = false;
                Value::int(0)
            }
        }
    })
}

fn url_state(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let op = arg(args, 1).as_num().unwrap_or(-1.0) as i32;
    let v = arg(args, 2);
    with_url(vm, &arg(args, 0), if op >= 2 { "#searchParams" } else { "#context" }, |d| match op {
        0 => Value::Bool(d.dirty),
        1 => {
            d.dirty = true;
            Value::Undefined
        }
        2 => d.sp.clone(),
        3 => {
            d.sp = v;
            Value::Undefined
        }
        _ => Value::Undefined,
    })
}

const GETTERS: [(&str, i32); 11] = [("origin", 10), ("protocol", 1), ("username", 2), ("password", 3), ("host", 4), ("hostname", 5), ("port", 6), ("pathname", 7), ("hash", 9), ("href", 0), ("search", 8)];

pub fn make(vm: &mut Vm, name: &str) -> Option<Obj> {
    if name == "url.URL" {
        return Some(vm.native_ctor("URL", 1, url_ctor));
    }
    if let Some(m) = name.strip_prefix("url.method:") {
        let m: &'static str = match m {
            "toString" => "toString",
            "toJSON" => "toJSON",
            _ => return None,
        };
        return Some(vm.native_fn(m, 0, |vm, this, _, _| getter(vm, this, 0)));
    }
    let field = name.strip_prefix("url.get:")?;
    let &(_, kind) = GETTERS.iter().find(|(n, _)| *n == field)?;
    Some(vm.native_fn(&format!("get {field}"), 0, move |vm, this, _, _| getter(vm, this, kind)))
}

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "url.parse" => (parse, 2, "parse"),
        "url.canParse" => (can_parse, 2, "canParse"),
        "url.update" => (update, 3, "update"),
        "url.part" => (part, 2, "part"),
        "url.init" => (url_init, 3, "init"),
        "url.kind" => (url_kind, 1, "kind"),
        "url.wrap" => (url_wrap, 1, "wrap"),
        "url.new" => (url_new, 2, "parse"),
        "url.get" => (url_get, 2, "get"),
        "url.set" => (url_set, 3, "set"),
        "url.state" => (url_state, 3, "state"),
        "url.domainToASCII" => (domain_to_ascii, 1, "domainToASCII"),
        "url.domainToUnicode" => (domain_to_unicode, 1, "domainToUnicode"),
        "url.spParse" => (sp_parse, 1, "parseParams"),
        "url.spSerialize" => (sp_serialize, 1, "serializeParams"),
        "url.spRecord" => (sp_record, 1, "recordParams"),
        "url.filePath" => (file_path, 3, "filePath"),
        _ => return None,
    })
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
                View::Str(s) => form_encode(&*s.units(), &mut out),
                _ => {
                    let s = vm.to_string(v)?;
                    form_encode(&*s.units(), &mut out)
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
                crate::property::PropKey::Index(i) => crate::convert::int_to_jsstr(*i as i64),
                _ => return vm.type_error("Cannot convert a Symbol value to a string"),
            },
        };
        let v = vm.get(&o, &key)?;
        let v = well_formed(vm.to_string(&v)?);
        match seen.get(&*k.units()) {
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
        let host = to_unicode(&units_to_string(&*hostname.units()));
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
