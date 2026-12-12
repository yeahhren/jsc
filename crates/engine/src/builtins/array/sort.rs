use super::runsort::sort_by;
use super::{delete_index, get_index, has_index, length_of, put_index, this_object};
use crate::elems::{HOLE_BITS, HOLE_INT};
use crate::native::arg;
use crate::object::Obj;
use crate::string::JsStr;
use crate::gc::root::Rooted;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::cmp::Ordering;
use std::mem::ManuallyDrop;

fn order(vm: &mut Vm, r: Value) -> JsResult<bool> {
    match r.as_num() {
        Some(n) => Ok(n < 0.0),
        None => Ok(vm.to_number(&r)? < 0.0),
    }
}

fn sort_with(vm: &mut Vm, cmp: &Value, items: &mut Vec<Value>) -> JsResult<()> {
    let prep = cmp.as_object().and_then(|f| vm.prepare(f));
    if let Some(p) = &prep {
        if let Some(nc) = p.numeric(2) {
            if items.iter().all(|v| v.is_num()) {
                let mut xs: Vec<f64> = items.iter().map(|v| v.as_num().unwrap_or(0.0)).collect();
                sort_by(&mut xs, |x, y| {
                    let r = match vm.call_numeric2(&nc, x, y) {
                        Some(r) => r?,
                        None => vm.call_prepared(p, &Value::Undefined, &[Value::Num(x), Value::Num(y)])?,
                    };
                    order(vm, r)
                })?;
                items.clear();
                items.extend(xs.into_iter().map(Value::Num));
                return Ok(());
            }
        }
    }
    let mut raw: Vec<u64> = items.iter().map(|v| v.to_bits()).collect();
    sort_by(&mut raw, |x, y| {
        let args = ManuallyDrop::new(unsafe { [Value::from_bits(x), Value::from_bits(y)] });
        let r = match &prep {
            Some(p) => vm.call_prepared(p, &Value::Undefined, &args[..])?,
            None => vm.call(cmp, &Value::Undefined, &args[..])?,
        };
        order(vm, r)
    })?;
    let out: Vec<Value> = raw.iter().map(|b| unsafe { (*(b as *const u64 as *const Value)).clone() }).collect();
    *items = out;
    Ok(())
}

fn digits(x: u64) -> u32 {
    let mut d = 1;
    let mut p = 10u64;
    while x >= p {
        d += 1;
        p *= 10;
    }
    d
}

fn decimal_order(a: u64, b: u64) -> Ordering {
    let (da, db) = (digits(a), digits(b));
    match da.cmp(&db) {
        Ordering::Equal => a.cmp(&b),
        Ordering::Less => (a * 10u64.pow(db - da)).cmp(&b).then(Ordering::Less),
        Ordering::Greater => a.cmp(&(b * 10u64.pow(da - db))).then(Ordering::Greater),
    }
}

fn int_text_order(a: i32, b: i32) -> Ordering {
    match (a < 0, b < 0) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => decimal_order(a.unsigned_abs() as u64, b.unsigned_abs() as u64),
    }
}

fn small_int(v: &Value) -> Option<i32> {
    let n = v.as_num()?;
    let i = n as i32;
    if i as f64 == n && (i != 0 || n.to_bits() == 0) {
        Some(i)
    } else {
        None
    }
}

fn sort_default_objects(vm: &mut Vm, items: &mut Vec<Value>) -> JsResult<()> {
    let mut keys = Rooted::new(Vec::<Option<JsStr>>::with_capacity(items.len()));
    for v in items.iter() {
        keys.push(if v.is_object() || v.is_sym() { None } else { Some(vm.to_string(v)?) });
    }
    let mut idx: Vec<u32> = (0..items.len() as u32).collect();
    {
        let items = &*items;
        let key = |vm: &mut Vm, i: u32| -> JsResult<JsStr> {
            match &keys[i as usize] {
                Some(k) => Ok(k.clone()),
                None => vm.to_string(&items[i as usize]),
            }
        };
        sort_by(&mut idx, |x, y| {
            let kx = key(vm, x)?;
            let ky = key(vm, y)?;
            Ok(kx < ky)
        })?;
    }
    let old = std::mem::take(items);
    items.extend(idx.iter().map(|&i| old[i as usize].clone()));
    Ok(())
}

fn sort_default(vm: &mut Vm, items: &mut Vec<Value>) -> JsResult<()> {
    if items.iter().any(|v| v.is_object()) {
        return sort_default_objects(vm, items);
    }
    if items.iter().all(|v| v.is_str()) {
        items.sort_by(|a, b| a.as_str().unwrap().cmp(b.as_str().unwrap()));
        return Ok(());
    }
    if items.iter().all(|v| small_int(v).is_some()) {
        let mut ints: Vec<i32> = items.iter().map(|v| small_int(v).unwrap_or(0)).collect();
        ints.sort_by(|a, b| int_text_order(*a, *b));
        items.clear();
        items.extend(ints.into_iter().map(Value::int));
        return Ok(());
    }
    let mut keyed = Rooted::new(Vec::<(JsStr, u32)>::with_capacity(items.len()));
    for (i, v) in items.iter().enumerate() {
        keyed.push((vm.to_string(v)?, i as u32));
    }
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    let old = std::mem::take(items);
    items.extend(keyed.iter().map(|(_, i)| old[*i as usize].clone()));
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

fn dense_collect(vm: &Vm, o: &Obj, len: f64, skip_holes: bool) -> Option<(Vec<Value>, usize)> {
    if !super::dense_source(vm, o) {
        return None;
    }
    let d = o.borrow();
    if d.props.array_len()? as f64 != len {
        return None;
    }
    let e = d.props.elems();
    let n = e.len().min(len as usize);
    let mut items = Vec::with_capacity(n);
    let mut holes = 0usize;
    let mut undef = 0usize;
    if let Some(xs) = e.i32s() {
        for &x in &xs[..n] {
            if x == HOLE_INT {
                holes += 1;
            } else {
                items.push(Value::int(x));
            }
        }
    } else if let Some(xs) = e.f64s() {
        for &x in &xs[..n] {
            if x.to_bits() == HOLE_BITS {
                holes += 1;
            } else {
                items.push(Value::Num(x));
            }
        }
    } else {
        for i in 0..n {
            match e.get(i) {
                Some(v) if v.is_undefined() => undef += 1,
                Some(v) => items.push(v),
                None => holes += 1,
            }
        }
    }
    if !skip_holes {
        undef += holes + (len as usize - n);
    }
    Some((items, undef))
}

fn collect(vm: &mut Vm, o: &Obj, len: f64, skip_holes: bool) -> JsResult<(Vec<Value>, usize)> {
    if let Some(r) = dense_collect(vm, o, len, skip_holes) {
        return Ok(r);
    }
    let mut items = Rooted::new(Vec::new());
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
    Ok((items.into_inner(), undef))
}

fn dense_store(vm: &Vm, o: &Obj, len: f64, items: Vec<Value>, undef: usize) -> Result<(), Vec<Value>> {
    if !super::dense_source(vm, o) {
        return Err(items);
    }
    let mut d = o.borrow_mut();
    let cur = d.props.elems().len();
    if !d.props.extensible || d.props.array_len().map(|n| n as f64) != Some(len) || cur as f64 > len {
        return Err(items);
    }
    let mut v = items;
    v.extend(std::iter::repeat_n(Value::Undefined, undef));
    if v.len() < cur {
        v.resize(cur, Value::Empty);
    }
    d.props.elems_mut().install(v);
    Ok(())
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
    let (items, undef) = collect(vm, &o, len, true)?;
    let mut items = Rooted::new(items);
    sort_items(vm, &cmp, &mut items)?;
    let n = items.len();
    let items = match dense_store(vm, &o, len, items.into_inner(), undef) {
        Ok(()) => return Ok(Value::Obj(o)),
        Err(items) => Rooted::new(items),
    };
    for i in 0..n {
        let v = items[i].clone();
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
    if len > 4294967295.0 {
        return vm.range_error("Invalid array length");
    }
    let (items, undef) = collect(vm, &o, len, false)?;
    let mut items = Rooted::new(items);
    sort_items(vm, &cmp, &mut items)?;
    let mut items = items.into_inner();
    items.extend(std::iter::repeat_n(Value::Undefined, undef));
    Ok(Value::Obj(vm.new_array(items)))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    gate!("Array_prototype__sort", vm, proto, vm.def_fn(proto, "sort", 1, |vm, this, args, _| sort(vm, this, args)));
    gate!("Array_prototype__toSorted", vm, proto, vm.def_fn(proto, "toSorted", 1, |vm, this, args, _| to_sorted(vm, this, args)));
}
