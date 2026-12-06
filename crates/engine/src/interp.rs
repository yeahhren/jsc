use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn call_closure(vm: &mut Vm, _f: &Obj, _this: &Value, _args: &[Value], _nt: Option<&Obj>) -> JsResult<Value> {
    vm.type_error("interpreter not implemented")
}

pub fn construct_closure(vm: &mut Vm, _f: &Obj, _args: &[Value], _nt: &Obj) -> JsResult<Value> {
    vm.type_error("interpreter not implemented")
}
