use crate::value::View;
use crate::interp::{resume, run, Flow, Frame, Resume};
use crate::object::{Class, Obj};
use crate::value::{JsResult, Value};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;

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
}

pub fn start_generator(vm: &mut Vm, f: &Obj, mut frame: Frame) -> JsResult<Value> {
    match run(vm, &mut frame)? {
        Flow::Start => {}
        _ => return vm.type_error("generator did not start"),
    }
    let fallback = vm.intr.protos.get("Generator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = vm.proto_from_constructor(f, &fallback)?;
    let binding = vm.get_str(f, "prototype")?;
    let proto = match binding.view() {
        View::Obj(p) => p,
        _ => &proto,
    };
    let state = GenState { frame: Some(frame), status: GenStatus::Start };
    Ok(Value::Obj(Obj::new(Some(*proto), Class::Host(Box::new(state)))))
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

pub fn step_fast(vm: &mut Vm, iter: &Value, next_fn: &Value) -> Option<JsResult<Option<Value>>> {
    let (View::Obj(o), View::Obj(nf)) = (iter.view(), next_fn.view()) else { return None };
    if !vm.intr.protos.get("Generator.next")?.ptr_eq(nf) {
        return None;
    }
    let (status, frame) = with_state(o, |s| (s.status, s.frame.take()))?;
    match status {
        GenStatus::Running => {
            with_state(o, |s| s.frame = frame);
            return Some(vm.type_error("Generator is already running"));
        }
        GenStatus::Done => return Some(Ok(None)),
        _ => {}
    }
    let mut frame = frame.expect("suspended generator frame");
    with_state(o, |s| s.status = GenStatus::Running);
    let started = status != GenStatus::Start;
    let r = resume(vm, &mut frame, Resume::Next(Value::Undefined), started);
    Some(match r {
        Ok(Flow::Yield(v)) => {
            with_state(o, |s| {
                s.status = GenStatus::Suspended;
                s.frame = Some(frame);
            });
            Ok(Some(v))
        }
        Ok(Flow::YieldResult(r)) => {
            with_state(o, |s| {
                s.status = GenStatus::Suspended;
                s.frame = Some(frame);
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
            with_state(o, |s| s.status = GenStatus::Done);
            Ok(None)
        }
        Ok(_) => {
            with_state(o, |s| s.status = GenStatus::Done);
            vm.type_error("unexpected suspension in generator")
        }
        Err(e) => {
            with_state(o, |s| s.status = GenStatus::Done);
            Err(e)
        }
    })
}

pub fn generator_resume(vm: &mut Vm, this: &Value, mode: Resume) -> JsResult<Value> {
    let View::Obj(o) = this.view() else {
        return vm.type_error("next method called on incompatible receiver");
    };
    let Some((status, frame)) = with_state(o, |s| (s.status, s.frame.take())) else {
        return vm.type_error("next method called on incompatible receiver");
    };
    if status == GenStatus::Running {
        return vm.type_error("Generator is already running");
    }
    let set = |st: GenStatus, fr: Option<Frame>| {
        with_state(o, |s| {
            s.status = st;
            s.frame = fr;
        });
    };
    match (status, mode) {
        (GenStatus::Done, Resume::Next(_)) => Ok(vm.create_iter_result(Value::Undefined, true)),
        (GenStatus::Done, Resume::Return(v)) => Ok(vm.create_iter_result(v, true)),
        (GenStatus::Done, Resume::Throw(e)) => Err(e),
        (GenStatus::Start, Resume::Return(v)) => {
            set(GenStatus::Done, None);
            Ok(vm.create_iter_result(v, true))
        }
        (GenStatus::Start, Resume::Throw(e)) => {
            set(GenStatus::Done, None);
            Err(e)
        }
        (st, mode) => {
            let mut frame = frame.expect("suspended generator frame");
            set(GenStatus::Running, None);
            let started = st != GenStatus::Start;
            match resume(vm, &mut frame, mode, started) {
                Ok(Flow::Yield(v)) => {
                    set(GenStatus::Suspended, Some(frame));
                    Ok(vm.create_iter_result(v, false))
                }
                Ok(Flow::YieldResult(r)) => {
                    set(GenStatus::Suspended, Some(frame));
                    Ok(r)
                }
                Ok(Flow::Return(v)) => {
                    set(GenStatus::Done, None);
                    Ok(vm.create_iter_result(v, true))
                }
                Ok(_) => {
                    set(GenStatus::Done, None);
                    vm.type_error("unexpected suspension in generator")
                }
                Err(e) => {
                    set(GenStatus::Done, None);
                    Err(e)
                }
            }
        }
    }
}

impl Trace for GenState {
    fn trace(&self, t: &mut dyn Tracer) {
        self.frame.trace(t);
    }
}

crate::host_traced!(GenState);
