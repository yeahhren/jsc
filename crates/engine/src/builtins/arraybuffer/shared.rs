use super::array_buffer::{construct_buffer, slice_buffer, this_buffer};
use super::{def_getter, def_species, def_tag, to_index, with_buffer};
use crate::builtins::link_constructor;
use crate::native::arg;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn grow(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_buffer(vm, this, true, "grow")?;
    let Some(max) = with_buffer(&o, |b| b.max).flatten() else {
        return vm.type_error("Method SharedArrayBuffer.prototype.grow called on incompatible receiver");
    };
    let new_len = to_index(vm, &arg(args, 0))?;
    let current = with_buffer(&o, |b| b.bytes.len()).unwrap_or(0);
    if new_len > max {
        return vm.range_error("SharedArrayBuffer.prototype.grow: Invalid length parameter");
    }
    if new_len < current {
        return vm.range_error("SharedArrayBuffer.prototype.grow: cannot shrink");
    }
    with_buffer(&o, |b| b.bytes.resize(new_len, 0));
    crate::builtins::typedarray::direct::bump_epoch();
    Ok(Value::Undefined)
}

fn init_getters(vm: &mut Vm, proto: &Obj) {
    def_getter(vm, proto, PropKey::name("byteLength"), "byteLength", |vm, this| {
        let o = this_buffer(vm, this, true, "byteLength")?;
        Ok(Value::Num(with_buffer(&o, |b| b.bytes.len()).unwrap_or(0) as f64))
    });
    def_getter(vm, proto, PropKey::name("growable"), "growable", |vm, this| {
        let o = this_buffer(vm, this, true, "growable")?;
        Ok(Value::Bool(with_buffer(&o, |b| b.max.is_some()).unwrap_or(false)))
    });
    def_getter(vm, proto, PropKey::name("maxByteLength"), "maxByteLength", |vm, this| {
        let o = this_buffer(vm, this, true, "maxByteLength")?;
        Ok(Value::Num(with_buffer(&o, |b| b.max.unwrap_or(b.bytes.len())).unwrap_or(0) as f64))
    });
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("SharedArrayBuffer", 1, |vm, _, args, nt| {
        let Some(nt) = nt else {
            return vm.type_error("Constructor SharedArrayBuffer requires 'new'");
        };
        construct_buffer(vm, args, nt, true)
    });
    link_constructor(vm, "SharedArrayBuffer", "SharedArrayBuffer.prototype", &ctor, &proto);
    def_species(vm, &ctor);
    init_getters(vm, &proto);
    gate!("SharedArrayBuffer_prototype__grow", vm, proto, vm.def_fn(&proto, "grow", 1, |vm, this, args, _| grow(vm, this, args)));
    gate!("SharedArrayBuffer_prototype__slice", vm, proto, vm.def_fn(&proto, "slice", 2, |vm, this, args, _| slice_buffer(vm, this, args, true)));
    def_tag(vm, &proto, "SharedArrayBuffer");
}
