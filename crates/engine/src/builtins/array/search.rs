use super::{callback, define_index, get_index, has_index, length_of, relative_index, species_create, this_object};
use crate::convert::{same_value_zero, strict_equals};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn index_of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    if len == 0.0 {
        return Ok(Value::Num(-1.0));
    }
    let start = relative_index(vm, &arg(args, 1), len, 0.0)?;
    let target = arg(args, 0);
    let mut k = start;
    while k < len {
        if has_index(vm, &o, k)? && strict_equals(&get_index(vm, &o, k)?, &target) {
            return Ok(Value::Num(k));
        }
        k += 1.0;
    }
    Ok(Value::Num(-1.0))
}

fn last_index_of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    if len == 0.0 {
        return Ok(Value::Num(-1.0));
    }
    let from = if args.len() > 1 { vm.to_integer_or_infinity(&args[1])? } else { len - 1.0 };
    let mut k = if from >= 0.0 { from.min(len - 1.0) } else { len + from };
    let target = arg(args, 0);
    while k >= 0.0 {
        if has_index(vm, &o, k)? && strict_equals(&get_index(vm, &o, k)?, &target) {
            return Ok(Value::Num(k));
        }
        k -= 1.0;
    }
    Ok(Value::Num(-1.0))
}

fn includes(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    if len == 0.0 {
        return Ok(Value::Bool(false));
    }
    let start = relative_index(vm, &arg(args, 1), len, 0.0)?;
    let target = arg(args, 0);
    let mut k = start;
    while k < len {
        if same_value_zero(&get_index(vm, &o, k)?, &target) {
            return Ok(Value::Bool(true));
        }
        k += 1.0;
    }
    Ok(Value::Bool(false))
}

#[derive(Clone, Copy)]
enum Find {
    Value,
    Index,
}

fn find(vm: &mut Vm, this: &Value, args: &[Value], from_end: bool, what: Find) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let f = callback(vm, args)?;
    let this_arg = arg(args, 1);
    let mut k = if from_end { len - 1.0 } else { 0.0 };
    while if from_end { k >= 0.0 } else { k < len } {
        let v = get_index(vm, &o, k)?;
        if vm.call(&f, &this_arg, &[v.clone(), Value::Num(k), Value::Obj(o.clone())])?.to_boolean() {
            return Ok(match what {
                Find::Value => v,
                Find::Index => Value::Num(k),
            });
        }
        k += if from_end { -1.0 } else { 1.0 };
    }
    Ok(match what {
        Find::Value => Value::Undefined,
        Find::Index => Value::Num(-1.0),
    })
}

fn for_each_present(
    vm: &mut Vm,
    this: &Value,
    args: &[Value],
    mut visit: impl FnMut(&mut Vm, &Obj, f64, Value, Value) -> JsResult<bool>,
) -> JsResult<()> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let f = callback(vm, args)?;
    let this_arg = arg(args, 1);
    let mut k = 0.0;
    while k < len {
        if has_index(vm, &o, k)? {
            let v = get_index(vm, &o, k)?;
            let r = vm.call(&f, &this_arg, &[v.clone(), Value::Num(k), Value::Obj(o.clone())])?;
            if !visit(vm, &o, k, v, r)? {
                return Ok(());
            }
        }
        k += 1.0;
    }
    Ok(())
}

fn map(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    callback(vm, args)?;
    let a = species_create(vm, &o, len)?;
    for_each_present(vm, this, args, |vm, _, k, _, r| {
        define_index(vm, &a, k, r)?;
        Ok(true)
    })?;
    Ok(Value::Obj(a))
}

fn filter(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    length_of(vm, &o)?;
    callback(vm, args)?;
    let a = species_create(vm, &o, 0.0)?;
    let mut to = 0.0;
    for_each_present(vm, this, args, |vm, _, _, v, r| {
        if r.to_boolean() {
            define_index(vm, &a, to, v)?;
            to += 1.0;
        }
        Ok(true)
    })?;
    Ok(Value::Obj(a))
}

fn some(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let mut found = false;
    for_each_present(vm, this, args, |_, _, _, _, r| {
        found = r.to_boolean();
        Ok(!found)
    })?;
    Ok(Value::Bool(found))
}

fn every(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let mut all = true;
    for_each_present(vm, this, args, |_, _, _, _, r| {
        all = r.to_boolean();
        Ok(all)
    })?;
    Ok(Value::Bool(all))
}

fn reduce(vm: &mut Vm, this: &Value, args: &[Value], right: bool) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let f = callback(vm, args)?;
    let step = if right { -1.0 } else { 1.0 };
    let mut k = if right { len - 1.0 } else { 0.0 };
    let in_range = |k: f64| if right { k >= 0.0 } else { k < len };
    let mut acc = if args.len() >= 2 {
        args[1].clone()
    } else {
        let mut found = None;
        while found.is_none() && in_range(k) {
            if has_index(vm, &o, k)? {
                found = Some(get_index(vm, &o, k)?);
            }
            k += step;
        }
        match found {
            Some(v) => v,
            None => return vm.type_error("Reduce of empty array with no initial value"),
        }
    };
    while in_range(k) {
        if has_index(vm, &o, k)? {
            let v = get_index(vm, &o, k)?;
            acc = vm.call(&f, &Value::Undefined, &[acc, v, Value::Num(k), Value::Obj(o.clone())])?;
        }
        k += step;
    }
    Ok(acc)
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "indexOf", 1, |vm, this, args, _| index_of(vm, this, args));
    vm.def_fn(proto, "lastIndexOf", 1, |vm, this, args, _| last_index_of(vm, this, args));
    vm.def_fn(proto, "includes", 1, |vm, this, args, _| includes(vm, this, args));
    vm.def_fn(proto, "find", 1, |vm, this, args, _| find(vm, this, args, false, Find::Value));
    vm.def_fn(proto, "findIndex", 1, |vm, this, args, _| find(vm, this, args, false, Find::Index));
    vm.def_fn(proto, "findLast", 1, |vm, this, args, _| find(vm, this, args, true, Find::Value));
    vm.def_fn(proto, "findLastIndex", 1, |vm, this, args, _| find(vm, this, args, true, Find::Index));
    vm.def_fn(proto, "forEach", 1, |vm, this, args, _| {
        for_each_present(vm, this, args, |_, _, _, _, _| Ok(true))?;
        Ok(Value::Undefined)
    });
    vm.def_fn(proto, "map", 1, |vm, this, args, _| map(vm, this, args));
    vm.def_fn(proto, "filter", 1, |vm, this, args, _| filter(vm, this, args));
    vm.def_fn(proto, "some", 1, |vm, this, args, _| some(vm, this, args));
    vm.def_fn(proto, "every", 1, |vm, this, args, _| every(vm, this, args));
    vm.def_fn(proto, "reduce", 1, |vm, this, args, _| reduce(vm, this, args, false));
    vm.def_fn(proto, "reduceRight", 1, |vm, this, args, _| reduce(vm, this, args, true));
}
