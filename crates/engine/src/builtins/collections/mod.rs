mod map;
mod set;
mod table;
mod weak;
pub use weak::host_weak_kind;

pub use table::Table;

use crate::value::View;
use crate::builtins::iterator::{define_iterator_proto, host_state};
use crate::object::{Class, Obj};
use crate::value::{JsResult, Value};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;

pub struct MapData(pub Table);
pub struct SetData(pub Table);

#[derive(Clone, Copy)]
pub enum IterKind {
    Keys,
    Values,
    Entries,
}

struct CollectionIter {
    target: Obj,
    pos: usize,
    kind: IterKind,
    is_map: bool,
    done: bool,
}

pub fn with_table<R>(o: &Obj, is_map: bool, f: impl FnOnce(&mut Table) -> R) -> Option<R> {
    let mut d = o.borrow_mut();
    match &mut d.class {
        Class::Host(h) if is_map => h.downcast_mut::<MapData>().map(|m| f(&mut m.0)),
        Class::Host(h) => h.downcast_mut::<SetData>().map(|s| f(&mut s.0)),
        _ => None,
    }
}

pub fn snapshot_entries(o: &Obj) -> Option<(bool, Vec<(Value, Value)>)> {
    for is_map in [true, false] {
        let found = with_table(o, is_map, |t| {
            let mut out = Vec::with_capacity(t.len());
            let mut pos = 0;
            while let Some(entry) = t.entry_at(pos) {
                out.extend(entry);
                pos += 1;
            }
            out
        });
        if let Some(entries) = found {
            return Some((is_map, entries));
        }
    }
    None
}

pub fn this_collection(vm: &mut Vm, this: &Value, is_map: bool, method: &str) -> JsResult<Obj> {
    if let View::Obj(o) = this.view() {
        if with_table(o, is_map, |_| ()).is_some() {
            return Ok(o.clone());
        }
    }
    let what = if is_map { "Map" } else { "Set" };
    vm.type_error(&format!("Method {what}.prototype.{method} called on incompatible receiver"))
}

pub fn create_iterator(vm: &mut Vm, target: Obj, kind: IterKind, is_map: bool) -> Value {
    let key = if is_map { "MapIterator.prototype" } else { "SetIterator.prototype" };
    let proto = vm.intr.protos.get(key).cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let state = CollectionIter { target, pos: 0, kind, is_map, done: false };
    Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(state))))
}

fn iterator_next(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let Some((target, mut pos, kind, is_map, done)) =
        host_state::<CollectionIter, _>(this, |s| (s.target.clone(), s.pos, s.kind, s.is_map, s.done))
    else {
        return vm.type_error("next method called on incompatible receiver");
    };
    if done {
        return Ok(vm.create_iter_result(Value::Undefined, true));
    }
    loop {
        let entry = with_table(&target, is_map, |t| t.entry_at(pos)).flatten();
        match entry {
            None => {
                host_state::<CollectionIter, _>(this, |s| s.done = true);
                return Ok(vm.create_iter_result(Value::Undefined, true));
            }
            Some(None) => pos += 1,
            Some(Some((k, v))) => {
                host_state::<CollectionIter, _>(this, |s| s.pos = pos + 1);
                let item = match (kind, is_map) {
                    (IterKind::Keys, _) => k,
                    (IterKind::Values, true) => v,
                    (IterKind::Values, false) => k,
                    (IterKind::Entries, true) => Value::Obj(vm.new_array(vec![k, v])),
                    (IterKind::Entries, false) => Value::Obj(vm.new_array(vec![k.clone(), k])),
                };
                return Ok(vm.create_iter_result(item, false));
            }
        }
    }
}

pub fn init(vm: &mut Vm) {
    define_iterator_proto(vm, "MapIterator.prototype", "Map Iterator", iterator_next);
    define_iterator_proto(vm, "SetIterator.prototype", "Set Iterator", iterator_next);
    map::init(vm);
    set::init(vm);
    weak::init(vm);
}

impl Trace for MapData {
    fn trace(&self, t: &mut dyn Tracer) {
        self.0.trace(t);
    }
}

impl Trace for SetData {
    fn trace(&self, t: &mut dyn Tracer) {
        self.0.trace(t);
    }
}

impl Trace for CollectionIter {
    fn trace(&self, t: &mut dyn Tracer) {
        self.target.trace(t);
    }
}

crate::host_traced!(MapData);

pub fn host_iter_kind(h: &dyn crate::gc::trace::HostData) -> u8 {
    match h.downcast_ref::<CollectionIter>() {
        Some(i) if i.is_map => 1,
        Some(_) => 2,
        None => 0,
    }
}
crate::host_traced!(SetData);
crate::host_traced!(CollectionIter);
