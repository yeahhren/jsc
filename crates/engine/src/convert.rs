use crate::value::View;
use crate::object::{Class, Obj};
use crate::property::PropKey;
use crate::string::{JsStr, Repr};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    Default,
    Number,
    String,
}

pub fn same_value(a: &Value, b: &Value) -> bool {
    match (a.view(), b.view()) {
        (View::Num(x), View::Num(y)) => {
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
    match (a.view(), b.view()) {
        (View::Num(x), View::Num(y)) => (x.is_nan() && y.is_nan()) || x == y,
        _ => strict_equals(a, b),
    }
}

pub fn strict_equals(a: &Value, b: &Value) -> bool {
    match (a.view(), b.view()) {
        (View::Undefined, View::Undefined) | (View::Null, View::Null) => true,
        (View::Bool(x), View::Bool(y)) => x == y,
        (View::Num(x), View::Num(y)) => x == y,
        (View::BigInt(x), View::BigInt(y)) => x == y,
        (View::Str(x), View::Str(y)) => x == y,
        (View::Sym(x), View::Sym(y)) => x == y,
        (View::Obj(x), View::Obj(y)) => x.ptr_eq(y),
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

pub trait Unit: Copy {
    fn u(self) -> u16;
}

impl Unit for u8 {
    #[inline(always)]
    fn u(self) -> u16 {
        self as u16
    }
}

impl Unit for u16 {
    #[inline(always)]
    fn u(self) -> u16 {
        self
    }
}

pub fn trim_units(units: &[u16], start: bool, end: bool) -> &[u16] {
    trim_gen(units, start, end)
}

pub fn trim_gen<T: Unit>(units: &[T], start: bool, end: bool) -> &[T] {
    let mut s = 0;
    let mut e = units.len();
    if start {
        while s < e && is_js_whitespace(units[s].u()) {
            s += 1;
        }
    }
    if end {
        while e > s && is_js_whitespace(units[e - 1].u()) {
            e -= 1;
        }
    }
    &units[s..e]
}

pub fn string_to_number(s: &JsStr) -> f64 {
    match s.repr() {
        Repr::L(b) => units_to_number(b),
        Repr::W(w) => units_to_number(w),
    }
}

fn units_to_number<T: Unit>(u: &[T]) -> f64 {
    let t = trim_gen(u, true, true);
    if t.is_empty() {
        return 0.0;
    }
    if t.len() <= 15 {
        let mut v = 0u64;
        let mut ok = true;
        for &u in t {
            let d = u.u().wrapping_sub(b'0' as u16);
            if d > 9 {
                ok = false;
                break;
            }
            v = v * 10 + d as u64;
        }
        if ok {
            return v as f64;
        }
    }
    if t.iter().any(|&u| u.u() >= 0x80) {
        return f64::NAN;
    }
    let mut stack = [0u8; 64];
    let heap: Vec<u8>;
    let b: &[u8] = if t.len() <= stack.len() {
        for (o, &u) in stack.iter_mut().zip(t) {
            *o = u.u() as u8;
        }
        &stack[..t.len()]
    } else {
        heap = t.iter().map(|&u| u.u() as u8).collect();
        &heap
    };
    let text = unsafe { std::str::from_utf8_unchecked(b) };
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
    match text {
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
    if n.fract() == 0.0 && n.abs() < 1e15 {
        return int_to_jsstr(n as i64);
    }
    JsStr::from(overture_rt::js_num_to_string(n))
}

thread_local! {
    static SMALL_INTS: Vec<JsStr> = (0..1024).map(|i| fmt_int(i).perm()).collect();
}

pub fn int_to_jsstr(v: i64) -> JsStr {
    if (0..1024).contains(&v) {
        return SMALL_INTS.with(|t| t[v as usize].clone());
    }
    fmt_int(v)
}

fn int_digits(v: i64, buf: &mut [u8; 20]) -> &[u8] {
    let mut i = buf.len();
    let mut m = v.unsigned_abs();
    loop {
        i -= 1;
        buf[i] = b'0' + (m % 10) as u8;
        m /= 10;
        if m == 0 {
            break;
        }
    }
    if v < 0 {
        i -= 1;
        buf[i] = b'-';
    }
    &buf[i..]
}

fn fmt_int(v: i64) -> JsStr {
    if (0..10).contains(&v) {
        return JsStr::single(b'0' as u16 + v as u16);
    }
    let mut buf = [0u8; 20];
    JsStr::from_latin1(int_digits(v, &mut buf))
}

pub fn with_number_ascii<R>(n: f64, f: impl FnOnce(&[u8]) -> R) -> R {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        let mut buf = [0u8; 20];
        f(int_digits(n as i64, &mut buf))
    } else {
        f(overture_rt::js_num_to_string(n).as_bytes())
    }
}

pub fn push_number(n: f64, out: &mut Vec<u8>) {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        let mut buf = [0u8; 20];
        out.extend_from_slice(int_digits(n as i64, &mut buf));
    } else {
        out.extend_from_slice(overture_rt::js_num_to_string(n).as_bytes());
    }
}

pub fn to_int32_f64(n: f64) -> i32 {
    if n.abs() < 2147483648.0 {
        return n as i32;
    }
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
        let View::Obj(o) = v.view() else {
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
        match v.view() {
            View::Num(n) => Ok(n),
            View::Undefined | View::Empty => Ok(f64::NAN),
            View::Null => Ok(0.0),
            View::Bool(b) => Ok(*b as u8 as f64),
            View::Str(s) => Ok(string_to_number(s)),
            View::Sym(_) => self.type_error("Cannot convert a Symbol value to a number"),
            View::BigInt(_) => self.type_error("Cannot convert a BigInt value to a number"),
            View::Obj(_) => {
                let p = self.to_primitive(v, Hint::Number)?;
                self.to_number(&p)
            }
        }
    }

    pub fn to_numeric(&mut self, v: &Value) -> JsResult<Value> {
        let p = self.to_primitive(v, Hint::Number)?;
        if matches!(p.view(), View::BigInt(_)) {
            return Ok(p);
        }
        Ok(Value::Num(self.to_number(&p)?))
    }

    pub fn to_string(&mut self, v: &Value) -> JsResult<JsStr> {
        match v.view() {
            View::Str(s) => Ok(s.clone()),
            View::Num(n) => Ok(number_to_jsstr(n)),
            View::Undefined | View::Empty => Ok(JsStr::from("undefined")),
            View::Null => Ok(JsStr::from("null")),
            View::Bool(b) => Ok(JsStr::from(if *b { "true" } else { "false" })),
            View::Sym(_) => self.type_error("Cannot convert a Symbol value to a string"),
            View::BigInt(b) => Ok(JsStr::from(b.to_string())),
            View::Obj(_) => {
                let p = self.to_primitive(v, Hint::String)?;
                self.to_string(&p)
            }
        }
    }

    pub fn to_property_key(&mut self, v: &Value) -> JsResult<PropKey> {
        match v.view() {
            View::Str(s) => Ok(PropKey::from_jsstr(s.clone())),
            View::Sym(s) => Ok(PropKey::Sym(s.clone())),
            View::Num(n) if n >= 0.0 && n < 4294967295.0 && n.fract() == 0.0 => Ok(PropKey::Index(n as u32)),
            View::Obj(_) => {
                let p = self.to_primitive(v, Hint::String)?;
                self.to_property_key(&p)
            }
            _ => {
                let s = self.to_string(v)?;
                Ok(PropKey::from_jsstr(s))
            }
        }
    }

    pub fn to_object(&mut self, v: &Value) -> JsResult<Obj> {
        match v.view() {
            View::Obj(o) => Ok(o.clone()),
            View::Undefined | View::Null | View::Empty => {
                self.type_error("Cannot convert undefined or null to object")
            }
            View::Bool(b) => Ok(Obj::new(Some(self.intr.boolean_proto.clone()), Class::Boolean(*b))),
            View::Num(n) => Ok(Obj::new(Some(self.intr.number_proto.clone()), Class::Number(n))),
            View::BigInt(b) => {
                let proto =
                    self.intr.protos.get("BigInt.prototype").cloned().unwrap_or_else(|| self.intr.object_proto.clone());
                Ok(Obj::new(Some(proto), Class::BigInt(crate::bigint::BigRef::new(b.clone()))))
            }
            View::Sym(s) => Ok(Obj::new(Some(self.intr.symbol_proto.clone()), Class::Symbol(s.clone()))),
            View::Str(s) => {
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

    pub fn typeof_str(&self, v: &Value) -> Value {
        let i = match v.view() {
            View::Undefined | View::Empty => 0,
            View::Null => 1,
            View::Bool(_) => 2,
            View::Num(_) => 3,
            View::Str(_) => 4,
            View::Sym(_) => 5,
            View::BigInt(_) => 6,
            View::Obj(o) => {
                if o.is_html_dda() {
                    0
                } else if o.is_callable() {
                    7
                } else {
                    1
                }
            }
        };
        unsafe { (*self.typeofs.add(i)).clone() }
    }

    pub fn typeof_value(&self, v: &Value) -> &'static str {
        match v.view() {
            View::Undefined | View::Empty => "undefined",
            View::Null => "object",
            View::Bool(_) => "boolean",
            View::Num(_) => "number",
            View::BigInt(_) => "bigint",
            View::Str(_) => "string",
            View::Sym(_) => "symbol",
            View::Obj(o) => {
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
        match (a.view(), b.view()) {
            (View::Undefined | View::Null, View::Undefined | View::Null) => Ok(true),
            (View::Undefined | View::Null, View::Obj(o)) | (View::Obj(o), View::Undefined | View::Null) => {
                Ok(o.is_html_dda())
            }
            (View::Undefined | View::Null, _) | (_, View::Undefined | View::Null) => Ok(false),
            (View::Num(_), View::Str(s)) => Ok(strict_equals(a, &Value::Num(string_to_number(s)))),
            (View::Str(s), View::Num(_)) => Ok(strict_equals(&Value::Num(string_to_number(s)), b)),
            (View::BigInt(x), View::Num(n)) | (View::Num(n), View::BigInt(x)) => {
                Ok(crate::bigint::compare_f64(x, n) == Some(std::cmp::Ordering::Equal))
            }
            (View::BigInt(x), View::Str(s)) | (View::Str(s), View::BigInt(x)) => {
                Ok(crate::bigint::string_to_bigint(&s.units()).is_some_and(|y| *x == y))
            }
            (View::Bool(x), _) => self.loose_equals(&Value::Num(*x as u8 as f64), b),
            (_, View::Bool(y)) => self.loose_equals(a, &Value::Num(*y as u8 as f64)),
            (View::Obj(_), View::Num(_) | View::Str(_) | View::Sym(_) | View::BigInt(_)) => {
                let p = self.to_primitive(a, Hint::Default)?;
                self.loose_equals(&p, b)
            }
            (View::Num(_) | View::Str(_) | View::Sym(_) | View::BigInt(_), View::Obj(_)) => {
                let p = self.to_primitive(b, Hint::Default)?;
                self.loose_equals(a, &p)
            }
            _ => Ok(strict_equals(a, b)),
        }
    }

    pub fn instance_of(&mut self, v: &Value, target: &Value) -> JsResult<bool> {
        if let Some(r) = unsafe { crate::poly_ic::instance_of(self, v, target) } {
            return Ok(r);
        }
        let View::Obj(t) = target.view() else {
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
        let View::Obj(co) = c.view() else {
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
        let View::Obj(o) = v.view() else {
            return Ok(false);
        };
        let proto = self.get_str(co, "prototype")?;
        let View::Obj(proto) = proto.view() else {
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

pub const TYPEOF_NAMES: [&str; 8] = ["undefined", "object", "boolean", "number", "string", "symbol", "bigint", "function"];

pub fn typeof_table() -> *const Value {
    thread_local! {
        static TABLE: &'static [Value] = Box::leak(
            TYPEOF_NAMES.iter().map(|n| Value::Str(crate::string::JsStr::intern(&n.encode_utf16().collect::<Vec<u16>>()).perm())).collect::<Vec<_>>().into_boxed_slice(),
        );
    }
    TABLE.with(|t| t.as_ptr())
}
