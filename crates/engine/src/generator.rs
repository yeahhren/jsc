use crate::value::View;
use crate::interp::{resume, run, Flow, Frame, Resume};
use crate::object::{Class, Obj};
use crate::value::{JsResult, Value};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;
use crate::coro::{CoRec, Step};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GenStatus {
    Start,
    Suspended,
    Running,
    Done,
}

pub struct GenState {
    pub frame: Option<Frame>,
    pub status: GenStatus,
    pub co: Option<Box<CoRec>>,
}

fn gen_object(vm: &mut Vm, f: &Obj, state: GenState) -> JsResult<Value> {
    let fallback = vm.intr.protos.get("Generator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = vm.proto_from_constructor(f, &fallback)?;
    let binding = vm.get_str(f, "prototype")?;
    let proto = match binding.view() {
        View::Obj(p) => p,
        _ => &proto,
    };
    Ok(Value::Obj(Obj::new(Some(*proto), Class::Host(Box::new(state)))))
}

pub fn start_native(vm: &mut Vm, f: &Obj, code: std::rc::Rc<crate::bytecode::FuncCode>, cenv: Option<crate::env::Env>, this: &Value, rf: crate::fast::FastFn, args: &[Value]) -> JsResult<Value> {
    let mut rec = crate::gc::root::Rooted::new(CoRec::new(code, cenv, this.clone(), *f, rf));
    let p: *mut CoRec = &mut **rec;
    match unsafe { crate::coro::run(vm, p, args)? } {
        Step::Suspend(_) | Step::Raw(_) | Step::Await(_) => {}
        Step::Done(_) => return vm.type_error("generator did not start"),
    }
    let st = GenState { frame: None, status: GenStatus::Start, co: None };
    let g = gen_object(vm, f, st)?;
    if let Some(o) = g.as_object() {
        with_state(o, |s| s.co = Some(rec.into_inner()));
    }
    Ok(g)
}

fn co_ptr(o: &Obj) -> Option<*mut CoRec> {
    with_state(o, |s| s.co.as_mut().map(|b| &mut **b as *mut CoRec)).flatten()
}

pub fn start_generator(vm: &mut Vm, f: &Obj, mut frame: Frame) -> JsResult<Value> {
    match run(vm, &mut frame)? {
        Flow::Start => {}
        _ => return vm.type_error("generator did not start"),
    }
    gen_object(vm, f, GenState { frame: Some(frame), status: GenStatus::Start, co: None })
}

pub fn start_async(vm: &mut Vm, frame: Frame) -> JsResult<Value> {
    crate::asyncfn::start_async(vm, frame)
}

pub fn start_async_generator(vm: &mut Vm, f: &Obj, frame: Frame) -> JsResult<Value> {
    crate::asyncgen::start_async_generator(vm, f, frame)
}

fn with_state<R>(o: &Obj, f: impl FnOnce(&mut GenState) -> R) -> Option<R> {
    let mut d = o.borrow_mut();
    match &mut d.class {
        Class::Host(h) => h.downcast_mut::<GenState>().map(f),
        _ => None,
    }
}

pub fn is_generator(v: &Value) -> bool {
    match v.view() {
        View::Obj(o) => with_state(o, |_| ()).is_some(),
        _ => false,
    }
}

pub fn set_next(vm: &mut Vm, f: Obj) {
    vm.gen_next = f.0.word();
}

fn state_ptr(o: &Obj) -> Option<*mut GenState> {
    let mut d = o.borrow_mut();
    match &mut d.class {
        Class::Host(h) => h.downcast_mut::<GenState>().map(|s| s as *mut GenState),
        _ => None,
    }
}

pub fn step_fast(vm: &mut Vm, iter: &Value, next_fn: &Value) -> Option<JsResult<Option<Value>>> {
    let (View::Obj(o), View::Obj(nf)) = (iter.view(), next_fn.view()) else { return None };
    if vm.gen_next != nf.0.word() {
        return None;
    }
    let sp = state_ptr(o)?;
    let (status, co) = unsafe {
        let s = &mut *sp;
        (s.status, s.co.as_mut().map(|b| &mut **b as *mut CoRec))
    };
    if let (Some(p), GenStatus::Start | GenStatus::Suspended) = (co, status) {
        unsafe { (*sp).status = GenStatus::Running };
        let r = unsafe { crate::coro::resume(vm, p, Resume::Next(Value::Undefined)) };
        o.0.barrier();
        let s = unsafe { &mut *sp };
        return Some(match r {
            Ok(Step::Suspend(v)) => {
                s.status = GenStatus::Suspended;
                Ok(Some(v))
            }
            Ok(Step::Raw(r)) => {
                s.status = GenStatus::Suspended;
                match r.view() {
                    View::Obj(ro) => match vm.get_str(ro, "done") {
                        Ok(d) if d.to_boolean() => Ok(None),
                        Ok(_) => vm.get_str(ro, "value").map(Some),
                        Err(e) => Err(e),
                    },
                    _ => vm.type_error("Iterator result is not an object"),
                }
            }
            Ok(Step::Done(_)) => {
                s.status = GenStatus::Done;
                s.co = None;
                Ok(None)
            }
            Ok(Step::Await(_)) => {
                s.status = GenStatus::Done;
                s.co = None;
                vm.type_error("unexpected suspension in generator")
            }
            Err(e) => {
                s.status = GenStatus::Done;
                s.co = None;
                Err(e)
            }
        });
    }
    let (status, frame, co) = with_state(o, |s| {
        let st = s.status;
        if matches!(st, GenStatus::Start | GenStatus::Suspended) {
            s.status = GenStatus::Running;
        }
        (st, s.frame.take(), s.co.as_mut().map(|b| &mut **b as *mut CoRec))
    })?;
    match status {
        GenStatus::Running => {
            with_state(o, |s| s.frame = frame);
            return Some(vm.type_error("Generator is already running"));
        }
        GenStatus::Done => return Some(Ok(None)),
        _ => {}
    }
    let (r, frame) = match co {
        Some(p) => (unsafe { crate::coro::resume_flow(vm, p, Resume::Next(Value::Undefined)) }, None),
        None => {
            let mut frame = frame.expect("suspended generator frame");
            let started = status != GenStatus::Start;
            (resume(vm, &mut frame, Resume::Next(Value::Undefined), started), Some(frame))
        }
    };
    Some(match r {
        Ok(Flow::Yield(v)) => {
            with_state(o, |s| {
                s.status = GenStatus::Suspended;
                s.frame = frame;
            });
            Ok(Some(v))
        }
        Ok(Flow::YieldResult(r)) => {
            with_state(o, |s| {
                s.status = GenStatus::Suspended;
                s.frame = frame;
            });
            match r.view() {
                View::Obj(ro) => match vm.get_str(ro, "done") {
                    Ok(d) if d.to_boolean() => Ok(None),
                    Ok(_) => vm.get_str(ro, "value").map(Some),
                    Err(e) => Err(e),
                },
                _ => vm.type_error("Iterator result is not an object"),
            }
        }
        Ok(Flow::Return(_)) => {
            with_state(o, |s| {
                s.status = GenStatus::Done;
                s.co = None;
            });
            Ok(None)
        }
        Ok(_) => {
            with_state(o, |s| {
                s.status = GenStatus::Done;
                s.co = None;
            });
            vm.type_error("unexpected suspension in generator")
        }
        Err(e) => {
            with_state(o, |s| {
                s.status = GenStatus::Done;
                s.co = None;
            });
            Err(e)
        }
    })
}

pub fn generator_resume(vm: &mut Vm, this: &Value, mode: Resume) -> JsResult<Value> {
    let View::Obj(o) = this.view() else {
        return vm.type_error("next method called on incompatible receiver");
    };
    let Some(sp) = state_ptr(o) else {
        return vm.type_error("next method called on incompatible receiver");
    };
    let status = unsafe { (*sp).status };
    if status == GenStatus::Running {
        return vm.type_error("Generator is already running");
    }
    let finish = move |st: GenStatus, fr: Option<Frame>| {
        let s = unsafe { &mut *sp };
        s.status = st;
        s.frame = fr;
        if st == GenStatus::Done {
            s.co = None;
        }
    };
    match (status, mode) {
        (GenStatus::Done, Resume::Next(_)) => Ok(vm.create_iter_result(Value::Undefined, true)),
        (GenStatus::Done, Resume::Return(v)) => Ok(vm.create_iter_result(v, true)),
        (GenStatus::Done, Resume::Throw(e)) => Err(e),
        (GenStatus::Start, Resume::Return(v)) => {
            finish(GenStatus::Done, None);
            Ok(vm.create_iter_result(v, true))
        }
        (GenStatus::Start, Resume::Throw(e)) => {
            finish(GenStatus::Done, None);
            Err(e)
        }
        (st, mode) => {
            let (native, frame) = unsafe {
                let s = &mut *sp;
                s.status = GenStatus::Running;
                (s.co.as_mut().map(|b| &mut **b as *mut CoRec), s.frame.take())
            };
            let (r, frame) = match native {
                Some(p) => (unsafe { crate::coro::resume_flow(vm, p, mode) }, None),
                None => {
                    let mut frame = frame.expect("suspended generator frame");
                    let started = st != GenStatus::Start;
                    (resume(vm, &mut frame, mode, started), Some(frame))
                }
            };
            o.0.barrier();
            match r {
                Ok(Flow::Yield(v)) => {
                    finish(GenStatus::Suspended, frame);
                    Ok(vm.create_iter_result(v, false))
                }
                Ok(Flow::YieldResult(r)) => {
                    finish(GenStatus::Suspended, frame);
                    Ok(r)
                }
                Ok(Flow::Return(v)) => {
                    finish(GenStatus::Done, None);
                    Ok(vm.create_iter_result(v, true))
                }
                Ok(_) => {
                    finish(GenStatus::Done, None);
                    vm.type_error("unexpected suspension in generator")
                }
                Err(e) => {
                    finish(GenStatus::Done, None);
                    Err(e)
                }
            }
        }
    }
}

impl Trace for GenState {
    fn trace(&self, t: &mut dyn Tracer) {
        self.frame.trace(t);
        if let Some(c) = &self.co {
            c.trace(t);
        }
    }
}

crate::host_traced!(GenState);
