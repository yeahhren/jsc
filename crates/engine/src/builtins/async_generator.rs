use crate::asyncgen::enqueue;
use crate::interp::Resume;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::Value;
use crate::vm::Vm;

fn tag(vm: &Vm, o: &Obj, name: &str) {
    let key = PropKey::Sym(vm.sym.to_string_tag.clone());
    o.borrow_mut().props.insert(key, Prop::data(Value::str(name), CONFIGURABLE));
}

pub fn init(vm: &mut Vm) {
    let async_iterator = vm.new_object();
    let identity = vm.native_fn("[Symbol.asyncIterator]", 0, |_, this, _, _| Ok(this.clone()));
    let key = PropKey::Sym(vm.sym.async_iterator.clone());
    async_iterator.borrow_mut().props.insert(key, Prop::data(Value::Obj(identity), crate::property::HIDDEN));
    vm.intr.protos.insert("AsyncIterator.prototype", async_iterator.clone());

    let proto = Obj::new(Some(async_iterator), Class::Ordinary);
    vm.def_fn(&proto, "next", 1, |vm, this, args, _| Ok(enqueue(vm, this, Resume::Next(arg(args, 0)))));
    vm.def_fn(&proto, "return", 1, |vm, this, args, _| Ok(enqueue(vm, this, Resume::Return(arg(args, 0)))));
    vm.def_fn(&proto, "throw", 1, |vm, this, args, _| Ok(enqueue(vm, this, Resume::Throw(arg(args, 0)))));
    tag(vm, &proto, "AsyncGenerator");
    vm.intr.protos.insert("AsyncGenerator.prototype", proto.clone());

    let func_proto = Obj::new(Some(vm.intr.function_proto.clone()), Class::Ordinary);
    tag(vm, &func_proto, "AsyncGeneratorFunction");
    func_proto.set_raw("prototype", Value::Obj(proto.clone()), CONFIGURABLE);
    proto.set_raw("constructor", Value::Obj(func_proto.clone()), CONFIGURABLE);
    vm.intr.protos.insert("AsyncGeneratorFunction.prototype", func_proto);

    super::async_from_sync::init(vm);
}
