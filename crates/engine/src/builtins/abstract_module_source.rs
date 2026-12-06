use crate::property::{Prop, PropKey, CONFIGURABLE, HIDDEN};
use crate::value::Value;
use crate::vm::Vm;

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("AbstractModuleSource", 0, |vm, _, _, _| {
        vm.type_error("Abstract class AbstractModuleSource not directly constructable")
    });
    ctor.set_raw("prototype", Value::Obj(proto.clone()), 0);
    proto.set_raw("constructor", Value::Obj(ctor.clone()), HIDDEN);
    vm.intr.ctors.insert("AbstractModuleSource", ctor);
    vm.intr.protos.insert("AbstractModuleSource.prototype", proto.clone());
    let getter = vm.native_fn("get [Symbol.toStringTag]", 0, |_, _, _, _| Ok(Value::Undefined));
    let key = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(key, Prop::accessor(Some(getter), None, CONFIGURABLE));
}
