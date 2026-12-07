use crate::value::View;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

#[derive(Clone)]
pub struct Opts(pub Option<Obj>);

impl Opts {
    pub fn coerce(vm: &mut Vm, v: &Value) -> JsResult<Opts> {
        match v.view() {
            View::Undefined => Ok(Opts(None)),
            other => Ok(Opts(Some(vm.to_object(&other.to_value())?))),
        }
    }

    pub fn object(vm: &mut Vm, v: &Value) -> JsResult<Opts> {
        match v.view() {
            View::Undefined => Ok(Opts(None)),
            View::Obj(o) => Ok(Opts(Some(o.clone()))),
            _ => vm.type_error("options must be an object or undefined"),
        }
    }

    pub fn raw(&self, vm: &mut Vm, name: &str) -> JsResult<Value> {
        match &self.0 {
            Some(o) => vm.get(o, &PropKey::name(name)),
            None => Ok(Value::Undefined),
        }
    }

    pub fn string(&self, vm: &mut Vm, name: &str, allowed: &[&str]) -> JsResult<Option<String>> {
        let v = self.raw(vm, name)?;
        if v.is_undefined() {
            return Ok(None);
        }
        let s = vm.to_string(&v)?.to_rust();
        if !allowed.is_empty() && !allowed.contains(&s.as_str()) {
            return vm.range_error(&format!("value {s} is invalid for option {name}"));
        }
        Ok(Some(s))
    }

    pub fn string_or(&self, vm: &mut Vm, name: &str, allowed: &[&str], default: &str) -> JsResult<String> {
        Ok(self.string(vm, name, allowed)?.unwrap_or_else(|| default.to_string()))
    }

    pub fn boolean(&self, vm: &mut Vm, name: &str) -> JsResult<Option<bool>> {
        let v = self.raw(vm, name)?;
        Ok(if v.is_undefined() { None } else { Some(v.to_boolean()) })
    }

    pub fn number(&self, vm: &mut Vm, name: &str, min: f64, max: f64) -> JsResult<Option<f64>> {
        let v = self.raw(vm, name)?;
        default_number_option(vm, &v, min, max, name)
    }
}

pub fn default_number_option(vm: &mut Vm, v: &Value, min: f64, max: f64, name: &str) -> JsResult<Option<f64>> {
    if v.is_undefined() {
        return Ok(None);
    }
    let n = vm.to_number(v)?;
    if n.is_nan() || n < min || n > max {
        return vm.range_error(&format!("{name} value is out of range"));
    }
    Ok(Some(n.floor()))
}

pub fn is_type_sequence(s: &str) -> bool {
    !s.is_empty()
        && s.split('-').all(|part| (3..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric()))
}
