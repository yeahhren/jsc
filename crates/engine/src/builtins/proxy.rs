use crate::value::View;
use super::install_global;
use crate::native::arg;
use crate::object::{Class, Obj, ProxyData};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn create(vm: &mut Vm, target: &Value, handler: &Value) -> JsResult<Obj> {
    let (View::Obj(t), View::Obj(h)) = (target.view(), handler.view()) else {
        return vm.type_error("Cannot create proxy with a non-object as target or handler");
    };
    let data = ProxyData { target: Some(t.clone()), handler: Some(h.clone()) };
    Ok(Obj::new(None, Class::Proxy(Box::new(data))))
}

fn revoke(proxy: &Obj) {
    if let Class::Proxy(p) = &mut proxy.borrow_mut().class {
        p.handler = None;
    }
}

pub fn init(vm: &mut Vm) {
    let ctor = vm.native_ctor("Proxy", 2, |vm, _, args, nt| {
        if nt.is_none() {
            return vm.type_error("Constructor Proxy requires 'new'");
        }
        Ok(Value::Obj(create(vm, &arg(args, 0), &arg(args, 1))?))
    });
    gate!("Proxy__revocable", vm, ctor, vm.def_fn(&ctor, "revocable", 2, |vm, _, args, _| {
        let proxy = create(vm, &arg(args, 0), &arg(args, 1))?;
        let held = proxy.clone();
        let revoker = vm.native_fn_rooted("", 0, std::rc::Rc::new(proxy.clone()), move |_, _, _, _| {
            revoke(&held);
            Ok(Value::Undefined)
        });
        let result = vm.new_object();
        result.set_raw("proxy", Value::Obj(proxy), crate::property::ALL);
        result.set_raw("revoke", Value::Obj(revoker), crate::property::ALL);
        Ok(Value::Obj(result))
    }));
    vm.intr.ctors.insert("Proxy", ctor.clone());
    install_global(vm, "Proxy", Value::Obj(ctor));
}
