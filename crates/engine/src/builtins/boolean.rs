use crate::value::View;
use super::link_constructor;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn this_boolean(vm: &mut Vm, this: &Value) -> JsResult<bool> {
    match this.view() {
        View::Bool(b) => return Ok(*b),
        View::Obj(o) => {
            if let Class::Boolean(b) = &o.borrow().class {
                return Ok(*b);
            }
        }
        _ => {}
    }
    vm.type_error("Boolean.prototype method called on incompatible receiver")
}

pub fn init(vm: &mut Vm) {
    let proto = vm.intr.boolean_proto.clone();
    let ctor = vm.native_ctor("Boolean", 1, |vm, _, args, nt| {
        let b = arg(args, 0).to_boolean();
        match nt {
            None => Ok(Value::Bool(b)),
            Some(nt) => {
                let default = vm.intr.boolean_proto.clone();
                let proto = vm.proto_from_constructor(nt, &default)?;
                Ok(Value::Obj(Obj::new(Some(proto), Class::Boolean(b))))
            }
        }
    });
    link_constructor(vm, "Boolean", "Boolean.prototype", &ctor, &proto);
    vm.def_fn(&proto, "toString", 0, |vm, this, _, _| {
        let b = this_boolean(vm, this)?;
        Ok(Value::str(if b { "true" } else { "false" }))
    });
    vm.def_fn(&proto, "valueOf", 0, |vm, this, _, _| Ok(Value::Bool(this_boolean(vm, this)?)));
}
