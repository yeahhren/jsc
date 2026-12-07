mod access;

use crate::value::View;
use crate::builtins::arraybuffer::{byte_length, def_getter, def_tag, is_buffer, is_fixed_length, to_index, ViewData};
use crate::builtins::link_constructor;
use crate::builtins::typedarray::Kind;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn this_view(vm: &mut Vm, this: &Value, method: &str) -> JsResult<ViewData> {
    if let View::Obj(o) = this.view() {
        if let Class::DataView(v) = &o.borrow().class {
            return Ok((**v).clone());
        }
    }
    vm.type_error(&format!("Method DataView.prototype.{method} called on incompatible receiver"))
}

pub fn view_length(vm: &mut Vm, v: &ViewData) -> JsResult<usize> {
    match v.length() {
        Some(n) => Ok(n),
        None => vm.type_error("Cannot perform this operation on a detached or out-of-bounds DataView"),
    }
}

fn construct(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Constructor DataView requires 'new'");
    };
    let buffer_arg = arg(args, 0);
    let View::Obj(buffer) = (&buffer_arg).view() else {
        return vm.type_error("First argument to DataView constructor must be an ArrayBuffer");
    };
    if !is_buffer(&buffer_arg) {
        return vm.type_error("First argument to DataView constructor must be an ArrayBuffer");
    }
    let offset = to_index(vm, &arg(args, 1))?;
    let Some(buf_len) = byte_length(buffer) else {
        return vm.type_error("Cannot construct a DataView on a detached ArrayBuffer");
    };
    if offset > buf_len {
        return vm.range_error(&format!("Start offset {offset} is outside the bounds of the buffer"));
    }
    let length_arg = arg(args, 2);
    let length = if length_arg.is_undefined() {
        if is_fixed_length(buffer) {
            Some(buf_len - offset)
        } else {
            None
        }
    } else {
        let n = to_index(vm, &length_arg)?;
        if offset as f64 + n as f64 > buf_len as f64 {
            return vm.range_error(&format!("Invalid DataView length {n}"));
        }
        Some(n)
    };
    let default = vm.intr.protos.get("DataView.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = vm.proto_from_constructor(nt, &default)?;
    let Some(buf_len) = byte_length(buffer) else {
        return vm.type_error("Cannot construct a DataView on a detached ArrayBuffer");
    };
    if offset > buf_len {
        return vm.range_error(&format!("Start offset {offset} is outside the bounds of the buffer"));
    }
    if !length_arg.is_undefined() && length.is_some_and(|n| offset + n > buf_len) {
        return vm.range_error("Invalid DataView length");
    }
    let view = ViewData { kind: Kind::Uint8, buffer: buffer.clone(), offset, length };
    Ok(Value::Obj(Obj::new(Some(proto), Class::DataView(Box::new(view)))))
}

fn init_getters(vm: &mut Vm, proto: &Obj) {
    def_getter(vm, proto, PropKey::name("buffer"), "buffer", |vm, this| {
        Ok(Value::Obj(this_view(vm, this, "buffer")?.buffer))
    });
    def_getter(vm, proto, PropKey::name("byteLength"), "byteLength", |vm, this| {
        let v = this_view(vm, this, "byteLength")?;
        Ok(Value::Num(v.length().unwrap_or(0) as f64))
    });
    def_getter(vm, proto, PropKey::name("byteOffset"), "byteOffset", |vm, this| {
        let v = this_view(vm, this, "byteOffset")?;
        Ok(Value::Num(if v.length().is_some() { v.offset as f64 } else { 0.0 }))
    });
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("DataView", 1, construct_entry);
    link_constructor(vm, "DataView", "DataView.prototype", &ctor, &proto);
    init_getters(vm, &proto);
    access::init(vm, &proto);
    def_tag(vm, &proto, "DataView");
}

fn construct_entry(vm: &mut Vm, _: &Value, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    construct(vm, args, nt)
}
