use crate::value::View;
use super::install_global;
use super::iterator::host_state;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::{ErrorKind, Vm};

struct TimerHandle(u32);

fn handle_id(v: &Value) -> Option<u32> {
    match v.view() {
        View::Num(n) if n >= 0.0 => Some(n as u32),
        View::Obj(_) => host_state::<TimerHandle, _>(v, |h| h.0),
        _ => None,
    }
}

fn new_handle(vm: &mut Vm, id: u32) -> Value {
    let proto = vm.intr.protos.get("Timeout.prototype").cloned();
    Value::Obj(Obj::new(proto, Class::Host(Box::new(TimerHandle(id)))))
}

fn received(vm: &mut Vm, v: &Value) -> String {
    match v.view() {
        View::Undefined => "undefined".to_string(),
        View::Null => "null".to_string(),
        View::Obj(_) if !v.is_callable() => "an instance of Object".to_string(),
        View::Obj(_) => "function".to_string(),
        _ => {
            let t = crate::builtins::inspect(vm, v);
            format!("type {} ({})", vm.typeof_value(v), t)
        }
    }
}

fn callback_error(vm: &mut Vm, v: &Value) -> Value {
    let msg = format!("The \"callback\" argument must be of type function. Received {}", received(vm, v));
    let e = vm.make_error(ErrorKind::Type, &msg);
    if let Some(o) = e.as_object() {
        let _ = vm.put(o, "code", Value::str("ERR_INVALID_ARG_TYPE"));
    }
    e
}

fn schedule(vm: &mut Vm, args: &[Value], repeat: bool, with_delay: bool) -> JsResult<Value> {
    let callback = arg(args, 0);
    if !callback.is_callable() {
        return Err(callback_error(vm, &callback));
    }
    let id = if with_delay {
        let delay = vm.to_number(&arg(args, 1))?;
        vm.add_timer(callback, args.iter().skip(2).cloned().collect(), delay, repeat)
    } else {
        vm.add_immediate(callback, args.iter().skip(1).cloned().collect())
    };
    Ok(new_handle(vm, id))
}

pub fn host_init(vm: &mut Vm, host: &Obj) {
    vm.def_fn(host, "nextTick", 1, |vm, _, args, _| {
        let callback = arg(args, 0);
        if !callback.is_callable() {
            return Err(callback_error(vm, &callback));
        }
        vm.enqueue_tick_with(callback, &args[1..]);
        Ok(Value::Undefined)
    });
    vm.def_fn(host, "ticksIdle", 0, |vm, _, _, _| Ok(Value::Bool(vm.timers.ticks.is_empty())));
    vm.def_fn(host, "tickFront1", 2, |vm, _, args, _| {
        vm.enqueue_tick1_front(arg(args, 0), arg(args, 1));
        Ok(Value::Undefined)
    });
    for (name, n) in [("tick0", 0usize), ("tick1", 1), ("tick2", 2), ("tick3", 3)] {
        vm.def_fn(host, name, n as u32 + 1, move |vm, _, args, _| {
            let callback = arg(args, 0);
            match n {
                0 => vm.enqueue_tick0(callback),
                1 => vm.enqueue_tick1(callback, arg(args, 1)),
                2 => vm.enqueue_tick2(callback, arg(args, 1), arg(args, 2)),
                _ => vm.enqueue_tick3(callback, arg(args, 1), arg(args, 2), arg(args, 3)),
            }
            Ok(Value::Undefined)
        });
    }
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
            return Err(callback_error(vm, &cb));
        }
        vm.enqueue_micro(crate::promise::Micro::Call(cb));
        Ok(Value::Undefined)
    });
    install_global(vm, "queueMicrotask", Value::Obj(queue));
}

crate::host_leaf!(TimerHandle);
