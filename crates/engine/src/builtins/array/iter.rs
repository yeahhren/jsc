use super::{get_index, length_of};
use crate::builtins::iterator::{define_iterator_proto, host_state};
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, HIDDEN};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

#[derive(Clone, Copy)]
pub enum Kind {
    Keys,
    Values,
    Entries,
}

struct ArrayIter {
    target: Option<Obj>,
    index: f64,
    kind: Kind,
}

fn create(vm: &mut Vm, this: &Value, kind: Kind) -> JsResult<Value> {
    let target = vm.to_object(this)?;
    Ok(create_array_iterator(vm, target, kind))
}

pub fn create_array_iterator(vm: &mut Vm, target: Obj, kind: Kind) -> Value {
    let proto = vm.intr.protos.get("ArrayIterator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let state = ArrayIter { target: Some(target), index: 0.0, kind };
    Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(state))))
}

fn next(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let Some((target, index, kind)) = host_state::<ArrayIter, _>(this, |s| (s.target.clone(), s.index, s.kind)) else {
        return vm.type_error("next method called on incompatible receiver");
    };
    let Some(target) = target else {
        return Ok(vm.create_iter_result(Value::Undefined, true));
    };
    let len = match crate::builtins::typedarray::iteration_length(vm, &target) {
        Some(Err(e)) => {
            host_state::<ArrayIter, _>(this, |s| s.target = None);
            return Err(e);
        }
        Some(Ok(n)) => n,
        None => length_of(vm, &target)?,
    };
    if index >= len {
        host_state::<ArrayIter, _>(this, |s| s.target = None);
        return Ok(vm.create_iter_result(Value::Undefined, true));
    }
    host_state::<ArrayIter, _>(this, |s| s.index = index + 1.0);
    let result = match kind {
        Kind::Keys => Value::Num(index),
        Kind::Values => get_index(vm, &target, index)?,
        Kind::Entries => {
            let v = get_index(vm, &target, index)?;
            Value::Obj(vm.new_array(vec![Value::Num(index), v]))
        }
    };
    Ok(vm.create_iter_result(result, false))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    define_iterator_proto(vm, "ArrayIterator.prototype", "Array Iterator", next);
    vm.def_fn(proto, "keys", 0, |vm, this, _, _| create(vm, this, Kind::Keys));
    vm.def_fn(proto, "entries", 0, |vm, this, _, _| create(vm, this, Kind::Entries));
    let values = vm.native_fn("values", 0, |vm, this, _, _| create(vm, this, Kind::Values));
    proto.set_raw("values", Value::Obj(values.clone()), HIDDEN);
    let key = PropKey::Sym(vm.sym.iterator.clone());
    proto.borrow_mut().props.insert(key, Prop::data(Value::Obj(values), HIDDEN));
}
