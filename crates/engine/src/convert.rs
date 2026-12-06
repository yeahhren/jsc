use crate::object::{Class, Obj};
use crate::property::PropKey;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    Default,
    Number,
    String,
}

pub fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => {
            if x.is_nan() && y.is_nan() {
                true
            } else {
                x == y && x.is_sign_negative() == y.is_sign_negative()
            }
        }
        _ => strict_equals(a, b),
    }
}

pub fn same_value_zero(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => (x.is_nan() && y.is_nan()) || x == y,
        _ => strict_equals(a, b),
    }
}

pub fn strict_equals(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Undefined, Value::Undefined) | (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Num(x), Value::Num(y)) => x == y,
        (Value::BigInt(x), Value::BigInt(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Sym(x), Value::Sym(y)) => x == y,
        (Value::Obj(x), Value::Obj(y)) => x.ptr_eq(y),
        _ => false,
    }
}

pub fn is_js_whitespace(u: u16) -> bool {
    matches!(
        u,
        0x09 | 0x0A | 0x0B | 0x0C | 0x0D | 0x20 | 0xA0 | 0x1680 | 0x2000
            ..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF
    )
}

pub fn trim_units(units: &[u16], start: bool, end: bool) -> &[u16] {
    let mut s = 0;
    let mut e = units.len();
    if start {
        while s < e && is_js_whitespace(units[s]) {
            s += 1;
        }
    }
    if end {
        while e > s && is_js_whitespace(units[e - 1]) {
            e -= 1;
        }
    }
    &units[s..e]
}

pub fn string_to_number(s: &JsStr) -> f64 {
    let t = trim_units(s.units(), true, true);
    if t.is_empty() {
        return 0.0;
    }
    let text: String = match String::from_utf16(t) {
        Ok(x) => x,
        Err(_) => return f64::NAN,
    };
    let b = text.as_bytes();
    if b.len() > 2 && b[0] == b'0' {
        let radix = match b[1] {
            b'x' | b'X' => 16,
            b'o' | b'O' => 8,
            b'b' | b'B' => 2,
            _ => 0,
        };
        if radix != 0 {
            let mut v = 0f64;
            for &c in &b[2..] {
                match (c as char).to_digit(radix) {
                    Some(d) => v = v * radix as f64 + d as f64,
                    None => return f64::NAN,
                }
            }
            return v;
        }
    }
    match text.as_str() {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let mut i = 0;
    if b[i] == b'+' || b[i] == b'-' {
        i += 1;
    }
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut seen = i > digits_start;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let f = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        seen |= i > f;
    }
    if !seen {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let e = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == e {
            return f64::NAN;
        }
    }
    if i != b.len() {
        return f64::NAN;
    }
    text.parse::<f64>().unwrap_or(f64::NAN)
}

pub fn number_to_jsstr(n: f64) -> JsStr {
    JsStr::from(jsrt::js_num_to_string(n))
}

pub fn to_int32_f64(n: f64) -> i32 {
    if !n.is_finite() {
        return 0;
    }
    let t = n.trunc();
    let m = t.rem_euclid(4294967296.0);
    m as u32 as i32
}

pub fn to_uint32_f64(n: f64) -> u32 {
    to_int32_f64(n) as u32
}

impl Vm {
    pub fn to_primitive(&mut self, v: &Value, hint: Hint) -> JsResult<Value> {
        let Value::Obj(o) = v else {
            return Ok(v.clone());
        };
        let key = PropKey::Sym(self.sym.to_primitive.clone());
        let exotic = self.get(o, &key)?;
        if !exotic.is_nullish() {
            if !exotic.is_callable() {
                return self.type_error("Symbol.toPrimitive is not a function");
            }
            let h = match hint {
                Hint::Default => "default",
                Hint::Number => "number",
                Hint::String => "string",
            };
            let r = self.call(&exotic, v, &[Value::str(h)])?;
            if r.is_object() {
                return self.type_error("Cannot convert object to primitive value");
            }
            return Ok(r);
        }
        let order = if hint == Hint::String { ["toString", "valueOf"] } else { ["valueOf", "toString"] };
        for name in order {
            let f = self.get_str(o, name)?;
            if f.is_callable() {
                let r = self.call(&f, v, &[])?;
                if !r.is_object() {
                    return Ok(r);
                }
            }
        }
        self.type_error("Cannot convert object to primitive value")
    }

    pub fn to_number(&mut self, v: &Value) -> JsResult<f64> {
        match v {
            Value::Num(n) => Ok(*n),
            Value::Undefined | Value::Empty => Ok(f64::NAN),
            Value::Null => Ok(0.0),
            Value::Bool(b) => Ok(*b as u8 as f64),
            Value::Str(s) => Ok(string_to_number(s)),
            Value::Sym(_) => self.type_error("Cannot convert a Symbol value to a number"),
            Value::BigInt(_) => self.type_error("Cannot convert a BigInt value to a number"),
            Value::Obj(_) => {
                let p = self.to_primitive(v, Hint::Number)?;
                self.to_number(&p)
            }
        }
    }

    pub fn to_numeric(&mut self, v: &Value) -> JsResult<Value> {
        let p = self.to_primitive(v, Hint::Number)?;
        if matches!(p, Value::BigInt(_)) {
            return Ok(p);
        }
        Ok(Value::Num(self.to_number(&p)?))
    }

    pub fn to_string(&mut self, v: &Value) -> JsResult<JsStr> {
        match v {
            Value::Str(s) => Ok(s.clone()),
            Value::Num(n) => Ok(number_to_jsstr(*n)),
            Value::Undefined | Value::Empty => Ok(JsStr::from("undefined")),
            Value::Null => Ok(JsStr::from("null")),
            Value::Bool(b) => Ok(JsStr::from(if *b { "true" } else { "false" })),
            Value::Sym(_) => self.type_error("Cannot convert a Symbol value to a string"),
            Value::BigInt(b) => Ok(JsStr::from(b.to_string())),
            Value::Obj(_) => {
                let p = self.to_primitive(v, Hint::String)?;
                self.to_string(&p)
            }
        }
    }

    pub fn to_property_key(&mut self, v: &Value) -> JsResult<PropKey> {
        match v {
            Value::Str(s) => Ok(PropKey::from_jsstr(s.clone())),
            Value::Sym(s) => Ok(PropKey::Sym(s.clone())),
            Value::Num(n) if *n >= 0.0 && *n < 4294967295.0 && n.fract() == 0.0 => Ok(PropKey::Index(*n as u32)),
            Value::Obj(_) => {
                let p = self.to_primitive(v, Hint::String)?;
                self.to_property_key(&p)
            }
            other => {
                let s = self.to_string(other)?;
                Ok(PropKey::from_jsstr(s))
            }
        }
    }

    pub fn to_object(&mut self, v: &Value) -> JsResult<Obj> {
        match v {
            Value::Obj(o) => Ok(o.clone()),
            Value::Undefined | Value::Null | Value::Empty => {
                self.type_error("Cannot convert undefined or null to object")
            }
            Value::Bool(b) => Ok(Obj::new(Some(self.intr.boolean_proto.clone()), Class::Boolean(*b))),
            Value::Num(n) => Ok(Obj::new(Some(self.intr.number_proto.clone()), Class::Number(*n))),
            Value::BigInt(b) => {
                let proto =
                    self.intr.protos.get("BigInt.prototype").cloned().unwrap_or_else(|| self.intr.object_proto.clone());
                Ok(Obj::new(Some(proto), Class::BigInt(b.clone())))
            }
            Value::Sym(s) => Ok(Obj::new(Some(self.intr.symbol_proto.clone()), Class::Symbol(s.clone()))),
            Value::Str(s) => {
                let o = Obj::new(Some(self.intr.string_proto.clone()), Class::String(s.clone()));
                o.set_raw("length", Value::Num(s.len() as f64), 0);
                Ok(o)
            }
        }
    }

    pub fn to_integer_or_infinity(&mut self, v: &Value) -> JsResult<f64> {
        let n = self.to_number(v)?;
        if n.is_nan() {
            return Ok(0.0);
        }
        if n.is_infinite() {
            return Ok(n);
        }
        Ok(n.trunc() + 0.0)
    }

    pub fn to_int32(&mut self, v: &Value) -> JsResult<i32> {
        Ok(to_int32_f64(self.to_number(v)?))
    }

    pub fn to_uint32(&mut self, v: &Value) -> JsResult<u32> {
        Ok(to_uint32_f64(self.to_number(v)?))
    }

    pub fn to_length(&mut self, v: &Value) -> JsResult<f64> {
        let n = self.to_integer_or_infinity(v)?;
        Ok(n.clamp(0.0, 9007199254740991.0))
    }

    pub fn typeof_value(&self, v: &Value) -> &'static str {
        match v {
            Value::Undefined | Value::Empty => "undefined",
            Value::Null => "object",
            Value::Bool(_) => "boolean",
            Value::Num(_) => "number",
            Value::BigInt(_) => "bigint",
            Value::Str(_) => "string",
            Value::Sym(_) => "symbol",
            Value::Obj(o) => {
                if o.is_html_dda() {
                    "undefined"
                } else if o.is_callable() {
                    "function"
                } else {
                    "object"
                }
            }
        }
    }

    pub fn loose_equals(&mut self, a: &Value, b: &Value) -> JsResult<bool> {
        match (a, b) {
            (Value::Undefined | Value::Null, Value::Undefined | Value::Null) => Ok(true),
            (Value::Undefined | Value::Null, Value::Obj(o)) | (Value::Obj(o), Value::Undefined | Value::Null) => {
                Ok(o.is_html_dda())
            }
            (Value::Undefined | Value::Null, _) | (_, Value::Undefined | Value::Null) => Ok(false),
            (Value::Num(_), Value::Str(s)) => Ok(strict_equals(a, &Value::Num(string_to_number(s)))),
            (Value::Str(s), Value::Num(_)) => Ok(strict_equals(&Value::Num(string_to_number(s)), b)),
            (Value::BigInt(x), Value::Num(n)) | (Value::Num(n), Value::BigInt(x)) => {
                Ok(crate::bigint::compare_f64(x, *n) == Some(std::cmp::Ordering::Equal))
            }
            (Value::BigInt(x), Value::Str(s)) | (Value::Str(s), Value::BigInt(x)) => {
                Ok(crate::bigint::string_to_bigint(s.units()).is_some_and(|y| **x == y))
            }
            (Value::Bool(x), _) => self.loose_equals(&Value::Num(*x as u8 as f64), b),
            (_, Value::Bool(y)) => self.loose_equals(a, &Value::Num(*y as u8 as f64)),
            (Value::Obj(_), Value::Num(_) | Value::Str(_) | Value::Sym(_) | Value::BigInt(_)) => {
                let p = self.to_primitive(a, Hint::Default)?;
                self.loose_equals(&p, b)
            }
            (Value::Num(_) | Value::Str(_) | Value::Sym(_) | Value::BigInt(_), Value::Obj(_)) => {
                let p = self.to_primitive(b, Hint::Default)?;
                self.loose_equals(a, &p)
            }
            _ => Ok(strict_equals(a, b)),
        }
    }

    pub fn instance_of(&mut self, v: &Value, target: &Value) -> JsResult<bool> {
        let Value::Obj(t) = target else {
            return self.type_error("Right-hand side of 'instanceof' is not an object");
        };
        let key = PropKey::Sym(self.sym.has_instance.clone());
        let h = self.get(t, &key)?;
        if !h.is_nullish() {
            let r = self.call(&h, target, &[v.clone()])?;
            return Ok(r.to_boolean());
        }
        if !t.is_callable() {
            return self.type_error("Right-hand side of 'instanceof' is not callable");
        }
        self.ordinary_has_instance(target, v)
    }

    pub fn ordinary_has_instance(&mut self, c: &Value, v: &Value) -> JsResult<bool> {
        let Value::Obj(co) = c else {
            return Ok(false);
        };
        if !co.is_callable() {
            return Ok(false);
        }
        let bound = match &co.borrow().class {
            Class::Function(f) => match &**f {
                crate::object::FuncKind::Bound(b) => Some(b.target.clone()),
                _ => None,
            },
            _ => None,
        };
        if let Some(target) = bound {
            return self.instance_of(v, &Value::Obj(target));
        }
        let Value::Obj(o) = v else {
            return Ok(false);
        };
        let proto = self.get_str(co, "prototype")?;
        let Value::Obj(proto) = proto else {
            return self.type_error("Function has non-object prototype in instanceof check");
        };
        let mut cur = self.get_prototype_of(o)?;
        while let Some(p) = cur {
            if p.ptr_eq(&proto) {
                return Ok(true);
            }
            cur = self.get_prototype_of(&p)?;
        }
        Ok(false)
    }
}
