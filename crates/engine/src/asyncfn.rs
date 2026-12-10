use crate::interp::{resume, run, Flow, Frame, Resume};
use crate::iter::IterRecord;
use crate::object::Obj;
use crate::gc::capture::{job, HandlerFn};
use crate::gc::trace::{Trace, Tracer};
use crate::promise::{Handler, NativeHandler};
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use crate::coro::{CoRec, Step};
use std::cell::RefCell;
use std::rc::Rc;

pub fn await_value(vm: &mut Vm, v: Value, on_ok: NativeHandler, on_err: NativeHandler) {
    let promise = match vm.intrinsic_promise_ctor() {
        Some(ctor) => vm.promise_resolve(&ctor, v),
        None => {
            let p = vm.new_promise();
            vm.resolve_promise(&p, v);
            Ok(Value::Obj(p))
        }
    };
    match promise {
        Ok(p) if p.is_object() => vm.perform_then(p.as_object().unwrap(), Handler::Native(on_ok), Handler::Native(on_err), None),
        Ok(_) => {}
        Err(e) => vm.enqueue(job((on_err, e), |vm, (on_err, e)| on_err.call(vm, e).map(|_| ()))),
    }
}

struct AsyncCo {
    frame: RefCell<Option<Frame>>,
    rec: RefCell<Option<Box<CoRec>>>,
    promise: Obj,
    me: std::rc::Weak<AsyncCo>,
}

impl AsyncCo {
    fn rec_ptr(&self) -> Option<*mut CoRec> {
        self.rec.borrow_mut().as_mut().map(|b| &mut **b as *mut CoRec)
    }
}

fn step_native(vm: &mut Vm, co: &AsyncCo, p: *mut CoRec, mode: Option<Resume>, args: &[Value]) -> Option<Value> {
    let r = unsafe {
        match mode {
            None => crate::coro::run(vm, p, args),
            Some(m) => crate::coro::resume(vm, p, m),
        }
    };
    match r {
        Ok(Step::Suspend(v)) => return Some(v),
        Ok(Step::Done(v)) => vm.resolve_promise(&co.promise, v),
        Err(e) => vm.reject_promise(&co.promise, e),
    }
    *co.rec.borrow_mut() = None;
    None
}

pub fn start_native(vm: &mut Vm, f: &Obj, code: Rc<crate::bytecode::FuncCode>, cenv: Option<crate::env::Env>, this: &Value, rf: crate::fast::FastFn, args: &[Value]) -> JsResult<Value> {
    let promise = vm.new_promise();
    let rec = CoRec::new(code, cenv, this.clone(), *f, rf);
    let co = Rc::new_cyclic(|me| AsyncCo { frame: RefCell::new(None), rec: RefCell::new(Some(rec)), promise: promise.clone(), me: me.clone() });
    vm.temp_roots.push(co.clone());
    let p = co.rec_ptr().unwrap();
    let pending = step_native(vm, &co, p, None, args);
    vm.temp_roots.pop();
    if let Some(v) = pending {
        suspend(vm, co, v);
    }
    Ok(Value::Obj(promise))
}

impl HandlerFn for AsyncCo {
    fn call(&self, vm: &mut Vm, v: Value) -> JsResult<Value> {
        self.resume(vm, v, false)
    }

    fn resume(&self, vm: &mut Vm, v: Value, rejected: bool) -> JsResult<Value> {
        let mode = if rejected { Resume::Throw(v) } else { Resume::Next(v) };
        let pending = match self.rec_ptr() {
            Some(p) => step_native(vm, self, p, Some(mode), &[]),
            None => {
                let Some(frame) = self.frame.borrow_mut().take() else {
                    return Ok(Value::Undefined);
                };
                step(vm, self, frame, Some(mode))
            }
        };
        if let Some(v) = pending {
            if let Some(co) = self.me.upgrade() {
                suspend(vm, co, v);
            }
        }
        Ok(Value::Undefined)
    }

    fn trace(&self, t: &mut dyn Tracer) {
        self.frame.trace(t);
        if let Ok(r) = self.rec.try_borrow() {
            if let Some(c) = r.as_ref() {
                c.trace(t);
            }
        }
        self.promise.trace(t);
    }
}

fn step(vm: &mut Vm, co: &AsyncCo, mut frame: Frame, mode: Option<Resume>) -> Option<Value> {
    let mut outcome = match mode {
        None => run(vm, &mut frame),
        Some(m) => resume(vm, &mut frame, m, true),
    };
    if matches!(outcome, Ok(Flow::Start)) {
        outcome = run(vm, &mut frame);
    }
    match outcome {
        Ok(Flow::Await(v)) => {
            *co.frame.borrow_mut() = Some(frame);
            return Some(v);
        }
        Ok(Flow::Return(v)) => vm.resolve_promise(&co.promise, v),
        Ok(_) => {
            let e = vm.make_error(crate::vm::ErrorKind::Type, "unexpected suspension in async function");
            vm.reject_promise(&co.promise, e);
        }
        Err(e) => vm.reject_promise(&co.promise, e),
    }
    None
}

fn suspend(vm: &mut Vm, co: Rc<AsyncCo>, v: Value) {
    let h: NativeHandler = co;
    if !v.is_object() {
        let ctx = vm.async_ctx.clone();
        vm.enqueue_in(ctx, job((h, v), |vm, (h, v)| {
            vm.temp_roots.push(h.clone());
            let r = h.resume(vm, v, false);
            vm.temp_roots.pop();
            r.map(|_| ())
        }));
        return;
    }
    let promise = match vm.intrinsic_promise_ctor() {
        Some(ctor) => vm.promise_resolve(&ctor, v),
        None => {
            let p = vm.new_promise();
            vm.resolve_promise(&p, v);
            Ok(Value::Obj(p))
        }
    };
    match promise {
        Ok(p) if p.is_object() => vm.perform_then(p.as_object().unwrap(), Handler::Resume(h.clone()), Handler::Resume(h), None),
        Ok(_) => {}
        Err(e) => vm.enqueue(job((h, e), |vm, (h, e)| {
            vm.temp_roots.push(h.clone());
            let r = h.resume(vm, e, true);
            vm.temp_roots.pop();
            r.map(|_| ())
        })),
    }
}

pub fn start_async(vm: &mut Vm, frame: Frame) -> JsResult<Value> {
    let promise = vm.new_promise();
    let co = Rc::new_cyclic(|me| AsyncCo { frame: RefCell::new(None), rec: RefCell::new(None), promise: promise.clone(), me: me.clone() });
    vm.temp_roots.push(co.clone());
    let pending = step(vm, &co, frame, None);
    vm.temp_roots.pop();
    if let Some(v) = pending {
        suspend(vm, co, v);
    }
    Ok(Value::Obj(promise))
}

pub fn get_async_iterator(vm: &mut Vm, v: &Value) -> JsResult<IterRecord> {
    let key = PropKey::Sym(vm.sym.async_iterator.clone());
    match vm.get_method(v, &key)? {
        Some(method) => vm.iterator_from_method(v, &method),
        None => {
            let rec = vm.get_iterator(v)?;
            Ok(crate::builtins::async_from_sync::wrap(vm, rec))
        }
    }
}
