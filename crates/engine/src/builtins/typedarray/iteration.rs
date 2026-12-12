use super::{get_element, species_create, to_numeric_for, validate, write};
use crate::builtins::array::{callback, create_array_iterator, ArrayIterKind};
use crate::native::arg;
use crate::object::Obj;
use crate::property::{Prop, PropKey, HIDDEN};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn iterator(vm: &mut Vm, this: &Value, kind: ArrayIterKind, method: &str) -> JsResult<Value> {
    let (o, _, _) = validate(vm, this, method)?;
    Ok(create_array_iterator(vm, o, kind))
}

fn for_each(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (o, v, len) = validate(vm, this, "forEach")?;
    let f = callback(vm, args)?;
    let this_arg = arg(args, 1);
    for k in 0..len {
        let value = get_element(&v, k as f64);
        vm.call(&f, &this_arg, &[value, Value::Num(k as f64), Value::Obj(o.clone())])?;
    }
    Ok(Value::Undefined)
}

fn test_each(vm: &mut Vm, this: &Value, args: &[Value], method: &str, want: bool) -> JsResult<Value> {
    let (o, v, len) = validate(vm, this, method)?;
    let f = callback(vm, args)?;
    let this_arg = arg(args, 1);
    for k in 0..len {
        let value = get_element(&v, k as f64);
        let r = vm.call(&f, &this_arg, &[value, Value::Num(k as f64), Value::Obj(o.clone())])?;
        if r.to_boolean() == want {
            return Ok(Value::Bool(want));
        }
    }
    Ok(Value::Bool(!want))
}

#[derive(Clone, Copy)]
enum Find {
    Value,
    Index,
}

fn find(vm: &mut Vm, this: &Value, args: &[Value], method: &str, from_end: bool, what: Find) -> JsResult<Value> {
    let (o, v, len) = validate(vm, this, method)?;
    let f = callback(vm, args)?;
    let this_arg = arg(args, 1);
    for i in 0..len {
        let k = if from_end { len - 1 - i } else { i };
        let value = get_element(&v, k as f64);
        let r = vm.call(&f, &this_arg, &[value.clone(), Value::Num(k as f64), Value::Obj(o.clone())])?;
        if r.to_boolean() {
            return Ok(match what {
                Find::Value => value,
                Find::Index => Value::Num(k as f64),
            });
        }
    }
    Ok(match what {
        Find::Value => Value::Undefined,
        Find::Index => Value::Num(-1.0),
    })
}

fn map(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (o, v, len) = validate(vm, this, "map")?;
    let f = callback(vm, args)?;
    let this_arg = arg(args, 1);
    let (a, _) = species_create(vm, &o, v.kind, &[Value::Num(len as f64)], true)?;
    for k in 0..len {
        let value = get_element(&v, k as f64);
        let mapped = vm.call(&f, &this_arg, &[value, Value::Num(k as f64), Value::Obj(o.clone())])?;
        vm.put(&a, PropKey::Index(k as u32), mapped)?;
    }
    Ok(Value::Obj(a))
}

fn filter(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (o, v, len) = validate(vm, this, "filter")?;
    let f = callback(vm, args)?;
    let this_arg = arg(args, 1);
    let mut kept = Vec::new();
    for k in 0..len {
        let value = get_element(&v, k as f64);
        let r = vm.call(&f, &this_arg, &[value.clone(), Value::Num(k as f64), Value::Obj(o.clone())])?;
        if r.to_boolean() {
            kept.push(value);
        }
    }
    let (a, av) = species_create(vm, &o, v.kind, &[Value::Num(kept.len() as f64)], true)?;
    for (n, value) in kept.iter().enumerate() {
        let num = to_numeric_for(vm, av.kind, value)?;
        if super::is_valid_index(&av, n as f64) {
            write(&av, n, &num);
        }
    }
    Ok(Value::Obj(a))
}

fn reduce(vm: &mut Vm, this: &Value, args: &[Value], right: bool) -> JsResult<Value> {
    let method = if right { "reduceRight" } else { "reduce" };
    let (o, v, len) = validate(vm, this, method)?;
    let f = callback(vm, args)?;
    let mut indices: Box<dyn Iterator<Item = usize>> = if right { Box::new((0..len).rev()) } else { Box::new(0..len) };
    let mut acc = if args.len() >= 2 {
        args[1].clone()
    } else {
        match indices.next() {
            Some(k) => get_element(&v, k as f64),
            None => return vm.type_error("Reduce of empty array with no initial value"),
        }
    };
    for k in indices {
        let value = get_element(&v, k as f64);
        acc = vm.call(&f, &Value::Undefined, &[acc, value, Value::Num(k as f64), Value::Obj(o.clone())])?;
    }
    Ok(acc)
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    gate!("TypedArray_prototype__entries", vm, proto, vm.def_fn(proto, "entries", 0, |vm, this, _, _| iterator(vm, this, ArrayIterKind::Entries, "entries")));
    gate!("TypedArray_prototype__keys", vm, proto, vm.def_fn(proto, "keys", 0, |vm, this, _, _| iterator(vm, this, ArrayIterKind::Keys, "keys")));
    let values = vm.native_fn("values", 0, |vm, this, _, _| iterator(vm, this, ArrayIterKind::Values, "values"));
    proto.set_raw("values", Value::Obj(values.clone()), HIDDEN);
    let key = PropKey::Sym(vm.sym.iterator.clone());
    proto.borrow_mut().props.insert(key, Prop::data(Value::Obj(values), HIDDEN));
    gate!("TypedArray_prototype__forEach", vm, proto, vm.def_fn(proto, "forEach", 1, |vm, this, args, _| for_each(vm, this, args)));
    gate!("TypedArray_prototype__every", vm, proto, vm.def_fn(proto, "every", 1, |vm, this, args, _| test_each(vm, this, args, "every", false)));
    gate!("TypedArray_prototype__some", vm, proto, vm.def_fn(proto, "some", 1, |vm, this, args, _| test_each(vm, this, args, "some", true)));
    gate!("TypedArray_prototype__find", vm, proto, vm.def_fn(proto, "find", 1, |vm, this, args, _| find(vm, this, args, "find", false, Find::Value)));
    gate!("TypedArray_prototype__findIndex", vm, proto, vm.def_fn(proto, "findIndex", 1, |vm, this, args, _| find(vm, this, args, "findIndex", false, Find::Index)));
    gate!("TypedArray_prototype__findLast", vm, proto, vm.def_fn(proto, "findLast", 1, |vm, this, args, _| find(vm, this, args, "findLast", true, Find::Value)));
    gate!("TypedArray_prototype__findLastIndex", vm, proto, vm.def_fn(proto, "findLastIndex", 1, |vm, this, args, _| find(vm, this, args, "findLastIndex", true, Find::Index)));
    gate!("TypedArray_prototype__map", vm, proto, vm.def_fn(proto, "map", 1, |vm, this, args, _| map(vm, this, args)));
    gate!("TypedArray_prototype__filter", vm, proto, vm.def_fn(proto, "filter", 1, |vm, this, args, _| filter(vm, this, args)));
    gate!("TypedArray_prototype__reduce", vm, proto, vm.def_fn(proto, "reduce", 1, |vm, this, args, _| reduce(vm, this, args, false)));
    gate!("TypedArray_prototype__reduceRight", vm, proto, vm.def_fn(proto, "reduceRight", 1, |vm, this, args, _| reduce(vm, this, args, true)));
}
