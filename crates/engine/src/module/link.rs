use super::loader::resolve_request;
use super::record::{ImportHost, Module, Resolved, Status, Target};
use crate::env::Env;
use crate::interp::{run, Delegate, Flow, Frame};
use crate::object::{Class, Obj};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

pub fn resolve_export(m: &Rc<Module>, name: &JsStr, set: &mut Vec<(usize, JsStr)>) -> Resolved {
    let id = m.id();
    if set.iter().any(|(i, n)| *i == id && n == name) {
        return Resolved::NotFound;
    }
    set.push((id, name.clone()));
    for (export, local) in m.code.local_exports.iter() {
        if export == name {
            return Resolved::Binding(m.clone(), local.clone());
        }
    }
    for ie in m.code.indirect_exports.iter() {
        if ie.export == *name {
            let imported = m.dep(ie.request);
            return match &ie.name {
                None => Resolved::Namespace(imported),
                Some(n) => resolve_export(&imported, n, set),
            };
        }
    }
    if name.to_rust() == "default" {
        return Resolved::NotFound;
    }
    let mut star: Option<Resolved> = None;
    for r in m.code.star_exports.iter() {
        let imported = m.dep(*r);
        let res = resolve_export(&imported, name, set);
        match res {
            Resolved::Ambiguous => return Resolved::Ambiguous,
            Resolved::NotFound => {}
            found => match &star {
                None => star = Some(found),
                Some(prev) => {
                    if !prev.same(&found) {
                        return Resolved::Ambiguous;
                    }
                }
            },
        }
    }
    star.unwrap_or(Resolved::NotFound)
}

pub fn exported_names(m: &Rc<Module>, visited: &mut Vec<usize>) -> Vec<JsStr> {
    let id = m.id();
    if visited.contains(&id) {
        return Vec::new();
    }
    visited.push(id);
    let mut names: Vec<JsStr> = m.code.local_exports.iter().map(|(e, _)| e.clone()).collect();
    names.extend(m.code.indirect_exports.iter().map(|e| e.export.clone()));
    for r in m.code.star_exports.iter() {
        let imported = m.dep(*r);
        for n in exported_names(&imported, visited) {
            if n.to_rust() != "default" && !names.contains(&n) {
                names.push(n);
            }
        }
    }
    names
}

fn collect(vm: &mut Vm, m: &Rc<Module>, order: &mut Vec<Rc<Module>>) -> JsResult<()> {
    if m.status.get() != Status::Unlinked {
        return Ok(());
    }
    m.status.set(Status::Linking);
    order.push(m.clone());
    let mut deps = Vec::new();
    for i in 0..m.code.requests.len() {
        deps.push(resolve_request(vm, m, i)?);
    }
    *m.deps.borrow_mut() = deps.clone();
    for d in deps {
        collect(vm, &d, order)?;
    }
    Ok(())
}

fn instantiate_env(vm: &mut Vm, m: &Rc<Module>) -> JsResult<()> {
    let code = m.code.code.clone();
    let env = Env::new(code.fn_layout.clone(), None);
    *m.env.borrow_mut() = Some(env.clone());
    let mut frame = Frame {
        code,
        pc: 0,
        stack: Vec::new(),
        env: Some(env.clone()),
        fn_env: Some(env),
        handlers: Vec::new(),
        args: Vec::new(),
        retval: Value::Undefined,
        func: None,
        delegate: Delegate::Idle,
    };
    match run(vm, &mut frame)? {
        Flow::Start => {}
        _ => {}
    }
    *m.frame.borrow_mut() = Some(frame);
    Ok(())
}

fn bind_imports(vm: &mut Vm, m: &Rc<Module>) -> JsResult<()> {
    let env = m.env.borrow().clone().expect("module env");
    let mut targets = Vec::new();
    for ni in m.code.named_imports.iter() {
        let dep = m.dep(ni.request);
        let res = resolve_export(&dep, &ni.name, &mut Vec::new());
        match res.target() {
            Some(t) => targets.push(t),
            None => {
                let what = if matches!(res, Resolved::Ambiguous) { "ambiguous" } else { "not found" };
                return vm.syntax_error(&format!("The requested module does not provide export '{}' ({what})", ni.name.to_rust()));
            }
        }
    }
    for ie in m.code.indirect_exports.iter() {
        let dep = m.dep(ie.request);
        if let Some(n) = &ie.name {
            if resolve_export(&dep, n, &mut Vec::new()).target().is_none() {
                return vm.syntax_error(&format!("Export '{}' cannot be resolved", ie.export.to_rust()));
            }
        }
    }
    for (req, local) in m.code.ns_imports.iter() {
        let dep = m.dep(*req);
        let ns = if m.code.request_defer[*req] {
            super::namespace::get_deferred(vm, &dep)
        } else {
            super::namespace::get(vm, &dep)
        };
        if let Some(slot) = m.slot_of(local) {
            env.set(slot, Value::Obj(ns));
        }
    }
    let host = Obj::new(None, Class::Host(Box::new(ImportHost(targets))));
    if let Some(slot) = m.slot_of(&JsStr::from("%imports")) {
        env.set(slot, Value::Obj(host));
    }
    Ok(())
}

fn rollback(order: &[Rc<Module>]) {
    for m in order {
        m.status.set(Status::Unlinked);
        *m.env.borrow_mut() = None;
        *m.frame.borrow_mut() = None;
        m.deps.borrow_mut().clear();
    }
}

pub fn link(vm: &mut Vm, root: &Rc<Module>) -> JsResult<()> {
    let mut order = Vec::new();
    let result = (|| {
        collect(vm, root, &mut order)?;
        for m in order.iter() {
            instantiate_env(vm, m)?;
        }
        for m in order.iter() {
            bind_imports(vm, m)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            for m in order.iter() {
                m.status.set(Status::Linked);
            }
            Ok(())
        }
        Err(e) => {
            rollback(&order);
            Err(e)
        }
    }
}

pub fn target_of(m: &Rc<Module>, name: &JsStr) -> Option<Target> {
    resolve_export(m, name, &mut Vec::new()).target()
}
