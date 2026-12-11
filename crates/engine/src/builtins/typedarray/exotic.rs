use crate::value::View;
use super::{get_element, is_valid_index, set_element, view_of, write};
use crate::builtins::arraybuffer::{is_fixed_length, is_immutable, is_shared};
use crate::convert::{number_to_jsstr, string_to_number};
use crate::object::{Class, Obj};
use crate::ops::apply_desc;
use crate::property::{Desc, Prop, PropKey, ALL, ENUMERABLE};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn canonical_numeric(s: &JsStr) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    let first = s.at(0);
    let plausible = (b'0' as u16..=b'9' as u16).contains(&first)
        || first == b'-' as u16
        || first == b'I' as u16
        || first == b'N' as u16;
    if !plausible {
        return None;
    }
    if s.eq_str("-0") {
        return Some(-0.0);
    }
    let n = string_to_number(s);
    (number_to_jsstr(n) == *s).then_some(n)
}

pub fn typed_index(o: &Obj, key: &PropKey) -> Option<f64> {
    if !matches!(o.borrow().class, Class::TypedArray(_)) {
        return None;
    }
    match key {
        PropKey::Index(i) => Some(*i as f64),
        PropKey::Str(s) => canonical_numeric(s),
        PropKey::Sym(_) => None,
    }
}

pub fn own_element(o: &Obj, index: f64) -> Option<Prop> {
    let v = view_of(o)?;
    if !is_valid_index(&v, index) {
        return None;
    }
    let flags = if is_immutable(&v.buffer) { ENUMERABLE } else { ALL };
    Some(Prop::data(get_element(&v, index), flags))
}

pub fn has_element(o: &Obj, index: f64) -> bool {
    view_of(o).is_some_and(|v| is_valid_index(&v, index))
}

pub fn get(o: &Obj, index: f64) -> Value {
    view_of(o).map_or(Value::Undefined, |v| get_element(&v, index))
}

pub fn set(vm: &mut Vm, o: &Obj, index: f64, value: &Value, receiver: &Value) -> JsResult<Result<Prop, bool>> {
    let Some(v) = view_of(o) else {
        return Ok(Err(true));
    };
    if is_immutable(&v.buffer) {
        return Ok(Err(false));
    }
    if matches!(receiver.view(), View::Obj(r) if r.ptr_eq(o)) {
        set_element(vm, &v, index, value)?;
        return Ok(Err(true));
    }
    Ok(own_element(o, index).ok_or(true))
}

pub fn define(vm: &mut Vm, o: &Obj, index: f64, desc: &Desc) -> JsResult<bool> {
    let Some(v) = view_of(o) else {
        return Ok(false);
    };
    if !is_valid_index(&v, index) {
        return Ok(false);
    }
    if is_immutable(&v.buffer) {
        let current = own_element(o, index);
        return Ok(apply_desc(current.as_ref(), desc, false).is_some());
    }
    if desc.configurable == Some(false) || desc.enumerable == Some(false) || desc.is_accessor() {
        return Ok(false);
    }
    if desc.writable == Some(false) {
        return Ok(false);
    }
    if let Some(value) = &desc.value {
        let num = super::to_numeric_for(vm, v.kind, value)?;
        if is_valid_index(&v, index) {
            write(&v, index as usize, &num);
        }
    }
    Ok(true)
}

pub fn delete(o: &Obj, index: f64) -> bool {
    !has_element(o, index)
}

pub fn element_count(o: &Obj) -> Option<u32> {
    view_of(o).map(|v| v.length_or_zero() as u32)
}

pub fn can_prevent_extensions(o: &Obj) -> bool {
    match view_of(o) {
        Some(v) => v.length.is_some() && (is_fixed_length(&v.buffer) || is_shared(&v.buffer)),
        None => true,
    }
}
