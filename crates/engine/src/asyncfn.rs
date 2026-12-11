use crate::interp::{resume, run, Flow, Frame, Resume};
use crate::iter::IterRecord;
use crate::object::Obj;
use crate::gc::capture::HandlerFn;
use crate::gc::trace::{Trace, Tracer};
use crate::promise::{Handler, NativeHandler, Reaction, Target};
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use crate::coro::{CoRec, Step};
use std::cell::RefCell;
use std::rc::Rc;

pub fn await_value(vm: &mut Vm, v: Value, on_ok: NativeHandler, on_err: NativeHandler) {
    vm.await_reaction(v, Reaction::Then(Handler::Native(on_ok), Handler::Native(on_err), Target::None));
}

struct AsyncCo {
    frame: RefCell<Option<Frame>>,
    rec: RefCell<Option<CoRec>>,
    promise: std::cell::Cell<Option<Obj>>,
    me: std::rc::Weak<AsyncCo>,
}

impl AsyncCo {
    fn rec_ptr(&self) -> Option<*mut CoRec> {
        self.rec.borrow_mut().as_mut().map(|b| b as *mut CoRec)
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
    let mut rec = CoRec::make(code, cenv, this.clone(), *f, rf);
    let p: *mut CoRec = &mut rec;
    let r = {
        let _held = unsafe { crate::gc::root::Held::new(p as *const dyn Trace) };
        unsafe { crate::coro::run(vm, p, args) }
    };
    let out = match r {
        Ok(Step::Suspend(v)) | Ok(Step::Raw(v)) | Ok(Step::Await(v)) => Out::Pending(v),
        Ok(Step::Done(v)) => Out::Done(v),
        Err(e) => Out::Threw(e),
    };
    match out {
        Out::Pending(v) => {
            rec.unlist();
            let co = Rc::new_cyclic(|me| AsyncCo { frame: RefCell::new(None), rec: RefCell::new(Some(rec)), promise: std::cell::Cell::new(None), me: me.clone() });
            if let Some(r) = co.rec.borrow_mut().as_mut() {
                r.relist();
            }
            vm.temp_roots.push(co.clone());
            let p = co.promise(vm);
            vm.temp_roots.pop();
            suspend(vm, co, v);
            Ok(Value::Obj(p))
        }
        Out::Done(v) => {
            drop(rec);
            if direct && !v.is_object() && promise_intact(vm) {
                return Ok(v);
            }
            let p = vm.new_promise();
            vm.resolve_promise(&p, v);
            Ok(Value::Obj(p))
        }
        Out::Threw(e) => {
            drop(rec);
            let p = vm.new_promise();
            vm.reject_promise(&p, e);
            Ok(Value::Obj(p))
        }
    }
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
    vm.await_reaction(v, Reaction::Await(co));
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
