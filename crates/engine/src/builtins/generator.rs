use crate::generator::generator_resume;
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

fn function_prototype(vm: &mut Vm, key: &'static str, name: &str) -> Obj {
    let proto = Obj::new(Some(vm.intr.function_proto.clone()), Class::Ordinary);
    tag(vm, &proto, name);
    vm.intr.protos.insert(key, proto.clone());
    proto
}

pub fn init(vm: &mut Vm) {
    let iterator = vm.intr.protos.get("Iterator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let gen_proto = Obj::new(Some(iterator), Class::Ordinary);
    vm.def_fn(&gen_proto, "next", 1, |vm, this, args, _| generator_resume(vm, this, Resume::Next(arg(args, 0))));
    vm.def_fn(&gen_proto, "return", 1, |vm, this, args, _| generator_resume(vm, this, Resume::Return(arg(args, 0))));
    vm.def_fn(&gen_proto, "throw", 1, |vm, this, args, _| generator_resume(vm, this, Resume::Throw(arg(args, 0))));
    tag(vm, &gen_proto, "Generator");
    if let Some(p) = gen_proto.get_own(&PropKey::name("next")) {
        if let crate::property::Slot::Data(v) = p.into_slot() {
            if let crate::value::View::Obj(f) = v.view() {
                vm.intr.protos.insert("Generator.next", f.clone());
                crate::generator::set_next(vm, *f);
            }
        }
    }
    vm.intr.protos.insert("Generator.prototype", gen_proto.clone());

    let gen_fn = function_prototype(vm, "GeneratorFunction.prototype", "GeneratorFunction");
    gen_fn.set_raw("prototype", Value::Obj(gen_proto.clone()), CONFIGURABLE);
    gen_proto.set_raw("constructor", Value::Obj(gen_fn), CONFIGURABLE);

    function_prototype(vm, "AsyncFunction.prototype", "AsyncFunction");
}
