use crate::value::View;
use crate::bigint;
use crate::convert::{strict_equals, to_int32_f64, to_uint32_f64, Hint};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use num_bigint::BigInt;
use std::cmp::Ordering;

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

fn apply_value(op: Arith, a: f64, b: f64) -> Value {
    match op {
        Arith::BitAnd => Value::int(to_int32_f64(a) & to_int32_f64(b)),
        Arith::BitOr => Value::int(to_int32_f64(a) | to_int32_f64(b)),
        Arith::BitXor => Value::int(to_int32_f64(a) ^ to_int32_f64(b)),
        Arith::Shl => Value::int(to_int32_f64(a).wrapping_shl(to_uint32_f64(b) & 31)),
        Arith::Shr => Value::int(to_int32_f64(a) >> (to_uint32_f64(b) & 31)),
        Arith::UShr => {
            let r = to_uint32_f64(a) >> (to_uint32_f64(b) & 31);
            if r <= i32::MAX as u32 {
                Value::int(r as i32)
            } else {
                Value::Num(r as f64)
            }
        }
        _ => Value::Num(apply(op, a, b)),
    }
}

#[inline]
fn int_arith(op: Arith, a: i32, b: i32) -> Option<Value> {
    let r = match op {
        Arith::Sub => a.checked_sub(b)?,
        Arith::Mul => {
            let r = a.checked_mul(b)?;
            if r == 0 && (a < 0 || b < 0) {
                return None;
            }
            r
        }
        Arith::Mod => {
            if b <= 0 || a < 0 {
                return None;
            }
            a % b
        }
        Arith::BitAnd => a & b,
        Arith::BitOr => a | b,
        Arith::BitXor => a ^ b,
        Arith::Shl => a.wrapping_shl(b as u32 & 31),
        Arith::Shr => a >> (b as u32 & 31),
        _ => return None,
    };
    Some(Value::int(r))
}

impl Vm {
    pub fn op_add(&mut self, a: Value, b: Value) -> JsResult<Value> {
        if let (Some(x), Some(y)) = (a.as_i32(), b.as_i32()) {
            if let Some(r) = x.checked_add(y) {
                return Ok(Value::int(r));
            }
        }
        match ((&a).view(), (&b).view()) {
            (View::Num(x), View::Num(y)) => return Ok(Value::Num(x + y)),
            (View::Str(x), View::Str(y)) => return Ok(Value::Str(x.concat(y))),
            (View::Str(x), View::Num(n)) => return Ok(Value::Str(x.concat_number(n, false))),
            (View::Num(n), View::Str(y)) => return Ok(Value::Str(y.concat_number(n, true))),
            _ => {}
        }
        let pa = self.to_primitive(&a, Hint::Default)?;
        let pb = self.to_primitive(&b, Hint::Default)?;
        if matches!(pa.view(), View::Str(_)) || matches!(pb.view(), View::Str(_)) {
            let sa = self.to_string(&pa)?;
            let sb = self.to_string(&pb)?;
            return Ok(Value::Str(sa.concat(&sb)));
        }
        let x = self.to_numeric(&pa)?;
        let y = self.to_numeric(&pb)?;
        match (x.view(), y.view()) {
            (View::Num(x), View::Num(y)) => Ok(Value::Num(x + y)),
            (View::BigInt(x), View::BigInt(y)) => Ok(Value::BigInt(crate::bigint::BigRef::new(&*x + &*y))),
            _ => self.type_error("Cannot mix BigInt and other types, use explicit conversions"),
        }
    }

    fn big_arith(&mut self, op: Arith, x: &BigInt, y: &BigInt) -> JsResult<Value> {
        let r = match op {
            Arith::Sub => x - y,
            Arith::Mul => x * y,
            Arith::Div => match bigint::div_trunc(x, y) {
                Some(v) => v,
                None => return self.range_error("Division by zero"),
            },
            Arith::Mod => match bigint::rem_trunc(x, y) {
                Some(v) => v,
                None => return self.range_error("Division by zero"),
            },
            Arith::Exp => match bigint::pow(x, y) {
                Ok(v) => v,
                Err(m) => return self.range_error(m),
            },
            Arith::BitAnd => x & y,
            Arith::BitOr => x | y,
            Arith::BitXor => x ^ y,
            Arith::Shl => match bigint::shift_left(x, y) {
                Ok(v) => v,
                Err(m) => return self.range_error(m),
            },
            Arith::Shr => match bigint::shift_left(x, &-y) {
                Ok(v) => v,
                Err(m) => return self.range_error(m),
            },
            Arith::UShr => return self.type_error("BigInts have no unsigned right shift, use >> instead"),
        };
        Ok(Value::BigInt(crate::bigint::BigRef::new(r)))
    }

    pub fn op_arith(&mut self, op: Arith, a: Value, b: Value) -> JsResult<Value> {
        if let (Some(x), Some(y)) = (a.as_i32(), b.as_i32()) {
            if let Some(r) = int_arith(op, x, y) {
                return Ok(r);
            }
        }
        if let (View::Num(x), View::Num(y)) = ((&a).view(), (&b).view()) {
            return Ok(apply_value(op, x, y));
        }
        let x = self.to_numeric(&a)?;
        let y = self.to_numeric(&b)?;
        match (x.view(), y.view()) {
            (View::Num(x), View::Num(y)) => Ok(apply_value(op, x, y)),
            (View::BigInt(x), View::BigInt(y)) => self.big_arith(op, x, y),
            _ => self.type_error("Cannot mix BigInt and other types, use explicit conversions"),
        }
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
        if let (View::Str(x), View::Str(y)) = ((&px).view(), (&py).view()) {
            return Ok(Some(x < y));
        }
        match ((&px).view(), (&py).view()) {
            (View::BigInt(x), View::Str(s)) => {
                return Ok(bigint::string_to_bigint(&s.units()).map(|y| *x < y));
            }
            (View::Str(s), View::BigInt(y)) => {
                return Ok(bigint::string_to_bigint(&s.units()).map(|x| x < *y));
            }
            _ => {}
        }
        let nx = self.to_numeric(&px)?;
        let ny = self.to_numeric(&py)?;
        Ok(match ((&nx).view(), (&ny).view()) {
            (View::Num(x), View::Num(y)) => (!x.is_nan() && !y.is_nan()).then_some(x < y),
            (View::BigInt(x), View::BigInt(y)) => Some(x < y),
            (View::BigInt(x), View::Num(y)) => bigint::compare_f64(x, y).map(|o| o == Ordering::Less),
            (View::Num(x), View::BigInt(y)) => bigint::compare_f64(y, x).map(|o| o == Ordering::Greater),
            _ => None,
        })
    }

    pub fn op_lt(&mut self, a: &Value, b: &Value) -> JsResult<bool> {
        if let (View::Num(x), View::Num(y)) = (a.view(), b.view()) {
            return Ok(x < y);
        }
        Ok(self.less_than(a, b, true)? == Some(true))
    }

    pub fn op_gt(&mut self, a: &Value, b: &Value) -> JsResult<bool> {
        if let (View::Num(x), View::Num(y)) = (a.view(), b.view()) {
            return Ok(x > y);
        }
        Ok(self.less_than(b, a, false)? == Some(true))
    }

    pub fn op_le(&mut self, a: &Value, b: &Value) -> JsResult<bool> {
        if let (View::Num(x), View::Num(y)) = (a.view(), b.view()) {
            return Ok(x <= y);
        }
        Ok(self.less_than(b, a, false)? == Some(false))
    }

    pub fn op_ge(&mut self, a: &Value, b: &Value) -> JsResult<bool> {
        if let (View::Num(x), View::Num(y)) = (a.view(), b.view()) {
            return Ok(x >= y);
        }
        Ok(self.less_than(a, b, true)? == Some(false))
    }

    pub fn op_strict_eq(&self, a: &Value, b: &Value) -> bool {
        strict_equals(a, b)
    }

    pub fn op_in(&mut self, key: &Value, obj: &Value) -> JsResult<bool> {
        let View::Obj(o) = obj.view() else {
            return self.type_error("Cannot use 'in' operator to search for a key in a non-object");
        };
        let k = self.to_property_key(key)?;
        if let Some(r) = unsafe { crate::poly_ic::has_key(self, obj, &k) } {
            return Ok(r);
        }
        self.has_property(o, &k)
    }

    pub fn op_has(&mut self, k: &crate::property::PropKey, obj: &Value) -> JsResult<bool> {
        let View::Obj(o) = obj.view() else {
            return self.type_error("Cannot use 'in' operator to search for a key in a non-object");
        };
        self.has_property(o, k)
    }

    pub fn op_neg(&mut self, v: Value) -> JsResult<Value> {
        let n = self.to_numeric(&v)?;
        match n.view() {
            View::BigInt(b) => Ok(Value::BigInt(crate::bigint::BigRef::new(-b))),
            _ => Ok(Value::Num(-self.to_number(&n)?)),
        }
    }

    pub fn op_bitnot(&mut self, v: Value) -> JsResult<Value> {
        let n = self.to_numeric(&v)?;
        match n.view() {
            View::BigInt(b) => Ok(Value::BigInt(crate::bigint::BigRef::new(!b))),
            _ => Ok(Value::Num(!to_int32_f64(self.to_number(&n)?) as f64)),
        }
    }

    pub fn op_inc(&mut self, v: Value, delta: f64) -> JsResult<Value> {
        if let View::Num(x) = v.view() {
            return Ok(Value::Num(x + delta));
        }
        let n = self.to_numeric(&v)?;
        match n.view() {
            View::BigInt(b) => Ok(Value::BigInt(crate::bigint::BigRef::new(b + delta as i64))),
            _ => Ok(Value::Num(self.to_number(&n)? + delta)),
        }
    }

    pub fn symbol_descriptive_string(&self, s: &crate::symbol::Symbol) -> JsStr {
        let d = s.description().map(|d| d.to_rust()).unwrap_or_default();
        JsStr::from(format!("Symbol({d})"))
    }
}
