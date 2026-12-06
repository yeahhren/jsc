use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub const MAX_FIELD: f64 = 1e30;

pub fn to_integer_with_truncation(vm: &mut Vm, v: &Value) -> JsResult<i128> {
    let n = vm.to_number(v)?;
    if !n.is_finite() {
        return vm.range_error("value must be a finite number");
    }
    let t = n.trunc();
    if t.abs() >= MAX_FIELD {
        return vm.range_error("value is out of range");
    }
    Ok(t as i128)
}

pub fn to_positive_integer_with_truncation(vm: &mut Vm, v: &Value) -> JsResult<i128> {
    let n = to_integer_with_truncation(vm, v)?;
    if n <= 0 {
        return vm.range_error("value must be a positive integer");
    }
    Ok(n)
}

pub fn to_integer_if_integral(vm: &mut Vm, v: &Value) -> JsResult<i128> {
    let n = vm.to_number(v)?;
    if !n.is_finite() || n.fract() != 0.0 || n.abs() >= MAX_FIELD {
        return vm.range_error("value must be an integer");
    }
    Ok(n as i128)
}

pub fn num(n: i128) -> Value {
    Value::Num(n as f64)
}

pub fn clamp_i64(n: i128) -> i64 {
    n.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

pub fn sign_of(n: i128) -> i32 {
    match n {
        0 => 0,
        n if n < 0 => -1,
        _ => 1,
    }
}
