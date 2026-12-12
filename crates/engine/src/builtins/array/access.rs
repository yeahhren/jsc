use crate::value::View;
use super::{
    array_with_length, define_index, delete_index, get_index, has_index, is_array, length_of, put_index,
    relative_index, set_length, species_create, this_object, MAX_SAFE,
};
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::PropKey;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn push(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    if let View::Obj(o) = this.view() {
        let mut d = o.borrow_mut();
        if matches!(d.class, Class::Array) && d.props.extensible && !d.props.is_sparse() {
            let mut ok = true;
            for v in args {
                if !d.props.array_push(v.clone()) {
                    ok = false;
                    break;
                }
            }
            if ok {
                return Ok(Value::Num(d.props.array_len().unwrap_or(0) as f64));
            }
        }
    }
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    if len + args.len() as f64 > MAX_SAFE {
        return vm.type_error("Pushing elements past 2^53-1 length");
    }
    let mut n = len;
    for v in args {
        put_index(vm, &o, n, v.clone())?;
        n += 1.0;
    }
    set_length(vm, &o, n)?;
    Ok(Value::Num(n))
}

fn pop(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    if len == 0.0 {
        set_length(vm, &o, 0.0)?;
        return Ok(Value::Undefined);
    }
    let v = get_index(vm, &o, len - 1.0)?;
    delete_index(vm, &o, len - 1.0)?;
    set_length(vm, &o, len - 1.0)?;
    Ok(v)
}

fn shift(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    if len == 0.0 {
        set_length(vm, &o, 0.0)?;
        return Ok(Value::Undefined);
    }
    let first = get_index(vm, &o, 0.0)?;
    let mut k = 1.0;
    while k < len {
        if has_index(vm, &o, k)? {
            let v = get_index(vm, &o, k)?;
            put_index(vm, &o, k - 1.0, v)?;
        } else {
            delete_index(vm, &o, k - 1.0)?;
        }
        k += 1.0;
    }
    delete_index(vm, &o, len - 1.0)?;
    set_length(vm, &o, len - 1.0)?;
    Ok(first)
}

fn unshift(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let count = args.len() as f64;
    if count > 0.0 {
        if len + count > MAX_SAFE {
            return vm.type_error("Invalid array length");
        }
        if len < 4294967295.0 && super::dense::dense_array(&o) {
            let done = o.borrow_mut().props.dense_splice(len as usize, 0, 0, args.to_vec()).is_ok();
            if done {
                return Ok(Value::Num(len + count));
            }
        }
        let mut k = len;
        while k > 0.0 {
            if has_index(vm, &o, k - 1.0)? {
                let v = get_index(vm, &o, k - 1.0)?;
                put_index(vm, &o, k + count - 1.0, v)?;
            } else {
                delete_index(vm, &o, k + count - 1.0)?;
            }
            k -= 1.0;
        }
        for (j, v) in args.iter().enumerate() {
            put_index(vm, &o, j as f64, v.clone())?;
        }
    }
    set_length(vm, &o, len + count)?;
    Ok(Value::Num(len + count))
}

fn slice(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let start = relative_index(vm, &arg(args, 0), len, 0.0)?;
    let end = relative_index(vm, &arg(args, 1), len, len)?;
    let count = (end - start).max(0.0);
    let (a, fresh) = super::species_create_ex(vm, &o, count)?;
    if fresh && super::dense_source(vm, &o) {
        let part = {
            let d = o.borrow();
            let src = d.props.elems();
            let mut out = crate::elems::Elems::default();
            let s = (start as usize).min(src.len());
            let e = (end as usize).min(src.len());
            out.append_range(src, s, e);
            out
        };
        if a.borrow_mut().props.array_install_elems(part, count).is_ok() {
            return Ok(Value::Obj(a));
        }
    }
    let (mut k, mut n) = (start, 0.0);
    while k < end {
        if has_index(vm, &o, k)? {
            let v = get_index(vm, &o, k)?;
            define_index(vm, &a, n, v)?;
        }
        k += 1.0;
        n += 1.0;
    }
    set_length(vm, &a, n)?;
    Ok(Value::Obj(a))
}

fn splice(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let start = relative_index(vm, &arg(args, 0), len, 0.0)?;
    let items: Vec<Value> = args.iter().skip(2).cloned().collect();
    let delete_count = match args.len() {
        0 => 0.0,
        1 => len - start,
        _ => vm.to_integer_or_infinity(&args[1])?.clamp(0.0, len - start),
    };
    if len + items.len() as f64 - delete_count > MAX_SAFE {
        return vm.type_error("Invalid array length");
    }
    let (removed, fresh) = super::species_create_ex(vm, &o, delete_count)?;
    let items = if fresh && len < 4294967295.0 {
        match splice_dense(&o, &removed, len as usize, start as usize, delete_count as usize, items) {
            Ok(()) => return Ok(Value::Obj(removed)),
            Err(items) => items,
        }
    } else {
        items
    };
    let mut k = 0.0;
    while k < delete_count {
        if has_index(vm, &o, start + k)? {
            let v = get_index(vm, &o, start + k)?;
            define_index(vm, &removed, k, v)?;
        }
        k += 1.0;
    }
    set_length(vm, &removed, delete_count)?;
    let item_count = items.len() as f64;
    if item_count < delete_count {
        let mut k = start;
        while k < len - delete_count {
            move_element(vm, &o, k + delete_count, k + item_count)?;
            k += 1.0;
        }
        let mut k = len;
        while k > len - delete_count + item_count {
            delete_index(vm, &o, k - 1.0)?;
            k -= 1.0;
        }
    } else if item_count > delete_count {
        let mut k = len - delete_count;
        while k > start {
            move_element(vm, &o, k + delete_count - 1.0, k + item_count - 1.0)?;
            k -= 1.0;
        }
    }
    for (i, v) in items.into_iter().enumerate() {
        put_index(vm, &o, start + i as f64, v)?;
    }
    set_length(vm, &o, len - delete_count + item_count)?;
    Ok(Value::Obj(removed))
}

fn splice_dense(o: &Obj, removed: &Obj, len: usize, start: usize, del: usize, items: Vec<Value>) -> Result<(), Vec<Value>> {
    if removed.ptr_eq(o) || !super::dense::dense_array(o) {
        return Err(items);
    }
    {
        let d = o.borrow();
        let p = &d.props;
        let n = p.elems().len();
        if p.array_len() != Some(len as u32) || n > len || !p.extensible || !removed.borrow().props.array_pristine() {
            return Err(items);
        }
        if del > 0 {
            let mut part = crate::elems::Elems::default();
            part.append_range(p.elems(), start.min(n), (start + del).min(n));
            let pad = (start + del).min(len).saturating_sub(n.max(start));
            if pad > 0 {
                part.resize_holes(part.len() + pad);
            }
            drop(d);
            if removed.borrow_mut().props.array_install_elems(part, del as f64).is_err() {
                return Err(items);
            }
        }
    }
    o.borrow_mut().props.dense_splice(len, start, del, items)
}

fn move_element(vm: &mut Vm, o: &Obj, from: f64, to: f64) -> JsResult<()> {
    if has_index(vm, o, from)? {
        let v = get_index(vm, o, from)?;
        put_index(vm, o, to, v)
    } else {
        delete_index(vm, o, to)
    }
}

fn is_concat_spreadable(vm: &mut Vm, v: &Value) -> JsResult<bool> {
    let View::Obj(o) = v.view() else {
        return Ok(false);
    };
    let key = PropKey::Sym(vm.sym.is_concat_spreadable.clone());
    let s = vm.get(o, &key)?;
    if !s.is_undefined() {
        return Ok(s.to_boolean());
    }
    is_array(vm, v)
}

fn concat(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let a = species_create(vm, &o, 0.0)?;
    let mut n = 0.0;
    let items = std::iter::once(Value::Obj(o)).chain(args.iter().cloned());
    for item in items {
        if is_concat_spreadable(vm, &item)? {
            let View::Obj(e) = (&item).view() else { continue };
            let len = length_of(vm, e)?;
            if n + len > MAX_SAFE {
                return vm.type_error("Invalid array length");
            }
            if super::dense_source(vm, e) && len < 1e9 && !e.ptr_eq(&a) {
                let done = {
                    let src = e.borrow();
                    a.borrow_mut().props.array_extend(src.props.elems(), 0, len as usize)
                };
                if done {
                    n += len;
                    continue;
                }
            }
            let mut k = 0.0;
            while k < len {
                if has_index(vm, e, k)? {
                    let v = get_index(vm, e, k)?;
                    define_index(vm, &a, n, v)?;
                }
                n += 1.0;
                k += 1.0;
            }
        } else {
            if n >= MAX_SAFE {
                return vm.type_error("Invalid array length");
            }
            define_index(vm, &a, n, item)?;
            n += 1.0;
        }
    }
    set_length(vm, &a, n)?;
    Ok(Value::Obj(a))
}

fn join(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let sep = match arg(args, 0).view() {
        View::Undefined => JsStr::from(","),
        v => vm.to_string(&v.to_value())?,
    };
    if vm.cycle_guard.contains(&o.id()) {
        return Ok(Value::str(""));
    }
    vm.cycle_guard.push(o.id());
    let result = join_elements(vm, &o, len, &sep);
    vm.cycle_guard.pop();
    result.map(Value::Str)
}

fn join_elements(vm: &mut Vm, o: &Obj, len: f64, sep: &JsStr) -> JsResult<JsStr> {
    let mut out = crate::string::StrBuf::new();
    let mut k = 0.0;
    while k < len {
        if k > 0.0 {
            out.push_str(sep);
        }
        let v = get_index(vm, o, k)?;
        match v.view() {
            View::Str(s) => out.push_str(s),
            _ if v.is_nullish() => {}
            _ => out.push_str(&vm.to_string(&v)?),
        }
        if out.len() > crate::builtins::string::MAX_STRING_LENGTH {
            return vm.range_error("Invalid string length");
        }
        k += 1.0;
    }
    Ok(out.finish())
}

fn to_locale_string(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    if vm.cycle_guard.contains(&o.id()) {
        return Ok(Value::str(""));
    }
    vm.cycle_guard.push(o.id());
    let result = locale_elements(vm, &o, len, args);
    vm.cycle_guard.pop();
    result.map(Value::Str)
}

fn locale_elements(vm: &mut Vm, o: &Obj, len: f64, args: &[Value]) -> JsResult<JsStr> {
    let locale_args = [arg(args, 0), arg(args, 1)];
    let mut out = crate::string::StrBuf::new();
    let mut k = 0.0;
    while k < len {
        if k > 0.0 {
            out.push(b',' as u16);
        }
        let v = get_index(vm, o, k)?;
        if !v.is_nullish() {
            let f = vm.get_v(&v, &PropKey::name("toLocaleString"))?;
            let r = vm.call(&f, &v, &locale_args)?;
            out.push_str(&vm.to_string(&r)?);
        }
        k += 1.0;
    }
    Ok(out.finish())
}

fn reverse(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let middle = (len / 2.0).floor();
    let mut lower = 0.0;
    while lower != middle {
        let upper = len - lower - 1.0;
        let lower_exists = has_index(vm, &o, lower)?;
        let lower_v = if lower_exists { get_index(vm, &o, lower)? } else { Value::Undefined };
        let upper_exists = has_index(vm, &o, upper)?;
        let upper_v = if upper_exists { get_index(vm, &o, upper)? } else { Value::Undefined };
        match (lower_exists, upper_exists) {
            (true, true) => {
                put_index(vm, &o, lower, upper_v)?;
                put_index(vm, &o, upper, lower_v)?;
            }
            (false, true) => {
                put_index(vm, &o, lower, upper_v)?;
                delete_index(vm, &o, upper)?;
            }
            (true, false) => {
                delete_index(vm, &o, lower)?;
                put_index(vm, &o, upper, lower_v)?;
            }
            (false, false) => {}
        }
        lower += 1.0;
    }
    Ok(Value::Obj(o))
}

fn at(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let rel = vm.to_integer_or_infinity(&arg(args, 0))?;
    let k = if rel >= 0.0 { rel } else { len + rel };
    if k < 0.0 || k >= len {
        return Ok(Value::Undefined);
    }
    get_index(vm, &o, k)
}

fn fill(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let start = relative_index(vm, &arg(args, 1), len, 0.0)?;
    let end = relative_index(vm, &arg(args, 2), len, len)?;
    if start < end && fill_dense(vm, &o, start as usize, end as usize, &arg(args, 0)) {
        return Ok(Value::Obj(o));
    }
    let mut k = start;
    while k < end {
        put_index(vm, &o, k, arg(args, 0))?;
        k += 1.0;
    }
    Ok(Value::Obj(o))
}

fn copy_within(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let to = relative_index(vm, &arg(args, 0), len, 0.0)?;
    let from = relative_index(vm, &arg(args, 1), len, 0.0)?;
    let fin = relative_index(vm, &arg(args, 2), len, len)?;
    let count = (fin - from).min(len - to);
    let (mut from, mut to, mut count, dir) = if from < to && to < from + count {
        (from + count - 1.0, to + count - 1.0, count, -1.0)
    } else {
        (from, to, count, 1.0)
    };
    while count > 0.0 {
        move_element(vm, &o, from, to)?;
        from += dir;
        to += dir;
        count -= 1.0;
    }
    Ok(Value::Obj(o))
}

fn flatten(
    vm: &mut Vm,
    target: &Obj,
    source: &Obj,
    len: f64,
    start: f64,
    depth: f64,
    mapper: Option<(&Value, &Value)>,
) -> JsResult<f64> {
    let mut target_index = start;
    let mut k = 0.0;
    while k < len {
        if has_index(vm, source, k)? {
            let mut element = get_index(vm, source, k)?;
            if let Some((f, this_arg)) = mapper {
                element = vm.call(f, this_arg, &[element, Value::Num(k), Value::Obj(source.clone())])?;
            }
            if depth > 0.0 && is_array(vm, &element)? {
                let View::Obj(inner) = (&element).view() else { continue };
                let inner_len = length_of(vm, inner)?;
                target_index = flatten(vm, target, inner, inner_len, target_index, depth - 1.0, None)?;
            } else {
                if target_index >= MAX_SAFE {
                    return vm.type_error("Invalid array length");
                }
                define_index(vm, target, target_index, element)?;
                target_index += 1.0;
            }
        }
        k += 1.0;
    }
    Ok(target_index)
}

fn flat(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let depth = match arg(args, 0).view() {
        View::Undefined => 1.0,
        v => vm.to_integer_or_infinity(&v.to_value())?.max(0.0),
    };
    let a = species_create(vm, &o, 0.0)?;
    flatten(vm, &a, &o, len, 0.0, depth, None)?;
    Ok(Value::Obj(a))
}

fn flat_map(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let f = super::callback(vm, args)?;
    let a = species_create(vm, &o, 0.0)?;
    let this_arg = arg(args, 1);
    flatten(vm, &a, &o, len, 0.0, 1.0, Some((&f, &this_arg)))?;
    Ok(Value::Obj(a))
}

fn to_reversed(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let a = array_with_length(vm, len)?;
    let mut k = 0.0;
    while k < len {
        let v = get_index(vm, &o, len - k - 1.0)?;
        define_index(vm, &a, k, v)?;
        k += 1.0;
    }
    Ok(Value::Obj(a))
}

fn to_spliced(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let start = relative_index(vm, &arg(args, 0), len, 0.0)?;
    let items: Vec<Value> = args.iter().skip(2).cloned().collect();
    let skip = match args.len() {
        0 => 0.0,
        1 => len - start,
        _ => vm.to_integer_or_infinity(&args[1])?.clamp(0.0, len - start),
    };
    let new_len = len + items.len() as f64 - skip;
    if new_len > MAX_SAFE {
        return vm.type_error("Invalid array length");
    }
    let a = array_with_length(vm, new_len)?;
    let mut i = 0.0;
    while i < start {
        let v = get_index(vm, &o, i)?;
        define_index(vm, &a, i, v)?;
        i += 1.0;
    }
    let mut n = start;
    for v in items {
        define_index(vm, &a, n, v)?;
        n += 1.0;
    }
    let mut r = start + skip;
    while n < new_len {
        let v = get_index(vm, &o, r)?;
        define_index(vm, &a, n, v)?;
        n += 1.0;
        r += 1.0;
    }
    Ok(Value::Obj(a))
}

fn with(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let rel = vm.to_integer_or_infinity(&arg(args, 0))?;
    let actual = if rel >= 0.0 { rel } else { len + rel };
    if actual >= len || actual < 0.0 {
        return vm.range_error("Invalid index");
    }
    let a = array_with_length(vm, len)?;
    let mut k = 0.0;
    while k < len {
        let v = if k == actual { arg(args, 1) } else { get_index(vm, &o, k)? };
        define_index(vm, &a, k, v)?;
        k += 1.0;
    }
    Ok(Value::Obj(a))
}

fn to_string(vm: &mut Vm, this: &Value, fallback: &Value) -> JsResult<Value> {
    let o = vm.to_object(this)?;
    let join_fn = vm.get_str(&o, "join")?;
    if join_fn.is_callable() {
        return vm.call(&join_fn, &Value::Obj(o), &[]);
    }
    vm.call(fallback, &Value::Obj(o), &[])
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    gate!("Array_prototype__push", vm, proto, vm.def_fn(proto, "push", 1, |vm, this, args, _| push(vm, this, args)));
    gate!("Array_prototype__pop", vm, proto, vm.def_fn(proto, "pop", 0, |vm, this, _, _| pop(vm, this)));
    gate!("Array_prototype__shift", vm, proto, vm.def_fn(proto, "shift", 0, |vm, this, _, _| shift(vm, this)));
    gate!("Array_prototype__unshift", vm, proto, vm.def_fn(proto, "unshift", 1, |vm, this, args, _| unshift(vm, this, args)));
    gate!("Array_prototype__slice", vm, proto, vm.def_fn(proto, "slice", 2, |vm, this, args, _| slice(vm, this, args)));
    gate!("Array_prototype__splice", vm, proto, vm.def_fn(proto, "splice", 2, |vm, this, args, _| splice(vm, this, args)));
    gate!("Array_prototype__concat", vm, proto, vm.def_fn(proto, "concat", 1, |vm, this, args, _| concat(vm, this, args)));
    gate!("Array_prototype__join", vm, proto, vm.def_fn(proto, "join", 1, |vm, this, args, _| join(vm, this, args)));
    gate!("Array_prototype__reverse", vm, proto, vm.def_fn(proto, "reverse", 0, |vm, this, _, _| reverse(vm, this)));
    gate!("Array_prototype__at", vm, proto, vm.def_fn(proto, "at", 1, |vm, this, args, _| at(vm, this, args)));
    gate!("Array_prototype__fill", vm, proto, vm.def_fn(proto, "fill", 1, |vm, this, args, _| fill(vm, this, args)));
    gate!("Array_prototype__copyWithin", vm, proto, vm.def_fn(proto, "copyWithin", 2, |vm, this, args, _| copy_within(vm, this, args)));
    gate!("Array_prototype__flat", vm, proto, vm.def_fn(proto, "flat", 0, |vm, this, args, _| flat(vm, this, args)));
    gate!("Array_prototype__flatMap", vm, proto, vm.def_fn(proto, "flatMap", 1, |vm, this, args, _| flat_map(vm, this, args)));
    gate!("Array_prototype__toReversed", vm, proto, vm.def_fn(proto, "toReversed", 0, |vm, this, _, _| to_reversed(vm, this)));
    gate!("Array_prototype__toSpliced", vm, proto, vm.def_fn(proto, "toSpliced", 2, |vm, this, args, _| to_spliced(vm, this, args)));
    gate!("Array_prototype__with", vm, proto, vm.def_fn(proto, "with", 2, |vm, this, args, _| with(vm, this, args)));
    let object_proto = vm.intr.object_proto.clone();
    let fallback = match object_proto.get_own(&PropKey::name("toString")).map(|p| p.into_slot()) {
        Some(crate::property::Slot::Data(v)) => v,
        _ => Value::Undefined,
    };
    let f = vm.native_fn_rooted("toString", 0, std::rc::Rc::new(fallback.clone()), move |vm, this, _, _| to_string(vm, this, &fallback));
    proto.set_raw("toString", Value::Obj(f), crate::property::HIDDEN);
    gate!("Array_prototype__toLocaleString", vm, proto, vm.def_fn(proto, "toLocaleString", 0, |vm, this, args, _| to_locale_string(vm, this, args)));
}

fn fill_dense(vm: &Vm, o: &Obj, start: usize, end: usize, v: &Value) -> bool {
    let ok = {
        let b = o.borrow();
        matches!(b.class, Class::Array)
            && b.props.extensible
            && b.proto.as_ref().is_some_and(|p| p.ptr_eq(&vm.intr.array_proto))
    };
    if !ok || !vm.intr.array_proto.borrow().props.no_indexed() || !vm.intr.object_proto.borrow().props.no_indexed() {
        return false;
    }
    o.borrow_mut().props.dense_fill(start, end, v)
}
