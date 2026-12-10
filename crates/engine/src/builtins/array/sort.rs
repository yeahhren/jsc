use super::runsort::sort_by;
use super::{array_with_length, define_index, delete_index, get_index, has_index, length_of, put_index, this_object};
use crate::native::arg;
use crate::object::Obj;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::mem::ManuallyDrop;

fn order(vm: &mut Vm, r: Value) -> JsResult<bool> {
    match r.as_num() {
        Some(n) => Ok(n < 0.0),
        None => Ok(vm.to_number(&r)? < 0.0),
    }
}

fn sort_with(vm: &mut Vm, cmp: &Value, items: &mut Vec<Value>) -> JsResult<()> {
    let mut raw: Vec<u64> = items.iter().map(|v| v.to_bits()).collect();
    sort_by(&mut raw, |x, y| {
        let args = ManuallyDrop::new(unsafe { [Value::from_bits(x), Value::from_bits(y)] });
        let r = vm.call(cmp, &Value::Undefined, &args[..])?;
        order(vm, r)
    })?;
    let out: Vec<Value> = raw.iter().map(|b| unsafe { (*(b as *const u64 as *const Value)).clone() }).collect();
    *items = out;
    Ok(())
}

fn sort_default(vm: &mut Vm, items: &mut Vec<Value>) -> JsResult<()> {
    let mut keyed: Vec<(JsStr, Value)> = Vec::with_capacity(items.len());
    for v in items.drain(..) {
        let k = vm.to_string(&v)?;
        keyed.push((k, v));
    }
    let mut idx: Vec<u32> = (0..keyed.len() as u32).collect();
    sort_by(&mut idx, |x, y| Ok(keyed[x as usize].0 < keyed[y as usize].0))?;
    let mut slots: Vec<Option<Value>> = keyed.into_iter().map(|(_, v)| Some(v)).collect();
    items.extend(idx.iter().map(|&i| slots[i as usize].take().unwrap_or(Value::Undefined)));
    Ok(())
}

fn sort_items(vm: &mut Vm, cmp: &Value, items: &mut Vec<Value>) -> JsResult<()> {
    if items.len() < 2 {
        return Ok(());
    }
    if cmp.is_undefined() {
        sort_default(vm, items)
    } else {
        sort_with(vm, cmp, items)
    }
}

fn collect(vm: &mut Vm, o: &Obj, len: f64, skip_holes: bool) -> JsResult<(Vec<Value>, usize)> {
    let mut items = Vec::new();
    let mut undef = 0usize;
    let mut k = 0.0;
    while k < len {
        if !skip_holes || has_index(vm, o, k)? {
            let v = get_index(vm, o, k)?;
            if v.is_undefined() {
                undef += 1;
            } else {
                items.push(v);
            }
        }
        k += 1.0;
    }
    Ok((items, undef))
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
    if len < 2.0 {
        return Ok(Value::Obj(o));
    }
    let (mut items, undef) = collect(vm, &o, len, true)?;
    sort_items(vm, &cmp, &mut items)?;
    let n = items.len();
    for (i, v) in items.into_iter().enumerate() {
        put_index(vm, &o, i as f64, v)?;
    }
    let mut k = n as f64;
    let count = (n + undef) as f64;
    while k < count {
        put_index(vm, &o, k, Value::Undefined)?;
        k += 1.0;
    }
    while k < len {
        delete_index(vm, &o, k)?;
        k += 1.0;
    }
    Ok(Value::Obj(o))
}

fn to_sorted(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let cmp = check_comparator(vm, args)?;
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let a = array_with_length(vm, len)?;
    let (mut items, undef) = collect(vm, &o, len, false)?;
    sort_items(vm, &cmp, &mut items)?;
    items.extend(std::iter::repeat_n(Value::Undefined, undef));
    for (i, v) in items.into_iter().enumerate() {
        define_index(vm, &a, i as f64, v)?;
    }
    Ok(Value::Obj(a))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "sort", 1, |vm, this, args, _| sort(vm, this, args));
    vm.def_fn(proto, "toSorted", 1, |vm, this, args, _| to_sorted(vm, this, args));
}
