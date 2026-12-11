use super::support::{direct, flattenable, limit_arg, require_callable, this_object};
use crate::builtins::iterator::host_state;
use crate::iter::IterRecord;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Map,
    Filter,
    Take,
    Drop,
    FlatMap,
    Script,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Start,
    Yielded,
    Running,
    Done,
}

struct Helper {
    rec: IterRecord,
    kind: Kind,
    state: State,
    func: Value,
    count: f64,
    limit: f64,
    inner: Option<IterRecord>,
    closer: Value,
    marker: Value,
}

fn create(vm: &mut Vm, rec: IterRecord, kind: Kind, func: Value, limit: f64) -> Value {
    let proto = vm.intr.protos.get("IteratorHelper.prototype").cloned();
    let helper = Helper {
        rec,
        kind,
        state: State::Start,
        func,
        count: 0.0,
        limit,
        inner: None,
        closer: Value::Undefined,
        marker: Value::Undefined,
    };
    Value::Obj(Obj::new(proto, Class::Host(Box::new(helper))))
}

pub fn create_scripted(vm: &mut Vm, step: Value, closer: Value, marker: Value) -> Value {
    let rec = IterRecord { iter: Value::Undefined, next: Value::Undefined };
    let proto = vm.intr.protos.get("IteratorHelper.prototype").cloned();
    let helper = Helper {
        rec,
        kind: Kind::Script,
        state: State::Start,
        func: step,
        count: 0.0,
        limit: 0.0,
        inner: None,
        closer,
        marker,
    };
    Value::Obj(Obj::new(proto, Class::Host(Box::new(helper))))
}

fn with_callback(vm: &mut Vm, this: &Value, args: &[Value], kind: Kind, name: &str) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let f = arg(args, 0);
    require_callable::<()>(vm, &o, &f, name)?;
    let rec = direct(vm, &o)?;
    Ok(create(vm, rec, kind, f, 0.0))
}

fn with_limit(vm: &mut Vm, this: &Value, args: &[Value], kind: Kind) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let limit = limit_arg(vm, &o, &arg(args, 0))?;
    let rec = direct(vm, &o)?;
    Ok(create(vm, rec, kind, Value::Undefined, limit))
}

struct Snapshot {
    rec: IterRecord,
    kind: Kind,
    func: Value,
    count: f64,
    limit: f64,
    inner: Option<IterRecord>,
    marker: Value,
}

fn run(vm: &mut Vm, s: &mut Snapshot) -> JsResult<Option<Value>> {
    let outer = s.rec.iter.clone();
    match s.kind {
        Kind::Script => {
            let r = vm.call(&s.func, &Value::Undefined, &[])?;
            if crate::convert::strict_equals(&r, &s.marker) {
                Ok(None)
            } else {
                Ok(Some(r))
            }
        }
        Kind::Map => {
            let Some(v) = vm.iterator_step(&s.rec)? else {
                return Ok(None);
            };
            let idx = s.count;
            s.count += 1.0;
            match vm.call(&s.func, &Value::Undefined, &[v, Value::Num(idx)]) {
                Ok(m) => Ok(Some(m)),
                Err(e) => {
                    vm.iterator_close_silent(&outer);
                    Err(e)
                }
            }
        }
        Kind::Filter => loop {
            let Some(v) = vm.iterator_step(&s.rec)? else {
                return Ok(None);
            };
            let idx = s.count;
            s.count += 1.0;
            match vm.call(&s.func, &Value::Undefined, &[v.clone(), Value::Num(idx)]) {
                Ok(sel) if sel.to_boolean() => return Ok(Some(v)),
                Ok(_) => {}
                Err(e) => {
                    vm.iterator_close_silent(&outer);
                    return Err(e);
                }
            }
        },
        Kind::Take => {
            if s.limit == 0.0 {
                vm.iterator_close(&outer)?;
                return Ok(None);
            }
            if s.limit.is_finite() {
                s.limit -= 1.0;
            }
            vm.iterator_step(&s.rec)
        }
        Kind::Drop => {
            while s.limit > 0.0 {
                if s.limit.is_finite() {
                    s.limit -= 1.0;
                }
                if vm.iterator_step(&s.rec)?.is_none() {
                    return Ok(None);
                }
            }
            vm.iterator_step(&s.rec)
        }
        Kind::FlatMap => loop {
            if let Some(inner) = s.inner.clone() {
                match vm.iterator_step(&inner) {
                    Ok(Some(v)) => return Ok(Some(v)),
                    Ok(None) => s.inner = None,
                    Err(e) => {
                        vm.iterator_close_silent(&outer);
                        return Err(e);
                    }
                }
                continue;
            }
            let Some(v) = vm.iterator_step(&s.rec)? else {
                return Ok(None);
            };
            let idx = s.count;
            s.count += 1.0;
            let mapped = match vm.call(&s.func, &Value::Undefined, &[v, Value::Num(idx)]) {
                Ok(m) => m,
                Err(e) => {
                    vm.iterator_close_silent(&outer);
                    return Err(e);
                }
            };
            match flattenable(vm, &mapped, false) {
                Ok(rec) => s.inner = Some(rec),
                Err(e) => {
                    vm.iterator_close_silent(&outer);
                    return Err(e);
                }
            }
        },
    }
}

fn next(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let taken = host_state::<Helper, _>(this, |h| match h.state {
        State::Running => Err(true),
        State::Done => Err(false),
        _ => {
            h.state = State::Running;
            Ok(Snapshot {
                rec: h.rec.clone(),
                kind: h.kind,
                func: h.func.clone(),
                count: h.count,
                limit: h.limit,
                inner: h.inner.clone(),
                marker: h.marker.clone(),
            })
        }
    });
    let mut snap = match taken {
        None => return vm.type_error("next method called on incompatible receiver"),
        Some(Err(true)) => return vm.type_error("Generator is already running"),
        Some(Err(false)) => return Ok(vm.create_iter_result(Value::Undefined, true)),
        Some(Ok(s)) => s,
    };
    let outcome = run(vm, &mut snap);
    host_state::<Helper, _>(this, |h| {
        h.count = snap.count;
        h.limit = snap.limit;
        h.inner = snap.inner.clone();
        h.state = match &outcome {
            Ok(Some(_)) => State::Yielded,
            _ => State::Done,
        };
    });
    match outcome? {
        Some(v) => Ok(vm.create_iter_result(v, false)),
        None => Ok(vm.create_iter_result(Value::Undefined, true)),
    }
}

fn finish(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let taken = host_state::<Helper, _>(this, |h| match h.state {
        State::Running => Err(()),
        State::Done => Ok(None),
        _ => {
            let was_yielded = h.state == State::Yielded;
            h.state = State::Done;
            if h.kind == Kind::Script {
                if was_yielded {
                    h.state = State::Running;
                }
                return Ok(Some((Value::Undefined, None, Some(h.closer.clone()))));
            }
            Ok(Some((h.rec.iter.clone(), h.inner.take(), None)))
        }
    });
    match taken {
        None => return vm.type_error("return method called on incompatible receiver"),
        Some(Err(())) => return vm.type_error("Generator is already running"),
        Some(Ok(None)) => {}
        Some(Ok(Some((_, _, Some(closer))))) => {
            let closed = vm.call(&closer, &Value::Undefined, &[]);
            host_state::<Helper, _>(this, |h| h.state = State::Done);
            closed?;
        }
        Some(Ok(Some((outer, inner, None)))) => {
            if let Some(inner) = inner {
                if let Err(e) = vm.iterator_close(&inner.iter) {
                    vm.iterator_close_silent(&outer);
                    return Err(e);
                }
            }
            vm.iterator_close(&outer)?;
        }
    }
    Ok(vm.create_iter_result(Value::Undefined, true))
}

pub fn init(vm: &mut Vm) {
    let parent = vm.intr.protos.get("Iterator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = Obj::new(Some(parent.clone()), Class::Ordinary);
    vm.def_fn(&proto, "next", 0, |vm, this, _, _| next(vm, this));
    vm.def_fn(&proto, "return", 0, |vm, this, _, _| finish(vm, this));
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(tag, Prop::data(Value::str("Iterator Helper"), CONFIGURABLE));
    vm.intr.protos.insert("IteratorHelper.prototype", proto);

    gate!("Iterator_prototype__map", vm, parent, vm.def_fn(&parent, "map", 1, |vm, this, args, _| with_callback(vm, this, args, Kind::Map, "mapper")));
    gate!("Iterator_prototype__filter", vm, parent, vm.def_fn(&parent, "filter", 1, |vm, this, args, _| with_callback(vm, this, args, Kind::Filter, "predicate")));
    gate!("Iterator_prototype__flatMap", vm, parent, vm.def_fn(&parent, "flatMap", 1, |vm, this, args, _| with_callback(vm, this, args, Kind::FlatMap, "mapper")));
    gate!("Iterator_prototype__take", vm, parent, vm.def_fn(&parent, "take", 1, |vm, this, args, _| with_limit(vm, this, args, Kind::Take)));
    gate!("Iterator_prototype__drop", vm, parent, vm.def_fn(&parent, "drop", 1, |vm, this, args, _| with_limit(vm, this, args, Kind::Drop)));
}

impl Trace for Helper {
    fn trace(&self, t: &mut dyn Tracer) {
        self.rec.trace(t);
        self.func.trace(t);
        self.inner.trace(t);
        self.closer.trace(t);
        self.marker.trace(t);
    }
}

crate::host_traced!(Helper);
