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

pub fn ratio_f64(num: i128, den: i128) -> f64 {
    if num == 0 || den == 0 {
        return 0.0;
    }
    let negative = (num < 0) != (den < 0);
    let (a, b) = (num.unsigned_abs(), den.unsigned_abs());
    let q = a / b;
    let mut r = a % b;
    let value = if q >= 1 << 53 {
        let shift = 128 - q.leading_zeros() - 53;
        let mut mant = (q >> shift) as u64;
        let low = q & ((1u128 << shift) - 1);
        let half = 1u128 << (shift - 1);
        if low > half || (low == half && (r != 0 || mant & 1 == 1)) {
            mant += 1;
        }
        mant as f64 * 2f64.powi(shift as i32)
    } else {
        let mut m = q as u64;
        let mut exp = 0i32;
        while m < (1 << 52) {
            if m == 0 && r == 0 {
                break;
            }
            r *= 2;
            let bit = r >= b;
            if bit {
                r -= b;
            }
            m = m * 2 + bit as u64;
            exp += 1;
        }
        if m >= (1 << 52) {
            let twice = r * 2;
            if twice > b || (twice == b && m & 1 == 1) {
                m += 1;
            }
        }
        m as f64 * 2f64.powi(-exp)
    };
    if negative {
        -value
    } else {
        value
    }
}

pub fn sign_of(n: i128) -> i32 {
    match n {
        0 => 0,
        n if n < 0 => -1,
        _ => 1,
    }
}
