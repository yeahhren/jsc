use crate::value::View;
use super::link_constructor;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::gc::capture::handler;
use crate::gc::trace::Leaf;
use crate::promise::{Handler, NativeHandler};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::{ErrorKind, Vm};
use std::rc::Rc;

struct ShadowRealmData {
    realm: u32,
}

fn realm_of(vm: &mut Vm, this: &Value) -> JsResult<u32> {
    if let View::Obj(o) = this.view() {
        if let Class::Host(h) = &o.borrow().class {
            if let Some(data) = h.downcast_ref::<ShadowRealmData>() {
                return Ok(data.realm);
            }
        }
    }
    vm.type_error("receiver is not a ShadowRealm")
}

fn wrap_into(vm: &mut Vm, destination: u32, source: u32, value: Value) -> JsResult<Value> {
    match value.view() {
        View::Obj(o) if o.is_callable() => {
            let wrapper = vm.in_realm(destination, |vm| wrap_function(vm, *o, source));
            wrapper.map(Value::Obj)
        }
        View::Obj(_) => vm.type_error("ShadowRealm values must be primitives or callable"),
        other => Ok(other.to_value()),
    }
}

fn copy_name_and_length(vm: &mut Vm, wrapper: &Obj, target: &Obj) -> JsResult<()> {
    let mut length = 0.0;
    if vm.has_own_property(target, &PropKey::name("length"))? {
        if let View::Num(n) = vm.get_str(target, "length")?.view() {
            length = if n == f64::INFINITY {
                n
            } else if n == f64::NEG_INFINITY {
                0.0
            } else {
                n.trunc().max(0.0)
            };
        }
    }
    let name = match vm.get_str(target, "name")?.view() {
        View::Str(s) => Value::Str(s.clone()),
        _ => Value::str(""),
    };
    wrapper.set_raw("length", Value::Num(length), CONFIGURABLE);
    wrapper.set_raw("name", name, CONFIGURABLE);
    Ok(())
}

fn wrap_function(vm: &mut Vm, target: Obj, target_realm: u32) -> JsResult<Obj> {
    let wrapper_realm = vm.realm;
    let callee = target.clone();
    let wrapper = vm.native_fn_rooted("", 0, Rc::new(target.clone()), move |vm, this, args, _| {
        let mut wrapped = Vec::with_capacity(args.len());
        for a in args {
            wrapped.push(wrap_into(vm, target_realm, wrapper_realm, a.clone())?);
        }
        let receiver = wrap_into(vm, target_realm, wrapper_realm, this.clone())?;
        match vm.call_obj(&callee, &receiver, &wrapped) {
            Ok(v) => wrap_into(vm, wrapper_realm, target_realm, v),
            Err(_) => vm.type_error("wrapped function threw an exception"),
        }
    });
    if copy_name_and_length(vm, &wrapper, &target).is_err() {
        return vm.type_error("failed to copy name and length of wrapped function");
    }
    Ok(wrapper)
}

fn evaluate(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let realm = realm_of(vm, this)?;
    let binding = arg(args, 0);
    let View::Str(source) = binding.view() else {
        return vm.type_error("evaluate requires a string");
    };
    let caller = vm.realm;
    let outcome = vm.in_realm(realm, |vm| match vm.compile_eval_source(&source, 0) {
        Ok(code) => Ok(vm.run_eval_code(code, None)),
        Err(e) => Err(e),
    });
    match outcome {
        Err(syntax) => {
            let message = match (&syntax).view() {
                View::Obj(o) => vm.in_realm(realm, |vm| vm.get_str(o, "message")).ok(),
                _ => None,
            };
            let text = match message {
                Some(v) if v.is_str() => v.as_str().unwrap().to_rust(),
                _ => String::new(),
            };
            vm.throw(ErrorKind::Syntax, &text)
        }
        Ok(Err(_)) => vm.type_error("ShadowRealm evaluation threw an exception"),
        Ok(Ok(v)) => wrap_into(vm, caller, realm, v),
    }
}

fn import_value(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let realm = realm_of(vm, this)?;
    let specifier = vm.to_string(&arg(args, 0))?;
    let export_v = arg(args, 1);
    let View::Str(export) = export_v.view() else {
        return vm.type_error("exportName must be a string");
    };
    let export = export.clone();
    let caller = vm.realm;
    let origin = vm.script_origin.clone();
    let result = vm.new_promise();
    let inner = vm.in_realm(realm, |vm| crate::module::dynamic_import(vm, Value::Str(specifier), Value::Undefined, origin, crate::module::Phase::Evaluation));
    let View::Obj(inner) = inner.view() else {
        return Ok(Value::Obj(result));
    };
    let on_fulfilled: NativeHandler = handler((result.clone(), Leaf((export, caller, realm))), |vm, (fulfilled_target, rest), namespace| {
        let (export, caller, realm) = (&rest.0 .0, rest.0 .1, rest.0 .2);
        vm.in_realm(caller, |vm| {
            let outcome = fetch_export(vm, &namespace, export, caller, realm);
            match outcome {
                Ok(v) => vm.resolve_promise(fulfilled_target, v),
                Err(e) => vm.reject_promise(fulfilled_target, e),
            }
        });
        Ok(Value::Undefined)
    });
    let on_rejected: NativeHandler = handler((result.clone(), Leaf(caller)), |vm, (rejected_target, caller), _| {
        vm.in_realm(caller.0, |vm| {
            let error = vm.make_error(ErrorKind::Type, "failed to import module in ShadowRealm");
            vm.reject_promise(rejected_target, error);
        });
        Ok(Value::Undefined)
    });
    vm.perform_then(&inner, Handler::Native(on_fulfilled), Handler::Native(on_rejected), None);
    Ok(Value::Obj(result))
}

fn fetch_export(vm: &mut Vm, namespace: &Value, export: &crate::string::JsStr, caller: u32, realm: u32) -> JsResult<Value> {
    let View::Obj(ns) = namespace.view() else {
        return vm.type_error("module namespace is not an object");
    };
    let key = PropKey::from_jsstr(export.clone());
    let present = vm.in_realm(realm, |vm| vm.has_own_property(ns, &key)).unwrap_or(false);
    if !present {
        return vm.type_error("export not found in module");
    }
    let value = vm.in_realm(realm, |vm| vm.get(ns, &key));
    match value {
        Ok(v) => wrap_into(vm, caller, realm, v),
        Err(_) => vm.type_error("failed to read export"),
    }
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("ShadowRealm", 0, |vm, _, _, nt| {
        let Some(nt) = nt else {
            return vm.type_error("Constructor ShadowRealm requires 'new'");
        };
        let default = vm.intr.protos.get("ShadowRealm.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
        let proto = vm.proto_from_constructor(nt, &default)?;
        let realm = vm.new_realm();
        Ok(Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(ShadowRealmData { realm })))))
    });
    link_constructor(vm, "ShadowRealm", "ShadowRealm.prototype", &ctor, &proto);
    gate!("ShadowRealm_prototype__evaluate", vm, proto, vm.def_fn(&proto, "evaluate", 1, |vm, this, args, _| evaluate(vm, this, args)));
    gate!("ShadowRealm_prototype__importValue", vm, proto, vm.def_fn(&proto, "importValue", 2, |vm, this, args, _| import_value(vm, this, args)));
    let key = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(key, Prop::data(Value::str("ShadowRealm"), CONFIGURABLE));
}

crate::host_leaf!(ShadowRealmData);
