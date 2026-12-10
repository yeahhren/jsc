pub mod fast;
mod map;
mod set;
mod table;
mod weak;
pub use weak::host_weak_kind;

pub use table::{Pin, Table};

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
    pin: Option<Pin>,
}

pub fn with_table<R>(o: &Obj, is_map: bool, f: impl FnOnce(&mut Table) -> R) -> Option<R> {
    let mut d = o.borrow_mut();
    match &mut d.class {
        Class::Host(h) if is_map => h.downcast_mut::<MapData>().map(|m| f(&mut m.0)),
        Class::Host(h) => h.downcast_mut::<SetData>().map(|s| f(&mut s.0)),
        _ => None,
    }
}

pub fn with_table_ref<R>(o: &Obj, is_map: bool, f: impl FnOnce(&Table) -> R) -> Option<R> {
    let d = o.borrow();
    match &d.class {
        Class::Host(h) if is_map => h.downcast_ref::<MapData>().map(|m| f(&m.0)),
        Class::Host(h) => h.downcast_ref::<SetData>().map(|s| f(&s.0)),
        _ => None,
    }
}

pub fn pin_table(o: &Obj, is_map: bool) -> Option<Pin> {
    with_table_ref(o, is_map, |t| t.pin())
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
        if with_table_ref(o, is_map, |_| ()).is_some() {
            return Ok(o.clone());
        }
    }
    let what = if is_map { "Map" } else { "Set" };
    vm.type_error(&format!("Method {what}.prototype.{method} called on incompatible receiver"))
}

pub fn create_iterator(vm: &mut Vm, target: Obj, kind: IterKind, is_map: bool) -> Value {
    let key = if is_map { "MapIterator.prototype" } else { "SetIterator.prototype" };
    let proto = vm.intr.protos.get(key).cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let pin = pin_table(&target, is_map);
    let state = CollectionIter { target, pos: 0, kind, is_map, done: false, pin };
    Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(state))))
}

pub fn iter_step(vm: &mut Vm, this: &Value) -> Option<Option<Value>> {
    let r = host_state::<CollectionIter, _>(this, |s| {
        if s.done {
            return None;
        }
        let hit = with_table_ref(&s.target, s.is_map, |t| t.next_live(s.pos).map(|(i, e)| (i, e.key.clone(), e.val.clone()))).flatten();
        match hit {
            None => {
                s.done = true;
                s.pin = None;
                None
            }
            Some((i, k, v)) => {
                s.pos = i + 1;
                Some((k, v, s.kind, s.is_map))
            }
        }
    })?;
    let Some((k, v, kind, is_map)) = r else { return Some(None) };
    Some(Some(match (kind, is_map) {
        (IterKind::Keys, _) => k,
        (IterKind::Values, true) => v,
        (IterKind::Values, false) => k,
        (IterKind::Entries, true) => Value::Obj(vm.new_array(vec![k, v])),
        (IterKind::Entries, false) => Value::Obj(vm.new_array(vec![k.clone(), k])),
    }))
}

pub fn pair_step(this: &Value) -> Option<Option<(Value, Value)>> {
    host_state::<CollectionIter, _>(this, |s| {
        if !matches!(s.kind, IterKind::Entries) {
            return None;
        }
        if s.done {
            return Some(None);
        }
        let hit = with_table_ref(&s.target, s.is_map, |t| t.next_live(s.pos).map(|(i, e)| (i, e.key.clone(), e.val.clone()))).flatten();
        match hit {
            None => {
                s.done = true;
                s.pin = None;
                Some(None)
            }
            Some((i, k, v)) => {
                s.pos = i + 1;
                Some(Some(if s.is_map { (k, v) } else { (k.clone(), k) }))
            }
        }
    })
    .flatten()
}

fn iterator_next(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    match iter_step(vm, this) {
        None => vm.type_error("next method called on incompatible receiver"),
        Some(None) => Ok(vm.create_iter_result(Value::Undefined, true)),
        Some(Some(item)) => Ok(vm.create_iter_result(item, false)),
    }
}

pub fn is_collection_next(vm: &Vm, f: &Obj) -> bool {
    vm.intr.collection_next.iter().any(|n| n.ptr_eq(f))
}

pub fn init(vm: &mut Vm) {
    for (key, tag) in [("MapIterator.prototype", "Map Iterator"), ("SetIterator.prototype", "Set Iterator")] {
        let ip = define_iterator_proto(vm, key, tag, iterator_next);
        if let Some(crate::property::Slot::Data(v)) = ip.get_own(&crate::property::PropKey::name("next")).map(|p| p.into_slot()) {
            if let Some(f) = v.as_object() {
                vm.intr.collection_next.push(*f);
            }
        }
    }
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
