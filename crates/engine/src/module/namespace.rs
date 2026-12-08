use super::link::{exported_names, resolve_export};
use super::record::{read_target, Module, Resolved, Target};
use crate::convert::same_value;
use crate::object::{Class, Obj};
use crate::property::{Desc, Prop, PropKey, ENUMERABLE, WRITABLE};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

pub struct NamespaceData {
    pub names: Vec<(JsStr, Target)>,
    pub deferred: Option<Rc<Module>>,
}

fn export_targets(m: &Rc<Module>) -> Vec<(JsStr, Target)> {
    let mut names: Vec<(JsStr, Target)> = Vec::new();
    for n in exported_names(m, &mut Vec::new()) {
        let res = resolve_export(m, &n, &mut Vec::new());
        if matches!(res, Resolved::Ambiguous | Resolved::NotFound) {
            continue;
        }
        if let Some(t) = res.target() {
            names.push((n, t));
        }
    }
    names.sort_by(|a, b| a.0.units().cmp(b.0.units()));
    names
}

fn build(vm: &mut Vm, m: &Rc<Module>, deferred: bool) -> Obj {
    let data = NamespaceData { names: export_targets(m), deferred: deferred.then(|| m.clone()) };
    let ns = Obj::new(None, Class::Namespace(Box::new(data)));
    let tag = if deferred { "Deferred Module" } else { "Module" };
    let mut d = ns.borrow_mut();
    d.props.extensible = false;
    d.props.insert(PropKey::Sym(vm.sym.to_string_tag.clone()), Prop::data(Value::str(tag), 0));
    drop(d);
    ns
}

pub fn get(vm: &mut Vm, m: &Rc<Module>) -> Obj {
    if let Some(ns) = m.namespace.borrow().clone() {
        return ns;
    }
    let ns = build(vm, m, false);
    *m.namespace.borrow_mut() = Some(ns.clone());
    ns
}

pub fn get_deferred(vm: &mut Vm, m: &Rc<Module>) -> Obj {
    if let Some(ns) = m.deferred_namespace.borrow().clone() {
        return ns;
    }
    let ns = build(vm, m, true);
    *m.deferred_namespace.borrow_mut() = Some(ns.clone());
    ns
}

fn trigger(vm: &mut Vm, o: &Obj, key: &PropKey) -> JsResult<()> {
    let module = match &o.borrow().class {
        Class::Namespace(ns) => ns.deferred.clone(),
        _ => None,
    };
    let Some(module) = module else { return Ok(()) };
    let symbol_like = match key {
        PropKey::Sym(_) => true,
        PropKey::Str(s) => s.to_rust() == "then",
        PropKey::Index(_) => false,
    };
    if symbol_like {
        return Ok(());
    }
    super::eval::evaluate_sync(vm, &module)
}

fn key_name(key: &PropKey) -> Option<JsStr> {
    match key {
        PropKey::Index(i) => Some(JsStr::from(i.to_string())),
        PropKey::Str(s) => Some(s.clone()),
        PropKey::Sym(_) => None,
    }
}

fn find(o: &Obj, key: &PropKey) -> Option<Target> {
    let name = key_name(key)?;
    match &o.borrow().class {
        Class::Namespace(ns) => ns.names.iter().find(|(n, _)| *n == name).map(|(_, t)| t.clone()),
        _ => None,
    }
}

pub fn get_own_property(vm: &mut Vm, o: &Obj, key: &PropKey) -> JsResult<Option<Prop>> {
    trigger(vm, o, key)?;
    if key.is_symbol() {
        return Ok(vm.ordinary_get_own(o, key));
    }
    match find(o, key) {
        None => Ok(None),
        Some(t) => {
            let v = read_target(vm, &t)?;
            Ok(Some(Prop::data(v, WRITABLE | ENUMERABLE)))
        }
    }
}

pub fn define_own_property(vm: &mut Vm, o: &Obj, key: &PropKey, d: &Desc) -> JsResult<bool> {
    if key.is_symbol() {
        return Ok(vm.ordinary_define(o, key, d));
    }
    let Some(current) = get_own_property(vm, o, key)? else {
        return Ok(false);
    };
    if d.configurable == Some(true) || d.enumerable == Some(false) || d.is_accessor() || d.writable == Some(false) {
        return Ok(false);
    }
    match (&d.value, &current.into_slot()) {
        (Some(v), crate::property::Slot::Data(c)) => Ok(same_value(v, &c)),
        _ => Ok(true),
    }
}

pub fn has(vm: &mut Vm, o: &Obj, key: &PropKey) -> JsResult<bool> {
    trigger(vm, o, key)?;
    if key.is_symbol() {
        return Ok(vm.ordinary_get_own(o, key).is_some());
    }
    Ok(find(o, key).is_some())
}

pub fn get_value(vm: &mut Vm, o: &Obj, key: &PropKey) -> JsResult<Value> {
    trigger(vm, o, key)?;
    if key.is_symbol() {
        return Ok(match vm.ordinary_get_own(o, key) {
            Some(p) => match p.into_slot() {
                crate::property::Slot::Data(v) => v,
                _ => Value::Undefined,
            },
            None => Value::Undefined,
        });
    }
    match find(o, key) {
        None => Ok(Value::Undefined),
        Some(t) => read_target(vm, &t),
    }
}

pub fn delete(vm: &mut Vm, o: &Obj, key: &PropKey) -> JsResult<bool> {
    trigger(vm, o, key)?;
    if key.is_symbol() {
        return Ok(vm.ordinary_get_own(o, key).is_none());
    }
    Ok(find(o, key).is_none())
}

pub fn own_keys(vm: &mut Vm, o: &Obj) -> JsResult<Vec<PropKey>> {
    let deferred = match &o.borrow().class {
        Class::Namespace(ns) => ns.deferred.clone(),
        _ => None,
    };
    if let Some(m) = deferred {
        super::eval::evaluate_sync(vm, &m)?;
    }
    let d = o.borrow();
    let mut keys = Vec::new();
    if let Class::Namespace(ns) = &d.class {
        keys.extend(ns.names.iter().map(|(n, _)| PropKey::from_jsstr(n.clone())));
    }
    keys.extend(d.props.named_keys().filter(|k| k.is_symbol()).cloned());
    Ok(keys)
}
