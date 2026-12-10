use crate::convert::strict_equals;
use crate::gc::capture::{HandlerFn, Job};
use crate::gc::trace::{Trace, Tracer};
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{PropKey, Slot};
use crate::value::{JsResult, Value, View};
use crate::vm::{ErrorKind, Vm};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

pub use crate::gc::capture::NativeHandler;
use crate::builtins::promise::Combine;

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

pub enum Target {
    None,
    Promise(Obj),
    Cap(Capability),
}

pub enum Reaction {
    Then(Handler, Handler, Target),
    Await(NativeHandler),
    Forward(Obj),
    Combine(Rc<Combine>, u32),
}

pub enum Micro {
    React(Reaction, Value, bool),
    Adopt(Obj, Obj, Obj),
    Thenable(Obj, Value, Value),
    Call(Value),
    Boxed(Job),
}

struct Entry {
    r: Reaction,
    ctx: Value,
}

#[derive(Default)]
enum List {
    #[default]
    Empty,
    One(Entry),
    Many(Vec<Entry>),
}

impl List {
    #[inline]
    fn push(&mut self, e: Entry) {
        match self {
            List::Empty => *self = List::One(e),
            List::Many(v) => v.push(e),
            List::One(_) => {
                let List::One(a) = std::mem::take(self) else { unreachable!() };
                let mut v = Vec::with_capacity(4);
                v.push(a);
                v.push(e);
                *self = List::Many(v);
            }
        }
    }
}

#[derive(Clone)]
pub enum State {
    Pending,
    Fulfilled(Value),
    Rejected(Value),
}

pub struct PromiseData {
    pub state: State,
    list: List,
    pub handled: bool,
    lo: Cell<u32>,
}

impl PromiseData {
    #[inline]
    pub fn new() -> PromiseData {
        PromiseData { state: State::Pending, list: List::Empty, handled: false, lo: Cell::new(0) }
    }
}

impl Default for PromiseData {
    fn default() -> Self {
        PromiseData::new()
    }
}

#[derive(Default)]
pub struct PromiseIntr {
    pub proto: Option<Obj>,
    pub ctor: Option<Obj>,
    pub then: Option<Obj>,
    pub resolve: Option<Obj>,
    pub species: Option<Obj>,
    checked: Cell<u32>,
    ok: Cell<bool>,
    nothen: Cell<bool>,
}

static EPOCH: AtomicU32 = AtomicU32::new(1);

thread_local! {
    static RESOLVER_SHAPE: Rc<crate::shape::Shape> = crate::shape::Shape::root().add(&PropKey::name("length")).add(&PropKey::name("name"));
    static THEN_KEY: PropKey = PropKey::name("then");
    static CTOR_KEY: PropKey = PropKey::name("constructor");
}

#[inline]
pub fn then_key() -> PropKey {
    THEN_KEY.with(|k| k.clone())
}

#[inline]
fn ctor_key() -> PropKey {
    CTOR_KEY.with(|k| k.clone())
}

pub fn touch() {
    let n = EPOCH.load(Ordering::Relaxed).wrapping_add(1).max(1);
    EPOCH.store(n, Ordering::Relaxed);
}

fn data_prop(o: &Obj, key: &PropKey) -> Option<Value> {
    match o.get_own(key)?.into_slot() {
        Slot::Data(v) => Some(v),
        Slot::Accessor(_) => None,
    }
}

fn same(v: Option<Value>, f: &Obj) -> bool {
    matches!(v.as_ref().map(|v| v.view()), Some(View::Obj(o)) if o.ptr_eq(f))
}

impl PromiseIntr {
    fn compute(&self, vm: &Vm) -> bool {
        let (Some(proto), Some(ctor), Some(then), Some(resolve), Some(species)) = (&self.proto, &self.ctor, &self.then, &self.resolve, &self.species) else {
            return false;
        };
        if !same(data_prop(proto, &PropKey::name("then")), then) || !same(data_prop(proto, &PropKey::name("constructor")), ctor) {
            return false;
        }
        if !same(data_prop(ctor, &PropKey::name("resolve")), resolve) {
            return false;
        }
        match ctor.get_own(&PropKey::Sym(vm.sym.species.clone())).map(|p| p.into_slot()) {
            Some(Slot::Accessor(a)) => a.get.as_ref().is_some_and(|g| g.ptr_eq(species)),
            _ => false,
        }
    }
}

impl Trace for PromiseIntr {
    fn trace(&self, t: &mut dyn Tracer) {
        self.proto.trace(t);
        self.ctor.trace(t);
        self.then.trace(t);
        self.resolve.trace(t);
        self.species.trace(t);
    }
}

#[inline]
fn with_data<R>(o: &Obj, f: impl FnOnce(&mut PromiseData) -> R) -> Option<R> {
    let mut d = o.borrow_mut();
    match &mut d.class {
        Class::Promise(p) => Some(f(p)),
        _ => None,
    }
}

pub fn promise_intact(vm: &Vm) -> bool {
    vm.promise_ok()
}

pub fn fulfilled_plain(vm: &Vm, o: &Obj) -> Option<Value> {
    if !vm.plain_promise(o) {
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

#[inline]
pub fn is_promise(v: &Value) -> bool {
    matches!(v.view(), View::Obj(o) if is_promise_obj(o))
}

#[inline]
pub fn is_promise_obj(o: &Obj) -> bool {
    matches!(o.borrow().class, Class::Promise(_))
}

pub fn promise_handled(o: &Obj) -> bool {
    match &o.borrow().class {
        Class::Promise(d) => d.handled,
        _ => true,
    }
}

pub fn promise_state(o: &Obj) -> Option<State> {
    match &o.borrow().class {
        Class::Promise(d) => Some(d.state.clone()),
        _ => None,
    }
}

impl Vm {
    #[inline]
    pub fn promise_ok(&self) -> bool {
        let pi = &self.intr.promise;
        let e = EPOCH.load(Ordering::Relaxed);
        if pi.checked.get() == e {
            return pi.ok.get();
        }
        self.promise_recheck(e)
    }

    #[cold]
    fn promise_recheck(&self, e: u32) -> bool {
        let pi = &self.intr.promise;
        let ok = pi.compute(self);
        let key = then_key();
        let op = &self.intr.object_proto;
        let ap = &self.intr.array_proto;
        let nothen = op.borrow().proto.is_none()
            && op.borrow().props.get(&key).is_none()
            && ap.borrow().props.get(&key).is_none()
            && matches!(&ap.borrow().proto, Some(p) if p.ptr_eq(op));
        pi.checked.set(e);
        pi.ok.set(ok);
        pi.nothen.set(nothen);
        ok
    }

    #[inline]
    fn no_inherited_then(&self) -> bool {
        let pi = &self.intr.promise;
        if pi.checked.get() != EPOCH.load(Ordering::Relaxed) {
            self.promise_recheck(EPOCH.load(Ordering::Relaxed));
        }
        pi.nothen.get()
    }

    #[inline]
    pub fn then_of(&mut self, o: &Obj) -> JsResult<Value> {
        if self.no_inherited_then() {
            let b = o.borrow();
            let shallow = match &b.proto {
                Some(p) => p.ptr_eq(&self.intr.object_proto) || p.ptr_eq(&self.intr.array_proto),
                None => true,
            };
            if shallow && matches!(b.class, Class::Ordinary | Class::Array) {
                let absent = THEN_KEY.with(|k| b.props.get(k).is_none());
                if absent {
                    return Ok(Value::Undefined);
                }
            }
        }
        self.get(o, &then_key())
    }

    #[inline]
    pub fn plain_promise(&self, o: &Obj) -> bool {
        let plain = {
            let b = o.borrow();
            matches!(b.class, Class::Promise(_))
                && b.props.named_count() == 0
                && matches!((&b.proto, &self.intr.promise.proto), (Some(a), Some(p)) if a.ptr_eq(p))
        };
        plain && self.promise_ok()
    }

    #[inline]
    pub fn is_promise_ctor(&self, c: &Value) -> bool {
        matches!((c.view(), &self.intr.promise.ctor), (View::Obj(o), Some(k)) if o.ptr_eq(k))
    }

    pub fn new_promise_with_proto(&mut self, proto: Obj) -> Obj {
        Obj::new(Some(proto), Class::Promise(Box::new(PromiseData::new())))
    }

    #[inline]
    pub fn new_promise(&mut self) -> Obj {
        let proto = match &self.intr.promise.proto {
            Some(p) => *p,
            None => self.intr.object_proto,
        };
        self.new_promise_with_proto(proto)
    }

    fn settle(&mut self, p: &Obj, value: Value, rejected: bool) {
        let (list, track) = {
            let mut b = p.borrow_mut();
            let Class::Promise(d) = &mut b.class else { return };
            if !matches!(d.state, State::Pending) {
                return;
            }
            d.state = if rejected { State::Rejected(value.clone()) } else { State::Fulfilled(value.clone()) };
            d.lo.set(0);
            (std::mem::take(&mut d.list), rejected && !d.handled)
        };
        match list {
            List::Empty => {}
            List::One(e) => self.jobs.push_back((e.ctx, Micro::React(e.r, value, rejected))),
            List::Many(v) => {
                for e in v {
                    self.jobs.push_back((e.ctx, Micro::React(e.r, value.clone(), rejected)));
                }
            }
        }
        if track {
            self.host.track_rejection(*p);
        }
    }

    pub fn run_micro(&mut self, m: Micro) -> JsResult<()> {
        match m {
            Micro::React(r, v, rejected) => self.run_reaction(r, v, rejected),
            Micro::Adopt(target, src, then) => self.run_adopt(target, src, then),
            Micro::Thenable(target, then, thenable) => self.run_thenable(target, then, thenable),
            Micro::Call(f) => {
                if let Err(e) = self.call(&f, &Value::Undefined, &[]) {
                    self.stash_error(e);
                }
                Ok(())
            }
            Micro::Boxed(j) => j.run(self),
        }
    }

    #[inline]
    fn call_handler(&mut self, h: NativeHandler, v: Value, rejected: bool, resume: bool) -> JsResult<Value> {
        let hp: *const dyn HandlerFn = &*h;
        self.temp_roots.push(h);
        let out = unsafe {
            if resume {
                (*hp).resume(self, v, rejected)
            } else {
                (*hp).call(self, v)
            }
        };
        self.temp_roots.pop();
        out
    }

    fn run_reaction(&mut self, r: Reaction, v: Value, rejected: bool) -> JsResult<()> {
        match r {
            Reaction::Await(h) => self.call_handler(h, v, rejected, true).map(|_| ()),
            Reaction::Forward(t) => {
                if rejected {
                    self.settle(&t, v, true);
                } else {
                    self.resolve_promise(&t, v);
                }
                Ok(())
            }
            Reaction::Combine(c, i) => crate::builtins::promise::combine_step(self, c, i, v, rejected),
            Reaction::Then(ok, err, target) => {
                let h = if rejected { err } else { ok };
                let result = match h {
                    Handler::Pass => {
                        if rejected {
                            Err(v)
                        } else {
                            Ok(v)
                        }
                    }
                    Handler::Js(f) => self.call(&f, &Value::Undefined, &[v]),
                    Handler::Native(f) => self.call_handler(f, v, rejected, false),
                    Handler::Resume(f) => self.call_handler(f, v, rejected, true),
                };
                match target {
                    Target::None => Ok(()),
                    Target::Promise(d) => {
                        match result {
                            Ok(x) => self.resolve_promise(&d, x),
                            Err(e) => self.settle(&d, e, true),
                        }
                        Ok(())
                    }
                    Target::Cap(cap) => match result {
                        Ok(x) => self.call(&cap.resolve, &Value::Undefined, &[x]).map(|_| ()),
                        Err(e) => self.call(&cap.reject, &Value::Undefined, &[e]).map(|_| ()),
                    },
                }
            }
        }
    }

    fn run_adopt(&mut self, target: Obj, src: Obj, then: Obj) -> JsResult<()> {
        if self.intr.promise.then.is_some_and(|t| t.ptr_eq(&then)) && self.plain_promise(&src) {
            self.perform_raw(&src, Reaction::Forward(target));
            return Ok(());
        }
        self.run_thenable(target, Value::Obj(then), Value::Obj(src))
    }

    fn run_thenable(&mut self, target: Obj, then: Value, thenable: Value) -> JsResult<()> {
        let (resolve, reject) = self.resolving_functions(&target);
        if let Err(e) = self.call(&then, &thenable, &[Value::Obj(resolve), Value::Obj(reject)]) {
            self.call_obj(&reject, &Value::Undefined, &[e])?;
        }
        Ok(())
    }

    pub fn fulfill_promise(&mut self, p: &Obj, v: Value) {
        self.settle(p, v, false);
    }

    pub fn reject_promise(&mut self, p: &Obj, e: Value) {
        self.settle(p, e, true);
    }

    pub fn resolve_promise(&mut self, p: &Obj, resolution: Value) {
        let r = match resolution.view() {
            View::Obj(r) => *r,
            _ => return self.settle(p, resolution, false),
        };
        if r.ptr_eq(p) {
            let e = self.make_error(ErrorKind::Type, "Chaining cycle detected for promise");
            return self.settle(p, e, true);
        }
        if self.plain_promise(&r) {
            if let Some(then) = self.intr.promise.then {
                let ctx = self.async_ctx.clone();
                self.jobs.push_back((ctx, Micro::Adopt(*p, r, then)));
                return;
            }
        }
        match self.then_of(&r) {
            Err(e) => self.settle(p, e, true),
            Ok(then) if then.is_callable() => {
                let ctx = self.async_ctx.clone();
                let m = match then.view() {
                    View::Obj(f) if is_promise_obj(&r) && self.intr.promise.then.is_some_and(|t| t.ptr_eq(f)) => Micro::Adopt(*p, r, *f),
                    _ => Micro::Thenable(*p, then, resolution),
                };
                self.jobs.push_back((ctx, m));
            }
            Ok(_) => self.settle(p, resolution, false),
        }
    }

    pub fn resolving_functions(&mut self, p: &Obj) -> (Obj, Obj) {
        let st = Rc::new(Resolving { p: *p, done: Cell::new(false) });
        let resolve = self.resolver_fn(st.clone(), false);
        let reject = self.resolver_fn(st, true);
        (resolve, reject)
    }

    fn resolver_fn(&mut self, st: Rc<Resolving>, rejects: bool) -> Obj {
        let s = st.clone();
        let call: crate::object::NativeFn = Rc::new(move |vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>| {
            if !s.done.replace(true) {
                vm.native_depth += 1;
                let p = s.p;
                if rejects {
                    vm.settle(&p, arg(args, 0), true);
                } else {
                    vm.resolve_promise(&p, arg(args, 0));
                }
                vm.native_depth -= 1;
            }
            Ok(Value::Undefined)
        });
        let kind = crate::object::FuncKind::Native(crate::object::NativeFunc {
            call,
            constructor: false,
            realm: self.realm,
            html_dda: false,
            intr: Default::default(),
            fast: Default::default(),
            roots: Some(st),
        });
        let f = Obj::new(Some(self.intr.function_proto), Class::Function(Box::new(kind)));
        RESOLVER_SHAPE.with(|sh| {
            f.borrow_mut().props.init_shaped(sh, [
                crate::property::Prop::data(Value::Num(1.0), crate::property::CONFIGURABLE),
                crate::property::Prop::data(Value::Str(crate::string::JsStr::empty()), crate::property::CONFIGURABLE),
            ])
        });
        f
    }

    pub fn perform_raw(&mut self, p: &Obj, r: Reaction) {
        let ctx = self.async_ctx.clone();
        let (v, rejected) = {
            let mut b = p.borrow_mut();
            let Class::Promise(d) = &mut b.class else { return };
            d.handled = true;
            match &d.state {
                State::Pending => {
                    d.list.push(Entry { r, ctx });
                    return;
                }
                State::Fulfilled(v) => (v.clone(), false),
                State::Rejected(v) => (v.clone(), true),
            }
        };
        self.jobs.push_back((ctx, Micro::React(r, v, rejected)));
    }

    pub fn perform_then(&mut self, p: &Obj, on_fulfilled: Handler, on_rejected: Handler, cap: Option<Capability>) {
        let target = match cap {
            Some(c) => Target::Cap(c),
            None => Target::None,
        };
        self.perform_raw(p, Reaction::Then(on_fulfilled, on_rejected, target));
    }

    pub fn react_now(&mut self, r: Reaction, v: Value, rejected: bool) {
        let ctx = self.async_ctx.clone();
        self.jobs.push_back((ctx, Micro::React(r, v, rejected)));
    }

    pub fn await_reaction(&mut self, v: Value, r: Reaction) {
        let o = match v.view() {
            View::Obj(o) => *o,
            _ => return self.react_now(r, v, false),
        };
        if self.plain_promise(&o) {
            return self.perform_raw(&o, r);
        }
        let r = crate::gc::root::Rooted::new(r);
        if !is_promise_obj(&o) && self.intr.promise.ctor.is_some() {
            let then = self.then_of(&o);
            return self.react_then(then, v, r);
        }
        let ctor = match self.intrinsic_promise_ctor() {
            Some(c) => c,
            None => {
                let p = self.new_promise();
                self.resolve_promise(&p, v);
                return self.perform_raw(&p, r.into_inner());
            }
        };
        match self.promise_resolve(&ctor, v) {
            Ok(p) => {
                if let View::Obj(p) = p.view() {
                    let p = *p;
                    self.perform_raw(&p, r.into_inner());
                }
            }
            Err(e) => self.react_now(r.into_inner(), e, true),
        }
    }

    pub fn react_then(&mut self, then: JsResult<Value>, v: Value, r: crate::gc::root::Rooted<Reaction>) {
        match then {
            Err(e) => self.react_now(r.into_inner(), e, true),
            Ok(then) if then.is_callable() => {
                let p = self.new_promise();
                let ctx = self.async_ctx.clone();
                self.jobs.push_back((ctx, Micro::Thenable(p, then, v)));
                self.perform_raw(&p, r.into_inner());
            }
            Ok(_) => self.react_now(r.into_inner(), v, false),
        }
    }

    pub fn promise_from_then(&mut self, then: JsResult<Value>, v: Value) -> Obj {
        let p = self.new_promise();
        match then {
            Err(e) => self.settle(&p, e, true),
            Ok(then) if then.is_callable() => {
                let ctx = self.async_ctx.clone();
                self.jobs.push_back((ctx, Micro::Thenable(p, then, v)));
            }
            Ok(_) => self.settle(&p, v, false),
        }
        p
    }

    pub fn new_target(&mut self, c: &Value) -> JsResult<(Value, Target)> {
        if self.is_promise_ctor(c) {
            let p = self.new_promise();
            return Ok((Value::Obj(p), Target::Promise(p)));
        }
        let cap = self.new_capability(c)?;
        Ok((cap.promise.clone(), Target::Cap(cap)))
    }

    pub fn new_capability(&mut self, c: &Value) -> JsResult<Capability> {
        if self.is_promise_ctor(c) {
            let p = self.new_promise();
            let (resolve, reject) = self.resolving_functions(&p);
            return Ok(Capability { promise: Value::Obj(p), resolve: Value::Obj(resolve), reject: Value::Obj(reject) });
        }
        if !matches!(c.view(), View::Obj(o) if o.is_constructor()) {
            return self.type_error("Promise capability constructor is not a constructor");
        }
        let slots: Rc<std::cell::RefCell<(Value, Value)>> = Rc::new(std::cell::RefCell::new((Value::Undefined, Value::Undefined)));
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
        if let View::Obj(o) = x.view() {
            let o = *o;
            if is_promise_obj(&o) {
                if self.plain_promise(&o) && self.is_promise_ctor(c) {
                    return Ok(x);
                }
                let ctor = self.get(&o, &ctor_key())?;
                if strict_equals(&ctor, c) {
                    return Ok(x);
                }
            }
        }
        if self.is_promise_ctor(c) {
            let p = self.new_promise();
            self.resolve_promise(&p, x);
            return Ok(Value::Obj(p));
        }
        let cap = self.new_capability(c)?;
        self.call(&cap.resolve, &Value::Undefined, &[x])?;
        Ok(cap.promise)
    }

    pub fn intrinsic_promise_ctor(&self) -> Option<Value> {
        self.intr.promise.ctor.map(Value::Obj)
    }
}

struct Resolving {
    p: Obj,
    done: Cell<bool>,
}

impl Trace for Resolving {
    fn trace(&self, t: &mut dyn Tracer) {
        self.p.trace(t);
    }
}

impl Trace for Target {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            Target::None => {}
            Target::Promise(p) => p.trace(t),
            Target::Cap(c) => c.trace(t),
        }
    }
}

impl Trace for Reaction {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            Reaction::Then(a, b, target) => {
                a.trace(t);
                b.trace(t);
                target.trace(t);
            }
            Reaction::Await(h) => h.trace(t),
            Reaction::Forward(p) => p.trace(t),
            Reaction::Combine(c, _) => c.trace(t),
        }
    }
}

impl Trace for Micro {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            Micro::React(r, v, _) => {
                r.trace(t);
                v.trace(t);
            }
            Micro::Adopt(a, b, c) => {
                a.trace(t);
                b.trace(t);
                c.trace(t);
            }
            Micro::Thenable(a, b, c) => {
                a.trace(t);
                b.trace(t);
                c.trace(t);
            }
            Micro::Call(f) => f.trace(t),
            Micro::Boxed(j) => j.trace(t),
        }
    }
}

impl Trace for Entry {
    fn trace(&self, t: &mut dyn Tracer) {
        self.r.trace(t);
        self.ctx.trace(t);
    }
}

impl PromiseData {
    pub fn trace_minor(&self, t: &mut dyn Tracer) {
        self.state.trace(t);
        match &self.list {
            List::Empty => {}
            List::One(e) => {
                if self.lo.get() == 0 {
                    e.trace(t);
                }
                self.lo.set(1);
            }
            List::Many(v) => {
                let from = (self.lo.get() as usize).min(v.len());
                v[from..].iter().for_each(|e| e.trace(t));
                self.lo.set(v.len() as u32);
            }
        }
    }
}

impl Trace for PromiseData {
    fn trace(&self, t: &mut dyn Tracer) {
        self.state.trace(t);
        match &self.list {
            List::Empty => {}
            List::One(e) => e.trace(t),
            List::Many(v) => v.iter().for_each(|e| e.trace(t)),
        }
    }
}
