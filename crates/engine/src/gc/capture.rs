use crate::gc::trace::{Trace, Tracer};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

pub trait JobFn {
    fn run(self: Box<Self>, vm: &mut Vm) -> JsResult<()>;
    fn trace(&self, t: &mut dyn Tracer);
}

struct JobCap<C, F> {
    cap: C,
    f: F,
}

impl<C: Trace, F: FnOnce(&mut Vm, C) -> JsResult<()>> JobFn for JobCap<C, F> {
    fn run(self: Box<Self>, vm: &mut Vm) -> JsResult<()> {
        let JobCap { cap, f } = *self;
        f(vm, cap)
    }

    fn trace(&self, t: &mut dyn Tracer) {
        self.cap.trace(t);
    }
}

pub type Job = Box<dyn JobFn>;

pub fn job<C: Trace + 'static, F: FnOnce(&mut Vm, C) -> JsResult<()> + 'static>(cap: C, f: F) -> Job {
    Box::new(JobCap { cap, f })
}

pub trait HandlerFn {
    fn call(&self, vm: &mut Vm, v: Value) -> JsResult<Value>;
    fn trace(&self, t: &mut dyn Tracer);
    fn resume(&self, vm: &mut Vm, v: Value, rejected: bool) -> JsResult<Value> {
        if rejected {
            Err(v)
        } else {
            self.call(vm, v)
        }
    }
}

struct HandlerCap<C, F> {
    cap: C,
    f: F,
}

impl<C: Trace, F: Fn(&mut Vm, &C, Value) -> JsResult<Value>> HandlerFn for HandlerCap<C, F> {
    fn call(&self, vm: &mut Vm, v: Value) -> JsResult<Value> {
        (self.f)(vm, &self.cap, v)
    }

    fn trace(&self, t: &mut dyn Tracer) {
        self.cap.trace(t);
    }
}

pub type NativeHandler = Rc<dyn HandlerFn>;

pub fn handler<C: Trace + 'static, F: Fn(&mut Vm, &C, Value) -> JsResult<Value> + 'static>(cap: C, f: F) -> NativeHandler {
    Rc::new(HandlerCap { cap, f })
}

pub trait ContFn {
    fn call(&self, vm: &mut Vm, r: Result<(), Value>);
    fn trace(&self, t: &mut dyn Tracer);
}

struct ContCap<C, F> {
    cap: C,
    f: F,
}

impl<C: Trace, F: Fn(&mut Vm, &C, Result<(), Value>)> ContFn for ContCap<C, F> {
    fn call(&self, vm: &mut Vm, r: Result<(), Value>) {
        (self.f)(vm, &self.cap, r)
    }

    fn trace(&self, t: &mut dyn Tracer) {
        self.cap.trace(t);
    }
}

pub type Continuation = Rc<dyn ContFn>;

pub fn continuation<C: Trace + 'static, F: Fn(&mut Vm, &C, Result<(), Value>) + 'static>(cap: C, f: F) -> Continuation {
    Rc::new(ContCap { cap, f })
}

impl Trace for dyn JobFn {
    fn trace(&self, t: &mut dyn Tracer) {
        JobFn::trace(self, t)
    }
}

impl Trace for dyn HandlerFn {
    fn trace(&self, t: &mut dyn Tracer) {
        HandlerFn::trace(self, t)
    }
}

impl Trace for dyn ContFn {
    fn trace(&self, t: &mut dyn Tracer) {
        ContFn::trace(self, t)
    }
}
