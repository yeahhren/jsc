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
    vm.temp_roots.push(on_ok.clone());
    vm.temp_roots.push(on_err.clone());
    let promise = match vm.intrinsic_promise_ctor() {
        Some(ctor) => vm.promise_resolve(&ctor, v),
        None => {
            let p = vm.new_promise();
            vm.resolve_promise(&p, v);
            Ok(Value::Obj(p))
        }
    };
    vm.temp_roots.truncate(vm.temp_roots.len() - 2);
    match promise {
        Ok(p) if p.is_object() => vm.perform_then(p.as_object().unwrap(), Handler::Native(on_ok), Handler::Native(on_err), None),
        Ok(_) => {}
        Err(e) => vm.enqueue(job((on_err, e), |vm, (on_err, e)| on_err.call(vm, e).map(|_| ()))),
    }
}

struct AsyncCo {
    frame: RefCell<Option<Frame>>,
    rec: RefCell<Option<Box<CoRec>>>,
    promise: std::cell::Cell<Option<Obj>>,
    me: std::rc::Weak<AsyncCo>,
}

impl AsyncCo {
    fn rec_ptr(&self) -> Option<*mut CoRec> {
        self.rec.borrow_mut().as_mut().map(|b| &mut **b as *mut CoRec)
    }

    fn promise(&self, vm: &mut Vm) -> Obj {
        match self.promise.get() {
            Some(p) => p,
            None => {
                let p = vm.new_promise();
                self.promise.set(Some(p));
                p
            }
        }
    }
}

enum Out {
    Pending(Value),
    Done(Value),
    Threw(Value),
}

fn run_native(vm: &mut Vm, co: &AsyncCo, p: *mut CoRec, mode: Option<Resume>, args: &[Value]) -> Out {
    let r = unsafe {
        match mode {
            None => crate::coro::run(vm, p, args),
            Some(m) => crate::coro::resume(vm, p, m),
        }
    };
    let out = match r {
        Ok(Step::Suspend(v)) | Ok(Step::Raw(v)) | Ok(Step::Await(v)) => return Out::Pending(v),
        Ok(Step::Done(v)) => Out::Done(v),
        Err(e) => Out::Threw(e),
    };
    *co.rec.borrow_mut() = None;
    out
}

fn finish(vm: &mut Vm, co: &AsyncCo, out: Out) -> Option<Value> {
    match out {
        Out::Pending(v) => return Some(v),
        Out::Done(v) => {
            let p = co.promise(vm);
            vm.resolve_promise(&p, v)
        }
        Out::Threw(e) => {
            let p = co.promise(vm);
            vm.reject_promise(&p, e)
        }
    }
    None
}

fn step_native(vm: &mut Vm, co: &AsyncCo, p: *mut CoRec, mode: Option<Resume>, args: &[Value]) -> Option<Value> {
    let out = run_native(vm, co, p, mode, args);
    finish(vm, co, out)
}

use crate::promise::promise_intact;

pub fn start_native(vm: &mut Vm, f: &Obj, code: Rc<crate::bytecode::FuncCode>, cenv: Option<crate::env::Env>, this: &Value, rf: crate::fast::FastFn, args: &[Value], direct: bool) -> JsResult<Value> {
    let rec = CoRec::new(code, cenv, this.clone(), *f, rf);
    let co = Rc::new_cyclic(|me| AsyncCo { frame: RefCell::new(None), rec: RefCell::new(Some(rec)), promise: std::cell::Cell::new(None), me: me.clone() });
    vm.temp_roots.push(co.clone());
    let p = co.rec_ptr().unwrap();
    let out = run_native(vm, &co, p, None, args);
    vm.temp_roots.pop();
    if direct {
        if let Out::Done(v) = &out {
            if !v.is_object() && promise_intact(vm) {
                return Ok(v.clone());
            }
        }
    }
    if let Some(v) = finish(vm, &co, out) {
        co.promise(vm);
        suspend(vm, co.clone(), v);
    }
    Ok(Value::Obj(co.promise(vm)))
}

impl HandlerFn for AsyncCo {
    fn call(&self, vm: &mut Vm, v: Value) -> JsResult<Value> {
        self.resume(vm, v, false)
    }

    fn resume(&self, vm: &mut Vm, v: Value, rejected: bool) -> JsResult<Value> {
        let mode = if rejected { Resume::Throw(v) } else { Resume::Next(v) };
        let me = self.me.upgrade();
        if let Some(c) = &me {
            vm.temp_roots.push(c.clone());
        }
        let pending = match self.rec_ptr() {
            Some(p) => {
                let prev = std::mem::replace(&mut vm.inline_rec, p as usize);
                let r = step_native(vm, self, p, Some(mode), &[]);
                vm.inline_rec = prev;
                r
            }
            None => {
                let frame = self.frame.borrow_mut().take();
                match frame {
                    Some(frame) => step(vm, self, frame, Some(mode)),
                    None => None,
                }
            }
        };
        if me.is_some() {
            vm.temp_roots.pop();
        }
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
        if let Some(p) = self.promise.get() {
            p.trace(t);
        }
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
        Ok(Flow::Return(v)) => {
            let p = co.promise(vm);
            vm.resolve_promise(&p, v)
        }
        Ok(_) => {
            let e = vm.make_error(crate::vm::ErrorKind::Type, "unexpected suspension in async function");
            let p = co.promise(vm);
            vm.reject_promise(&p, e);
        }
        Err(e) => {
            let p = co.promise(vm);
            vm.reject_promise(&p, e)
        }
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
    vm.temp_roots.push(h.clone());
    let promise = match vm.intrinsic_promise_ctor() {
        Some(ctor) => vm.promise_resolve(&ctor, v),
        None => {
            let p = vm.new_promise();
            vm.resolve_promise(&p, v);
            Ok(Value::Obj(p))
        }
    };
    vm.temp_roots.pop();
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
    let co = Rc::new_cyclic(|me| AsyncCo { frame: RefCell::new(None), rec: RefCell::new(None), promise: std::cell::Cell::new(Some(promise)), me: me.clone() });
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
