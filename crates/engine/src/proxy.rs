use crate::object::Obj;
use crate::property::{Desc, Prop, PropKey};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn unsupported<T>(vm: &mut Vm) -> JsResult<T> {
    vm.type_error("Proxy is not supported yet")
}

pub fn get_prototype_of(vm: &mut Vm, _o: &Obj) -> JsResult<Option<Obj>> {
    unsupported(vm)
}

pub fn set_prototype_of(vm: &mut Vm, _o: &Obj, _p: Option<Obj>) -> JsResult<bool> {
    unsupported(vm)
}

pub fn is_extensible(vm: &mut Vm, _o: &Obj) -> JsResult<bool> {
    unsupported(vm)
}

pub fn prevent_extensions(vm: &mut Vm, _o: &Obj) -> JsResult<bool> {
    unsupported(vm)
}

pub fn get_own_property(vm: &mut Vm, _o: &Obj, _k: &PropKey) -> JsResult<Option<Prop>> {
    unsupported(vm)
}

pub fn define_own_property(vm: &mut Vm, _o: &Obj, _k: &PropKey, _d: &Desc) -> JsResult<bool> {
    unsupported(vm)
}

pub fn has(vm: &mut Vm, _o: &Obj, _k: &PropKey) -> JsResult<bool> {
    unsupported(vm)
}

pub fn get(vm: &mut Vm, _o: &Obj, _k: &PropKey, _r: &Value) -> JsResult<Value> {
    unsupported(vm)
}

pub fn set(vm: &mut Vm, _o: &Obj, _k: &PropKey, _v: Value, _r: &Value) -> JsResult<bool> {
    unsupported(vm)
}

pub fn delete(vm: &mut Vm, _o: &Obj, _k: &PropKey) -> JsResult<bool> {
    unsupported(vm)
}

pub fn own_keys(vm: &mut Vm, _o: &Obj) -> JsResult<Vec<PropKey>> {
    unsupported(vm)
}

pub fn is_array(vm: &mut Vm, _o: &Obj) -> JsResult<bool> {
    unsupported(vm)
}

pub fn call(vm: &mut Vm, _o: &Obj, _this: &Value, _args: &[Value]) -> JsResult<Value> {
    unsupported(vm)
}

pub fn construct(vm: &mut Vm, _o: &Obj, _args: &[Value], _nt: &Obj) -> JsResult<Value> {
    unsupported(vm)
}
