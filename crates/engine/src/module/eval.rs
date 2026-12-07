use super::record::{Module, Outcome, Status};
use crate::object::Obj;
use crate::promise::{promise_state, Handler, NativeHandler, State};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::cell::Cell;
use std::rc::Rc;

fn run_body(vm: &mut Vm, m: &Rc<Module>) -> Outcome {
    let Some(frame) = m.frame.borrow_mut().take() else {
        return Outcome::Done;
    };
    match crate::generator::start_async(vm, frame) {
        Ok(pv) if pv.is_object() => {
            let p = pv.as_object().unwrap().clone();
            match promise_state(&p) {
                Some(State::Fulfilled(_)) => Outcome::Done,
                Some(State::Rejected(e)) => Outcome::Failed(e),
                _ => Outcome::Pending(p),
            }
        }
        Ok(_) => Outcome::Done,
        Err(e) => Outcome::Failed(e),
    }
}

fn settle(vm: &mut Vm, m: &Rc<Module>, o: Outcome) -> Outcome {
    *m.outcome.borrow_mut() = Some(o.clone());
    m.status.set(Status::Evaluated);
    if let Outcome::Pending(p) = &o {
        let (m1, m2) = (m.clone(), m.clone());
        let ok: NativeHandler = Rc::new(move |_, _| {
            *m1.outcome.borrow_mut() = Some(Outcome::Done);
            Ok(Value::Undefined)
        });
        let err: NativeHandler = Rc::new(move |_, e| {
            *m2.outcome.borrow_mut() = Some(Outcome::Failed(e));
            Ok(Value::Undefined)
        });
        vm.perform_then(p, Handler::Native(ok), Handler::Native(err), None);
    }
    o
}

type Continuation = Rc<dyn Fn(&mut Vm, Result<(), Value>)>;

fn wait_all(vm: &mut Vm, promises: Vec<Obj>, then: Continuation) {
    let remaining = Rc::new(Cell::new(promises.len()));
    let finished = Rc::new(Cell::new(false));
    for p in promises {
        let (r, f, t) = (remaining.clone(), finished.clone(), then.clone());
        let ok: NativeHandler = Rc::new(move |vm, _| {
            r.set(r.get() - 1);
            if r.get() == 0 && !f.get() {
                f.set(true);
                t(vm, Ok(()));
            }
            Ok(Value::Undefined)
        });
        let (f2, t2) = (finished.clone(), then.clone());
        let err: NativeHandler = Rc::new(move |vm, e| {
            if !f2.get() {
                f2.set(true);
                t2(vm, Err(e));
            }
            Ok(Value::Undefined)
        });
        vm.perform_then(&p, Handler::Native(ok), Handler::Native(err), None);
    }
}

fn forward(vm: &mut Vm, from: &Obj, to: &Obj) {
    let (t1, t2) = (to.clone(), to.clone());
    let ok: NativeHandler = Rc::new(move |vm, _| {
        vm.resolve_promise(&t1, Value::Undefined);
        Ok(Value::Undefined)
    });
    let err: NativeHandler = Rc::new(move |vm, e| {
        vm.reject_promise(&t2, e);
        Ok(Value::Undefined)
    });
    vm.perform_then(from, Handler::Native(ok), Handler::Native(err), None);
}

fn ready(m: &Rc<Module>, seen: &mut Vec<usize>) -> bool {
    let id = m.id();
    if seen.contains(&id) {
        return true;
    }
    seen.push(id);
    if m.status.get() == Status::Evaluating {
        return false;
    }
    match m.outcome.borrow().clone() {
        Some(Outcome::Pending(_)) => return false,
        Some(_) => return true,
        None => {}
    }
    if m.code.has_tla {
        return false;
    }
    let deps: Vec<Rc<Module>> = m.deps.borrow().clone();
    deps.iter().enumerate().all(|(i, d)| m.code.request_defer[i] || ready(d, seen))
}

pub fn evaluate_sync(vm: &mut Vm, m: &Rc<Module>) -> JsResult<()> {
    if !ready(m, &mut Vec::new()) {
        return vm.type_error("deferred module is not ready for synchronous evaluation");
    }
    match evaluate(vm, m) {
        Outcome::Done => Ok(()),
        Outcome::Failed(e) => Err(e),
        Outcome::Pending(_) => vm.type_error("deferred module evaluates asynchronously"),
    }
}

fn gather_async(m: &Rc<Module>, seen: &mut Vec<usize>, out: &mut Vec<Rc<Module>>) {
    let id = m.id();
    if seen.contains(&id) {
        return;
    }
    seen.push(id);
    if m.outcome.borrow().is_some() || m.status.get() == Status::Evaluating {
        return;
    }
    if m.code.has_tla {
        out.push(m.clone());
        return;
    }
    let deps: Vec<Rc<Module>> = m.deps.borrow().clone();
    for d in deps.iter() {
        gather_async(d, seen, out);
    }
}

pub fn evaluate_deferred(vm: &mut Vm, m: &Rc<Module>) -> Obj {
    let mut found = Vec::new();
    gather_async(m, &mut Vec::new(), &mut found);
    let result = vm.new_promise();
    let mut pending = Vec::new();
    for a in found.iter() {
        match evaluate(vm, a) {
            Outcome::Failed(e) => {
                vm.reject_promise(&result, e);
                return result;
            }
            Outcome::Pending(p) => pending.push(p),
            Outcome::Done => {}
        }
    }
    if pending.is_empty() {
        vm.resolve_promise(&result, Value::Undefined);
        return result;
    }
    let target = result.clone();
    wait_all(
        vm,
        pending,
        Rc::new(move |vm, res| match res {
            Ok(()) => vm.resolve_promise(&target, Value::Undefined),
            Err(e) => vm.reject_promise(&target, e),
        }),
    );
    result
}

pub fn evaluate(vm: &mut Vm, m: &Rc<Module>) -> Outcome {
    if let Some(o) = m.outcome.borrow().clone() {
        return o;
    }
    if m.status.get() == Status::Evaluating {
        return Outcome::Done;
    }
    m.status.set(Status::Evaluating);
    let deps: Vec<Rc<Module>> = m.deps.borrow().clone();
    let mut pending = Vec::new();
    for (i, d) in deps.iter().enumerate() {
        let mut gathered = Vec::new();
        if m.code.request_defer[i] {
            gather_async(d, &mut Vec::new(), &mut gathered);
        } else {
            gathered.push(d.clone());
        }
        for g in gathered.iter() {
            match evaluate(vm, g) {
                Outcome::Failed(e) => return settle(vm, m, Outcome::Failed(e)),
                Outcome::Pending(p) => pending.push(p),
                Outcome::Done => {}
            }
        }
    }
    if pending.is_empty() {
        let o = run_body(vm, m);
        return settle(vm, m, o);
    }
    let result = vm.new_promise();
    let outcome = settle(vm, m, Outcome::Pending(result.clone()));
    let (m2, r2) = (m.clone(), result.clone());
    wait_all(
        vm,
        pending,
        Rc::new(move |vm, res| match res {
            Err(e) => vm.reject_promise(&r2, e),
            Ok(()) => match run_body(vm, &m2) {
                Outcome::Done => vm.resolve_promise(&r2, Value::Undefined),
                Outcome::Failed(e) => vm.reject_promise(&r2, e),
                Outcome::Pending(q) => forward(vm, &q, &r2),
            },
        }),
    );
    outcome
}

pub fn evaluate_promise(vm: &mut Vm, m: &Rc<Module>) -> Obj {
    match evaluate(vm, m) {
        Outcome::Pending(p) => p,
        Outcome::Done => {
            let p = vm.new_promise();
            vm.resolve_promise(&p, Value::Undefined);
            p
        }
        Outcome::Failed(e) => {
            let p = vm.new_promise();
            vm.reject_promise(&p, e);
            p
        }
    }
}
