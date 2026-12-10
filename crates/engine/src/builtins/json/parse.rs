use crate::value::View;
use crate::native::arg;
use crate::object::Obj;
use crate::property::{Prop, PropKey, ALL};
use crate::shape::Shape;
use crate::string::JsStr;
use std::cell::RefCell;
use std::rc::Rc;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub struct RecData {
    value: Value,
    source: Option<JsStr>,
    elements: Vec<Rec>,
    entries: Vec<(PropKey, Rec)>,
}

pub struct Rec(Option<Box<RecData>>);

impl Rec {
    fn leaf(value: Value, source: JsStr) -> Rec {
        Rec(Some(Box::new(RecData { value, source: Some(source), elements: Vec::new(), entries: Vec::new() })))
    }

    fn node(value: Value, elements: Vec<Rec>, entries: Vec<(PropKey, Rec)>) -> Rec {
        Rec(Some(Box::new(RecData { value, source: None, elements, entries })))
    }

    fn none() -> Rec {
        Rec(None)
    }
}

struct ShapeCache {
    shapes: Vec<Rc<Shape>>,
    next: usize,
}

thread_local! {
    static KEY_CACHE: RefCell<Vec<Option<(Box<[u16]>, PropKey)>>> = RefCell::new((0..128).map(|_| None).collect());
    static SHAPE_CACHE: RefCell<ShapeCache> = const { RefCell::new(ShapeCache { shapes: Vec::new(), next: 0 }) };
}

fn cached_key(units: &[u16]) -> PropKey {
    let n = units.len();
    if n == 0 || n > 32 {
        return PropKey::from_units(units);
    }
    let h = (n * 7 + units[0] as usize * 31 + units[n - 1] as usize * 131 + units[n / 2] as usize) & 127;
    KEY_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((s, k)) = &c[h] {
            if **s == *units {
                return k.clone();
            }
        }
        let k = PropKey::from_units(units);
        c[h] = Some((units.into(), k.clone()));
        k
    })
}

fn shape_for(fields: &[(PropKey, Value)]) -> Option<Rc<Shape>> {
    SHAPE_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        for sh in &c.shapes {
            if sh.len() == fields.len() && sh.keys().iter().zip(fields).all(|(a, (b, _))| a == b) {
                return Some(sh.clone());
            }
        }
        let mut sh = Shape::root();
        for (k, _) in fields {
            if !matches!(k, PropKey::Str(_)) || sh.find(k).is_some() {
                return None;
            }
            sh = sh.add(k);
        }
        if c.shapes.len() < 16 {
            c.shapes.push(sh.clone());
        } else {
            let i = c.next;
            c.shapes[i] = sh.clone();
            c.next = (i + 1) % 16;
        }
        Some(sh)
    })
}

struct Parser<'a> {
    src: &'a [u16],
    pos: usize,
    record: bool,
    fields: Vec<(PropKey, Value)>,
}

type PResult<T> = Result<T, String>;

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u16> {
        self.src.get(self.pos).copied()
    }

    fn error<T>(&self) -> PResult<T> {
        match self.peek() {
            Some(c) => {
                let ch = char::from_u32(c as u32).unwrap_or('\u{FFFD}');
                Err(format!("Unexpected token '{ch}', position {}", self.pos))
            }
            None => Err("Unexpected end of JSON input".to_string()),
        }
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(0x20 | 0x09 | 0x0A | 0x0D)) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, c: u8) -> PResult<()> {
        if self.peek() == Some(c as u16) {
            self.pos += 1;
            Ok(())
        } else {
            self.error()
        }
    }

    fn literal(&mut self, word: &str) -> PResult<()> {
        for b in word.bytes() {
            self.expect(b)?;
        }
        Ok(())
    }

    fn value(&mut self, vm: &mut Vm) -> PResult<(Value, Rec)> {
        self.skip_ws();
        let start = self.pos;
        let v = match self.peek() {
            Some(c) if c == b'{' as u16 => return self.object(vm),
            Some(c) if c == b'[' as u16 => return self.array(vm),
            Some(c) if c == b'"' as u16 => Value::Str(self.string()?),
            Some(c) if c == b't' as u16 => self.literal("true").map(|_| Value::Bool(true))?,
            Some(c) if c == b'f' as u16 => self.literal("false").map(|_| Value::Bool(false))?,
            Some(c) if c == b'n' as u16 => self.literal("null").map(|_| Value::Null)?,
            Some(c) if c == b'-' as u16 || (b'0' as u16..=b'9' as u16).contains(&c) => self.number()?,
            _ => return self.error(),
        };
        let rec = if self.record {
            Rec::leaf(v.clone(), JsStr::new(self.src[start..self.pos].to_vec()))
        } else {
            Rec::none()
        };
        Ok((v, rec))
    }

    fn number(&mut self) -> PResult<Value> {
        let start = self.pos;
        if self.peek() == Some(b'-' as u16) {
            self.pos += 1;
        }
        let digits = |p: &mut Parser<'_>| {
            let s = p.pos;
            while matches!(p.peek(), Some(c) if (b'0' as u16..=b'9' as u16).contains(&c)) {
                p.pos += 1;
            }
            p.pos > s
        };
        if self.peek() == Some(b'0' as u16) {
            self.pos += 1;
        } else if !digits(self) {
            return self.error();
        }
        if self.peek() == Some(b'.' as u16) {
            self.pos += 1;
            if !digits(self) {
                return self.error();
            }
        }
        if matches!(self.peek(), Some(c) if c == b'e' as u16 || c == b'E' as u16) {
            self.pos += 1;
            if matches!(self.peek(), Some(c) if c == b'+' as u16 || c == b'-' as u16) {
                self.pos += 1;
            }
            if !digits(self) {
                return self.error();
            }
        }
        let lit = &self.src[start..self.pos];
        let (neg, ds) = if lit[0] == b'-' as u16 { (true, &lit[1..]) } else { (false, lit) };
        if ds.len() <= 15 && ds.iter().all(|c| (b'0' as u16..=b'9' as u16).contains(c)) {
            let mut n: i64 = 0;
            for &c in ds {
                n = n * 10 + (c - b'0' as u16) as i64;
            }
            let v = if neg { -n } else { n };
            if v >= i32::MIN as i64 && v <= i32::MAX as i64 && !(neg && n == 0) {
                return Ok(Value::int(v as i32));
            }
            let x = n as f64;
            return Ok(Value::Num(if neg { -x } else { x }));
        }
        let mut buf = [0u8; 64];
        let text: String;
        let s = if lit.len() <= buf.len() {
            for (o, u) in buf.iter_mut().zip(lit) {
                *o = *u as u8;
            }
            unsafe { std::str::from_utf8_unchecked(&buf[..lit.len()]) }
        } else {
            text = lit.iter().map(|u| *u as u8 as char).collect();
            text.as_str()
        };
        Ok(Value::Num(s.parse::<f64>().unwrap_or(f64::NAN)))
    }

    fn hex4(&mut self) -> PResult<u16> {
        let mut v = 0u16;
        for _ in 0..4 {
            let Some(c) = self.peek() else { return self.error() };
            let Some(d) = char::from_u32(c as u32).and_then(|c| c.to_digit(16)) else {
                return self.error();
            };
            v = v * 16 + d as u16;
            self.pos += 1;
        }
        Ok(v)
    }

    fn plain_end(&self) -> Option<usize> {
        let rest = &self.src[self.pos..];
        let i = rest.iter().position(|&c| c == 0x22 || c == 0x5C || c < 0x20)?;
        if rest[i] == 0x22 {
            Some(self.pos + i)
        } else {
            None
        }
    }

    fn key(&mut self) -> PResult<PropKey> {
        self.expect(b'"')?;
        if let Some(end) = self.plain_end() {
            let k = cached_key(&self.src[self.pos..end]);
            self.pos = end + 1;
            return Ok(k);
        }
        self.pos -= 1;
        Ok(PropKey::from_jsstr(self.string()?))
    }

    fn string(&mut self) -> PResult<JsStr> {
        self.expect(b'"')?;
        if let Some(end) = self.plain_end() {
            let units = &self.src[self.pos..end];
            let s = match units.len() {
                0 => JsStr::empty(),
                1 => JsStr::single(units[0]),
                _ => JsStr::from_slice(units),
            };
            self.pos = end + 1;
            return Ok(s);
        }
        let mut out: Vec<u16> = Vec::new();
        loop {
            let Some(c) = self.peek() else { return self.error() };
            self.pos += 1;
            match c {
                0x22 => return Ok(JsStr::new(out)),
                0x5C => {
                    let Some(e) = self.peek() else { return self.error() };
                    self.pos += 1;
                    match char::from_u32(e as u32) {
                        Some('"') => out.push(0x22),
                        Some('\\') => out.push(0x5C),
                        Some('/') => out.push(0x2F),
                        Some('b') => out.push(0x08),
                        Some('f') => out.push(0x0C),
                        Some('n') => out.push(0x0A),
                        Some('r') => out.push(0x0D),
                        Some('t') => out.push(0x09),
                        Some('u') => out.push(self.hex4()?),
                        _ => {
                            self.pos -= 1;
                            return self.error();
                        }
                    }
                }
                c if c < 0x20 => {
                    self.pos -= 1;
                    return self.error();
                }
                c => out.push(c),
            }
        }
    }

    fn array(&mut self, vm: &mut Vm) -> PResult<(Value, Rec)> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        let mut elements = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']' as u16) {
            self.pos += 1;
            return Ok(self.finish_array(vm, items, elements));
        }
        loop {
            let (v, r) = self.value(vm)?;
            items.push(v);
            if self.record {
                elements.push(r);
            }
            self.skip_ws();
            match self.peek() {
                Some(c) if c == b',' as u16 => self.pos += 1,
                Some(c) if c == b']' as u16 => {
                    self.pos += 1;
                    return Ok(self.finish_array(vm, items, elements));
                }
                _ => return self.error(),
            }
        }
    }

    fn finish_array(&self, vm: &mut Vm, items: Vec<Value>, elements: Vec<Rec>) -> (Value, Rec) {
        let v = Value::Obj(vm.new_array(items));
        let rec = if self.record { Rec::node(v.clone(), elements, Vec::new()) } else { Rec::none() };
        (v, rec)
    }

    fn object(&mut self, vm: &mut Vm) -> PResult<(Value, Rec)> {
        self.expect(b'{')?;
        let base = self.fields.len();
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}' as u16) {
            self.pos += 1;
            return Ok(self.finish_object(vm, base, entries));
        }
        loop {
            self.skip_ws();
            let key = self.key()?;
            self.skip_ws();
            self.expect(b':')?;
            let (v, r) = match self.value(vm) {
                Ok(x) => x,
                Err(e) => {
                    self.fields.truncate(base);
                    return Err(e);
                }
            };
            if self.record {
                entries.push((key.clone(), r));
            }
            self.fields.push((key, v));
            self.skip_ws();
            match self.peek() {
                Some(c) if c == b',' as u16 => self.pos += 1,
                Some(c) if c == b'}' as u16 => {
                    self.pos += 1;
                    return Ok(self.finish_object(vm, base, entries));
                }
                _ => {
                    self.fields.truncate(base);
                    return self.error();
                }
            }
        }
    }

    fn finish_object(&mut self, vm: &mut Vm, base: usize, entries: Vec<(PropKey, Rec)>) -> (Value, Rec) {
        let n = self.fields.len() - base;
        let o = Obj::with_inline(Some(vm.intr.object_proto.clone()), crate::object::Class::Ordinary, n.max(2));
        let shape = if n > 0 && n <= 32 { shape_for(&self.fields[base..]) } else { None };
        {
            let mut d = o.borrow_mut();
            match shape {
                Some(sh) => d.props.init_shaped(&sh, self.fields.drain(base..).map(|(_, v)| Prop::data(v, ALL))),
                None => {
                    for (k, v) in self.fields.drain(base..) {
                        d.props.insert(k, Prop::data(v, ALL));
                    }
                }
            }
        }
        let v = Value::Obj(o);
        let rec = if self.record { Rec::node(v.clone(), Vec::new(), entries) } else { Rec::none() };
        (v, rec)
    }
}

fn internalize(vm: &mut Vm, holder: &Obj, key: PropKey, reviver: &Value, rec: &Rec) -> JsResult<Value> {
    let val = vm.get(holder, &key)?;
    let context = vm.new_object();
    let data = rec.0.as_deref().filter(|d| d.source.is_some() || !matches!(d.value.view(), View::Empty));
    let data = data.filter(|d| crate::convert::same_value(&d.value, &val));
    let live = data.is_some();
    if live && !val.is_object() {
        if let Some(src) = data.and_then(|d| d.source.as_ref()) {
            context.set_raw("source", Value::Str(src.clone()), crate::property::ALL);
        }
    }
    if let View::Obj(o) = (&val).view() {
        if super::super::array::is_array(vm, &val)? {
            let len_v = vm.get_str(o, "length")?;
            let len = vm.to_length(&len_v)? as u32;
            for i in 0..len {
                let child = data.and_then(|d| d.elements.get(i as usize));
                revive_property(vm, o, PropKey::Index(i), reviver, child.unwrap_or(&Rec::none()))?;
            }
        } else {
            let mut keys = Vec::new();
            for k in vm.own_keys(o)? {
                if !k.is_symbol() && vm.get_own_property(o, &k)?.is_some_and(|p| p.enumerable()) {
                    keys.push(k);
                }
            }
            for k in keys {
                let child = data.and_then(|d| d.entries.iter().rev().find(|(ek, _)| *ek == k).map(|(_, r)| r));
                revive_property(vm, o, k, reviver, child.unwrap_or(&Rec::none()))?;
            }
        }
    }
    vm.call(reviver, &Value::Obj(holder.clone()), &[key.to_value(), val, Value::Obj(context)])
}

fn revive_property(vm: &mut Vm, o: &Obj, key: PropKey, reviver: &Value, rec: &Rec) -> JsResult<()> {
    let new = internalize(vm, o, key.clone(), reviver, rec)?;
    if new.is_undefined() {
        vm.delete(o, &key)?;
    } else {
        vm.create_data_property(o, &key, new)?;
    }
    Ok(())
}

fn parse_with(vm: &mut Vm, text: &JsStr, record: bool) -> JsResult<(Value, Rec)> {
    let mut p = Parser { src: text.units(), pos: 0, record, fields: Vec::new() };
    let result = p.value(vm).and_then(|v| {
        p.skip_ws();
        if p.pos < p.src.len() {
            p.error()
        } else {
            Ok(v)
        }
    });
    match result {
        Ok(v) => Ok(v),
        Err(msg) => vm.syntax_error(&msg),
    }
}

pub fn parse_text(vm: &mut Vm, text: &JsStr) -> JsResult<Value> {
    parse_with(vm, text, false).map(|(v, _)| v)
}

pub fn parse(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let text = vm.to_string(&arg(args, 0))?;
    let reviver = arg(args, 1);
    let callable = reviver.is_callable();
    let (value, rec) = parse_with(vm, &text, callable)?;
    if callable {
        let root = vm.new_object();
        root.set_raw("", value, crate::property::ALL);
        let rec = crate::gc::root::Rooted::new(rec);
        return internalize(vm, &root, PropKey::name(""), &reviver, &rec);
    }
    Ok(value)
}

impl crate::gc::trace::Trace for Rec {
    fn trace(&self, t: &mut dyn crate::gc::trace::Tracer) {
        if let Some(d) = &self.0 {
            d.value.trace(t);
            d.elements.trace(t);
            for (_, r) in d.entries.iter() {
                r.trace(t);
            }
        }
    }
}
