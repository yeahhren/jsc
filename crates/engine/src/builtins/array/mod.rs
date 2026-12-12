mod access;
pub mod dense;
mod iter;
mod runsort;
mod search;
mod sort;

pub use iter::{close_indexed, create_array_iterator, index_step, indexed_forof, next_fast as array_iter_next_fast, pair_fast, pair_pristine, recycle_iter, step_fast, step_values, Kind as ArrayIterKind};

use crate::value::View;
use super::link_constructor;
use crate::native::arg;
use crate::object::Obj;
use crate::property::{PropKey, ALL, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub const MAX_SAFE: f64 = 9007199254740991.0;

pub fn index_key(i: f64) -> PropKey {
    if i >= 0.0 && i < 4294967295.0 {
        PropKey::Index(i as u32)
    } else {
        PropKey::from_jsstr(crate::convert::number_to_jsstr(i))
    }
}

fn dense_array_len(o: &Obj) -> Option<f64> {
    let d = o.borrow();
    if matches!(d.class, crate::object::Class::Array) {
        d.props.array_len().map(|n| n as f64)
    } else {
        None
    }
}

#[inline(always)]
fn dense_elem(o: &Obj, i: f64) -> Option<Value> {
    if !(i >= 0.0 && i < 4294967295.0) {
        return None;
    }
    let d = o.borrow();
    if !matches!(d.class, crate::object::Class::Array) || d.props.is_sparse() {
        return None;
    }
    d.props.elems().get(i as usize)
}

pub fn length_of(vm: &mut Vm, o: &Obj) -> JsResult<f64> {
    if let Some(n) = dense_array_len(o) {
        return Ok(n);
    }
    let v = vm.get_str(o, "length")?;
    vm.to_length(&v)
}

pub fn set_length(vm: &mut Vm, o: &Obj, len: f64) -> JsResult<()> {
    vm.put(o, "length", Value::Num(len))
}

pub fn relative_index(vm: &mut Vm, v: &Value, len: f64, default: f64) -> JsResult<f64> {
    if v.is_undefined() {
        return Ok(default);
    }
    let n = vm.to_integer_or_infinity(v)?;
    Ok(if n < 0.0 { (len + n).max(0.0) } else { n.min(len) })
}

pub fn callback(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let f = arg(args, 0);
    if !f.is_callable() {
        return vm.type_error("callback is not a function");
    }
    Ok(f)
}

pub fn this_object(vm: &mut Vm, this: &Value) -> JsResult<Obj> {
    vm.to_object(this)
}

pub fn has_index(vm: &mut Vm, o: &Obj, i: f64) -> JsResult<bool> {
    if dense_elem(o, i).is_some() {
        return Ok(true);
    }
    vm.has_property(o, &index_key(i))
}

pub fn get_index(vm: &mut Vm, o: &Obj, i: f64) -> JsResult<Value> {
    if let Some(v) = dense_elem(o, i) {
        return Ok(v);
    }
    vm.get(o, &index_key(i))
}

pub fn put_index(vm: &mut Vm, o: &Obj, i: f64, v: Value) -> JsResult<()> {
    vm.put(o, index_key(i), v)
}

pub fn define_index(vm: &mut Vm, o: &Obj, i: f64, v: Value) -> JsResult<()> {
    {
        let mut d = o.borrow_mut();
        if matches!(d.class, crate::object::Class::Array) && d.props.extensible && d.props.array_len().is_some_and(|n| n as f64 == i) && d.props.array_push(v.clone()) {
            return Ok(());
        }
    }
    if !vm.create_data_property(o, &index_key(i), v)? {
        return vm.type_error("Cannot add property to array");
    }
    Ok(())
}

pub fn delete_index(vm: &mut Vm, o: &Obj, i: f64) -> JsResult<()> {
    if !vm.delete(o, &index_key(i))? {
        return vm.type_error("Cannot delete array element");
    }
    Ok(())
}

pub fn array_with_length(vm: &mut Vm, len: f64) -> JsResult<Obj> {
    if len > 4294967295.0 {
        return vm.range_error("Invalid array length");
    }
    let a = vm.new_array(Vec::new());
    a.set_raw("length", Value::Num(len), crate::property::WRITABLE);
    Ok(a)
}

pub fn species_create(vm: &mut Vm, original: &Obj, len: f64) -> JsResult<Obj> {
    species_create_ex(vm, original, len).map(|r| r.0)
}

pub fn species_create_ex(vm: &mut Vm, original: &Obj, len: f64) -> JsResult<(Obj, bool)> {
    if !is_array(vm, &Value::Obj(original.clone()))? {
        return Ok((array_with_length(vm, len)?, true));
    }
    let mut c = vm.get_str(original, "constructor")?;
    if matches!((&c).view(), View::Obj(co) if vm.is_foreign_array_ctor(co)) {
        c = Value::Undefined;
    }
    if let View::Obj(co) = (&c).view() {
        let species = PropKey::Sym(vm.sym.species.clone());
        c = vm.get(co, &species)?;
        if c.is_null() {
            c = Value::Undefined;
        }
    }
    if c.is_undefined() || matches!((&c).view(), View::Obj(co) if vm.intr.ctors.get("Array").is_some_and(|a| a.ptr_eq(co))) {
        return Ok((array_with_length(vm, len)?, true));
    }
    if !matches!((&c).view(), View::Obj(o) if o.is_constructor()) {
        return vm.type_error("object.constructor[Symbol.species] is not a constructor");
    }
    match (vm.construct(&c, &[Value::Num(len)], None)?).view() {
        View::Obj(o) => Ok((*o, false)),
        _ => vm.type_error("species constructor did not return an object"),
    }
}

pub fn is_array(vm: &mut Vm, v: &Value) -> JsResult<bool> {
    match v.view() {
        View::Obj(o) if o.is_array() => Ok(true),
        View::Obj(o) if o.is_proxy() => crate::proxy::is_array(vm, o),
        _ => Ok(false),
    }
}

fn construct_array(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let a = match args {
        [v] if v.is_num() => {
            let n = &v.as_num().unwrap();
            if *n < 0.0 || n.fract() != 0.0 || *n > 4294967295.0 {
                return vm.range_error("Invalid array length");
            }
            array_with_length(vm, *n)?
        }
        _ => vm.new_array(args.to_vec()),
    };
    if let Some(nt) = nt {
        let default = vm.intr.array_proto.clone();
        let proto = vm.proto_from_constructor(nt, &default)?;
        a.borrow_mut().proto = Some(proto);
    }
    Ok(Value::Obj(a))
}

fn array_from(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let items = arg(args, 0);
    let map_fn = arg(args, 1);
    let this_arg = arg(args, 2);
    if !map_fn.is_undefined() && !map_fn.is_callable() {
        return vm.type_error("Array.from: when provided, the second argument must be a function");
    }
    let is_ctor = matches!(this.view(), View::Obj(o) if o.is_constructor());
    let iter_key = PropKey::Sym(vm.sym.iterator.clone());
    let using_iterator = if items.is_nullish() { None } else { vm.get_method(&items, &iter_key)? };
    let map_value = |vm: &mut Vm, v: Value, i: f64| -> JsResult<Value> {
        if map_fn.is_undefined() {
            Ok(v)
        } else {
            vm.call(&map_fn, &this_arg, &[v, Value::Num(i)])
        }
    };
    if let Some(method) = using_iterator {
        let target = if is_ctor { vm.construct(this, &[], None)? } else { Value::Obj(vm.new_array(Vec::new())) };
        let View::Obj(target) = target.view() else {
            return vm.type_error("constructor did not return an object");
        };
        let rec = vm.iterator_from_method(&items, &method)?;
        let mut k = 0.0;
        while let Some(v) = vm.iterator_step(&rec)? {
            let mapped = match map_value(vm, v, k) {
                Ok(m) => m,
                Err(e) => {
                    vm.iterator_close_silent(&rec.iter);
                    return Err(e);
                }
            };
            if let Err(e) = define_index(vm, &target, k, mapped) {
                vm.iterator_close_silent(&rec.iter);
                return Err(e);
            }
            k += 1.0;
        }
        set_length(vm, &target, k)?;
        return Ok(Value::Obj(*target));
    }
    let src = vm.to_object(&items)?;
    let len = length_of(vm, &src)?;
    let target =
        if is_ctor { vm.construct(this, &[Value::Num(len)], None)? } else { Value::Obj(array_with_length(vm, len)?) };
    let View::Obj(target) = target.view() else {
        return vm.type_error("constructor did not return an object");
    };
    let mut k = 0.0;
    while k < len {
        let v = get_index(vm, &src, k)?;
        let mapped = map_value(vm, v, k)?;
        define_index(vm, &target, k, mapped)?;
        k += 1.0;
    }
    set_length(vm, &target, len)?;
    Ok(Value::Obj(*target))
}

fn array_of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let len = args.len() as f64;
    let target = if matches!(this.view(), View::Obj(o) if o.is_constructor()) {
        vm.construct(this, &[Value::Num(len)], None)?
    } else {
        Value::Obj(array_with_length(vm, len)?)
    };
    let View::Obj(target) = target.view() else {
        return vm.type_error("constructor did not return an object");
    };
    for (i, v) in args.iter().enumerate() {
        define_index(vm, &target, i as f64, v.clone())?;
    }
    set_length(vm, &target, len)?;
    Ok(Value::Obj(*target))
}

pub fn init(vm: &mut Vm) {
    let proto = vm.intr.array_proto.clone();
    let ctor = vm.native_ctor("Array", 1, |vm, _, args, nt| construct_array(vm, args, nt));
    link_constructor(vm, "Array", "Array.prototype", &ctor, &proto);
    gate!("Array__isArray", vm, ctor, vm.def_fn(&ctor, "isArray", 1, |vm, _, args, _| Ok(Value::Bool(is_array(vm, &arg(args, 0))?))));
    gate!("Array__from", vm, ctor, vm.def_fn(&ctor, "from", 1, |vm, this, args, _| array_from(vm, this, args)));
    gate!("Array__of", vm, ctor, vm.def_fn(&ctor, "of", 0, |vm, this, args, _| array_of(vm, this, args)));
    let species = vm.native_fn("get [Symbol.species]", 0, |_, this, _, _| Ok(this.clone()));
    vm.intr.protos.insert("Array.species", species.clone());
    let key = PropKey::Sym(vm.sym.species.clone());
    ctor.borrow_mut().props.insert(key, crate::property::Prop::accessor(Some(species), None, CONFIGURABLE));
    access::init(vm, &proto);
    search::init(vm, &proto);
    sort::init(vm, &proto);
    iter::init(vm, &proto);
    let unscopables = vm.new_object();
    for name in [
        "at",
        "copyWithin",
        "entries",
        "fill",
        "find",
        "findIndex",
        "findLast",
        "findLastIndex",
        "flat",
        "flatMap",
        "includes",
        "keys",
        "toReversed",
        "toSorted",
        "toSpliced",
        "values",
    ] {
        unscopables.set_raw(name, Value::Bool(true), ALL);
    }
    unscopables.borrow_mut().proto = None;
    let key = PropKey::Sym(vm.sym.unscopables.clone());
    proto.borrow_mut().props.insert(key, crate::property::Prop::data(Value::Obj(unscopables), CONFIGURABLE));
}

pub fn dense_source(vm: &Vm, o: &Obj) -> bool {
    let ok = {
        let b = o.borrow();
        matches!(b.class, crate::object::Class::Array) && !b.props.is_sparse() && b.proto.as_ref().is_some_and(|p| p.ptr_eq(&vm.intr.array_proto))
    };
    ok && vm.intr.array_proto.borrow().props.no_indexed() && vm.intr.object_proto.borrow().props.no_indexed()
}
