use crate::value::View;
use super::{create_same_type, get_element, is_valid_index, validate, write};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::cmp::Ordering;

fn default_compare(a: &Value, b: &Value) -> Ordering {
    match (a.view(), b.view()) {
        (View::BigInt(x), View::BigInt(y)) => x.cmp(y),
        (View::Num(x), View::Num(y)) => match (x.is_nan(), y.is_nan()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            _ if x < y => Ordering::Less,
            _ if x > y => Ordering::Greater,
            _ => x.is_sign_positive().cmp(&y.is_sign_positive()),
        },
        _ => Ordering::Equal,
    }
}

fn less_or_equal(vm: &mut Vm, cmp: &Value, a: &Value, b: &Value) -> JsResult<bool> {
    if cmp.is_undefined() {
        return Ok(default_compare(a, b) != Ordering::Greater);
    }
    let r = vm.call(cmp, &Value::Undefined, &[a.clone(), b.clone()])?;
    let n = vm.to_number(&r)?;
    Ok(n.is_nan() || n <= 0.0)
}

fn merge_sort(vm: &mut Vm, cmp: &Value, items: Vec<Value>) -> JsResult<Vec<Value>> {
    if items.len() <= 1 {
        return Ok(items);
    }
    let mut right = items;
    let left: Vec<Value> = right.drain(..right.len() / 2).collect();
    let left = merge_sort(vm, cmp, left)?;
    let right = merge_sort(vm, cmp, right)?;
    let mut out = Vec::with_capacity(left.len() + right.len());
    let (mut l, mut r) = (left.into_iter().peekable(), right.into_iter().peekable());
    while let (Some(a), Some(b)) = (l.peek(), r.peek()) {
        if less_or_equal(vm, cmp, a, b)? {
            out.extend(l.next());
        } else {
            out.extend(r.next());
        }
    }
    out.extend(l);
    out.extend(r);
    Ok(out)
}

fn comparator(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let cmp = arg(args, 0);
    if !cmp.is_undefined() && !cmp.is_callable() {
        return vm.type_error("The comparison function must be either a function or undefined");
    }
    Ok(cmp)
}

fn sort(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let cmp = comparator(vm, args)?;
    let (o, v, len) = super::validate_write(vm, this, "sort")?;
    let values: Vec<Value> = (0..len).map(|k| get_element(&v, k as f64)).collect();
    let sorted = merge_sort(vm, &cmp, values)?;
    for (k, value) in sorted.iter().enumerate() {
        if is_valid_index(&v, k as f64) {
            write(&v, k, value);
        }
    }
    Ok(Value::Obj(o))
}

fn to_sorted(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let cmp = comparator(vm, args)?;
    let (_, v, len) = validate(vm, this, "toSorted")?;
    let (a, av) = create_same_type(vm, v.kind, len)?;
    let values: Vec<Value> = (0..len).map(|k| get_element(&v, k as f64)).collect();
    let sorted = merge_sort(vm, &cmp, values)?;
    for (k, value) in sorted.iter().enumerate() {
        write(&av, k, value);
    }
    Ok(Value::Obj(a))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    gate!("TypedArray_prototype__sort", vm, proto, vm.def_fn(proto, "sort", 1, |vm, this, args, _| sort(vm, this, args)));
    gate!("TypedArray_prototype__toSorted", vm, proto, vm.def_fn(proto, "toSorted", 1, |vm, this, args, _| to_sorted(vm, this, args)));
}
