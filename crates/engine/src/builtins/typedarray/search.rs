use crate::value::View;
use super::{get_element, is_valid_index, validate};
use crate::convert::{same_value_zero, strict_equals};
use crate::native::arg;
use crate::object::Obj;
use crate::property::{PropKey, HIDDEN};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn start_index(vm: &mut Vm, v: &Value, len: f64) -> JsResult<Option<f64>> {
    let n = vm.to_integer_or_infinity(v)?;
    if n == f64::INFINITY {
        return Ok(None);
    }
    Ok(Some(if n >= 0.0 { n } else { (len + n).max(0.0) }))
}

fn index_of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, v, len) = validate(vm, this, "indexOf")?;
    if len == 0 {
        return Ok(Value::Num(-1.0));
    }
    let Some(mut k) = start_index(vm, &arg(args, 1), len as f64)? else {
        return Ok(Value::Num(-1.0));
    };
    let target = arg(args, 0);
    while k < len as f64 {
        if is_valid_index(&v, k) && strict_equals(&get_element(&v, k), &target) {
            return Ok(Value::Num(k));
        }
        k += 1.0;
    }
    Ok(Value::Num(-1.0))
}

fn last_index_of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, v, len) = validate(vm, this, "lastIndexOf")?;
    if len == 0 {
        return Ok(Value::Num(-1.0));
    }
    let lenf = len as f64;
    let n = if args.len() > 1 { vm.to_integer_or_infinity(&args[1])? } else { lenf - 1.0 };
    if n == f64::NEG_INFINITY {
        return Ok(Value::Num(-1.0));
    }
    let mut k = if n >= 0.0 { n.min(lenf - 1.0) } else { lenf + n };
    let target = arg(args, 0);
    while k >= 0.0 {
        if is_valid_index(&v, k) && strict_equals(&get_element(&v, k), &target) {
            return Ok(Value::Num(k));
        }
        k -= 1.0;
    }
    Ok(Value::Num(-1.0))
}

fn includes(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, v, len) = validate(vm, this, "includes")?;
    if len == 0 {
        return Ok(Value::Bool(false));
    }
    let Some(mut k) = start_index(vm, &arg(args, 1), len as f64)? else {
        return Ok(Value::Bool(false));
    };
    let target = arg(args, 0);
    while k < len as f64 {
        if same_value_zero(&get_element(&v, k), &target) {
            return Ok(Value::Bool(true));
        }
        k += 1.0;
    }
    Ok(Value::Bool(false))
}

fn join(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, v, len) = validate(vm, this, "join")?;
    let sep = match arg(args, 0).view() {
        View::Undefined => JsStr::from(","),
        s => vm.to_string(&s.to_value())?,
    };
    let mut out: Vec<u16> = Vec::new();
    for k in 0..len {
        if k > 0 {
            out.extend(sep.repr().iter());
        }
        let e = get_element(&v, k as f64);
        if !e.is_undefined() {
            out.extend(vm.to_string(&e)?.repr().iter());
        }
    }
    Ok(Value::Str(JsStr::new(out)))
}

fn to_locale_string(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, v, len) = validate(vm, this, "toLocaleString")?;
    let mut out: Vec<u16> = Vec::new();
    for k in 0..len {
        if k > 0 {
            out.push(b',' as u16);
        }
        let e = get_element(&v, k as f64);
        if !e.is_nullish() {
            let f = vm.get_v(&e, &PropKey::name("toLocaleString"))?;
            let locale_args = [arg(args, 0), arg(args, 1)];
            let r = vm.call(&f, &e, &locale_args)?;
            out.extend_from_slice(&vm.to_string(&r)?.units());
        }
    }
    Ok(Value::Str(JsStr::new(out)))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    gate!("TypedArray_prototype__indexOf", vm, proto, vm.def_fn(proto, "indexOf", 1, |vm, this, args, _| index_of(vm, this, args)));
    gate!("TypedArray_prototype__lastIndexOf", vm, proto, vm.def_fn(proto, "lastIndexOf", 1, |vm, this, args, _| last_index_of(vm, this, args)));
    gate!("TypedArray_prototype__includes", vm, proto, vm.def_fn(proto, "includes", 1, |vm, this, args, _| includes(vm, this, args)));
    gate!("TypedArray_prototype__join", vm, proto, vm.def_fn(proto, "join", 1, |vm, this, args, _| join(vm, this, args)));
    gate!("TypedArray_prototype__toLocaleString", vm, proto, vm.def_fn(proto, "toLocaleString", 0, |vm, this, args, _| to_locale_string(vm, this, args)));
    if let Some(p) = vm.intr.array_proto.get_own(&PropKey::name("toString")) {
        if let crate::property::Slot::Data(f) = p.into_slot() {
            proto.set_raw("toString", f, HIDDEN);
        }
    }
}
