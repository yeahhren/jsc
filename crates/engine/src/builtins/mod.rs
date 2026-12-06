mod console;
mod error;
mod function;
mod global;
mod inspect;
mod object;

use crate::object::{Class, FuncKind, Obj};
use crate::property::HIDDEN;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub use inspect::inspect;

pub type NativeCall = dyn Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value>;

pub fn install_global(vm: &mut Vm, name: &str, value: Value) {
    vm.global.set_raw(name, value, HIDDEN);
}

pub fn link_constructor(vm: &mut Vm, name: &'static str, proto_key: &'static str, ctor: &Obj, proto: &Obj) {
    ctor.set_raw("prototype", Value::Obj(proto.clone()), 0);
    proto.set_raw("constructor", Value::Obj(ctor.clone()), HIDDEN);
    vm.intr.ctors.insert(name, ctor.clone());
    vm.intr.protos.insert(proto_key, proto.clone());
    install_global(vm, name, Value::Obj(ctor.clone()));
}

pub fn function_name(f: &Obj) -> String {
    match f.get_own(&crate::property::PropKey::name("name")).map(|p| p.slot) {
        Some(crate::property::Slot::Data(Value::Str(s))) => s.to_rust(),
        _ => String::new(),
    }
}

pub fn is_class_constructor(f: &Obj) -> bool {
    match &f.borrow().class {
        Class::Function(k) => match &**k {
            FuncKind::Closure(c) => c.code.is_class_constructor,
            _ => false,
        },
        _ => false,
    }
}

pub fn init(vm: &mut Vm) {
    global::init(vm);
    function::init(vm);
    object::init(vm);
    error::init(vm);
    console::init(vm);
}
