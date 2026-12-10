use super::error::aggregate_error;
use super::{link_constructor, species_constructor};
use crate::gc::capture::HandlerFn;
use crate::gc::trace::{Trace, Tracer};
use crate::native::arg;
use crate::object::Obj;
use crate::promise::{is_promise, Capability, Handler, Reaction, Target};
use crate::property::{Prop, PropKey, CONFIGURABLE, HIDDEN};
use crate::value::{JsResult, Value, View};
use crate::vm::Vm;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn this_promise(vm: &mut Vm, this: &Value) -> JsResult<Obj> {
    match this.view() {
        View::Obj(o) if is_promise(this) => Ok(*o),
        _ => vm.type_error("Method Promise.prototype.then called on incompatible receiver"),
    }
}

#[inline]
fn handler_of(v: Value) -> Handler {
    if v.is_callable() {
        Handler::Js(v)
    } else {
        Handler::Pass
    }
}

fn then_on(vm: &mut Vm, p: &Obj, on_ok: Value, on_err: Value) -> JsResult<Value> {
    if vm.plain_promise(p) {
        let d = vm.new_promise();
        vm.perform_raw(p, Reaction::Then(handler_of(on_ok), handler_of(on_err), Target::Promise(d)));
        return Ok(Value::Obj(d));
    }
    let default = vm.intr_ctor("Promise");
    let c = species_constructor(vm, p, &default)?;
    let (promise, target) = vm.new_target(&c)?;
    vm.perform_raw(p, Reaction::Then(handler_of(on_ok), handler_of(on_err), target));
    Ok(promise)
}

fn then(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let p = this_promise(vm, this)?;
    then_on(vm, &p, arg(args, 0), arg(args, 1))
}

fn catch(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    if let View::Obj(o) = this.view() {
        let o = *o;
        if vm.plain_promise(&o) {
            return then_on(vm, &o, Value::Undefined, arg(args, 0));
        }
    }
    vm.invoke(this, "then", &[Value::Undefined, arg(args, 0)])
}

fn finally(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let View::Obj(p) = this.view() else {
        return vm.type_error("Promise.prototype.finally called on a non-object");
    };
    let default = vm.intr_ctor("Promise");
    let c = species_constructor(vm, p, &default)?;
    let on_finally = arg(args, 0);
    if !on_finally.is_callable() {
        return vm.invoke(this, "then", &[on_finally.clone(), on_finally]);
    }
    let (f1, c1) = (on_finally.clone(), c.clone());
    let then_finally = vm.native_fn_rooted("", 1, Rc::new((f1.clone(), c1.clone())), move |vm, _, args, _| {
        let value = arg(args, 0);
        let result = vm.call(&f1, &Value::Undefined, &[])?;
        let promise = vm.promise_resolve(&c1, result)?;
        let thunk = vm.native_fn_rooted("", 0, Rc::new(value.clone()), move |_, _, _, _| Ok(value.clone()));
        vm.invoke(&promise, "then", &[Value::Obj(thunk)])
    });
    let (f2, c2) = (on_finally, c);
    let catch_finally = vm.native_fn_rooted("", 1, Rc::new((f2.clone(), c2.clone())), move |vm, _, args, _| {
        let reason = arg(args, 0);
        let result = vm.call(&f2, &Value::Undefined, &[])?;
        let promise = vm.promise_resolve(&c2, result)?;
        let thrower = vm.native_fn_rooted("", 0, Rc::new(reason.clone()), move |_, _, _, _| Err(reason.clone()));
        vm.invoke(&promise, "then", &[Value::Obj(thrower)])
    });
    vm.invoke(this, "then", &[Value::Obj(then_finally), Value::Obj(catch_finally)])
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    All,
    AllSettled,
    Any,
    Race,
}

pub enum Out {
    Promise(Obj),
    Cap(Capability),
}

pub struct Combine {
    mode: Mode,
    out: Out,
    values: Obj,
    remaining: Cell<usize>,
    done: Cell<bool>,
    fns: RefCell<Option<(Value, Value)>>,
}

impl Trace for Combine {
    fn trace(&self, t: &mut dyn Tracer) {
        match &self.out {
            Out::Promise(p) => p.trace(t),
            Out::Cap(c) => c.trace(t),
        }
        self.values.trace(t);
        if let Ok(f) = self.fns.try_borrow() {
            if let Some((a, b)) = f.as_ref() {
                a.trace(t);
                b.trace(t);
            }
        }
    }
}

impl HandlerFn for Combine {
    fn call(&self, _vm: &mut Vm, _v: Value) -> JsResult<Value> {
        Ok(Value::Undefined)
    }

    fn trace(&self, t: &mut dyn Tracer) {
        Trace::trace(self, t)
    }
}

fn settle_entry(vm: &mut Vm, rejected: bool, v: Value) -> Value {
    let o = vm.new_object();
    if rejected {
        o.set_raw("status", Value::str("rejected"), crate::property::ALL);
        o.set_raw("reason", v, crate::property::ALL);
    } else {
        o.set_raw("status", Value::str("fulfilled"), crate::property::ALL);
        o.set_raw("value", v, crate::property::ALL);
    }
    Value::Obj(o)
}

fn out_settle(vm: &mut Vm, c: &Combine, v: Value, rejected: bool) -> JsResult<()> {
    match &c.out {
        Out::Promise(p) => {
            let p = *p;
            if c.done.replace(true) {
                return Ok(());
            }
            if rejected {
                vm.reject_promise(&p, v);
            } else {
                vm.resolve_promise(&p, v);
            }
            Ok(())
        }
        Out::Cap(cap) => {
            let f = if rejected { cap.reject.clone() } else { cap.resolve.clone() };
            vm.call(&f, &Value::Undefined, &[v]).map(|_| ())
        }
    }
}

fn finish_one(vm: &mut Vm, c: &Combine) -> JsResult<()> {
    let n = c.remaining.get() - 1;
    c.remaining.set(n);
    if n != 0 {
        return Ok(());
    }
    if c.mode == Mode::Any {
        let values: Vec<Value> = {
            let b = c.values.borrow();
            let e = b.props.elems();
            (0..e.len()).map(|i| e.get(i).unwrap_or(Value::Undefined)).collect()
        };
        let e = aggregate_error(vm, values);
        out_settle(vm, c, e, true)
    } else {
        let arr = Obj::new(Some(vm.intr.array_proto), crate::object::Class::Array);
        let values = c.values.borrow_mut().props.elems_mut().take_values();
        let len = values.len() as f64;
        arr.borrow_mut().props.init_array(values, len);
        out_settle(vm, c, Value::Obj(arr), false)
    }
}

fn step_inner(vm: &mut Vm, c: &Combine, i: u32, v: Value, rejected: bool) -> JsResult<()> {
    match (c.mode, rejected) {
        (Mode::Race, _) | (Mode::All, true) | (Mode::Any, false) => out_settle(vm, c, v, rejected),
        (mode, _) => {
            let stored = if mode == Mode::AllSettled { settle_entry(vm, rejected, v) } else { v };
            if (i as usize) < c.values.borrow().props.elems().len() {
                c.values.borrow_mut().props.elems_mut().set(i as usize, stored);
            }
            finish_one(vm, c)
        }
    }
}

pub fn combine_step(vm: &mut Vm, c: Rc<Combine>, i: u32, v: Value, rejected: bool) -> JsResult<()> {
    let cp: *const Combine = &*c;
    vm.temp_roots.push(c);
    let r = step_inner(vm, unsafe { &*cp }, i, v, rejected);
    vm.temp_roots.pop();
    r
}

fn out_fn(vm: &mut Vm, c: &Rc<Combine>, rejected: bool) -> Value {
    if let Out::Cap(cap) = &c.out {
        return if rejected { cap.reject.clone() } else { cap.resolve.clone() };
    }
    if let Some((a, b)) = c.fns.borrow().as_ref() {
        return if rejected { b.clone() } else { a.clone() };
    }
    let make = |vm: &mut Vm, rej: bool| {
        let cc = c.clone();
        Value::Obj(vm.native_fn_rooted("", 1, c.clone(), move |vm, _, args, _| {
            let r = c_settle(vm, &cc, arg(args, 0), rej);
            r.map(|_| Value::Undefined)
        }))
    };
    let a = make(vm, false);
    let b = make(vm, true);
    crate::gc::collect::shade_value(&a);
    crate::gc::collect::shade_value(&b);
    *c.fns.borrow_mut() = Some((a.clone(), b.clone()));
    if rejected {
        b
    } else {
        a
    }
}

fn c_settle(vm: &mut Vm, c: &Rc<Combine>, v: Value, rejected: bool) -> JsResult<()> {
    out_settle(vm, c, v, rejected)
}

fn elem_fn(vm: &mut Vm, c: &Rc<Combine>, index: u32, rejected: bool, called: Rc<Cell<bool>>) -> Value {
    let cc = c.clone();
    Value::Obj(vm.native_fn_rooted("", 1, c.clone(), move |vm, _, args, _| {
        if called.replace(true) {
            return Ok(Value::Undefined);
        }
        step_inner(vm, &cc, index, arg(args, 0), rejected)?;
        Ok(Value::Undefined)
    }))
}

fn element_fns(vm: &mut Vm, c: &Rc<Combine>, index: u32) -> (Value, Value) {
    match c.mode {
        Mode::All => {
            let ok = elem_fn(vm, c, index, false, Rc::new(Cell::new(false)));
            (ok, out_fn(vm, c, true))
        }
        Mode::AllSettled => {
            let called = Rc::new(Cell::new(false));
            let ok = elem_fn(vm, c, index, false, called.clone());
            let err = elem_fn(vm, c, index, true, called);
            (ok, err)
        }
        Mode::Any => {
            let err = elem_fn(vm, c, index, true, Rc::new(Cell::new(false)));
            (out_fn(vm, c, false), err)
        }
        Mode::Race => (out_fn(vm, c, false), out_fn(vm, c, true)),
    }
}

fn add_one(vm: &mut Vm, ctor: &Value, resolve: &Value, fast: bool, c: &Rc<Combine>, index: u32, item: Value) -> JsResult<()> {
    if c.mode != Mode::Race {
        c.values.borrow_mut().props.elems_mut().push(Value::Undefined);
    }
    let next = if fast {
        match item.view() {
            View::Obj(o) => {
                let o = *o;
                if vm.plain_promise(&o) {
                    if c.mode != Mode::Race {
                        c.remaining.set(c.remaining.get() + 1);
                    }
                    vm.perform_raw(&o, Reaction::Combine(c.clone(), index));
                    return Ok(());
                }
                if !crate::promise::is_promise_obj(&o) {
                    let then = vm.then_of(&o);
                    if vm.promise_ok() {
                        if c.mode != Mode::Race {
                            c.remaining.set(c.remaining.get() + 1);
                        }
                        vm.react_then(then, item, crate::gc::root::Rooted::new(Reaction::Combine(c.clone(), index)));
                        return Ok(());
                    }
                    Value::Obj(vm.promise_from_then(then, item))
                } else {
                    vm.promise_resolve(ctor, item)?
                }
            }
            _ => {
                if vm.promise_ok() {
                    if c.mode != Mode::Race {
                        c.remaining.set(c.remaining.get() + 1);
                    }
                    vm.react_now(Reaction::Combine(c.clone(), index), item, false);
                    return Ok(());
                }
                vm.promise_resolve(ctor, item)?
            }
        }
    } else {
        vm.call(resolve, ctor, &[item])?
    };
    if c.mode != Mode::Race {
        c.remaining.set(c.remaining.get() + 1);
    }
    if let View::Obj(o) = next.view() {
        let o = *o;
        if vm.plain_promise(&o) {
            vm.perform_raw(&o, Reaction::Combine(c.clone(), index));
            return Ok(());
        }
    }
    let (on_ok, on_err) = element_fns(vm, c, index);
    vm.invoke(&next, "then", &[on_ok, on_err])?;
    Ok(())
}

fn combine(vm: &mut Vm, ctor: &Value, iterable: Value, c: &Rc<Combine>) -> JsResult<()> {
    let View::Obj(co) = ctor.view() else {
        return vm.type_error("Promise combinator called on non-object");
    };
    let co = *co;
    let fast = vm.is_promise_ctor(ctor) && vm.promise_ok();
    let resolve = if fast {
        Value::Undefined
    } else {
        let r = vm.get_str(&co, "resolve")?;
        if !r.is_callable() {
            return vm.type_error("Promise resolve or reject function is not callable");
        }
        r
    };
    let rec = vm.get_iterator(&iterable)?;
    let mut index = 0u32;
    loop {
        let item = match vm.iterator_step(&rec)? {
            Some(v) => v,
            None => break,
        };
        if let Err(e) = add_one(vm, ctor, &resolve, fast, c, index, item) {
            vm.iterator_close_silent(&rec.iter);
            return Err(e);
        }
        index += 1;
    }
    if c.mode != Mode::Race {
        finish_one(vm, c)?;
    }
    Ok(())
}

fn combinator(vm: &mut Vm, this: &Value, args: &[Value], mode: Mode) -> JsResult<Value> {
    let (promise, out) = if vm.is_promise_ctor(this) {
        let p = vm.new_promise();
        (Value::Obj(p), Out::Promise(p))
    } else {
        let cap = vm.new_capability(this)?;
        (cap.promise.clone(), Out::Cap(cap))
    };
    let c = Rc::new(Combine { mode, out, values: vm.new_array(Vec::new()), remaining: Cell::new(1), done: Cell::new(false), fns: RefCell::new(None) });
    crate::gc::root::share(Rc::downgrade(&c));
    vm.temp_roots.push(c.clone());
    let r = combine(vm, this, arg(args, 0), &c);
    let r = match r {
        Ok(()) => Ok(()),
        Err(e) => out_settle(vm, &c, e, true),
    };
    vm.temp_roots.pop();
    r.map(|_| promise)
}

fn construct(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Promise constructor cannot be invoked without 'new'");
    };
    let executor = arg(args, 0);
    if !executor.is_callable() {
        return vm.type_error("Promise resolver is not a function");
    }
    let p = if vm.intr.promise.ctor.is_some_and(|k| k.ptr_eq(nt)) {
        vm.new_promise()
    } else {
        let default = vm.intr.promise.proto.unwrap_or(vm.intr.object_proto);
        let proto = vm.proto_from_constructor(nt, &default)?;
        vm.new_promise_with_proto(proto)
    };
    let (resolve, reject) = vm.resolving_functions(&p);
    if let Err(e) = vm.call(&executor, &Value::Undefined, &[Value::Obj(resolve), Value::Obj(reject)]) {
        vm.call_obj(&reject, &Value::Undefined, &[e])?;
    }
    Ok(Value::Obj(p))
}

fn install(vm: &mut Vm, target: &Obj, name: &str, length: u32, f: impl Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value> + 'static) -> Obj {
    let func = vm.native_fn(name, length, f);
    target.set_raw(name, Value::Obj(func), HIDDEN);
    func
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("Promise", 1, |vm, _, args, nt| construct(vm, args, nt));
    link_constructor(vm, "Promise", "Promise.prototype", &ctor, &proto);
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(tag, Prop::data(Value::str("Promise"), CONFIGURABLE));
    let species = vm.native_fn("get [Symbol.species]", 0, |_, this, _, _| Ok(this.clone()));
    let key = PropKey::Sym(vm.sym.species.clone());
    ctor.borrow_mut().props.insert(key, Prop::accessor(Some(species), None, CONFIGURABLE));

    let then_fn = install(vm, &proto, "then", 2, |vm, this, args, _| then(vm, this, args));
    install(vm, &proto, "catch", 1, |vm, this, args, _| catch(vm, this, args));
    install(vm, &proto, "finally", 1, |vm, this, args, _| finally(vm, this, args));

    let resolve_fn = install(vm, &ctor, "resolve", 1, |vm, this, args, _| {
        if !this.is_object() {
            return vm.type_error("PromiseResolve called on non-object");
        }
        vm.promise_resolve(this, arg(args, 0))
    });
    install(vm, &ctor, "reject", 1, |vm, this, args, _| {
        if vm.is_promise_ctor(this) {
            let p = vm.new_promise();
            vm.reject_promise(&p, arg(args, 0));
            return Ok(Value::Obj(p));
        }
        let cap = vm.new_capability(this)?;
        vm.call(&cap.reject, &Value::Undefined, &[arg(args, 0)])?;
        Ok(cap.promise)
    });
    install(vm, &ctor, "withResolvers", 0, |vm, this, _, _| {
        let cap = vm.new_capability(this)?;
        let o = vm.new_object();
        o.set_raw("promise", cap.promise, crate::property::ALL);
        o.set_raw("resolve", cap.resolve, crate::property::ALL);
        o.set_raw("reject", cap.reject, crate::property::ALL);
        Ok(Value::Obj(o))
    });
    install(vm, &ctor, "all", 1, |vm, this, args, _| combinator(vm, this, args, Mode::All));
    install(vm, &ctor, "allSettled", 1, |vm, this, args, _| combinator(vm, this, args, Mode::AllSettled));
    install(vm, &ctor, "any", 1, |vm, this, args, _| combinator(vm, this, args, Mode::Any));
    install(vm, &ctor, "race", 1, |vm, this, args, _| combinator(vm, this, args, Mode::Race));

    vm.intr.promise.proto = Some(proto);
    vm.intr.promise.ctor = Some(ctor);
    vm.intr.promise.then = Some(then_fn);
    vm.intr.promise.resolve = Some(resolve_fn);
    vm.intr.promise.species = Some(species);
}

pub fn protect(vm: &mut Vm) {
    let pi = &vm.intr.promise;
    for o in pi.proto.iter().chain(pi.ctor.iter()) {
        o.borrow_mut().props.watch_unique(crate::property::WATCH_PROMISE);
    }
    vm.intr.object_proto.borrow_mut().props.watch_unique(crate::property::WATCH_PROMISE);
    vm.intr.array_proto.borrow_mut().props.watch_unique(crate::property::WATCH_PROMISE);
    crate::promise::touch();
}
