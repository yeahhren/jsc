use crate::convert::{strict_equals, to_int32_f64, to_uint32_f64, Hint};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

#[derive(Clone, Copy)]
pub enum Arith {
    Sub,
    Mul,
    Div,
    Mod,
    Exp,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,
}

pub fn js_pow(base: f64, exp: f64) -> f64 {
    if exp.is_nan() {
        return f64::NAN;
    }
    if exp == 0.0 {
        return 1.0;
    }
    if base.abs() == 1.0 && exp.is_infinite() {
        return f64::NAN;
    }
    base.powf(exp)
}

fn apply(op: Arith, a: f64, b: f64) -> f64 {
    match op {
        Arith::Sub => a - b,
        Arith::Mul => a * b,
        Arith::Div => a / b,
        Arith::Mod => a % b,
        Arith::Exp => js_pow(a, b),
        Arith::BitAnd => (to_int32_f64(a) & to_int32_f64(b)) as f64,
        Arith::BitOr => (to_int32_f64(a) | to_int32_f64(b)) as f64,
        Arith::BitXor => (to_int32_f64(a) ^ to_int32_f64(b)) as f64,
        Arith::Shl => to_int32_f64(a).wrapping_shl(to_uint32_f64(b) & 31) as f64,
        Arith::Shr => (to_int32_f64(a) >> (to_uint32_f64(b) & 31)) as f64,
        Arith::UShr => (to_uint32_f64(a) >> (to_uint32_f64(b) & 31)) as f64,
    }
}

impl Vm {
    pub fn op_add(&mut self, a: Value, b: Value) -> JsResult<Value> {
        match (&a, &b) {
            (Value::Num(x), Value::Num(y)) => return Ok(Value::Num(x + y)),
            (Value::Str(x), Value::Str(y)) => return Ok(Value::Str(x.concat(y))),
            _ => {}
        }
        let pa = self.to_primitive(&a, Hint::Default)?;
        let pb = self.to_primitive(&b, Hint::Default)?;
        if matches!(pa, Value::Str(_)) || matches!(pb, Value::Str(_)) {
            let sa = self.to_string(&pa)?;
            let sb = self.to_string(&pb)?;
            return Ok(Value::Str(sa.concat(&sb)));
        }
        let x = self.to_number(&pa)?;
        let y = self.to_number(&pb)?;
        Ok(Value::Num(x + y))
    }

    pub fn op_arith(&mut self, op: Arith, a: Value, b: Value) -> JsResult<Value> {
        if let (Value::Num(x), Value::Num(y)) = (&a, &b) {
            return Ok(Value::Num(apply(op, *x, *y)));
        }
        let x = self.to_numeric(&a)?;
        let y = self.to_numeric(&b)?;
        let (Value::Num(x), Value::Num(y)) = (x, y) else {
            return self.type_error("Cannot mix BigInt and other types");
        };
        Ok(Value::Num(apply(op, x, y)))
    }

    pub fn less_than(&mut self, a: &Value, b: &Value, left_first: bool) -> JsResult<Option<bool>> {
        let (px, py) = if left_first {
            let x = self.to_primitive(a, Hint::Number)?;
            let y = self.to_primitive(b, Hint::Number)?;
            (x, y)
        } else {
            let y = self.to_primitive(b, Hint::Number)?;
            let x = self.to_primitive(a, Hint::Number)?;
            (x, y)
        };
        if let (Value::Str(x), Value::Str(y)) = (&px, &py) {
            return Ok(Some(x < y));
        }
        let nx = self.to_number(&px)?;
        let ny = self.to_number(&py)?;
        if nx.is_nan() || ny.is_nan() {
            return Ok(None);
        }
        Ok(Some(nx < ny))
    }

    pub fn op_lt(&mut self, a: &Value, b: &Value) -> JsResult<bool> {
        Ok(self.less_than(a, b, true)? == Some(true))
    }

    pub fn op_gt(&mut self, a: &Value, b: &Value) -> JsResult<bool> {
        Ok(self.less_than(b, a, false)? == Some(true))
    }

    pub fn op_le(&mut self, a: &Value, b: &Value) -> JsResult<bool> {
        Ok(self.less_than(b, a, false)? == Some(false))
    }

    pub fn op_ge(&mut self, a: &Value, b: &Value) -> JsResult<bool> {
        Ok(self.less_than(a, b, true)? == Some(false))
    }

    pub fn op_strict_eq(&self, a: &Value, b: &Value) -> bool {
        strict_equals(a, b)
    }

    pub fn op_in(&mut self, key: &Value, obj: &Value) -> JsResult<bool> {
        let Value::Obj(o) = obj else {
            return self.type_error("Cannot use 'in' operator to search for a key in a non-object");
        };
        let k = self.to_property_key(key)?;
        self.has_property(o, &k)
    }

    pub fn op_neg(&mut self, v: Value) -> JsResult<Value> {
        let n = self.to_number(&v)?;
        Ok(Value::Num(-n))
    }

    pub fn op_bitnot(&mut self, v: Value) -> JsResult<Value> {
        let n = self.to_int32(&v)?;
        Ok(Value::Num(!n as f64))
    }

    pub fn op_inc(&mut self, v: Value, delta: f64) -> JsResult<Value> {
        let n = self.to_number(&v)?;
        Ok(Value::Num(n + delta))
    }

    pub fn symbol_descriptive_string(&self, s: &crate::symbol::Symbol) -> JsStr {
        let d = s.description().map(|d| d.to_rust()).unwrap_or_default();
        JsStr::from(format!("Symbol({d})"))
    }
}
