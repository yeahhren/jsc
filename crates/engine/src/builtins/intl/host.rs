use crate::value::View;
use crate::object::{Class, Obj};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

pub fn slot<T: crate::gc::trace::Slots>(v: &Value) -> Option<Rc<T>> {
    let View::Obj(o) = v.view() else {
        return None;
    };
    match &o.borrow().class {
        Class::Host(h) => h.downcast_ref::<Rc<T>>().cloned(),
        _ => None,
    }
}

pub fn this_slot<T: crate::gc::trace::Slots>(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<T>> {
    match slot::<T>(this) {
        Some(d) => Ok(d),
        None => vm.type_error(&format!("{method} called on incompatible receiver")),
    }
}

pub fn new_instance<T: crate::gc::trace::Slots>(proto: Obj, data: T) -> Obj {
    Obj::new(Some(proto), Class::Host(Box::new(Rc::new(data))))
}

pub fn proto_for(vm: &mut Vm, key: &str, new_target: Option<&Obj>) -> JsResult<Obj> {
    let default = vm.intr.protos.get(key).cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    match new_target {
        Some(nt) => vm.proto_from_constructor(nt, &default),
        None => Ok(default),
    }
}
