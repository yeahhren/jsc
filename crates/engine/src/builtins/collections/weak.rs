use crate::builtins::link_constructor;
use crate::native::arg;
use crate::object::{Class, Obj, ObjCell};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use rustc_hash::FxHashMap;
use std::rc::{Rc, Weak};

struct WeakEntry {
    key: Weak<ObjCell>,
    value: Value,
}

#[derive(Default)]
struct WeakTable {
    entries: FxHashMap<usize, WeakEntry>,
}

impl WeakTable {
    fn live(&mut self, o: &Obj) -> Option<&mut WeakEntry> {
        let id = o.id();
        let alive = self.entries.get(&id).is_some_and(|e| e.key.upgrade().is_some_and(|k| Rc::ptr_eq(&k, &o.0)));
        if !alive {
            self.entries.remove(&id);
            return None;
        }
        self.entries.get_mut(&id)
    }

    fn set(&mut self, o: &Obj, value: Value) {
        if let Some(e) = self.live(o) {
            e.value = value;
            return;
        }
        if self.entries.len() >= 64 && self.entries.len().is_power_of_two() {
            self.entries.retain(|_, e| e.key.strong_count() > 0);
        }
        self.entries.insert(o.id(), WeakEntry { key: Rc::downgrade(&o.0), value });
    }

    fn get(&mut self, o: &Obj) -> Option<Value> {
        self.live(o).map(|e| e.value.clone())
    }

    fn has(&mut self, o: &Obj) -> bool {
        self.live(o).is_some()
    }

    fn delete(&mut self, o: &Obj) -> bool {
        if self.live(o).is_none() {
            return false;
        }
        self.entries.remove(&o.id()).is_some()
    }
}

struct WeakMapData(WeakTable);
struct WeakSetData(WeakTable);
struct WeakRefData(Weak<ObjCell>);
struct RegistryData;

fn with_weak<R>(
    vm: &mut Vm,
    this: &Value,
    is_map: bool,
    method: &str,
    f: impl FnOnce(&mut WeakTable) -> R,
) -> JsResult<R> {
    if let Value::Obj(o) = this {
        let mut d = o.borrow_mut();
        if let Class::Host(h) = &mut d.class {
            if is_map {
                if let Some(m) = h.downcast_mut::<WeakMapData>() {
                    return Ok(f(&mut m.0));
                }
            } else if let Some(s) = h.downcast_mut::<WeakSetData>() {
                return Ok(f(&mut s.0));
            }
        }
    }
    let what = if is_map { "WeakMap" } else { "WeakSet" };
    vm.type_error(&format!("Method {what}.prototype.{method} called on incompatible receiver"))
}

fn weak_key(vm: &mut Vm, v: &Value, what: &str) -> JsResult<Obj> {
    match v {
        Value::Obj(o) => Ok(o.clone()),
        _ => vm.type_error(&format!("Invalid value used {what}")),
    }
}

fn proto_for(vm: &mut Vm, nt: Option<&Obj>, name: &str, key: &str) -> JsResult<Obj> {
    let Some(nt) = nt else {
        return vm.type_error(&format!("Constructor {name} requires 'new'"));
    };
    let default = vm.intr.protos.get(key).cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    vm.proto_from_constructor(nt, &default)
}

fn fill_from_iterable(vm: &mut Vm, target: &Obj, adder_name: &str, pairs: bool, iterable: &Value) -> JsResult<()> {
    if iterable.is_nullish() {
        return Ok(());
    }
    let adder = vm.get_str(target, adder_name)?;
    if !adder.is_callable() {
        return vm.type_error(&format!("'{adder_name}' is not a function"));
    }
    let rec = vm.get_iterator(iterable)?;
    while let Some(item) = vm.iterator_step(&rec)? {
        let added = (|| -> JsResult<()> {
            if pairs {
                if !item.is_object() {
                    return vm.type_error("Iterator value is not an entry object");
                }
                let k = vm.get_v(&item, &PropKey::Index(0))?;
                let v = vm.get_v(&item, &PropKey::Index(1))?;
                vm.call(&adder, &Value::Obj(target.clone()), &[k, v])?;
            } else {
                vm.call(&adder, &Value::Obj(target.clone()), &[item.clone()])?;
            }
            Ok(())
        })();
        if let Err(e) = added {
            vm.iterator_close_silent(&rec.iter);
            return Err(e);
        }
    }
    Ok(())
}

fn tag(vm: &mut Vm, proto: &Obj, name: &str) {
    let key = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(key, Prop::data(Value::str(name), CONFIGURABLE));
}

fn init_weak_map(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("WeakMap", 0, |vm, _, args, nt| {
        let proto = proto_for(vm, nt, "WeakMap", "WeakMap.prototype")?;
        let map = Obj::new(Some(proto), Class::Host(Box::new(WeakMapData(WeakTable::default()))));
        fill_from_iterable(vm, &map, "set", true, &arg(args, 0))?;
        Ok(Value::Obj(map))
    });
    link_constructor(vm, "WeakMap", "WeakMap.prototype", &ctor, &proto);
    vm.def_fn(&proto, "get", 1, |vm, this, args, _| {
        let Value::Obj(k) = arg(args, 0) else {
            with_weak(vm, this, true, "get", |_| ())?;
            return Ok(Value::Undefined);
        };
        Ok(with_weak(vm, this, true, "get", |t| t.get(&k))?.unwrap_or(Value::Undefined))
    });
    vm.def_fn(&proto, "set", 2, |vm, this, args, _| {
        with_weak(vm, this, true, "set", |_| ())?;
        let k = weak_key(vm, &arg(args, 0), "as weak map key")?;
        let v = arg(args, 1);
        with_weak(vm, this, true, "set", |t| t.set(&k, v))?;
        Ok(this.clone())
    });
    vm.def_fn(&proto, "has", 1, |vm, this, args, _| {
        let Value::Obj(k) = arg(args, 0) else {
            with_weak(vm, this, true, "has", |_| ())?;
            return Ok(Value::Bool(false));
        };
        Ok(Value::Bool(with_weak(vm, this, true, "has", |t| t.has(&k))?))
    });
    vm.def_fn(&proto, "delete", 1, |vm, this, args, _| {
        let Value::Obj(k) = arg(args, 0) else {
            with_weak(vm, this, true, "delete", |_| ())?;
            return Ok(Value::Bool(false));
        };
        Ok(Value::Bool(with_weak(vm, this, true, "delete", |t| t.delete(&k))?))
    });
    tag(vm, &proto, "WeakMap");
}

fn init_weak_set(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("WeakSet", 0, |vm, _, args, nt| {
        let proto = proto_for(vm, nt, "WeakSet", "WeakSet.prototype")?;
        let set = Obj::new(Some(proto), Class::Host(Box::new(WeakSetData(WeakTable::default()))));
        fill_from_iterable(vm, &set, "add", false, &arg(args, 0))?;
        Ok(Value::Obj(set))
    });
    link_constructor(vm, "WeakSet", "WeakSet.prototype", &ctor, &proto);
    vm.def_fn(&proto, "add", 1, |vm, this, args, _| {
        with_weak(vm, this, false, "add", |_| ())?;
        let k = weak_key(vm, &arg(args, 0), "in weak set")?;
        with_weak(vm, this, false, "add", |t| t.set(&k, Value::Undefined))?;
        Ok(this.clone())
    });
    vm.def_fn(&proto, "has", 1, |vm, this, args, _| {
        let Value::Obj(k) = arg(args, 0) else {
            with_weak(vm, this, false, "has", |_| ())?;
            return Ok(Value::Bool(false));
        };
        Ok(Value::Bool(with_weak(vm, this, false, "has", |t| t.has(&k))?))
    });
    vm.def_fn(&proto, "delete", 1, |vm, this, args, _| {
        let Value::Obj(k) = arg(args, 0) else {
            with_weak(vm, this, false, "delete", |_| ())?;
            return Ok(Value::Bool(false));
        };
        Ok(Value::Bool(with_weak(vm, this, false, "delete", |t| t.delete(&k))?))
    });
    tag(vm, &proto, "WeakSet");
}

fn init_weak_ref(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("WeakRef", 1, |vm, _, args, nt| {
        let proto = proto_for(vm, nt, "WeakRef", "WeakRef.prototype")?;
        let target = weak_key(vm, &arg(args, 0), "as WeakRef target")?;
        let data = WeakRefData(Rc::downgrade(&target.0));
        Ok(Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(data)))))
    });
    link_constructor(vm, "WeakRef", "WeakRef.prototype", &ctor, &proto);
    vm.def_fn(&proto, "deref", 0, |vm, this, _, _| {
        if let Value::Obj(o) = this {
            if let Class::Host(h) = &o.borrow().class {
                if let Some(r) = h.downcast_ref::<WeakRefData>() {
                    return Ok(r.0.upgrade().map_or(Value::Undefined, |rc| Value::Obj(Obj(rc))));
                }
            }
        }
        vm.type_error("Method WeakRef.prototype.deref called on incompatible receiver")
    });
    tag(vm, &proto, "WeakRef");
}

fn init_registry(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("FinalizationRegistry", 1, |vm, _, args, nt| {
        let proto = proto_for(vm, nt, "FinalizationRegistry", "FinalizationRegistry.prototype")?;
        let cleanup = arg(args, 0);
        if !cleanup.is_callable() {
            return vm.type_error("FinalizationRegistry: cleanup must be callable");
        }
        Ok(Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(RegistryData)))))
    });
    link_constructor(vm, "FinalizationRegistry", "FinalizationRegistry.prototype", &ctor, &proto);
    vm.def_fn(&proto, "register", 2, |vm, this, args, _| {
        check_registry(vm, this, "register")?;
        let target = weak_key(vm, &arg(args, 0), "as FinalizationRegistry target")?;
        if let Value::Obj(held) = arg(args, 1) {
            if held.ptr_eq(&target) {
                return vm.type_error("FinalizationRegistry.prototype.register: target and holdings must not be same");
            }
        }
        Ok(Value::Undefined)
    });
    vm.def_fn(&proto, "unregister", 1, |vm, this, args, _| {
        check_registry(vm, this, "unregister")?;
        weak_key(vm, &arg(args, 0), "as unregister token")?;
        Ok(Value::Bool(false))
    });
    tag(vm, &proto, "FinalizationRegistry");
}

fn check_registry(vm: &mut Vm, this: &Value, method: &str) -> JsResult<()> {
    if let Value::Obj(o) = this {
        if let Class::Host(h) = &o.borrow().class {
            if h.downcast_ref::<RegistryData>().is_some() {
                return Ok(());
            }
        }
    }
    vm.type_error(&format!("Method FinalizationRegistry.prototype.{method} called on incompatible receiver"))
}

pub fn init(vm: &mut Vm) {
    init_weak_map(vm);
    init_weak_set(vm);
    init_weak_ref(vm);
    init_registry(vm);
}
