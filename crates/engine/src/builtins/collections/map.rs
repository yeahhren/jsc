use super::{
    copy_source, create_iterator, dense_pair, is_intrinsic, pin_table, register_intrinsic, this_collection, with_table, with_table_ref, IterKind,
    MapData, MAP_ITER, MAP_SET,
};
use crate::builtins::link_constructor;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE, HIDDEN};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn construct(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Constructor Map requires 'new'");
    };
    let default = vm.intr.protos.get("Map.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = vm.proto_from_constructor(nt, &default)?;
    let map = Obj::new(Some(proto), Class::Host(Box::new(MapData(Default::default()))));
    let iterable = arg(args, 0);
    if iterable.is_nullish() {
        return Ok(Value::Obj(map));
    }
    let direct = map.proto().is_some_and(|p| vm.intr.protos.get("Map.prototype").is_some_and(|mp| mp.ptr_eq(&p)))
        && crate::watch::intact(crate::watch::P_MAP_SET, || vm.intr.protos.get("Map.prototype").copied(), || PropKey::name("set"), || vm.intr.protos.get("Map.prototype.set").copied());
    let adder = if direct { Value::Undefined } else { vm.get_str(&map, "set")? };
    if !direct && !adder.is_callable() {
        return vm.type_error("'set' returned for property 'set' of object '#<Map>' is not a function");
    }
    let direct = direct || is_intrinsic(MAP_SET, &adder);
    if direct {
        if let Some(t) = copy_source(vm, &iterable, true) {
            with_table(&map, true, |m| *m = t);
            return Ok(Value::Obj(map));
        }
    }
    let rec = vm.get_iterator(&iterable)?;
    while let Some(item) = vm.iterator_step(&rec)? {
        if direct {
            if let Some((k, v)) = dense_pair(&item) {
                with_table(&map, true, |t| t.set(k, v));
                continue;
            }
        }
        let added = (|| -> JsResult<()> {
            if !item.is_object() {
                return vm.type_error("Iterator value is not an entry object");
            }
            let k = vm.get_v(&item, &PropKey::Index(0))?;
            let v = vm.get_v(&item, &PropKey::Index(1))?;
            if direct {
                with_table(&map, true, |t| t.set(k, v));
            } else {
                vm.call(&adder, &Value::Obj(map.clone()), &[k, v])?;
            }
            Ok(())
        })();
        if let Err(e) = added {
            vm.iterator_close_silent(&rec.iter);
            return Err(e);
        }
    }
    Ok(Value::Obj(map))
}

fn for_each(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let m = this_collection(vm, this, true, "forEach")?;
    let f = arg(args, 0);
    if !f.is_callable() {
        return vm.type_error("callback is not a function");
    }
    let this_arg = arg(args, 1);
    let _pin = pin_table(&m, true);
    let mut pos = 0;
    loop {
        match with_table_ref(&m, true, |t| t.entry_at(pos)).flatten() {
            None => return Ok(Value::Undefined),
            Some(None) => {}
            Some(Some((k, v))) => {
                vm.call(&f, &this_arg, &[v, k, this.clone()])?;
            }
        }
        pos += 1;
    }
}

fn group_by(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let items = arg(args, 0);
    let callback = arg(args, 1);
    if items.is_nullish() {
        return vm.type_error("Map.groupBy called on null or undefined");
    }
    if !callback.is_callable() {
        return vm.type_error("callback is not a function");
    }
    let proto = vm.intr.protos.get("Map.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let map = Obj::new(Some(proto), Class::Host(Box::new(MapData(Default::default()))));
    let rec = vm.get_iterator(&items)?;
    let mut k = 0.0;
    while let Some(v) = vm.iterator_step(&rec)? {
        let key = match vm.call(&callback, &Value::Undefined, &[v.clone(), Value::Num(k)]) {
            Ok(key) => key,
            Err(e) => {
                vm.iterator_close_silent(&rec.iter);
                return Err(e);
            }
        };
        let existing = with_table(&map, true, |t| t.get(&key).cloned()).flatten();
        match existing {
            Some(g) if g.is_object() => vm.array_append(&g.as_object().unwrap().clone(), v),
            _ => {
                let group = vm.new_array(vec![v]);
                with_table(&map, true, |t| t.set(key, Value::Obj(group)));
            }
        }
        k += 1.0;
    }
    Ok(Value::Obj(map))
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("Map", 0, |vm, _, args, nt| construct(vm, args, nt));
    link_constructor(vm, "Map", "Map.prototype", &ctor, &proto);
    let species = vm.native_fn("get [Symbol.species]", 0, |_, this, _, _| Ok(this.clone()));
    let key = PropKey::Sym(vm.sym.species.clone());
    ctor.borrow_mut().props.insert(key, Prop::accessor(Some(species), None, CONFIGURABLE));
    gate!("Map__groupBy", vm, ctor, vm.def_fn(&ctor, "groupBy", 2, |vm, _, args, _| group_by(vm, args)));

    gate!("Map_prototype__get", vm, proto, vm.def_fn(&proto, "get", 1, |vm, this, args, _| {
        let m = this_collection(vm, this, true, "get")?;
        Ok(with_table_ref(&m, true, |t| t.get(&arg(args, 0)).cloned()).flatten().unwrap_or(Value::Undefined))
    }));
    gate!("Map_prototype__set", vm, proto, vm.def_fn(&proto, "set", 2, |vm, this, args, _| {
        let m = this_collection(vm, this, true, "set")?;
        with_table(&m, true, |t| t.set(arg(args, 0), arg(args, 1)));
        Ok(this.clone())
    }));
    if let Some(crate::property::Slot::Data(f)) = proto.get_own(&PropKey::name("set")).map(|p| p.into_slot()) {
        if let Some(f) = f.as_object() {
            vm.intr.protos.insert("Map.prototype.set", f.clone());
        }
    }
    gate!("Map_prototype__getOrInsert", vm, proto, vm.def_fn(&proto, "getOrInsert", 2, |vm, this, args, _| {
        let m = this_collection(vm, this, true, "getOrInsert")?;
        if let Some(v) = with_table(&m, true, |t| t.get(&arg(args, 0)).cloned()).flatten() {
            return Ok(v);
        }
        let v = arg(args, 1);
        with_table(&m, true, |t| t.set(arg(args, 0), v.clone()));
        Ok(v)
    }));
    gate!("Map_prototype__getOrInsertComputed", vm, proto, vm.def_fn(&proto, "getOrInsertComputed", 2, |vm, this, args, _| {
        let m = this_collection(vm, this, true, "getOrInsertComputed")?;
        let callback = arg(args, 1);
        if !callback.is_callable() {
            return vm.type_error("getOrInsertComputed: callback is not a function");
        }
        if let Some(v) = with_table(&m, true, |t| t.get(&arg(args, 0)).cloned()).flatten() {
            return Ok(v);
        }
        let key = super::table::normalize_key(&arg(args, 0));
        let v = vm.call(&callback, &Value::Undefined, &[key.clone()])?;
        with_table(&m, true, |t| t.set(key, v.clone()));
        Ok(v)
    }));
    gate!("Map_prototype__has", vm, proto, vm.def_fn(&proto, "has", 1, |vm, this, args, _| {
        let m = this_collection(vm, this, true, "has")?;
        Ok(Value::Bool(with_table_ref(&m, true, |t| t.has(&arg(args, 0))).unwrap_or(false)))
    }));
    gate!("Map_prototype__delete", vm, proto, vm.def_fn(&proto, "delete", 1, |vm, this, args, _| {
        let m = this_collection(vm, this, true, "delete")?;
        Ok(Value::Bool(with_table(&m, true, |t| t.delete(&arg(args, 0))).unwrap_or(false)))
    }));
    gate!("Map_prototype__clear", vm, proto, vm.def_fn(&proto, "clear", 0, |vm, this, _, _| {
        let m = this_collection(vm, this, true, "clear")?;
        with_table(&m, true, |t| t.clear());
        Ok(Value::Undefined)
    }));
    let size = vm.native_fn("get size", 0, |vm, this, _, _| {
        let m = this_collection(vm, this, true, "size")?;
        Ok(Value::Num(with_table_ref(&m, true, |t| t.len()).unwrap_or(0) as f64))
    });
    proto.borrow_mut().props.insert(PropKey::name("size"), Prop::accessor(Some(size), None, CONFIGURABLE));
    gate!("Map_prototype__forEach", vm, proto, vm.def_fn(&proto, "forEach", 1, |vm, this, args, _| for_each(vm, this, args)));
    gate!("Map_prototype__keys", vm, proto, vm.def_fn(&proto, "keys", 0, |vm, this, _, _| {
        let m = this_collection(vm, this, true, "keys")?;
        Ok(create_iterator(vm, m, IterKind::Keys, true))
    }));
    gate!("Map_prototype__values", vm, proto, vm.def_fn(&proto, "values", 0, |vm, this, _, _| {
        let m = this_collection(vm, this, true, "values")?;
        Ok(create_iterator(vm, m, IterKind::Values, true))
    }));
    let entries = vm.native_fn("entries", 0, |vm, this, _, _| {
        let m = this_collection(vm, this, true, "entries")?;
        Ok(create_iterator(vm, m, IterKind::Entries, true))
    });
    proto.set_raw("entries", Value::Obj(entries.clone()), HIDDEN);
    let iter_key = PropKey::Sym(vm.sym.iterator.clone());
    proto.borrow_mut().props.insert(iter_key.clone(), Prop::data(Value::Obj(entries), HIDDEN));
    register_intrinsic(MAP_ITER, &proto, &iter_key);
    register_intrinsic(MAP_SET, &proto, &PropKey::name("set"));
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(tag, Prop::data(Value::str("Map"), CONFIGURABLE));
}
