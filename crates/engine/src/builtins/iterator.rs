use crate::value::View;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn define_iterator_proto(
    vm: &mut Vm,
    key: &'static str,
    tag: &str,
    next: impl Fn(&mut Vm, &Value) -> JsResult<Value> + 'static,
) -> Obj {
    let parent = vm.intr.protos.get("Iterator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = Obj::new(Some(parent), Class::Ordinary);
    vm.def_fn(&proto, "next", 0, move |vm, this, _, _| next(vm, this));
    let tag_key = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(tag_key, Prop::data(Value::str(tag), CONFIGURABLE));
    vm.intr.protos.insert(key, proto.clone());
    proto
}

pub fn host_state<T: 'static, R>(this: &Value, f: impl FnOnce(&mut T) -> R) -> Option<R> {
    let View::Obj(o) = this.view() else {
        return None;
    };
    let mut d = o.borrow_mut();
    match &mut d.class {
        Class::Host(h) => h.downcast_mut::<T>().map(f),
        _ => None,
    }
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let key = PropKey::Sym(vm.sym.iterator.clone());
    let f = vm.native_fn("[Symbol.iterator]", 0, |_, this, _, _| Ok(this.clone()));
    proto.borrow_mut().props.insert(key, Prop::data(Value::Obj(f), crate::property::HIDDEN));
    vm.intr.protos.insert("Iterator.prototype", proto);
}
