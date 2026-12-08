use crate::value::View;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn dispose_method(vm: &mut Vm, value: &Value, is_async: bool) -> JsResult<(Value, f64)> {
    if is_async {
        let key = PropKey::Sym(vm.sym.async_dispose.clone());
        if let Some(m) = vm.get_method(value, &key)? {
            return Ok((m, 1.0));
        }
    }
    let key = PropKey::Sym(vm.sym.dispose.clone());
    match vm.get_method(value, &key)? {
        Some(m) => Ok((m, if is_async { 2.0 } else { 0.0 })),
        None => vm.type_error("Object is not disposable"),
    }
}

pub fn add_disposable(vm: &mut Vm, list: &Value, value: Value, is_async: bool) -> JsResult<()> {
    let View::Obj(arr) = list.view() else {
        return vm.type_error("Disposal scope is not initialized");
    };
    let entry = if value.is_nullish() {
        if !is_async {
            return Ok(());
        }
        [Value::Undefined, Value::Undefined, Value::Num(3.0)]
    } else if !value.is_object() {
        return vm.type_error("Initializer of a using declaration must be an object, null or undefined");
    } else {
        let (method, kind) = dispose_method(vm, &value, is_async)?;
        [value, method, Value::Num(kind)]
    };
    for v in entry {
        vm.array_append(arr, v);
    }
    Ok(())
}
