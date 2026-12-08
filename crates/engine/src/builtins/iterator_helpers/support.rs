use crate::value::View;
use crate::iter::IterRecord;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn this_object(vm: &mut Vm, this: &Value) -> JsResult<Obj> {
    match this.view() {
        View::Obj(o) => Ok(o.clone()),
        _ => vm.type_error("Iterator helper called on non-object"),
    }
}

pub fn direct(vm: &mut Vm, o: &Obj) -> JsResult<IterRecord> {
    let next = vm.get(o, &PropKey::name("next"))?;
    Ok(IterRecord { iter: Value::Obj(o.clone()), next })
}

pub fn require_callable<T>(vm: &mut Vm, o: &Obj, f: &Value, what: &str) -> JsResult<Option<T>> {
    if f.is_callable() {
        return Ok(None);
    }
    vm.iterator_close_silent(&Value::Obj(o.clone()));
    vm.type_error(&format!("{what} is not a function"))
}

pub fn limit_arg(vm: &mut Vm, o: &Obj, v: &Value) -> JsResult<f64> {
    let n = match vm.to_number(v) {
        Ok(n) => n,
        Err(e) => {
            vm.iterator_close_silent(&Value::Obj(o.clone()));
            return Err(e);
        }
    };
    if n.is_nan() {
        vm.iterator_close_silent(&Value::Obj(o.clone()));
        return vm.range_error("limit must be a number");
    }
    let limit = n.trunc();
    if limit < 0.0 || (limit.is_finite() && limit > 9007199254740991.0) {
        vm.iterator_close_silent(&Value::Obj(o.clone()));
        return vm.range_error("limit must be non-negative");
    }
    Ok(limit)
}

pub fn flattenable(vm: &mut Vm, v: &Value, allow_strings: bool) -> JsResult<IterRecord> {
    if !v.is_object() && !(allow_strings && matches!(v.view(), View::Str(_))) {
        return vm.type_error("value is not an object");
    }
    let key = PropKey::Sym(vm.sym.iterator.clone());
    let iterator = match vm.get_method(v, &key)? {
        None => v.clone(),
        Some(m) => vm.call(&m, v, &[])?,
    };
    match (&iterator).view() {
        View::Obj(o) => direct(vm, o),
        _ => vm.type_error("iterator is not an object"),
    }
}
