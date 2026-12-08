use crate::value::View;
use super::eval::evaluate_promise;
use super::link::link;
use super::loader::{referrer_or_script, resolve_path};
use super::namespace;
use crate::promise::{Handler, NativeHandler};
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::{ErrorKind, Vm};
use std::rc::Rc;

fn validate_options(vm: &mut Vm, options: &Value) -> JsResult<Option<String>> {
    if options.is_undefined() {
        return Ok(None);
    }
    let View::Obj(o) = options.view() else {
        return vm.type_error("The second argument of import() must be an object");
    };
    let with = vm.get(o, &PropKey::name("with"))?;
    if with.is_undefined() {
        return Ok(None);
    }
    let View::Obj(w) = (&with).view() else {
        return vm.type_error("The 'with' option must be an object");
    };
    let mut ty = None;
    for key in vm.own_keys(w)? {
        if key.is_symbol() {
            continue;
        }
        let Some(p) = vm.get_own_property(w, &key)? else { continue };
        if !p.enumerable() {
            continue;
        }
        let value_v = vm.get(w, &key)?;
        let View::Str(value) = value_v.view() else {
            return vm.type_error("Import attribute values must be strings");
        };
        if key.as_jsstr().is_some_and(|k| k.to_rust() == "type") {
            ty = Some(value.to_rust());
        }
    }
    Ok(ty)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Evaluation,
    Defer,
    Source,
}

pub fn dynamic_import(vm: &mut Vm, spec: Value, options: Value, origin: Rc<str>, phase: Phase) -> Value {
    let p = vm.new_promise();
    let origin = referrer_or_script(vm, &origin);
    let prepared = vm.to_string(&spec).and_then(|s| validate_options(vm, &options).map(|t| (s, t)));
    let (specifier, ty) = match prepared {
        Ok((s, t)) => (s.to_rust(), t),
        Err(e) => {
            vm.reject_promise(&p, e);
            return Value::Obj(p);
        }
    };
    let target = p.clone();
    let realm = vm.realm;
    vm.enqueue(crate::gc::capture::job((target, crate::gc::trace::Leaf((specifier, origin, phase, ty, realm))), |vm, (target, rest)| {
        let (specifier, origin, phase, ty, realm) = rest.0;
        vm.in_realm(realm, |vm| {
            if let Err(e) = import_job(vm, &target, &specifier, &origin, phase, ty.as_deref()) {
                vm.reject_promise(&target, e);
            }
        });
        Ok(())
    }));
    Value::Obj(p)
}

fn import_job(vm: &mut Vm, p: &crate::object::Obj, specifier: &str, origin: &str, phase: Phase, ty: Option<&str>) -> JsResult<()> {
    let key = match resolve_path(origin, specifier) {
        Ok(k) => k,
        Err(msg) => return vm.throw(ErrorKind::Error, &msg),
    };
    let m = super::loader::load_typed(vm, &key, ty)?;
    if phase == Phase::Source {
        return vm.syntax_error("Source phase imports are not available for source text modules");
    }
    link(vm, &m)?;
    let ev = match phase {
        Phase::Defer => super::eval::evaluate_deferred(vm, &m),
        _ => evaluate_promise(vm, &m),
    };
    let ok: NativeHandler = crate::gc::capture::handler((p.clone(), m.clone(), crate::gc::trace::Leaf(phase)), |vm, (ok_p, m2, phase), _| {
        let ns = match phase.0 {
            Phase::Defer => namespace::get_deferred(vm, m2),
            _ => namespace::get(vm, m2),
        };
        vm.resolve_promise(ok_p, Value::Obj(ns));
        Ok(Value::Undefined)
    });
    let err: NativeHandler = crate::gc::capture::handler(p.clone(), |vm, err_p, e| {
        vm.reject_promise(err_p, e);
        Ok(Value::Undefined)
    });
    vm.perform_then(&ev, Handler::Native(ok), Handler::Native(err), None);
    Ok(())
}
