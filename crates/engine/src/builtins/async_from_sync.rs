use crate::value::View;
use super::iterator::host_state;
use crate::interp::Resume;
use crate::iter::IterRecord;
use crate::gc::capture::handler;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::promise::Handler;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;

struct SyncRecord {
    iter: Value,
    next: Value,
}

fn rejected(vm: &mut Vm, e: Value) -> Value {
    let p = vm.new_promise();
    vm.reject_promise(&p, e);
    Value::Obj(p)
}

fn settle(vm: &mut Vm, result: Value, sync_iter: &Value, close_on_reject: bool) -> JsResult<Value> {
    let View::Obj(ro) = (&result).view() else {
        return vm.type_error("Iterator result is not an object");
    };
    let done = vm.get_str(ro, "done")?.to_boolean();
    let value = vm.get_str(ro, "value")?;
    let Some(ctor) = vm.intrinsic_promise_ctor() else {
        return vm.type_error("Promise is not available");
    };
    let wrapped = match vm.promise_resolve(&ctor, value) {
        Ok(w) => w,
        Err(e) => {
            if !done && close_on_reject {
                vm.iterator_close_silent(sync_iter);
            }
            return Err(e);
        }
    };
    let cap = vm.new_capability(&ctor)?;
    let on_ok = Handler::Native(handler(crate::gc::trace::Leaf(done), |vm, done, v| Ok(vm.create_iter_result(v, done.0))));
    let on_err = if !done && close_on_reject {
        let iter = sync_iter.clone();
        Handler::Native(handler(iter, |vm, iter, e| {
            vm.iterator_close_silent(iter);
            Err(e)
        }))
    } else {
        Handler::Pass
    };
    let promise = cap.promise.clone();
    if let View::Obj(w) = (&wrapped).view() {
        vm.perform_then(w, on_ok, on_err, Some(cap));
    }
    Ok(promise)
}

fn state(vm: &mut Vm, this: &Value) -> JsResult<(Value, Value)> {
    match host_state::<SyncRecord, _>(this, |s| (s.iter.clone(), s.next.clone())) {
        Some(s) => Ok(s),
        None => vm.type_error("not an async-from-sync iterator"),
    }
}

fn step(vm: &mut Vm, this: &Value, mode: Resume, present: bool) -> JsResult<Value> {
    let (iter, next) = state(vm, this)?;
    let outcome = (|| -> JsResult<Value> {
        match mode {
            Resume::Next(v) => {
                let given = [v];
                let r = vm.call(&next, &iter, if present { &given } else { &[] })?;
                settle(vm, r, &iter, true)
            }
            Resume::Return(v) => match vm.get_method(&iter, &PropKey::name("return"))? {
                None => {
                    let r = vm.create_iter_result(v, true);
                    let Some(ctor) = vm.intrinsic_promise_ctor() else {
                        return vm.type_error("Promise is not available");
                    };
                    vm.promise_resolve(&ctor, r)
                }
                Some(m) => {
                    let given = [v];
                    let r = vm.call(&m, &iter, if present { &given } else { &[] })?;
                    settle(vm, r, &iter, false)
                }
            },
            Resume::Throw(e) => match vm.get_method(&iter, &PropKey::name("throw"))? {
                None => {
                    vm.iterator_close(&iter)?;
                    vm.type_error("The iterator does not provide a 'throw' method")
                }
                Some(m) => {
                    let given = [e];
                    let r = vm.call(&m, &iter, if present { &given } else { &[] })?;
                    settle(vm, r, &iter, true)
                }
            },
        }
    })();
    Ok(match outcome {
        Ok(p) => p,
        Err(e) => rejected(vm, e),
    })
}

pub fn wrap(vm: &mut Vm, rec: IterRecord) -> IterRecord {
    let proto = vm.intr.protos.get("AsyncFromSyncIterator.prototype").cloned();
    let data = SyncRecord { iter: rec.iter, next: rec.next };
    let wrapper = Obj::new(proto, Class::Host(Box::new(data)));
    let next = vm.get(&wrapper, &PropKey::name("next")).unwrap_or(Value::Undefined);
    IterRecord { iter: Value::Obj(wrapper), next }
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    vm.def_fn(&proto, "next", 1, |vm, this, args, _| step(vm, this, Resume::Next(arg(args, 0)), !args.is_empty()));
    vm.def_fn(&proto, "return", 1, |vm, this, args, _| step(vm, this, Resume::Return(arg(args, 0)), !args.is_empty()));
    vm.def_fn(&proto, "throw", 1, |vm, this, args, _| step(vm, this, Resume::Throw(arg(args, 0)), !args.is_empty()));
    vm.intr.protos.insert("AsyncFromSyncIterator.prototype", proto);
}

impl Trace for SyncRecord {
    fn trace(&self, t: &mut dyn Tracer) {
        self.iter.trace(t);
        self.next.trace(t);
    }
}

crate::host_traced!(SyncRecord);
