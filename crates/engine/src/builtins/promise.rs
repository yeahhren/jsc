use crate::gc::trace::{Trace, Tracer};
use crate::value::View;
use super::error::aggregate_error;
use super::{link_constructor, species_constructor};
use crate::native::arg;
use crate::object::Obj;
use crate::promise::{is_promise, Capability, Handler};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn this_promise(vm: &mut Vm, this: &Value) -> JsResult<Obj> {
    match this.view() {
        View::Obj(o) if is_promise(this) => Ok(o.clone()),
        _ => vm.type_error("Method Promise.prototype.then called on incompatible receiver"),
    }
}

fn handler_of(v: Value) -> Handler {
    if v.is_callable() {
        Handler::Js(v)
    } else {
        Handler::Pass
    }
}

fn then(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let p = this_promise(vm, this)?;
    let default = vm.intr_ctor("Promise");
    let c = species_constructor(vm, &p, &default)?;
    let cap = vm.new_capability(&c)?;
    let promise = cap.promise.clone();
    vm.perform_then(&p, handler_of(arg(args, 0)), handler_of(arg(args, 1)), Some(cap));
    Ok(promise)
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
enum Mode {
    All,
    AllSettled,
    Any,
    Race,
}

fn settle_entry(vm: &mut Vm, status: &str, key: &str, v: Value) -> Value {
    let o = vm.new_object();
    o.set_raw("status", Value::str(status), crate::property::ALL);
    o.set_raw(key, v, crate::property::ALL);
    Value::Obj(o)
}

impl Trace for Aggregate {
    fn trace(&self, t: &mut dyn Tracer) {
        self.values.trace(t);
    }
}

struct Aggregate {
    values: RefCell<Vec<Value>>,
    remaining: Cell<usize>,
}

fn element_fn(vm: &mut Vm, agg: Rc<Aggregate>, index: usize, mode: Mode, cap: Capability, rejected: bool) -> Obj {
    let called = Rc::new(Cell::new(false));
    let roots: Rc<dyn Trace> = Rc::new((agg.clone(), cap.clone()));
    vm.native_fn_rooted("", 1, roots, move |vm, _, args, _| {
        if called.replace(true) {
            return Ok(Value::Undefined);
        }
        let x = arg(args, 0);
        let stored = match (mode, rejected) {
            (Mode::AllSettled, false) => settle_entry(vm, "fulfilled", "value", x),
            (Mode::AllSettled, true) => settle_entry(vm, "rejected", "reason", x),
            _ => x,
        };
        crate::gc::collect::shade_value(&stored);
        agg.values.borrow_mut()[index] = stored;
        agg.remaining.set(agg.remaining.get() - 1);
        if agg.remaining.get() == 0 {
            let values = agg.values.borrow().clone();
            let outcome = if mode == Mode::Any {
                (cap.reject.clone(), aggregate_error(vm, values))
            } else {
                (cap.resolve.clone(), Value::Obj(vm.new_array(values)))
            };
            vm.call(&outcome.0, &Value::Undefined, &[outcome.1])?;
        }
        Ok(Value::Undefined)
    })
}

fn combine(vm: &mut Vm, c: &Value, iterable: Value, mode: Mode, cap: &Capability) -> JsResult<()> {
    let View::Obj(co) = c.view() else {
        return vm.type_error("Promise combinator called on non-object");
    };
    let resolve = vm.get_str(co, "resolve")?;
    if !resolve.is_callable() {
        return vm.type_error("Promise resolve or reject function is not callable");
    }
    let rec = vm.get_iterator(&iterable)?;
    let agg = Rc::new(Aggregate { values: RefCell::new(Vec::new()), remaining: Cell::new(1) });
    crate::gc::root::share(Rc::downgrade(&agg));
    let mut index = 0;
    loop {
        let item = match vm.iterator_step(&rec) {
            Ok(Some(v)) => v,
            Ok(None) => break,
            Err(e) => return Err(e),
        };
        let step = (|| -> JsResult<()> {
            agg.values.borrow_mut().push(Value::Undefined);
            let next = vm.call(&resolve, c, &[item])?;
            let (on_ok, on_err) = match mode {
                Mode::Race => (cap.resolve.clone(), cap.reject.clone()),
                Mode::All => {
                    agg.remaining.set(agg.remaining.get() + 1);
                    (Value::Obj(element_fn(vm, agg.clone(), index, mode, cap.clone(), false)), cap.reject.clone())
                }
                Mode::AllSettled => {
                    agg.remaining.set(agg.remaining.get() + 1);
                    let ok = element_fn(vm, agg.clone(), index, mode, cap.clone(), false);
                    let err = element_fn(vm, agg.clone(), index, mode, cap.clone(), true);
                    (Value::Obj(ok), Value::Obj(err))
                }
                Mode::Any => {
                    agg.remaining.set(agg.remaining.get() + 1);
                    (cap.resolve.clone(), Value::Obj(element_fn(vm, agg.clone(), index, mode, cap.clone(), true)))
                }
            };
            vm.invoke(&next, "then", &[on_ok, on_err])?;
            Ok(())
        })();
        if let Err(e) = step {
            vm.iterator_close_silent(&rec.iter);
            return Err(e);
        }
        index += 1;
    }
    if mode != Mode::Race {
        agg.remaining.set(agg.remaining.get() - 1);
        if agg.remaining.get() == 0 {
            let values = agg.values.borrow().clone();
            if mode == Mode::Any {
                let e = aggregate_error(vm, values);
                vm.call(&cap.reject, &Value::Undefined, &[e])?;
            } else {
                let arr = Value::Obj(vm.new_array(values));
                vm.call(&cap.resolve, &Value::Undefined, &[arr])?;
            }
        }
    }
    Ok(())
}

fn combinator(vm: &mut Vm, this: &Value, args: &[Value], mode: Mode) -> JsResult<Value> {
    let cap = vm.new_capability(this)?;
    if let Err(e) = combine(vm, this, arg(args, 0), mode, &cap) {
        vm.call(&cap.reject, &Value::Undefined, &[e])?;
    }
    Ok(cap.promise)
}

fn construct(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Promise constructor cannot be invoked without 'new'");
    };
    let executor = arg(args, 0);
    if !executor.is_callable() {
        return vm.type_error("Promise resolver is not a function");
    }
    let default = vm.intr.protos.get("Promise.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = vm.proto_from_constructor(nt, &default)?;
    let p = vm.new_promise_with_proto(proto);
    let (resolve, reject) = vm.resolving_functions(&p);
    if let Err(e) = vm.call(&executor, &Value::Undefined, &[Value::Obj(resolve), Value::Obj(reject.clone())]) {
        vm.call_obj(&reject, &Value::Undefined, &[e])?;
    }
    Ok(Value::Obj(p))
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

    vm.def_fn(&proto, "then", 2, |vm, this, args, _| then(vm, this, args));
    vm.def_fn(&proto, "catch", 1, |vm, this, args, _| vm.invoke(this, "then", &[Value::Undefined, arg(args, 0)]));
    vm.def_fn(&proto, "finally", 1, |vm, this, args, _| finally(vm, this, args));

    vm.def_fn(&ctor, "resolve", 1, |vm, this, args, _| {
        if !this.is_object() {
            return vm.type_error("PromiseResolve called on non-object");
        }
        vm.promise_resolve(this, arg(args, 0))
    });
    vm.def_fn(&ctor, "reject", 1, |vm, this, args, _| {
        let cap = vm.new_capability(this)?;
        vm.call(&cap.reject, &Value::Undefined, &[arg(args, 0)])?;
        Ok(cap.promise)
    });
    vm.def_fn(&ctor, "withResolvers", 0, |vm, this, _, _| {
        let cap = vm.new_capability(this)?;
        let o = vm.new_object();
        o.set_raw("promise", cap.promise, crate::property::ALL);
        o.set_raw("resolve", cap.resolve, crate::property::ALL);
        o.set_raw("reject", cap.reject, crate::property::ALL);
        Ok(Value::Obj(o))
    });
    vm.def_fn(&ctor, "all", 1, |vm, this, args, _| combinator(vm, this, args, Mode::All));
    vm.def_fn(&ctor, "allSettled", 1, |vm, this, args, _| combinator(vm, this, args, Mode::AllSettled));
    vm.def_fn(&ctor, "any", 1, |vm, this, args, _| combinator(vm, this, args, Mode::Any));
    vm.def_fn(&ctor, "race", 1, |vm, this, args, _| combinator(vm, this, args, Mode::Race));
}
