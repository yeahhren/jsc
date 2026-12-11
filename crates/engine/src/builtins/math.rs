use super::install_global;
use crate::arith::js_pow;
use crate::native::arg;
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::cell::Cell;

fn num(vm: &mut Vm, args: &[Value], i: usize) -> JsResult<f64> {
    vm.to_number(&arg(args, i))
}

fn unary(vm: &mut Vm, math: &crate::object::Obj, name: &str, f: fn(f64) -> f64) {
    vm.def_fn(math, name, 1, move |vm, _, args, _| Ok(Value::Num(f(num(vm, args, 0)?))));
}

pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x.fract() == 0.0 {
        return x;
    }
    if x > 0.0 && x < 0.5 {
        return 0.0;
    }
    if x < 0.0 && x >= -0.5 {
        return -0.0;
    }
    (x + 0.5).floor()
}

pub fn js_sign(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        x
    } else {
        x.signum()
    }
}

fn hypot(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let mut values = Vec::with_capacity(args.len());
    for v in args {
        values.push(vm.to_number(v)?);
    }
    if values.iter().any(|v| v.is_infinite()) {
        return Ok(Value::Num(f64::INFINITY));
    }
    if values.iter().any(|v| v.is_nan()) {
        return Ok(Value::Num(f64::NAN));
    }
    let max = values.iter().fold(0f64, |m, v| m.max(v.abs()));
    if max == 0.0 {
        return Ok(Value::Num(0.0));
    }
    let sum: f64 = values.iter().map(|v| (v / max) * (v / max)).sum();
    Ok(Value::Num(sum.sqrt() * max))
}

fn extremum(vm: &mut Vm, args: &[Value], max: bool) -> JsResult<Value> {
    let mut result = if max { f64::NEG_INFINITY } else { f64::INFINITY };
    let mut nan = false;
    for v in args {
        let n = vm.to_number(v)?;
        if n.is_nan() {
            nan = true;
        } else if max {
            if n > result || (n == 0.0 && result == 0.0 && !n.is_sign_negative()) {
                result = n;
            }
        } else if n < result || (n == 0.0 && result == 0.0 && n.is_sign_negative()) {
            result = n;
        }
    }
    Ok(Value::Num(if nan { f64::NAN } else { result }))
}

fn next_random(state: &Cell<u64>) -> f64 {
    let mut x = state.get();
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    state.set(x);
    (x >> 11) as f64 / (1u64 << 53) as f64
}

fn seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    nanos | 1
}

pub fn init(vm: &mut Vm) {
    let math = vm.new_object();
    for (name, v) in [
        ("E", std::f64::consts::E),
        ("LN10", std::f64::consts::LN_10),
        ("LN2", std::f64::consts::LN_2),
        ("LOG10E", std::f64::consts::LOG10_E),
        ("LOG2E", std::f64::consts::LOG2_E),
        ("PI", std::f64::consts::PI),
        ("SQRT1_2", std::f64::consts::FRAC_1_SQRT_2),
        ("SQRT2", std::f64::consts::SQRT_2),
    ] {
        math.set_raw(name, Value::Num(v), 0);
    }
    let unary_fns: [(&str, fn(f64) -> f64); 26] = [
        ("abs", f64::abs),
        ("acos", f64::acos),
        ("acosh", f64::acosh),
        ("asin", f64::asin),
        ("asinh", f64::asinh),
        ("atan", f64::atan),
        ("atanh", f64::atanh),
        ("cbrt", f64::cbrt),
        ("ceil", f64::ceil),
        ("cos", f64::cos),
        ("cosh", f64::cosh),
        ("exp", f64::exp),
        ("expm1", f64::exp_m1),
        ("floor", f64::floor),
        ("log", f64::ln),
        ("log1p", f64::ln_1p),
        ("log10", f64::log10),
        ("log2", f64::log2),
        ("round", js_round),
        ("sign", js_sign),
        ("sin", f64::sin),
        ("sinh", f64::sinh),
        ("sqrt", f64::sqrt),
        ("tan", f64::tan),
        ("tanh", f64::tanh),
        ("trunc", f64::trunc),
    ];
    for (name, f) in unary_fns {
        unary(vm, &math, name, f);
    }
    unary(vm, &math, "fround", |x| x as f32 as f64);
    unary(vm, &math, "f16round", crate::builtins::typedarray::round_to_f16);
    unary(vm, &math, "clz32", |x| crate::convert::to_uint32_f64(x).leading_zeros() as f64);
    gate!("Math__atan2", vm, math, vm.def_fn(&math, "atan2", 2, |vm, _, args, _| {
        let y = num(vm, args, 0)?;
        let x = num(vm, args, 1)?;
        Ok(Value::Num(y.atan2(x)))
    }));
    gate!("Math__pow", vm, math, vm.def_fn(&math, "pow", 2, |vm, _, args, _| {
        let b = num(vm, args, 0)?;
        let e = num(vm, args, 1)?;
        Ok(Value::Num(js_pow(b, e)))
    }));
    gate!("Math__imul", vm, math, vm.def_fn(&math, "imul", 2, |vm, _, args, _| {
        let a = vm.to_int32(&arg(args, 0))?;
        let b = vm.to_int32(&arg(args, 1))?;
        Ok(Value::Num(a.wrapping_mul(b) as f64))
    }));
    gate!("Math__max", vm, math, vm.def_fn(&math, "max", 2, |vm, _, args, _| extremum(vm, args, true)));
    gate!("Math__min", vm, math, vm.def_fn(&math, "min", 2, |vm, _, args, _| extremum(vm, args, false)));
    gate!("Math__hypot", vm, math, vm.def_fn(&math, "hypot", 2, |vm, _, args, _| hypot(vm, args)));
    let state = Cell::new(seed());
    vm.def_fn(&math, "random", 0, move |_, _, _, _| Ok(Value::Num(next_random(&state))));
    for (name, id) in [("sqrt", 1), ("floor", 2), ("ceil", 3), ("trunc", 4), ("abs", 5), ("min", 6), ("max", 7), ("sin", 8), ("cos", 9), ("exp", 10), ("log", 11), ("round", 12), ("pow", 13), ("atan2", 14), ("imul", 15), ("tan", 16), ("atan", 17), ("log2", 40), ("log10", 41), ("log1p", 42), ("expm1", 43), ("cbrt", 44), ("sign", 45), ("fround", 46), ("asin", 47), ("acos", 48), ("sinh", 49), ("cosh", 50), ("tanh", 51), ("asinh", 52), ("acosh", 53), ("atanh", 54), ("clz32", 55), ("hypot", 60)] {
        if let Some(p) = math.get_own(&PropKey::from(name)) {
            if let Some(f) = (match p.into_slot() { crate::property::Slot::Data(v) => Some(v), _ => None }).as_ref().and_then(|v| v.as_object().cloned()) {
                if let crate::object::Class::Function(k) = &f.borrow().class {
                    if let crate::object::FuncKind::Native(n) = &**k {
                        n.intr.set(id);
                    }
                }
            }
        }
    }
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    math.borrow_mut().props.insert(tag, Prop::data(Value::str("Math"), CONFIGURABLE));
    install_global(vm, "Math", Value::Obj(math));
}
