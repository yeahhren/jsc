mod access;
mod base64;
mod ctor;
pub mod direct;
mod element;
pub use element::round_to_f16;
pub mod exotic;
mod hex;
mod iteration;
mod search;
mod slice;
mod sort;

pub use element::Kind;

use crate::value::View;
use crate::builtins::arraybuffer::{allocate_default, is_immutable, read_bytes, write_bytes, ViewData};
use crate::builtins::species_constructor;
use crate::object::{Class, Obj};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn view_of(o: &Obj) -> Option<ViewData> {
    match &o.borrow().class {
        Class::TypedArray(v) => Some((**v).clone()),
        _ => None,
    }
}

pub fn this_view(vm: &mut Vm, this: &Value, method: &str) -> JsResult<(Obj, ViewData)> {
    if let View::Obj(o) = this.view() {
        if let Some(v) = view_of(o) {
            return Ok((o.clone(), v));
        }
    }
    vm.type_error(&format!("Method %TypedArray%.prototype.{method} called on incompatible receiver"))
}

pub fn validate_view(vm: &mut Vm, v: &ViewData) -> JsResult<usize> {
    match v.length() {
        Some(n) => Ok(n),
        None => vm.type_error("Cannot perform this operation on a detached or out-of-bounds TypedArray"),
    }
}

pub fn validate(vm: &mut Vm, this: &Value, method: &str) -> JsResult<(Obj, ViewData, usize)> {
    let (o, v) = this_view(vm, this, method)?;
    let len = validate_view(vm, &v)?;
    Ok((o, v, len))
}

pub fn validate_write(vm: &mut Vm, this: &Value, method: &str) -> JsResult<(Obj, ViewData, usize)> {
    let (o, v) = this_view(vm, this, method)?;
    check_mutable(vm, &v)?;
    let len = validate_view(vm, &v)?;
    Ok((o, v, len))
}

pub fn check_mutable(vm: &mut Vm, v: &ViewData) -> JsResult<()> {
    if is_immutable(&v.buffer) {
        return vm.type_error("Cannot modify a TypedArray backed by an immutable ArrayBuffer");
    }
    Ok(())
}

pub fn iteration_length(vm: &mut Vm, o: &Obj) -> Option<JsResult<f64>> {
    let v = view_of(o)?;
    Some(validate_view(vm, &v).map(|n| n as f64))
}

pub fn read(v: &ViewData, index: usize) -> Value {
    let size = v.kind.size();
    let bytes = read_bytes(&v.buffer, v.offset + index * size, size);
    element::decode(v.kind, &bytes, true)
}

pub fn write(v: &ViewData, index: usize, value: &Value) {
    let bytes = element::encode(v.kind, value, true);
    write_bytes(&v.buffer, v.offset + index * v.kind.size(), &bytes);
}

pub fn is_valid_index(v: &ViewData, index: f64) -> bool {
    if index.fract() != 0.0 || (index == 0.0 && index.is_sign_negative()) || index < 0.0 {
        return false;
    }
    v.length().is_some_and(|n| index < n as f64)
}

pub fn get_element(v: &ViewData, index: f64) -> Value {
    if is_valid_index(v, index) {
        read(v, index as usize)
    } else {
        Value::Undefined
    }
}

pub fn set_element(vm: &mut Vm, v: &ViewData, index: f64, value: &Value) -> JsResult<()> {
    let num = element::to_numeric_for(vm, v.kind, value)?;
    if is_valid_index(v, index) {
        write(v, index as usize, &num);
    }
    Ok(())
}

pub fn to_numeric_for(vm: &mut Vm, kind: Kind, v: &Value) -> JsResult<Value> {
    element::to_numeric_for(vm, kind, v)
}

pub fn encode(kind: Kind, v: &Value, little: bool) -> Vec<u8> {
    element::encode(kind, v, little)
}

pub fn decode(kind: Kind, bytes: &[u8], little: bool) -> Value {
    element::decode(kind, bytes, little)
}

pub fn proto_for(vm: &Vm, kind: Kind) -> Obj {
    vm.intr.protos.get(kind.proto_key()).cloned().unwrap_or_else(|| vm.intr.object_proto.clone())
}

pub fn make_typed(proto: Obj, view: ViewData) -> Obj {
    Obj::new(Some(proto), Class::TypedArray(Box::new(view)))
}

pub fn allocate_typed(vm: &mut Vm, kind: Kind, proto: Obj, len: usize) -> JsResult<(Obj, ViewData)> {
    let Some(bytes) = len.checked_mul(kind.size()) else {
        return vm.range_error("Invalid typed array length");
    };
    let buffer = allocate_default(vm, bytes)?;
    let view = ViewData { kind, buffer, offset: 0, length: Some(len) };
    Ok((make_typed(proto, view.clone()), view))
}

pub fn create_same_type(vm: &mut Vm, kind: Kind, len: usize) -> JsResult<(Obj, ViewData)> {
    let proto = proto_for(vm, kind);
    allocate_typed(vm, kind, proto, len)
}

pub fn create_from_constructor(vm: &mut Vm, ctor: &Value, args: &[Value], write: bool) -> JsResult<(Obj, ViewData)> {
    let created = vm.construct(ctor, args, None)?;
    let (o, v, len) =
        if write { validate_write(vm, &created, "constructor")? } else { validate(vm, &created, "constructor")? };
    if let [Some(n)] = args.iter().map(|v| v.as_num()).collect::<Vec<_>>()[..] {
        let n = &n;
        if (len as f64) < *n {
            return vm.type_error("Derived TypedArray constructor created an array which was too small");
        }
    }
    Ok((o, v))
}

pub fn species_create(
    vm: &mut Vm,
    exemplar: &Obj,
    kind: Kind,
    args: &[Value],
    write: bool,
) -> JsResult<(Obj, ViewData)> {
    let default = vm.intr_ctor(kind.name());
    let ctor = species_constructor(vm, exemplar, &default)?;
    let (o, v) = create_from_constructor(vm, &ctor, args, write)?;
    if v.kind.is_bigint() != kind.is_bigint() {
        return vm.type_error("TypedArray species constructor returned an array with an incompatible content type");
    }
    Ok((o, v))
}

pub fn init(vm: &mut Vm) {
    ctor::init(vm);
}
