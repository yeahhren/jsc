use crate::value::View;
use super::{
    copy_source, create_iterator, is_intrinsic, pin_table, register_intrinsic, this_collection, with_table, with_table_ref, IterKind, SetData,
    SET_ADD, SET_ITER,
};
use crate::builtins::link_constructor;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE, HIDDEN};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn new_set(vm: &mut Vm, proto: Option<Obj>) -> Obj {
    let proto =
        proto.or_else(|| vm.intr.protos.get("Set.prototype").cloned()).unwrap_or_else(|| vm.intr.object_proto.clone());
    Obj::new(Some(proto), Class::Host(Box::new(SetData(Default::default()))))
}

fn construct(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Constructor Set requires 'new'");
    };
    let default = vm.intr.protos.get("Set.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = vm.proto_from_constructor(nt, &default)?;
    let set = new_set(vm, Some(proto));
    let iterable = arg(args, 0);
    if iterable.is_nullish() {
        return Ok(Value::Obj(set));
    }
    let direct = set.proto().is_some_and(|p| vm.intr.protos.get("Set.prototype").is_some_and(|sp| sp.ptr_eq(&p)))
        && crate::watch::intact(crate::watch::P_SET_ADD, || vm.intr.protos.get("Set.prototype").copied(), || PropKey::name("add"), || vm.intr.protos.get("Set.prototype.add").copied());
    let adder = if direct { Value::Undefined } else { vm.get_str(&set, "add")? };
    if !direct && !adder.is_callable() {
        return vm.type_error("'add' returned for property 'add' of object '#<Set>' is not a function");
    }
    let direct = direct || is_intrinsic(SET_ADD, &adder);
    if direct {
        if let Some(t) = copy_source(vm, &iterable, false) {
            with_table(&set, false, |s| *s = t);
            return Ok(Value::Obj(set));
        }
    }
    let rec = vm.get_iterator(&iterable)?;
    while let Some(item) = vm.iterator_step(&rec)? {
        if direct {
            with_table(&set, false, |t| t.set(item, Value::Undefined));
            continue;
        }
        if let Err(e) = vm.call(&adder, &Value::Obj(set.clone()), &[item]) {
            vm.iterator_close_silent(&rec.iter);
            return Err(e);
        }
    }
    Ok(Value::Obj(set))
}

fn for_each(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_collection(vm, this, false, "forEach")?;
    let f = arg(args, 0);
    if !f.is_callable() {
        return vm.type_error("callback is not a function");
    }
    let this_arg = arg(args, 1);
    let _pin = pin_table(&s, false);
    let mut pos = 0;
    loop {
        match with_table_ref(&s, false, |t| t.entry_at(pos)).flatten() {
            None => return Ok(Value::Undefined),
            Some(None) => {}
            Some(Some((k, _))) => {
                vm.call(&f, &this_arg, &[k.clone(), k, this.clone()])?;
            }
        }
        pos += 1;
    }
}

struct SetRecord {
    size: f64,
    has: Value,
    keys: Value,
    obj: Value,
}

fn set_record(vm: &mut Vm, other: &Value) -> JsResult<SetRecord> {
    let View::Obj(o) = other.view() else {
        return vm.type_error("The argument must be an object");
    };
    let raw = vm.get_str(o, "size")?;
    let n = vm.to_number(&raw)?;
    if n.is_nan() {
        return vm.type_error("The 'size' property must be a number");
    }
    let size = vm.to_integer_or_infinity(&Value::Num(n))?;
    if size < 0.0 {
        return vm.range_error("The 'size' property must be non-negative");
    }
    let has = vm.get_str(o, "has")?;
    if !has.is_callable() {
        return vm.type_error("The 'has' property must be a function");
    }
    let keys = vm.get_str(o, "keys")?;
    if !keys.is_callable() {
        return vm.type_error("The 'keys' property must be a function");
    }
    Ok(SetRecord { size, has, keys, obj: other.clone() })
}

struct KeysIter {
    iter: Value,
    next: Value,
}

fn open_keys(vm: &mut Vm, rec: &SetRecord) -> JsResult<KeysIter> {
    let iter = vm.call(&rec.keys, &rec.obj, &[])?;
    if !iter.is_object() {
        return vm.type_error("keys() result is not an object");
    }
    let next = vm.get_v(&iter, &PropKey::name("next"))?;
    Ok(KeysIter { iter, next })
}

fn drain_keys(vm: &mut Vm, keys: &KeysIter, mut f: impl FnMut(&mut Vm, Value) -> JsResult<bool>) -> JsResult<()> {
    loop {
        let r = vm.call(&keys.next, &keys.iter, &[])?;
        let View::Obj(ro) = (&r).view() else {
            return vm.type_error("Iterator result is not an object");
        };
        if vm.get_str(ro, "done")?.to_boolean() {
            return Ok(());
        }
        let v = vm.get_str(ro, "value")?;
        if !f(vm, v)? {
            vm.iterator_close(&keys.iter)?;
            return Ok(());
        }
    }
}

fn each_other_key(vm: &mut Vm, rec: &SetRecord, f: impl FnMut(&mut Vm, Value) -> JsResult<bool>) -> JsResult<()> {
    let keys = open_keys(vm, rec)?;
    drain_keys(vm, &keys, f)
}

fn snapshot(s: &Obj) -> Vec<Value> {
    let mut out = Vec::new();
    let _pin = pin_table(&s, false);
    let mut pos = 0;
    while let Some(entry) = with_table_ref(s, false, |t| t.entry_at(pos)).flatten() {
        if let Some((k, _)) = entry {
            out.push(k);
        }
        pos += 1;
    }
    out
}

fn this_has(s: &Obj, v: &Value) -> bool {
    with_table_ref(s, false, |t| t.has(v)).unwrap_or(false)
}

fn add_to(s: &Obj, v: Value) {
    with_table(s, false, |t| t.set(v, Value::Undefined));
}

fn copy_of(vm: &mut Vm, s: &Obj) -> Obj {
    let result = new_set(vm, None);
    for k in snapshot(s) {
        add_to(&result, k);
    }
    result
}

fn size_of(s: &Obj) -> f64 {
    with_table_ref(s, false, |t| t.len()).unwrap_or(0) as f64
}

fn call_has(vm: &mut Vm, rec: &SetRecord, v: &Value) -> JsResult<bool> {
    Ok(vm.call(&rec.has, &rec.obj, &[v.clone()])?.to_boolean())
}

fn union(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_collection(vm, this, false, "union")?;
    let rec = set_record(vm, &arg(args, 0))?;
    let keys = open_keys(vm, &rec)?;
    let result = copy_of(vm, &s);
    drain_keys(vm, &keys, |_, v| {
        add_to(&result, v);
        Ok(true)
    })?;
    Ok(Value::Obj(result))
}

fn intersection(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_collection(vm, this, false, "intersection")?;
    let rec = set_record(vm, &arg(args, 0))?;
    let result = new_set(vm, None);
    if size_of(&s) <= rec.size {
        let _pin = pin_table(&s, false);
        let mut pos = 0;
        while let Some(entry) = with_table_ref(&s, false, |t| t.entry_at(pos)).flatten() {
            if let Some((k, _)) = entry {
                if call_has(vm, &rec, &k)? {
                    add_to(&result, k);
                }
            }
            pos += 1;
        }
    } else {
        each_other_key(vm, &rec, |_, v| {
            if this_has(&s, &v) {
                add_to(&result, v);
            }
            Ok(true)
        })?;
    }
    Ok(Value::Obj(result))
}

fn difference(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_collection(vm, this, false, "difference")?;
    let rec = set_record(vm, &arg(args, 0))?;
    let result = copy_of(vm, &s);
    if size_of(&s) <= rec.size {
        let _pin = pin_table(&s, false);
        let mut pos = 0;
        while let Some(entry) = with_table_ref(&s, false, |t| t.entry_at(pos)).flatten() {
            if let Some((k, _)) = entry {
                if call_has(vm, &rec, &k)? {
                    with_table(&result, false, |t| t.delete(&k));
                }
            }
            pos += 1;
        }
    } else {
        each_other_key(vm, &rec, |_, v| {
            with_table(&result, false, |t| t.delete(&v));
            Ok(true)
        })?;
    }
    Ok(Value::Obj(result))
}

fn symmetric_difference(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_collection(vm, this, false, "symmetricDifference")?;
    let rec = set_record(vm, &arg(args, 0))?;
    let keys = open_keys(vm, &rec)?;
    let result = copy_of(vm, &s);
    drain_keys(vm, &keys, |_, v| {
        if this_has(&s, &v) {
            with_table(&result, false, |t| t.delete(&v));
        } else {
            add_to(&result, v);
        }
        Ok(true)
    })?;
    Ok(Value::Obj(result))
}

fn is_subset_of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_collection(vm, this, false, "isSubsetOf")?;
    let rec = set_record(vm, &arg(args, 0))?;
    if size_of(&s) > rec.size {
        return Ok(Value::Bool(false));
    }
    let _pin = pin_table(&s, false);
    let mut pos = 0;
    while let Some(entry) = with_table_ref(&s, false, |t| t.entry_at(pos)).flatten() {
        if let Some((k, _)) = entry {
            if !call_has(vm, &rec, &k)? {
                return Ok(Value::Bool(false));
            }
        }
        pos += 1;
    }
    Ok(Value::Bool(true))
}

fn is_superset_of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_collection(vm, this, false, "isSupersetOf")?;
    let rec = set_record(vm, &arg(args, 0))?;
    if size_of(&s) < rec.size {
        return Ok(Value::Bool(false));
    }
    let mut result = true;
    each_other_key(vm, &rec, |_, v| {
        result = this_has(&s, &v);
        Ok(result)
    })?;
    Ok(Value::Bool(result))
}

fn is_disjoint_from(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_collection(vm, this, false, "isDisjointFrom")?;
    let rec = set_record(vm, &arg(args, 0))?;
    if size_of(&s) <= rec.size {
        let _pin = pin_table(&s, false);
        let mut pos = 0;
        while let Some(entry) = with_table_ref(&s, false, |t| t.entry_at(pos)).flatten() {
            if let Some((k, _)) = entry {
                if call_has(vm, &rec, &k)? {
                    return Ok(Value::Bool(false));
                }
            }
            pos += 1;
        }
        return Ok(Value::Bool(true));
    }
    let mut disjoint = true;
    each_other_key(vm, &rec, |_, v| {
        disjoint = !this_has(&s, &v);
        Ok(disjoint)
    })?;
    Ok(Value::Bool(disjoint))
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("Set", 0, |vm, _, args, nt| construct(vm, args, nt));
    link_constructor(vm, "Set", "Set.prototype", &ctor, &proto);
    let species = vm.native_fn("get [Symbol.species]", 0, |_, this, _, _| Ok(this.clone()));
    let key = PropKey::Sym(vm.sym.species.clone());
    ctor.borrow_mut().props.insert(key, Prop::accessor(Some(species), None, CONFIGURABLE));

    gate!("Set_prototype__add", vm, proto, vm.def_fn(&proto, "add", 1, |vm, this, args, _| {
        let s = this_collection(vm, this, false, "add")?;
        add_to(&s, arg(args, 0));
        Ok(this.clone())
    }));
    if let Some(crate::property::Slot::Data(f)) = proto.get_own(&PropKey::name("add")).map(|p| p.into_slot()) {
        if let Some(f) = f.as_object() {
            vm.intr.protos.insert("Set.prototype.add", f.clone());
        }
    }
    gate!("Set_prototype__has", vm, proto, vm.def_fn(&proto, "has", 1, |vm, this, args, _| {
        let s = this_collection(vm, this, false, "has")?;
        Ok(Value::Bool(this_has(&s, &arg(args, 0))))
    }));
    gate!("Set_prototype__delete", vm, proto, vm.def_fn(&proto, "delete", 1, |vm, this, args, _| {
        let s = this_collection(vm, this, false, "delete")?;
        Ok(Value::Bool(with_table(&s, false, |t| t.delete(&arg(args, 0))).unwrap_or(false)))
    }));
    gate!("Set_prototype__clear", vm, proto, vm.def_fn(&proto, "clear", 0, |vm, this, _, _| {
        let s = this_collection(vm, this, false, "clear")?;
        with_table(&s, false, |t| t.clear());
        Ok(Value::Undefined)
    }));
    let size = vm.native_fn("get size", 0, |vm, this, _, _| {
        let s = this_collection(vm, this, false, "size")?;
        Ok(Value::Num(size_of(&s)))
    });
    proto.borrow_mut().props.insert(PropKey::name("size"), Prop::accessor(Some(size), None, CONFIGURABLE));
    gate!("Set_prototype__forEach", vm, proto, vm.def_fn(&proto, "forEach", 1, |vm, this, args, _| for_each(vm, this, args)));
    gate!("Set_prototype__entries", vm, proto, vm.def_fn(&proto, "entries", 0, |vm, this, _, _| {
        let s = this_collection(vm, this, false, "entries")?;
        Ok(create_iterator(vm, s, IterKind::Entries, false))
    }));
    let values = vm.native_fn("values", 0, |vm, this, _, _| {
        let s = this_collection(vm, this, false, "values")?;
        Ok(create_iterator(vm, s, IterKind::Values, false))
    });
    proto.set_raw("values", Value::Obj(values.clone()), HIDDEN);
    proto.set_raw("keys", Value::Obj(values.clone()), HIDDEN);
    let iter_key = PropKey::Sym(vm.sym.iterator.clone());
    proto.borrow_mut().props.insert(iter_key.clone(), Prop::data(Value::Obj(values), HIDDEN));
    register_intrinsic(SET_ITER, &proto, &iter_key);
    register_intrinsic(SET_ADD, &proto, &PropKey::name("add"));
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(tag, Prop::data(Value::str("Set"), CONFIGURABLE));
    gate!("Set_prototype__union", vm, proto, vm.def_fn(&proto, "union", 1, |vm, this, args, _| union(vm, this, args)));
    gate!("Set_prototype__intersection", vm, proto, vm.def_fn(&proto, "intersection", 1, |vm, this, args, _| intersection(vm, this, args)));
    gate!("Set_prototype__difference", vm, proto, vm.def_fn(&proto, "difference", 1, |vm, this, args, _| difference(vm, this, args)));
    gate!("Set_prototype__symmetricDifference", vm, proto, vm.def_fn(&proto, "symmetricDifference", 1, |vm, this, args, _| symmetric_difference(vm, this, args)));
    gate!("Set_prototype__isSubsetOf", vm, proto, vm.def_fn(&proto, "isSubsetOf", 1, |vm, this, args, _| is_subset_of(vm, this, args)));
    gate!("Set_prototype__isSupersetOf", vm, proto, vm.def_fn(&proto, "isSupersetOf", 1, |vm, this, args, _| is_superset_of(vm, this, args)));
    gate!("Set_prototype__isDisjointFrom", vm, proto, vm.def_fn(&proto, "isDisjointFrom", 1, |vm, this, args, _| is_disjoint_from(vm, this, args)));
}
