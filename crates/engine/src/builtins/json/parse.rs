use crate::native::arg;
use crate::object::Obj;
use crate::property::PropKey;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

struct Parser<'a> {
    src: &'a [u16],
    pos: usize,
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

    fn value(&mut self, vm: &mut Vm) -> PResult<Value> {
        self.skip_ws();
        match self.peek() {
            Some(c) if c == b'{' as u16 => self.object(vm),
            Some(c) if c == b'[' as u16 => self.array(vm),
            Some(c) if c == b'"' as u16 => Ok(Value::Str(self.string()?)),
            Some(c) if c == b't' as u16 => self.literal("true").map(|_| Value::Bool(true)),
            Some(c) if c == b'f' as u16 => self.literal("false").map(|_| Value::Bool(false)),
            Some(c) if c == b'n' as u16 => self.literal("null").map(|_| Value::Null),
            Some(c) if c == b'-' as u16 || (b'0' as u16..=b'9' as u16).contains(&c) => self.number(),
            _ => self.error(),
        }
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
        let text: String = self.src[start..self.pos].iter().map(|u| *u as u8 as char).collect();
        Ok(Value::Num(text.parse::<f64>().unwrap_or(f64::NAN)))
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

    fn string(&mut self) -> PResult<JsStr> {
        self.expect(b'"')?;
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

    fn array(&mut self, vm: &mut Vm) -> PResult<Value> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']' as u16) {
            self.pos += 1;
            return Ok(Value::Obj(vm.new_array(items)));
        }
        loop {
            items.push(self.value(vm)?);
            self.skip_ws();
            match self.peek() {
                Some(c) if c == b',' as u16 => self.pos += 1,
                Some(c) if c == b']' as u16 => {
                    self.pos += 1;
                    return Ok(Value::Obj(vm.new_array(items)));
                }
                _ => return self.error(),
            }
        }
    }

    fn object(&mut self, vm: &mut Vm) -> PResult<Value> {
        self.expect(b'{')?;
        let o = vm.new_object();
        self.skip_ws();
        if self.peek() == Some(b'}' as u16) {
            self.pos += 1;
            return Ok(Value::Obj(o));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            self.expect(b':')?;
            let v = self.value(vm)?;
            o.set_raw(PropKey::from_jsstr(key), v, crate::property::ALL);
            self.skip_ws();
            match self.peek() {
                Some(c) if c == b',' as u16 => self.pos += 1,
                Some(c) if c == b'}' as u16 => {
                    self.pos += 1;
                    return Ok(Value::Obj(o));
                }
                _ => return self.error(),
            }
        }
    }
}

fn internalize(vm: &mut Vm, holder: &Obj, key: PropKey, reviver: &Value) -> JsResult<Value> {
    let val = vm.get(holder, &key)?;
    if let Value::Obj(o) = &val {
        if super::super::array::is_array(vm, &val)? {
            let len_v = vm.get_str(o, "length")?;
            let len = vm.to_length(&len_v)? as u32;
            for i in 0..len {
                revive_property(vm, o, PropKey::Index(i), reviver)?;
            }
        } else {
            for k in vm.own_keys(o)? {
                if k.is_symbol() {
                    continue;
                }
                if vm.get_own_property(o, &k)?.is_some_and(|p| p.enumerable()) {
                    revive_property(vm, o, k, reviver)?;
                }
            }
        }
    }
    vm.call(reviver, &Value::Obj(holder.clone()), &[key.to_value(), val])
}

fn revive_property(vm: &mut Vm, o: &Obj, key: PropKey, reviver: &Value) -> JsResult<()> {
    let new = internalize(vm, o, key.clone(), reviver)?;
    if new.is_undefined() {
        vm.delete(o, &key)?;
    } else {
        vm.create_data_property(o, &key, new)?;
    }
    Ok(())
}

pub fn parse(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let text = vm.to_string(&arg(args, 0))?;
    let mut p = Parser { src: text.units(), pos: 0 };
    let result = p.value(vm).and_then(|v| {
        p.skip_ws();
        if p.pos < p.src.len() {
            p.error()
        } else {
            Ok(v)
        }
    });
    let value = match result {
        Ok(v) => v,
        Err(msg) => return vm.syntax_error(&msg),
    };
    let reviver = arg(args, 1);
    if reviver.is_callable() {
        let root = vm.new_object();
        root.set_raw("", value, crate::property::ALL);
        return internalize(vm, &root, PropKey::name(""), &reviver);
    }
    Ok(value)
}
