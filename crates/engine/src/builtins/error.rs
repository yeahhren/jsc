use crate::value::View;
use super::link_constructor;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{PropKey, HIDDEN};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::{ErrorKind, Vm};

const KINDS: [(ErrorKind, &str, &str); 7] = [
    (ErrorKind::Error, "Error", "Error.prototype"),
    (ErrorKind::Type, "TypeError", "TypeError.prototype"),
    (ErrorKind::Range, "RangeError", "RangeError.prototype"),
    (ErrorKind::Reference, "ReferenceError", "ReferenceError.prototype"),
    (ErrorKind::Syntax, "SyntaxError", "SyntaxError.prototype"),
    (ErrorKind::Eval, "EvalError", "EvalError.prototype"),
    (ErrorKind::Uri, "URIError", "URIError.prototype"),
];

pub fn install_cause(vm: &mut Vm, e: &Obj, options: &Value) -> JsResult<()> {
    if let View::Obj(opts) = options.view() {
        let key = PropKey::name("cause");
        if vm.has_property(opts, &key)? {
            let cause = vm.get(opts, &key)?;
            e.set_raw("cause", cause, HIDDEN);
        }
    }
    Ok(())
}

pub fn construct_error(
    vm: &mut Vm,
    proto: &Obj,
    nt: Option<&Obj>,
    message: &Value,
    options: &Value,
) -> JsResult<Value> {
    let p = match nt {
        Some(nt) => vm.proto_from_constructor(nt, proto)?,
        None => proto.clone(),
    };
    let e = Obj::new(Some(p), Class::Error(crate::stackmap::capture_for_construct(vm, nt)));
    if !message.is_undefined() {
        let s = vm.to_string(message)?;
        e.set_raw("message", Value::Str(s), HIDDEN);
    }
    install_cause(vm, &e, options)?;
    Ok(Value::Obj(e))
}

fn error_to_string(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let View::Obj(o) = this.view() else {
        return vm.type_error("Error.prototype.toString called on non-object");
    };
    let name = match vm.get_str(o, "name")?.view() {
        View::Undefined => JsStr::from("Error"),
        v => vm.to_string(&v.to_value())?,
    };
    let msg = match vm.get_str(o, "message")?.view() {
        View::Undefined => JsStr::empty(),
        v => vm.to_string(&v.to_value())?,
    };
    if name.is_empty() {
        return Ok(Value::Str(msg));
    }
    if msg.is_empty() {
        return Ok(Value::Str(name));
    }
    Ok(Value::Str(JsStr::from(format!("{name}: {msg}"))))
}

fn stack_header(vm: &mut Vm, this: &Value) -> String {
    match error_to_string(vm, this) {
        Ok(v) if v.is_str() => v.as_str().unwrap().to_rust(),
        _ => String::from("Error"),
    }
}

fn capture_stack_trace(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let target = arg(args, 0);
    let View::Obj(o) = target.view() else {
        return vm.type_error("Invalid argument");
    };
    let Some(limit) = crate::stackmap::trace_limit(vm) else {
        return Ok(Value::Undefined);
    };
    let skip = match arg(args, 1).view() {
        View::Obj(f) => match &f.borrow().class {
            Class::Function(k) => match &**k {
                crate::object::FuncKind::Closure(c) => Some(c.code.clone()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    let mut sites = crate::stackmap::capture(vm, if skip.is_some() { limit + 64 } else { limit });
    if let Some(code) = skip {
        sites = match sites.iter().position(|s| std::rc::Rc::ptr_eq(&s.code, &code)) {
            Some(i) => sites.split_off(i + 1),
            None => Vec::new(),
        };
    }
    sites.truncate(limit);
    if let Class::Error(slot) = &mut o.borrow_mut().class {
        *slot = Some(Box::new(crate::stackmap::Trace { sites }));
        return Ok(Value::Undefined);
    }
    let text = format!("{}{}", stack_header(vm, &target), crate::stackmap::format(&sites));
    vm.create_data_property(o, &PropKey::name("stack"), Value::str(&text))?;
    Ok(Value::Undefined)
}

fn init_stack(vm: &mut Vm, base_proto: &Obj) {
    let getter = vm.native_fn("get stack", 0, |vm, this, _, _| {
        let View::Obj(o) = this.view() else {
            return vm.type_error("Error.prototype.stack getter called on non-object");
        };
        let frames = match &o.borrow().class {
            Class::Error(Some(t)) => crate::stackmap::format(&t.sites),
            _ => return Ok(Value::Undefined),
        };
        Ok(Value::str(&format!("{}{frames}", stack_header(vm, this))))
    });
    let home = base_proto.clone();
    let setter = vm.native_fn("set stack", 1, move |vm, this, args, _| {
        let View::Obj(o) = this.view() else {
            return vm.type_error("Error.prototype.stack setter called on non-object");
        };
        if o.ptr_eq(&home) {
            return vm.type_error("Cannot set stack on Error.prototype");
        }
        let key = PropKey::name("stack");
        let value = arg(args, 0);
        if !matches!(value.view(), View::Str(_)) {
            return vm.type_error("Error.prototype.stack must be set to a string");
        }
        if vm.get_own_property(o, &key)?.is_none() {
            if !vm.create_data_property(o, &key, value)? {
                return vm.type_error("Cannot define property 'stack'");
            }
        } else if !vm.set(o, &key, value, &Value::Obj(o.clone()))? {
            return vm.type_error("Cannot assign to read only property 'stack'");
        }
        Ok(Value::Undefined)
    });
    let accessor = crate::property::Prop::accessor(Some(getter), Some(setter), crate::property::CONFIGURABLE);
    base_proto.borrow_mut().props.insert(PropKey::name("stack"), accessor);
}

pub fn init(vm: &mut Vm) {
    let base_proto = vm.new_object();
    let mut base_ctor: Option<Obj> = None;
    for (kind, name, proto_key) in KINDS {
        let proto = if kind == ErrorKind::Error {
            base_proto.clone()
        } else {
            Obj::new(Some(base_proto.clone()), Class::Ordinary)
        };
        let captured = proto.clone();
        let ctor = vm.native_ctor(name, 1, move |vm, _, args, nt| {
            construct_error(vm, &captured, nt, &arg(args, 0), &arg(args, 1))
        });
        link_constructor(vm, name, proto_key, &ctor, &proto);
        proto.set_raw("name", Value::str(name), HIDDEN);
        proto.set_raw("message", Value::str(""), HIDDEN);
        vm.intr.error_protos.insert(kind as u8, proto);
        match &base_ctor {
            None => base_ctor = Some(ctor),
            Some(b) => ctor.borrow_mut().proto = Some(b.clone()),
        }
    }
    init_stack(vm, &base_proto);
    vm.def_fn(&base_proto, "toString", 0, |vm, this, _, _| error_to_string(vm, this));
    if let Some(base) = base_ctor {
        vm.def_fn(&base, "captureStackTrace", 2, |vm, _, args, _| capture_stack_trace(vm, args));
        base.set_raw("stackTraceLimit", Value::Num(10.0), crate::property::ALL);
        vm.def_fn(&base, "isError", 1, |_, _, args, _| {
            Ok(Value::Bool(args.first().and_then(|v| v.as_object()).map_or(false, |o| matches!(o.borrow().class, Class::Error(_)))))
        });
        init_aggregate(vm, &base_proto, &base);
        init_suppressed(vm, &base_proto, &base);
    }
}

fn init_aggregate(vm: &mut Vm, base_proto: &Obj, base_ctor: &Obj) {
    let proto = Obj::new(Some(base_proto.clone()), Class::Ordinary);
    let captured = proto.clone();
    let ctor = vm.native_ctor("AggregateError", 2, move |vm, _, args, nt| {
        let e = construct_error(vm, &captured, nt, &arg(args, 1), &arg(args, 2))?;
        if let View::Obj(o) = (&e).view() {
            let list = vm.iterate_to_vec(&arg(args, 0))?;
            let errors = vm.new_array(list);
            o.set_raw("errors", Value::Obj(errors), HIDDEN);
        }
        Ok(e)
    });
    link_constructor(vm, "AggregateError", "AggregateError.prototype", &ctor, &proto);
    proto.set_raw("name", Value::str("AggregateError"), HIDDEN);
    proto.set_raw("message", Value::str(""), HIDDEN);
    ctor.borrow_mut().proto = Some(base_ctor.clone());
}

fn init_suppressed(vm: &mut Vm, base_proto: &Obj, base_ctor: &Obj) {
    let proto = Obj::new(Some(base_proto.clone()), Class::Ordinary);
    let captured = proto.clone();
    let ctor = vm.native_ctor("SuppressedError", 3, move |vm, _, args, nt| {
        let e = construct_error(vm, &captured, nt, &arg(args, 2), &Value::Undefined)?;
        if let View::Obj(o) = (&e).view() {
            o.set_raw("error", arg(args, 0), HIDDEN);
            o.set_raw("suppressed", arg(args, 1), HIDDEN);
        }
        Ok(e)
    });
    link_constructor(vm, "SuppressedError", "SuppressedError.prototype", &ctor, &proto);
    proto.set_raw("name", Value::str("SuppressedError"), HIDDEN);
    proto.set_raw("message", Value::str(""), HIDDEN);
    ctor.borrow_mut().proto = Some(base_ctor.clone());
}

pub fn aggregate_error(vm: &mut Vm, errors: Vec<Value>) -> Value {
    let proto = vm.intr.protos.get("AggregateError.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let e = Obj::new(Some(proto), Class::Error(crate::stackmap::capture_for_error(vm)));
    e.set_raw("message", Value::str("All promises were rejected"), HIDDEN);
    let list = vm.new_array(errors);
    e.set_raw("errors", Value::Obj(list), HIDDEN);
    Value::Obj(e)
}
