mod eager;
mod lazy;
mod support;

use crate::value::View;
use super::install_global;
use crate::builtins::iterator::host_state;
use crate::iter::IterRecord;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;
use support::flattenable;

pub use lazy::create_scripted;

fn setter_ignoring_prototype(vm: &mut Vm, this: &Value, home: &Obj, key: PropKey, v: Value) -> JsResult<Value> {
    let View::Obj(o) = this.view() else {
        return vm.type_error("Iterator.prototype setter called on non-object");
    };
    if o.ptr_eq(home) {
        return vm.type_error("Cannot assign to this property of Iterator.prototype");
    }
    if vm.get_own_property(o, &key)?.is_none() {
        vm.create_data_property(o, &key, v)?;
    } else {
        let recv = this.clone();
        vm.set(o, &key, v, &recv)?;
    }
    Ok(Value::Undefined)
}

struct Wrapped(IterRecord);

fn wrap_next(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    match host_state::<Wrapped, _>(this, |w| w.0.clone()) {
        Some(rec) => vm.call(&rec.next, &rec.iter, &[]),
        None => vm.type_error("next method called on incompatible receiver"),
    }
}

fn wrap_return(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let Some(rec) = host_state::<Wrapped, _>(this, |w| w.0.clone()) else {
        return vm.type_error("return method called on incompatible receiver");
    };
    match vm.get_method(&rec.iter, &PropKey::name("return"))? {
        None => Ok(vm.create_iter_result(Value::Undefined, true)),
        Some(m) => vm.call(&m, &rec.iter, &[]),
    }
}

fn from(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let rec = flattenable(vm, &arg(args, 0), true)?;
    let ctor = vm.intr_ctor("Iterator");
    if vm.ordinary_has_instance(&ctor, &rec.iter)? {
        return Ok(rec.iter);
    }
    let proto = vm.intr.protos.get("WrapForValidIterator.prototype").cloned();
    Ok(Value::Obj(Obj::new(proto, Class::Host(Box::new(Wrapped(rec))))))
}

pub fn init(vm: &mut Vm) {
    let proto = vm.intr.protos.get("Iterator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let ctor = vm.native_ctor("Iterator", 0, |vm, _, _, nt| {
        let Some(nt) = nt else {
            return vm.type_error("Constructor Iterator requires 'new'");
        };
        if matches!(vm.intr.ctors.get("Iterator"), Some(c) if c.ptr_eq(nt)) {
            return vm.type_error("Abstract class Iterator not directly constructable");
        }
        let default = vm.intr.protos.get("Iterator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
        let p = vm.proto_from_constructor(nt, &default)?;
        Ok(Value::Obj(Obj::new(Some(p), Class::Ordinary)))
    });
    ctor.set_raw("prototype", Value::Obj(proto.clone()), 0);
    vm.intr.ctors.insert("Iterator", ctor.clone());
    install_global(vm, "Iterator", Value::Obj(ctor.clone()));
    gate!("Iterator__from", vm, ctor, vm.def_fn(&ctor, "from", 1, |vm, _, args, _| from(vm, args)));

    let home = proto.clone();
    let get_ctor = vm.native_fn("get constructor", 0, |vm, _, _, _| Ok(vm.intr_ctor("Iterator")));
    let set_ctor = vm.native_fn("set constructor", 1, move |vm, this, args, _| {
        setter_ignoring_prototype(vm, this, &home, PropKey::name("constructor"), arg(args, 0))
    });
    proto
        .borrow_mut()
        .props
        .insert(PropKey::name("constructor"), Prop::accessor(Some(get_ctor), Some(set_ctor), CONFIGURABLE));
    let home = proto.clone();
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    let tag_key = tag.clone();
    let get_tag = vm.native_fn("get [Symbol.toStringTag]", 0, |_, _, _, _| Ok(Value::str("Iterator")));
    let set_tag = vm.native_fn("set [Symbol.toStringTag]", 1, move |vm, this, args, _| {
        setter_ignoring_prototype(vm, this, &home, tag_key.clone(), arg(args, 0))
    });
    proto.borrow_mut().props.insert(tag, Prop::accessor(Some(get_tag), Some(set_tag), CONFIGURABLE));

    let wrap = Obj::new(Some(proto.clone()), Class::Ordinary);
    vm.def_fn(&wrap, "next", 0, |vm, this, _, _| wrap_next(vm, this));
    vm.def_fn(&wrap, "return", 0, |vm, this, _, _| wrap_return(vm, this));
    vm.intr.protos.insert("WrapForValidIterator.prototype", wrap);

    lazy::init(vm);
    eager::init(vm, &proto);
}

impl Trace for Wrapped {
    fn trace(&self, t: &mut dyn Tracer) {
        self.0.trace(t);
    }
}

crate::host_traced!(Wrapped);
