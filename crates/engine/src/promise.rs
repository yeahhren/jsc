use crate::value::View;
use crate::convert::strict_equals;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::value::{JsResult, Value};
use crate::vm::{ErrorKind, Vm};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub use crate::gc::capture::NativeHandler;
use crate::gc::capture::job;
use crate::gc::trace::{Leaf, Trace, Tracer};

#[derive(Clone)]
pub enum Handler {
    Js(Value),
    Native(NativeHandler),
    Resume(NativeHandler),
    Pass,
}

#[derive(Clone)]
pub struct Capability {
    pub promise: Value,
    pub resolve: Value,
    pub reject: Value,
}

#[derive(Clone)]
struct Reaction {
    cap: Option<Capability>,
    handler: Handler,
    ctx: Value,
}

#[derive(Clone)]
pub enum State {
    Pending,
    Fulfilled(Value),
    Rejected(Value),
}

pub struct PromiseData {
    pub state: State,
    fulfill: Vec<Reaction>,
    reject: Vec<Reaction>,
    pub handled: bool,
}

fn with_data<R>(o: &Obj, f: impl FnOnce(&mut PromiseData) -> R) -> Option<R> {
    let mut d = o.borrow_mut();
    match &mut d.class {
        Class::Host(h) => h.downcast_mut::<PromiseData>().map(f),
        _ => None,
    }
}

thread_local! {
    static CTOR_KEY: crate::property::PropKey = crate::property::PropKey::name("constructor");
}

pub fn promise_intact(vm: &Vm) -> bool {
    let (Some(pp), Some(pc)) = (vm.intr.protos.get("Promise.prototype"), vm.intr.ctors.get("Promise")) else { return false };
    let Some(p) = CTOR_KEY.with(|k| pp.get_own(k)) else { return false };
    match p.into_slot() {
        crate::property::Slot::Data(v) => matches!(v.view(), View::Obj(o) if o.ptr_eq(pc)),
        _ => false,
    }
}

pub fn fulfilled_plain(vm: &Vm, o: &Obj) -> Option<Value> {
    let pp = vm.intr.protos.get("Promise.prototype")?;
    {
        let d = o.borrow();
        if !d.proto.is_some_and(|p| p.ptr_eq(pp)) || CTOR_KEY.with(|k| d.props.get(k).is_some()) {
            return None;
        }
    }
    if !promise_intact(vm) {
        return None;
    }
    with_data(o, |d| match &d.state {
        State::Fulfilled(v) => {
            d.handled = true;
            Some(v.clone())
        }
        _ => None,
    })?
}

pub fn is_promise(v: &Value) -> bool {
    matches!(v.view(), View::Obj(o) if with_data(o, |_| ()).is_some())
}

pub fn promise_handled(o: &Obj) -> bool {
    with_data(o, |d| d.handled).unwrap_or(true)
}

pub fn promise_state(o: &Obj) -> Option<State> {
    with_data(o, |d| d.state.clone())
}

impl Vm {
    pub fn new_promise_with_proto(&mut self, proto: Obj) -> Obj {
        let data = PromiseData { state: State::Pending, fulfill: Vec::new(), reject: Vec::new(), handled: false };
        Obj::new(Some(proto), Class::Host(Box::new(data)))
    }

    pub fn new_promise(&mut self) -> Obj {
        let proto =
            self.intr.protos.get("Promise.prototype").cloned().unwrap_or_else(|| self.intr.object_proto.clone());
        self.new_promise_with_proto(proto)
    }

    fn settle(&mut self, p: &Obj, state: State) {
        let value = match &state {
            State::Fulfilled(v) | State::Rejected(v) => v.clone(),
            State::Pending => return,
        };
        let rejected = matches!(state, State::Rejected(_));
        let reactions = with_data(p, |d| {
            if !matches!(d.state, State::Pending) {
                return None;
            }
            let rs = if rejected { std::mem::take(&mut d.reject) } else { std::mem::take(&mut d.fulfill) };
            d.fulfill.clear();
            d.reject.clear();
            d.state = state;
            Some(rs)
        })
        .flatten();
        let fresh = reactions.is_some();
        let had_reactions = reactions.as_ref().is_some_and(|r| !r.is_empty());
        for r in reactions.unwrap_or_default() {
            self.enqueue_reaction(r, value.clone(), rejected);
        }
        if fresh && rejected && !had_reactions && !with_data(p, |d| d.handled).unwrap_or(true) {
            self.host.track_rejection(p.clone());
        }
    }

    fn enqueue_reaction(&mut self, r: Reaction, arg: Value, rejected: bool) {
        let ctx = r.ctx.clone();
        self.enqueue_in(ctx, job((r, arg, Leaf(rejected)), |vm, (r, arg, rejected)| vm.run_reaction(r, arg, rejected.0)));
    }

    fn run_reaction(&mut self, r: Reaction, value: Value, rejected: bool) -> JsResult<()> {
        let result = match &r.handler {
            Handler::Pass => {
                if rejected {
                    Err(value)
                } else {
                    Ok(value)
                }
            }
            Handler::Js(f) => self.call(f, &Value::Undefined, &[value]),
            Handler::Native(f) => {
                self.temp_roots.push(f.clone());
                let out = f.call(self, value);
                self.temp_roots.pop();
                out
            }
            Handler::Resume(f) => {
                self.temp_roots.push(f.clone());
                let out = f.resume(self, value, rejected);
                self.temp_roots.pop();
                out
            }
        };
        let Some(cap) = r.cap else {
            return Ok(());
        };
        match result {
            Ok(v) => self.call(&cap.resolve, &Value::Undefined, &[v]).map(|_| ()),
            Err(e) => self.call(&cap.reject, &Value::Undefined, &[e]).map(|_| ()),
        }
    }

    pub fn fulfill_promise(&mut self, p: &Obj, v: Value) {
        self.settle(p, State::Fulfilled(v));
    }

    pub fn reject_promise(&mut self, p: &Obj, e: Value) {
        self.settle(p, State::Rejected(e));
    }

    pub fn resolve_promise(&mut self, p: &Obj, resolution: Value) {
        let View::Obj(r) = (&resolution).view() else {
            return self.fulfill_promise(p, resolution);
        };
        if r.ptr_eq(p) {
            let e = self.make_error(ErrorKind::Type, "Chaining cycle detected for promise");
            return self.reject_promise(p, e);
        }
        match self.get_str(r, "then") {
            Err(e) => self.reject_promise(p, e),
            Ok(then) if then.is_callable() => {
                let target = p.clone();
                let thenable = resolution.clone();
                self.enqueue(job((target, then, thenable), |vm, (target, then, thenable)| {
                    let (resolve, reject) = vm.resolving_functions(&target);
                    let args = [Value::Obj(resolve), Value::Obj(reject.clone())];
                    if let Err(e) = vm.call(&then, &thenable, &args) {
                        vm.call_obj(&reject, &Value::Undefined, &[e])?;
                    }
                    Ok(())
                }));
            }
            Ok(_) => self.fulfill_promise(p, resolution),
        }
    }

    pub fn resolving_functions(&mut self, p: &Obj) -> (Obj, Obj) {
        let done = Rc::new(Cell::new(false));
        let (p1, d1) = (p.clone(), done.clone());
        let resolve = self.native_fn_rooted("", 1, Rc::new(p.clone()), move |vm, _, args, _| {
            if !d1.replace(true) {
                vm.resolve_promise(&p1, arg(args, 0));
            }
            Ok(Value::Undefined)
        });
        let (p2, d2) = (p.clone(), done);
        let reject = self.native_fn_rooted("", 1, Rc::new(p.clone()), move |vm, _, args, _| {
            if !d2.replace(true) {
                vm.reject_promise(&p2, arg(args, 0));
            }
            Ok(Value::Undefined)
        });
        (resolve, reject)
    }

    pub fn perform_then(&mut self, p: &Obj, on_fulfilled: Handler, on_rejected: Handler, cap: Option<Capability>) {
        let ctx = self.async_ctx.clone();
        let fr = Reaction { cap: cap.clone(), handler: on_fulfilled, ctx: ctx.clone() };
        let rr = Reaction { cap, handler: on_rejected, ctx };
        let ready = with_data(p, |d| {
            d.handled = true;
            match &d.state {
                State::Pending => {
                    d.fulfill.push(fr);
                    d.reject.push(rr);
                    None
                }
                State::Fulfilled(v) => Some((fr, v.clone(), false)),
                State::Rejected(v) => Some((rr, v.clone(), true)),
            }
        })
        .flatten();
        if let Some((r, v, rejected)) = ready {
            self.enqueue_reaction(r, v, rejected);
        }
    }

    pub fn new_capability(&mut self, c: &Value) -> JsResult<Capability> {
        let intrinsic = self.intr.ctors.get("Promise").cloned();
        if let (Some(ic), View::Obj(co)) = (&intrinsic, c.view()) {
            if ic.ptr_eq(co) {
                let p = self.new_promise();
                let (resolve, reject) = self.resolving_functions(&p);
                return Ok(Capability {
                    promise: Value::Obj(p),
                    resolve: Value::Obj(resolve),
                    reject: Value::Obj(reject),
                });
            }
        }
        if !matches!(c.view(), View::Obj(o) if o.is_constructor()) {
            return self.type_error("Promise capability constructor is not a constructor");
        }
        let slots: Rc<RefCell<(Value, Value)>> = Rc::new(RefCell::new((Value::Undefined, Value::Undefined)));
        let captured = slots.clone();
        let executor = self.native_fn_rooted("", 2, slots.clone(), move |vm, _, args, _| {
            let mut s = captured.borrow_mut();
            if !s.0.is_undefined() || !s.1.is_undefined() {
                return vm.type_error("Promise executor has already been invoked");
            }
            s.0 = arg(args, 0);
            s.1 = arg(args, 1);
            Ok(Value::Undefined)
        });
        let promise = self.construct(c, &[Value::Obj(executor)], None)?;
        let (resolve, reject) = slots.borrow().clone();
        if !resolve.is_callable() || !reject.is_callable() {
            return self.type_error("Promise resolve or reject function is not callable");
        }
        Ok(Capability { promise, resolve, reject })
    }

    pub fn promise_resolve(&mut self, c: &Value, x: Value) -> JsResult<Value> {
        if let View::Obj(o) = (&x).view() {
            if is_promise(&x) {
                let ctor = self.get_str(o, "constructor")?;
                if strict_equals(&ctor, c) {
                    return Ok(x);
                }
            }
        }
        if let (Some(ic), View::Obj(co)) = (self.intr.ctors.get("Promise"), c.view()) {
            if ic.ptr_eq(co) {
                let p = self.new_promise();
                self.resolve_promise(&p, x);
                return Ok(Value::Obj(p));
            }
        }
        let cap = self.new_capability(c)?;
        self.call(&cap.resolve, &Value::Undefined, &[x])?;
        Ok(cap.promise)
    }

    pub fn intrinsic_promise_ctor(&self) -> Option<Value> {
        self.intr.ctors.get("Promise").map(|o| Value::Obj(o.clone()))
    }
}

impl Trace for Reaction {
    fn trace(&self, t: &mut dyn Tracer) {
        self.cap.trace(t);
        self.handler.trace(t);
        self.ctx.trace(t);
    }
}

impl Trace for PromiseData {
    fn trace(&self, t: &mut dyn Tracer) {
        self.state.trace(t);
        self.fulfill.iter().for_each(|r| r.trace(t));
        self.reject.iter().for_each(|r| r.trace(t));
    }
}

crate::host_traced!(PromiseData);
