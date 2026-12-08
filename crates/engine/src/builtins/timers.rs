use crate::value::View;
use super::install_global;
use super::iterator::host_state;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

struct TimerHandle(u32);

fn handle_id(v: &Value) -> Option<u32> {
    match v.view() {
        View::Num(n) if *n >= 0.0 => Some(*n as u32),
        View::Obj(_) => host_state::<TimerHandle, _>(v, |h| h.0),
        _ => None,
    }
}

fn new_handle(vm: &mut Vm, id: u32) -> Value {
    let proto = vm.intr.protos.get("Timeout.prototype").cloned();
    Value::Obj(Obj::new(proto, Class::Host(Box::new(TimerHandle(id)))))
}

fn schedule(vm: &mut Vm, args: &[Value], repeat: bool, with_delay: bool) -> JsResult<Value> {
    let callback = arg(args, 0);
    if !callback.is_callable() {
        return vm.type_error("The \"callback\" argument must be of type function");
    }
    let (delay, rest) = if with_delay {
        (vm.to_number(&arg(args, 1))?, args.iter().skip(2).cloned().collect())
    } else {
        (0.0, args.iter().skip(1).cloned().collect())
    };
    let id = vm.add_timer(callback, rest, delay, repeat);
    Ok(new_handle(vm, id))
}

fn handle_method(vm: &mut Vm, proto: &Obj, name: &str, f: fn(&mut Vm, u32) -> Value) {
    vm.def_fn(proto, name, 0, move |vm, this, _, _| match handle_id(this) {
        Some(id) => {
            f(vm, id);
            Ok(this.clone())
        }
        None => vm.type_error("Illegal invocation"),
    });
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    handle_method(vm, &proto, "ref", |vm, id| {
        vm.set_timer_ref(id, true);
        Value::Undefined
    });
    handle_method(vm, &proto, "unref", |vm, id| {
        vm.set_timer_ref(id, false);
        Value::Undefined
    });
    handle_method(vm, &proto, "refresh", |vm, id| {
        vm.refresh_timer(id);
        Value::Undefined
    });
    vm.def_fn(&proto, "hasRef", 0, |vm, this, _, _| match handle_id(this) {
        Some(id) => Ok(Value::Bool(vm.timer_is_refed(id))),
        None => vm.type_error("Illegal invocation"),
    });
    let to_prim = vm.native_fn("[Symbol.toPrimitive]", 0, |vm, this, _, _| match handle_id(this) {
        Some(id) => Ok(Value::Num(id as f64)),
        None => vm.type_error("Illegal invocation"),
    });
    let key = PropKey::Sym(vm.sym.to_primitive.clone());
    proto.borrow_mut().props.insert(key, Prop::data(Value::Obj(to_prim), CONFIGURABLE));
    vm.intr.protos.insert("Timeout.prototype", proto);

    let set_timeout = vm.native_fn("setTimeout", 2, |vm, _, args, _| schedule(vm, args, false, true));
    let set_interval = vm.native_fn("setInterval", 2, |vm, _, args, _| schedule(vm, args, true, true));
    let set_immediate = vm.native_fn("setImmediate", 1, |vm, _, args, _| schedule(vm, args, false, false));
    install_global(vm, "setTimeout", Value::Obj(set_timeout));
    install_global(vm, "setInterval", Value::Obj(set_interval));
    install_global(vm, "setImmediate", Value::Obj(set_immediate));
    for name in ["clearTimeout", "clearInterval", "clearImmediate"] {
        let clear = vm.native_fn(name, 1, |vm, _, args, _| {
            if let Some(id) = handle_id(&arg(args, 0)) {
                vm.clear_timer(id);
            }
            Ok(Value::Undefined)
        });
        install_global(vm, name, Value::Obj(clear));
    }
    let queue = vm.native_fn("queueMicrotask", 1, |vm, _, args, _| {
        let cb = arg(args, 0);
        if !cb.is_callable() {
            return vm.type_error("The \"callback\" argument must be of type function");
        }
        vm.enqueue(crate::gc::capture::job(cb, |vm, cb| vm.call(&cb, &Value::Undefined, &[]).map(|_| ())));
        Ok(Value::Undefined)
    });
    install_global(vm, "queueMicrotask", Value::Obj(queue));
}

crate::host_leaf!(TimerHandle);
