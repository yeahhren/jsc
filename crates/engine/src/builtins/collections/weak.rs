use crate::value::View;
use crate::builtins::link_constructor;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::objref::ObjWeak;
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::symbol::Symbol;
use crate::value::{JsResult, Value};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;
use rustc_hash::FxHashMap;

struct WeakEntry {
    key: ObjWeak,
    value: Value,
}

#[derive(Default)]
struct WeakTable {
    entries: FxHashMap<usize, WeakEntry>,
    symbols: FxHashMap<Symbol, Value>,
}

impl WeakTable {
    fn live(&mut self, o: &Obj) -> Option<&mut WeakEntry> {
        let id = !o.id();
        let alive = self.entries.get(&id).is_some_and(|e| e.key.upgrade().is_some_and(|k| crate::objref::ObjRef::ptr_eq(&k, &o.0)));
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
            self.entries.retain(|_, e| e.key.is_alive());
        }
        self.entries.insert(!o.id(), WeakEntry { key: o.0.downgrade(), value });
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
        self.entries.remove(&!o.id()).is_some()
    }

    fn set_value(&mut self, key: &Value, value: Value) {
        match key.view() {
            View::Obj(o) => self.set(o, value),
            View::Sym(s) => {
                self.symbols.insert(s.clone(), value);
            }
            _ => {}
        }
    }

    fn get_value(&mut self, key: &Value) -> Option<Value> {
        match key.view() {
            View::Obj(o) => self.get(o),
            View::Sym(s) => self.symbols.get(s).cloned(),
            _ => None,
        }
    }

    fn has_value(&mut self, key: &Value) -> bool {
        match key.view() {
            View::Obj(o) => self.has(o),
            View::Sym(s) => self.symbols.contains_key(s),
            _ => false,
        }
    }

    fn delete_value(&mut self, key: &Value) -> bool {
        match key.view() {
            View::Obj(o) => self.delete(o),
            View::Sym(s) => self.symbols.remove(s).is_some(),
            _ => false,
        }
    }
}

fn holdable(v: &Value) -> bool {
    match v.view() {
        View::Obj(_) => true,
        View::Sym(s) => !s.registered,
        _ => false,
    }
}

struct WeakMapData(WeakTable);
struct WeakSetData(WeakTable);
enum WeakRefData {
    Obj(ObjWeak),
    Sym(Symbol),
}
struct RegistryData {
    tokens: std::cell::RefCell<Vec<Value>>,
}

fn with_weak<R>(
    vm: &mut Vm,
    this: &Value,
    is_map: bool,
    method: &str,
    f: impl FnOnce(&mut WeakTable) -> R,
) -> JsResult<R> {
    if let View::Obj(o) = this.view() {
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

fn weak_key(vm: &mut Vm, v: &Value, what: &str) -> JsResult<Value> {
    if holdable(v) {
        Ok(v.clone())
    } else {
        vm.type_error(&format!("Invalid value used {what}"))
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
    gate!("WeakCollection_prototype__get", vm, proto, vm.def_fn(&proto, "get", 1, |vm, this, args, _| {
        let k = arg(args, 0);
        Ok(with_weak(vm, this, true, "get", |t| t.get_value(&k))?.unwrap_or(Value::Undefined))
    }));
    gate!("WeakCollection_prototype__set", vm, proto, vm.def_fn(&proto, "set", 2, |vm, this, args, _| {
        with_weak(vm, this, true, "set", |_| ())?;
        let k = weak_key(vm, &arg(args, 0), "as weak map key")?;
        let v = arg(args, 1);
        with_weak(vm, this, true, "set", |t| t.set_value(&k, v))?;
        Ok(this.clone())
    }));
    gate!("WeakCollection_prototype__getOrInsert", vm, proto, vm.def_fn(&proto, "getOrInsert", 2, |vm, this, args, _| {
        with_weak(vm, this, true, "getOrInsert", |_| ())?;
        let k = weak_key(vm, &arg(args, 0), "as weak map key")?;
        if let Some(v) = with_weak(vm, this, true, "getOrInsert", |t| t.get_value(&k))? {
            return Ok(v);
        }
        let v = arg(args, 1);
        with_weak(vm, this, true, "getOrInsert", |t| t.set_value(&k, v.clone()))?;
        Ok(v)
    }));
    gate!("WeakCollection_prototype__getOrInsertComputed", vm, proto, vm.def_fn(&proto, "getOrInsertComputed", 2, |vm, this, args, _| {
        with_weak(vm, this, true, "getOrInsertComputed", |_| ())?;
        let k = weak_key(vm, &arg(args, 0), "as weak map key")?;
        let callback = arg(args, 1);
        if !callback.is_callable() {
            return vm.type_error("getOrInsertComputed: callback is not a function");
        }
        if let Some(v) = with_weak(vm, this, true, "getOrInsertComputed", |t| t.get_value(&k))? {
            return Ok(v);
        }
        let v = vm.call(&callback, &Value::Undefined, &[k.clone()])?;
        with_weak(vm, this, true, "getOrInsertComputed", |t| t.set_value(&k, v.clone()))?;
        Ok(v)
    }));
    vm.def_fn(&proto, "has", 1, |vm, this, args, _| {
        let k = arg(args, 0);
        Ok(Value::Bool(with_weak(vm, this, true, "has", |t| t.has_value(&k))?))
    });
    vm.def_fn(&proto, "delete", 1, |vm, this, args, _| {
        let k = arg(args, 0);
        Ok(Value::Bool(with_weak(vm, this, true, "delete", |t| t.delete_value(&k))?))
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
    gate!("WeakCollection_prototype__add", vm, proto, vm.def_fn(&proto, "add", 1, |vm, this, args, _| {
        with_weak(vm, this, false, "add", |_| ())?;
        let k = weak_key(vm, &arg(args, 0), "in weak set")?;
        with_weak(vm, this, false, "add", |t| t.set_value(&k, Value::Undefined))?;
        Ok(this.clone())
    }));
    gate!("WeakCollection_prototype__has", vm, proto, vm.def_fn(&proto, "has", 1, |vm, this, args, _| {
        let k = arg(args, 0);
        Ok(Value::Bool(with_weak(vm, this, false, "has", |t| t.has_value(&k))?))
    }));
    gate!("WeakCollection_prototype__delete", vm, proto, vm.def_fn(&proto, "delete", 1, |vm, this, args, _| {
        let k = arg(args, 0);
        Ok(Value::Bool(with_weak(vm, this, false, "delete", |t| t.delete_value(&k))?))
    }));
    tag(vm, &proto, "WeakSet");
}

fn init_weak_ref(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("WeakRef", 1, |vm, _, args, nt| {
        let proto = proto_for(vm, nt, "WeakRef", "WeakRef.prototype")?;
        let target = weak_key(vm, &arg(args, 0), "as WeakRef target")?;
        let data = match (&target).view() {
            View::Obj(o) => WeakRefData::Obj(o.0.downgrade()),
            View::Sym(s) => WeakRefData::Sym(s.clone()),
            _ => unreachable!("weak_key admits objects and symbols"),
        };
        Ok(Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(data)))))
    });
    link_constructor(vm, "WeakRef", "WeakRef.prototype", &ctor, &proto);
    gate!("WeakCollection_prototype__deref", vm, proto, vm.def_fn(&proto, "deref", 0, |vm, this, _, _| {
        if let View::Obj(o) = this.view() {
            if let Class::Host(h) = &o.borrow().class {
                if let Some(r) = h.downcast_ref::<WeakRefData>() {
                    return Ok(match r {
                        WeakRefData::Obj(w) => w.upgrade().map_or(Value::Undefined, |rc| Value::Obj(Obj(rc))),
                        WeakRefData::Sym(s) => Value::Sym(s.clone()),
                    });
                }
            }
        }
        vm.type_error("Method WeakRef.prototype.deref called on incompatible receiver")
    }));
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
        Ok(Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(RegistryData { tokens: std::cell::RefCell::new(Vec::new()) })))))
    });
    link_constructor(vm, "FinalizationRegistry", "FinalizationRegistry.prototype", &ctor, &proto);
    gate!("WeakCollection_prototype__register", vm, proto, vm.def_fn(&proto, "register", 2, |vm, this, args, _| {
        check_registry(vm, this, "register")?;
        let target = weak_key(vm, &arg(args, 0), "as FinalizationRegistry target")?;
        if crate::convert::same_value(&arg(args, 1), &target) {
            return vm.type_error("FinalizationRegistry.prototype.register: target and holdings must not be same");
        }
        let token = arg(args, 2);
        if !token.is_undefined() && !holdable(&token) {
            return vm.type_error("Invalid value used as unregister token");
        }
        with_registry(this, |r| r.tokens.borrow_mut().push(token));
        if let Some(o) = this.as_object() {
            o.0.barrier();
        }
        Ok(Value::Undefined)
    }));
    gate!("WeakCollection_prototype__unregister", vm, proto, vm.def_fn(&proto, "unregister", 1, |vm, this, args, _| {
        check_registry(vm, this, "unregister")?;
        let token = arg(args, 0);
        if !holdable(&token) {
            return vm.type_error("Invalid value used as unregister token");
        }
        let removed = with_registry(this, |r| {
            let mut tokens = r.tokens.borrow_mut();
            let before = tokens.len();
            tokens.retain(|t| !crate::convert::same_value(t, &token));
            before != tokens.len()
        });
        Ok(Value::Bool(removed))
    }));
    tag(vm, &proto, "FinalizationRegistry");
}

fn with_registry<R>(this: &Value, f: impl FnOnce(&RegistryData) -> R) -> R {
    let View::Obj(o) = this.view() else {
        unreachable!("registry receiver checked")
    };
    let d = o.borrow();
    let Class::Host(h) = &d.class else {
        unreachable!("registry receiver checked")
    };
    f(h.downcast_ref::<RegistryData>().expect("registry receiver checked"))
}

fn check_registry(vm: &mut Vm, this: &Value, method: &str) -> JsResult<()> {
    if let View::Obj(o) = this.view() {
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

impl Trace for WeakTable {
    fn trace(&self, t: &mut dyn Tracer) {
        for e in self.entries.values() {
            if let Some(k) = e.key.upgrade() {
                t.ephemeron(&Obj(k), &e.value);
            }
        }
        for (k, v) in self.symbols.iter() {
            k.trace(t);
            v.trace(t);
        }
    }
}

impl Trace for WeakMapData {
    fn trace(&self, t: &mut dyn Tracer) {
        self.0.trace(t);
    }
}

impl Trace for WeakSetData {
    fn trace(&self, t: &mut dyn Tracer) {
        self.0.trace(t);
    }
}

impl Trace for WeakRefData {
    fn trace(&self, t: &mut dyn Tracer) {
        if let WeakRefData::Sym(s) = self {
            s.trace(t);
        }
    }
}

impl Trace for RegistryData {
    fn trace(&self, t: &mut dyn Tracer) {
        self.tokens.trace(t);
    }
}

crate::host_traced!(WeakMapData);

pub fn host_weak_kind(h: &dyn crate::gc::trace::HostData) -> u8 {
    if h.is::<WeakMapData>() {
        1
    } else if h.is::<WeakSetData>() {
        2
    } else if h.is::<WeakRefData>() {
        3
    } else {
        0
    }
}
crate::host_traced!(WeakSetData);
crate::host_traced!(RegistryData);
crate::host_traced!(WeakRefData);
