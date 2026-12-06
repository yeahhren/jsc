use super::{this_view, view_length};
use crate::builtins::arraybuffer::{is_immutable, read_bytes, to_index, write_bytes};
use crate::builtins::typedarray::{decode, encode, to_numeric_for, Kind};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

const TYPES: [(&str, Kind); 11] = [
    ("Int8", Kind::Int8),
    ("Uint8", Kind::Uint8),
    ("Int16", Kind::Int16),
    ("Uint16", Kind::Uint16),
    ("Int32", Kind::Int32),
    ("Uint32", Kind::Uint32),
    ("Float16", Kind::Float16),
    ("Float32", Kind::Float32),
    ("Float64", Kind::Float64),
    ("BigInt64", Kind::BigInt64),
    ("BigUint64", Kind::BigUint64),
];

fn get_value(vm: &mut Vm, this: &Value, args: &[Value], kind: Kind, method: &str) -> JsResult<Value> {
    let v = this_view(vm, this, method)?;
    let index = to_index(vm, &arg(args, 0))?;
    let little = arg(args, 1).to_boolean();
    let size = view_length(vm, &v)?;
    if index as f64 + kind.size() as f64 > size as f64 {
        return vm.range_error("Offset is outside the bounds of the DataView");
    }
    let bytes = read_bytes(&v.buffer, v.offset + index, kind.size());
    Ok(decode(kind, &bytes, little))
}

fn set_value(vm: &mut Vm, this: &Value, args: &[Value], kind: Kind, method: &str) -> JsResult<Value> {
    let v = this_view(vm, this, method)?;
    if is_immutable(&v.buffer) {
        return vm.type_error("Cannot modify a DataView backed by an immutable ArrayBuffer");
    }
    let index = to_index(vm, &arg(args, 0))?;
    let value = to_numeric_for(vm, kind, &arg(args, 1))?;
    let little = arg(args, 2).to_boolean();
    let size = view_length(vm, &v)?;
    if index as f64 + kind.size() as f64 > size as f64 {
        return vm.range_error("Offset is outside the bounds of the DataView");
    }
    write_bytes(&v.buffer, v.offset + index, &encode(kind, &value, little));
    Ok(Value::Undefined)
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    for (name, kind) in TYPES {
        let getter = format!("get{name}");
        let setter = format!("set{name}");
        let g = getter.clone();
        vm.def_fn(proto, &getter, 1, move |vm, this, args, _| get_value(vm, this, args, kind, &g));
        let s = setter.clone();
        vm.def_fn(proto, &setter, 2, move |vm, this, args, _| set_value(vm, this, args, kind, &s));
    }
}
