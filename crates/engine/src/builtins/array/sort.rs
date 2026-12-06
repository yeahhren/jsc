use super::{array_with_length, define_index, delete_index, get_index, has_index, length_of, put_index, this_object};
use crate::native::arg;
use crate::object::Obj;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

type Keyed = (Value, Option<JsStr>);

fn compare(vm: &mut Vm, cmp: &Value, a: &Keyed, b: &Keyed) -> JsResult<bool> {
    if cmp.is_undefined() {
        return Ok(a.1 <= b.1);
    }
    let r = vm.call(cmp, &Value::Undefined, &[a.0.clone(), b.0.clone()])?;
    let n = vm.to_number(&r)?;
    Ok(n.is_nan() || n <= 0.0)
}

fn merge_sort(vm: &mut Vm, cmp: &Value, items: Vec<Keyed>) -> JsResult<Vec<Keyed>> {
    if items.len() <= 1 {
        return Ok(items);
    }
    let mut right = items;
    let left = right.drain(..right.len() / 2).collect::<Vec<_>>();
    let left = merge_sort(vm, cmp, left)?;
    let right = merge_sort(vm, cmp, right)?;
    let mut out = Vec::with_capacity(left.len() + right.len());
    let (mut l, mut r) = (left.into_iter().peekable(), right.into_iter().peekable());
    while let (Some(a), Some(b)) = (l.peek(), r.peek()) {
        if compare(vm, cmp, a, b)? {
            out.extend(l.next());
        } else {
            out.extend(r.next());
        }
    }
    out.extend(l);
    out.extend(r);
    Ok(out)
}

fn sort_values(vm: &mut Vm, cmp: &Value, values: Vec<Value>) -> JsResult<Vec<Value>> {
    let mut defined: Vec<Keyed> = Vec::with_capacity(values.len());
    let mut undefined = 0;
    for v in values {
        if v.is_undefined() {
            undefined += 1;
        } else {
            let key = if cmp.is_undefined() { Some(vm.to_string(&v)?) } else { None };
            defined.push((v, key));
        }
    }
    let sorted = merge_sort(vm, cmp, defined)?;
    let mut out: Vec<Value> = sorted.into_iter().map(|(v, _)| v).collect();
    out.extend(std::iter::repeat_n(Value::Undefined, undefined));
    Ok(out)
}

fn check_comparator(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let cmp = arg(args, 0);
    if !cmp.is_undefined() && !cmp.is_callable() {
        return vm.type_error("The comparison function must be either a function or undefined");
    }
    Ok(cmp)
}

fn sort(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let cmp = check_comparator(vm, args)?;
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let mut values = Vec::new();
    let mut k = 0.0;
    while k < len {
        if has_index(vm, &o, k)? {
            values.push(get_index(vm, &o, k)?);
        }
        k += 1.0;
    }
    let count = values.len() as f64;
    let sorted = sort_values(vm, &cmp, values)?;
    for (i, v) in sorted.into_iter().enumerate() {
        put_index(vm, &o, i as f64, v)?;
    }
    let mut k = count;
    while k < len {
        if has_index(vm, &o, k)? {
            delete_index(vm, &o, k)?;
        }
        k += 1.0;
    }
    Ok(Value::Obj(o))
}

fn to_sorted(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let cmp = check_comparator(vm, args)?;
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let a = array_with_length(vm, len)?;
    let mut values = Vec::new();
    let mut k = 0.0;
    while k < len {
        values.push(get_index(vm, &o, k)?);
        k += 1.0;
    }
    for (i, v) in sort_values(vm, &cmp, values)?.into_iter().enumerate() {
        define_index(vm, &a, i as f64, v)?;
    }
    Ok(Value::Obj(a))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "sort", 1, |vm, this, args, _| sort(vm, this, args));
    vm.def_fn(proto, "toSorted", 1, |vm, this, args, _| to_sorted(vm, this, args));
}
