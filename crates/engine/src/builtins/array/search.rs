use crate::value::View;
use super::{callback, define_index, dense_elem, get_index, has_index, index_key, length_of, relative_index, species_create_ex, this_object};
use crate::convert::{same_value_zero, strict_equals};
use crate::native::arg;
use crate::call::{NumCall, Prepared};
use crate::object::{Class, FuncKind, Obj};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

const FAST_LIMIT: f64 = (1u32 << 26) as f64;

enum Scan {
    Hit(f64),
    Gap(f64),
}

fn scan_dense(o: &Obj, from: f64, len: f64, target: &Value, zero: bool) -> Scan {
    let d = o.borrow();
    if !matches!(d.class, Class::Array) || d.props.is_sparse() {
        return Scan::Gap(from);
    }
    let el = d.props.elems();
    let end = (len as usize).min(el.len());
    let mut i = from as usize;
    while i < end {
        let Some(e) = el.get(i) else { break };
        let e = &e;
        if if zero { same_value_zero(e, target) } else { strict_equals(e, target) } {
            return Scan::Hit(i as f64);
        }
        i += 1;
    }
    Scan::Gap(i as f64)
}

#[inline(always)]
fn present(vm: &mut Vm, o: &Obj, k: f64) -> JsResult<Option<Value>> {
    if let Some(v) = dense_elem(o, k) {
        return Ok(Some(v));
    }
    let key = index_key(k);
    if vm.has_property(o, &key)? {
        Ok(Some(vm.get(o, &key)?))
    } else {
        Ok(None)
    }
}

fn cb_arity(f: &Value, max: usize) -> usize {
    if let View::Obj(o) = f.view() {
        if let Class::Function(k) = &o.borrow().class {
            if let FuncKind::Closure(c) = &**k {
                if c.code.simple_params && c.code.args_slot.is_none() {
                    return (c.code.param_count as usize).min(max);
                }
            }
        }
    }
    max
}

struct Cb {
    f: Value,
    this_arg: Value,
    n: usize,
    prep: Option<Prepared>,
    numc: Option<NumCall>,
}

impl Cb {
    fn new(vm: &Vm, f: Value, this_arg: Value, max: usize) -> Cb {
        let n = cb_arity(&f, max);
        let prep = match (&f).view() {
            View::Obj(o) => vm.prepare(o),
            _ => None,
        };
        let numc = prep.as_ref().and_then(|p| p.numeric(n));
        Cb { f, this_arg, n, prep, numc }
    }

    #[inline(always)]
    fn run(&self, vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
        if let Some(nc) = &self.numc {
            if let Some(r) = vm.call_numeric(nc, a) {
                return r;
            }
        }
        match &self.prep {
            Some(p) => vm.call_prepared(p, &self.this_arg, a),
            None => vm.call(&self.f, &self.this_arg, a),
        }
    }
}

#[inline(always)]
fn call_cb(vm: &mut Vm, cb: &Cb, v: Value, k: f64, o: &Obj) -> JsResult<Value> {
    match cb.n {
        0 => cb.run(vm, &[]),
        1 => cb.run(vm, &[v]),
        2 => cb.run(vm, &[v, Value::Num(k)]),
        _ => cb.run(vm, &[v, Value::Num(k), Value::Obj(o.clone())]),
    }
}

fn pristine(a: &Obj, fresh: bool) -> bool {
    fresh && {
        let d = a.borrow();
        matches!(d.class, Class::Array) && d.props.extensible && d.props.array_pristine()
    }
}

fn flush(vm: &mut Vm, a: &Obj, out: crate::elems::Elems, len: f64) -> JsResult<()> {
    let leftover = a.borrow_mut().props.array_install_elems(out, len).err();
    if let Some(mut out) = leftover {
        for (i, v) in out.take_values().into_iter().enumerate() {
            if !v.is_empty() {
                define_index(vm, a, i as f64, v)?;
            }
        }
    }
    Ok(())
}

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
        match scan_dense(&o, k, len, &target, false) {
            Scan::Hit(i) => return Ok(Value::Num(i)),
            Scan::Gap(i) => k = i,
        }
        if k >= len {
            break;
        }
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
        match scan_dense(&o, k, len, &target, true) {
            Scan::Hit(_) => return Ok(Value::Bool(true)),
            Scan::Gap(i) => k = i,
        }
        if k >= len {
            break;
        }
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
    let cb = Cb::new(vm, f, arg(args, 1), 3);
    let mut k = if from_end { len - 1.0 } else { 0.0 };
    while if from_end { k >= 0.0 } else { k < len } {
        let v = get_index(vm, &o, k)?;
        if call_cb(vm, &cb, v.clone(), k, &o)?.to_boolean() {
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
    keep: bool,
    mut visit: impl FnMut(&mut Vm, &Obj, f64, Value, Value) -> JsResult<bool>,
) -> JsResult<()> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let f = callback(vm, args)?;
    let cb = Cb::new(vm, f, arg(args, 1), 3);
    let mut k = 0.0;
    while k < len {
        if let Some(v) = present(vm, &o, k)? {
            let (arg_v, kept) = if keep { (v.clone(), v) } else { (v, Value::Undefined) };
            let r = call_cb(vm, &cb, arg_v, k, &o)?;
            if !visit(vm, &o, k, kept, r)? {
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
    let f = callback(vm, args)?;
    let cb = Cb::new(vm, f, arg(args, 1), 3);
    let (a, fresh) = species_create_ex(vm, &o, len)?;
    let fast = len <= FAST_LIMIT && pristine(&a, fresh);
    let mut out = crate::gc::root::Rooted::new(crate::elems::Elems::default());
    let mut k = 0.0;
    while k < len {
        if let Some(v) = present(vm, &o, k)? {
            let r = call_cb(vm, &cb, v, k, &o)?;
            if fast {
                if out.len() != k as usize {
                    out.resize_holes(k as usize);
                }
                out.push(r);
                if out.len() == 1 {
                    out.reserve_total(len as usize);
                }
            } else {
                define_index(vm, &a, k, r)?;
            }
        }
        k += 1.0;
    }
    if fast {
        out.resize_holes(len as usize);
        flush(vm, &a, out.into_inner(), len)?;
    }
    Ok(Value::Obj(a))
}

fn filter(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let f = callback(vm, args)?;
    let cb = Cb::new(vm, f, arg(args, 1), 3);
    let (a, fresh) = species_create_ex(vm, &o, 0.0)?;
    let fast = len <= FAST_LIMIT && pristine(&a, fresh);
    let mut out = crate::gc::root::Rooted::new(crate::elems::Elems::default());
    let mut to = 0.0;
    let mut k = 0.0;
    while k < len {
        if let Some(v) = present(vm, &o, k)? {
            if call_cb(vm, &cb, v.clone(), k, &o)?.to_boolean() {
                if fast {
                    out.push(v);
                    if out.len() == 1 {
                        out.reserve_total((len / 2.0) as usize + 1);
                    }
                } else {
                    define_index(vm, &a, to, v)?;
                }
                to += 1.0;
            }
        }
        k += 1.0;
    }
    if fast {
        let n = out.len() as f64;
        flush(vm, &a, out.into_inner(), n)?;
    }
    Ok(Value::Obj(a))
}

fn some(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let mut found = false;
    for_each_present(vm, this, args, false, |_, _, _, _, r| {
        found = r.to_boolean();
        Ok(!found)
    })?;
    Ok(Value::Bool(found))
}

fn every(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let mut all = true;
    for_each_present(vm, this, args, false, |_, _, _, _, r| {
        all = r.to_boolean();
        Ok(all)
    })?;
    Ok(Value::Bool(all))
}

fn reduce(vm: &mut Vm, this: &Value, args: &[Value], right: bool) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let len = length_of(vm, &o)?;
    let f = callback(vm, args)?;
    let cb = Cb::new(vm, f, Value::Undefined, 4);
    let step = if right { -1.0 } else { 1.0 };
    let mut k = if right { len - 1.0 } else { 0.0 };
    let in_range = |k: f64| if right { k >= 0.0 } else { k < len };
    let mut acc = if args.len() >= 2 {
        args[1].clone()
    } else {
        let mut found = None;
        while found.is_none() && in_range(k) {
            found = present(vm, &o, k)?;
            k += step;
        }
        match found {
            Some(v) => v,
            None => return vm.type_error("Reduce of empty array with no initial value"),
        }
    };
    while in_range(k) {
        if let Some(v) = present(vm, &o, k)? {
            acc = match cb.n {
                0 => cb.run(vm, &[])?,
                1 => cb.run(vm, &[acc])?,
                2 => cb.run(vm, &[acc, v])?,
                3 => cb.run(vm, &[acc, v, Value::Num(k)])?,
                _ => cb.run(vm, &[acc, v, Value::Num(k), Value::Obj(o.clone())])?,
            };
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
        for_each_present(vm, this, args, false, |_, _, _, _, _| Ok(true))?;
        Ok(Value::Undefined)
    });
    vm.def_fn(proto, "map", 1, |vm, this, args, _| map(vm, this, args));
    vm.def_fn(proto, "filter", 1, |vm, this, args, _| filter(vm, this, args));
    vm.def_fn(proto, "some", 1, |vm, this, args, _| some(vm, this, args));
    vm.def_fn(proto, "every", 1, |vm, this, args, _| every(vm, this, args));
    vm.def_fn(proto, "reduce", 1, |vm, this, args, _| reduce(vm, this, args, false));
    vm.def_fn(proto, "reduceRight", 1, |vm, this, args, _| reduce(vm, this, args, true));
}
