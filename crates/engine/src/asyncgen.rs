use crate::value::View;
use crate::asyncfn::await_value;
use crate::interp::{resume, run, Flow, Frame, Resume};
use crate::object::{Class, Obj};
use crate::gc::capture::handler;
use crate::gc::trace::{Leaf, Trace, Tracer};
use crate::promise::NativeHandler;
use crate::value::{JsResult, Value};
use crate::vm::{ErrorKind, Vm};
use crate::coro::{CoRec, Step};
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    SuspendedStart,
    SuspendedYield,
    Executing,
    AwaitingReturn,
    Completed,
}

struct Request {
    mode: Resume,
    promise: Obj,
}

struct AsyncGenState {
    frame: Option<Frame>,
    co: Option<Box<CoRec>>,
    status: Status,
    started: bool,
    queue: VecDeque<Request>,
}

fn with_state<R>(o: &Obj, f: impl FnOnce(&mut AsyncGenState) -> R) -> Option<R> {
    let mut d = o.borrow_mut();
    match &mut d.class {
        Class::Host(h) => h.downcast_mut::<AsyncGenState>().map(f),
        _ => None,
    }
}

pub fn start_async_generator(vm: &mut Vm, f: &Obj, mut frame: Frame) -> JsResult<Value> {
    match run(vm, &mut frame)? {
        Flow::Start => {}
        _ => return vm.type_error("generator did not start"),
    }
    let fallback =
        vm.intr.protos.get("AsyncGenerator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = match vm.get_str(f, "prototype")?.view() {
        View::Obj(p) => p.clone(),
        _ => fallback,
    };
    let state =
        AsyncGenState { frame: Some(frame), co: None, status: Status::SuspendedStart, started: false, queue: VecDeque::new() };
    Ok(Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(state)))))
}

pub fn start_native(vm: &mut Vm, f: &Obj, code: std::rc::Rc<crate::bytecode::FuncCode>, cenv: Option<crate::env::Env>, this: &Value, rf: crate::fast::FastFn, args: &[Value]) -> JsResult<Value> {
    let mut rec = CoRec::new(code, cenv, this.clone(), *f, rf);
    let p: *mut CoRec = &mut *rec;
    match unsafe { crate::coro::run(vm, p, args)? } {
        Step::Suspend(_) => {}
        _ => return vm.type_error("generator did not start"),
    }
    let fallback =
        vm.intr.protos.get("AsyncGenerator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = match vm.get_str(f, "prototype")?.view() {
        View::Obj(p) => p.clone(),
        _ => fallback,
    };
    let state = AsyncGenState { frame: None, co: Some(rec), status: Status::SuspendedStart, started: false, queue: VecDeque::new() };
    Ok(Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(state)))))
}

pub fn enqueue(vm: &mut Vm, this: &Value, mode: Resume) -> Value {
    let promise = vm.new_promise();
    let gen = match this.view() {
        View::Obj(o) if with_state(o, |_| ()).is_some() => o.clone(),
        _ => {
            let e = vm.make_error(ErrorKind::Type, "AsyncGenerator method called on incompatible receiver");
            vm.reject_promise(&promise, e);
            return Value::Obj(promise);
        }
    };
    let status = with_state(&gen, |s| {
        s.queue.push_back(Request { mode, promise: promise.clone() });
        s.status
    });
    if !matches!(status, Some(Status::Executing | Status::AwaitingReturn)) {
        drain(vm, &gen);
    }
    Value::Obj(promise)
}

fn set_status(gen: &Obj, status: Status) {
    with_state(gen, |s| s.status = status);
}

fn complete_front(vm: &mut Vm, gen: &Obj, outcome: JsResult<Value>) {
    let Some(req) = with_state(gen, |s| s.queue.pop_front()).flatten() else {
        return;
    };
    match outcome {
        Ok(v) => vm.resolve_promise(&req.promise, v),
        Err(e) => vm.reject_promise(&req.promise, e),
    }
}

fn handlers(
    gen: &Obj,
    on_ok: fn(&mut Vm, &Obj, Value),
    on_err: fn(&mut Vm, &Obj, Value),
) -> (NativeHandler, NativeHandler) {
    let ok: NativeHandler = handler((gen.clone(), Leaf(on_ok)), |vm, (g, f), v| {
        (f.0)(vm, g, v);
        Ok(Value::Undefined)
    });
    let err: NativeHandler = handler((gen.clone(), Leaf(on_err)), |vm, (g, f), e| {
        (f.0)(vm, g, e);
        Ok(Value::Undefined)
    });
    (ok, err)
}

fn finish_return_ok(vm: &mut Vm, gen: &Obj, v: Value) {
    set_status(gen, Status::Completed);
    let r = vm.create_iter_result(v, true);
    complete_front(vm, gen, Ok(r));
    drain(vm, gen);
}

fn finish_return_err(vm: &mut Vm, gen: &Obj, e: Value) {
    set_status(gen, Status::Completed);
    complete_front(vm, gen, Err(e));
    drain(vm, gen);
}

fn resume_return_ok(vm: &mut Vm, gen: &Obj, v: Value) {
    run_frame(vm, gen, Resume::Return(v));
}

fn resume_throw(vm: &mut Vm, gen: &Obj, e: Value) {
    run_frame(vm, gen, Resume::Throw(e));
}

fn resume_next(vm: &mut Vm, gen: &Obj, v: Value) {
    run_frame(vm, gen, Resume::Next(v));
}

fn drain(vm: &mut Vm, gen: &Obj) {
    loop {
        let Some((status, mode)) = with_state(gen, |s| s.queue.front().map(|r| (s.status, r.mode.clone()))).flatten()
        else {
            return;
        };
        match (status, mode) {
            (Status::Executing | Status::AwaitingReturn, _) => return,
            (Status::SuspendedStart, mode) if !matches!(mode, Resume::Next(_)) => {
                set_status(gen, Status::Completed);
                with_state(gen, |s| {
                    s.frame = None;
                    s.co = None;
                });
            }
            (Status::Completed, Resume::Next(_)) => {
                let r = vm.create_iter_result(Value::Undefined, true);
                complete_front(vm, gen, Ok(r));
            }
            (Status::Completed, Resume::Throw(e)) => complete_front(vm, gen, Err(e)),
            (Status::Completed, Resume::Return(v)) => {
                set_status(gen, Status::AwaitingReturn);
                let (ok, err) = handlers(gen, finish_return_ok, finish_return_err);
                await_value(vm, v, ok, err);
                return;
            }
            (Status::SuspendedYield, Resume::Return(v)) => {
                set_status(gen, Status::Executing);
                let (ok, err) = handlers(gen, resume_return_ok, resume_throw);
                await_value(vm, v, ok, err);
                return;
            }
            (_, mode) => {
                set_status(gen, Status::Executing);
                run_frame(vm, gen, mode);
                return;
            }
        }
    }
}

fn run_native(vm: &mut Vm, gen: &Obj, p: *mut CoRec, mode: Resume) {
    let outcome = unsafe { crate::coro::resume(vm, p, mode) };
    gen.0.barrier();
    match outcome {
        Ok(Step::Await(v)) => {
            let (ok, err) = handlers(gen, resume_next, resume_throw);
            await_value(vm, v, ok, err);
        }
        Ok(Step::Suspend(v)) | Ok(Step::Raw(v)) => {
            set_status(gen, Status::SuspendedYield);
            let r = vm.create_iter_result(v, false);
            complete_front(vm, gen, Ok(r));
            drain(vm, gen);
        }
        Ok(Step::Done(v)) => {
            with_state(gen, |s| s.co = None);
            finish_return_ok(vm, gen, v);
        }
        Err(e) => {
            with_state(gen, |s| s.co = None);
            finish_return_err(vm, gen, e);
        }
    }
}

fn run_frame(vm: &mut Vm, gen: &Obj, mode: Resume) {
    if let Some(p) = with_state(gen, |s| {
        s.started = true;
        s.co.as_mut().map(|b| &mut **b as *mut CoRec)
    })
    .flatten()
    {
        run_native(vm, gen, p, mode);
        return;
    }
    let Some((Some(mut frame), started)) = with_state(gen, |s| {
        let started = s.started;
        s.started = true;
        (s.frame.take(), started)
    }) else {
        return;
    };
    let outcome = resume(vm, &mut frame, mode, started);
    match outcome {
        Ok(Flow::Await(v)) => {
            with_state(gen, |s| s.frame = Some(frame));
            let (ok, err) = handlers(gen, resume_next, resume_throw);
            await_value(vm, v, ok, err);
        }
        Ok(Flow::Yield(v)) => {
            with_state(gen, |s| s.frame = Some(frame));
            set_status(gen, Status::SuspendedYield);
            let r = vm.create_iter_result(v, false);
            complete_front(vm, gen, Ok(r));
            drain(vm, gen);
        }
        Ok(Flow::Return(v)) => finish_return_ok(vm, gen, v),
        Ok(_) => {
            let e = vm.make_error(ErrorKind::Type, "unexpected suspension in async generator");
            finish_return_err(vm, gen, e);
        }
        Err(e) => finish_return_err(vm, gen, e),
    }
}

impl Trace for Request {
    fn trace(&self, t: &mut dyn Tracer) {
        self.mode.trace(t);
        self.promise.trace(t);
    }
}

impl Trace for AsyncGenState {
    fn trace(&self, t: &mut dyn Tracer) {
        self.frame.trace(t);
        if let Some(c) = &self.co {
            c.trace(t);
        }
        self.queue.trace(t);
    }
}

crate::host_traced!(AsyncGenState);

pub fn is_async_gen(h: &dyn crate::gc::trace::HostData) -> bool {
    h.is::<AsyncGenState>()
}
