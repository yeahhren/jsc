use crate::value::View;
use super::{
    allocate, buffer_proto, byte_length, create_bytes, def_getter, def_species, def_tag, detach, is_immutable,
    read_bytes, to_index, with_buffer, write_bytes, MAX_BYTE_LENGTH,
};
use crate::builtins::link_constructor;
use crate::builtins::species_constructor;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn this_buffer(vm: &mut Vm, this: &Value, shared: bool, method: &str) -> JsResult<Obj> {
    if let View::Obj(o) = this.view() {
        if with_buffer(o, |b| b.shared == shared).unwrap_or(false) {
            return Ok(o.clone());
        }
    }
    let name = if shared { "SharedArrayBuffer" } else { "ArrayBuffer" };
    vm.type_error(&format!("Method {name}.prototype.{method} called on incompatible receiver"))
}

pub fn max_length_option(vm: &mut Vm, options: &Value) -> JsResult<Option<usize>> {
    let View::Obj(o) = options.view() else {
        return Ok(None);
    };
    let max = vm.get_str(o, "maxByteLength")?;
    if max.is_undefined() {
        return Ok(None);
    }
    Ok(Some(to_index(vm, &max)?))
}

pub fn construct_buffer(vm: &mut Vm, args: &[Value], nt: &Obj, shared: bool) -> JsResult<Value> {
    let len = to_index(vm, &arg(args, 0))?;
    let max = max_length_option(vm, &arg(args, 1))?;
    if max.is_some_and(|m| len > m) {
        return vm.range_error("Invalid array buffer length: exceeds maxByteLength");
    }
    let key = if shared { "SharedArrayBuffer.prototype" } else { "ArrayBuffer.prototype" };
    let default = vm.intr.protos.get(key).cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = vm.proto_from_constructor(nt, &default)?;
    let buf = allocate(vm, proto, len, max, shared)?;
    if max.is_some_and(|m| m > MAX_BYTE_LENGTH) {
        return vm.range_error("Invalid array buffer max length");
    }
    Ok(Value::Obj(buf))
}

fn resize(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_buffer(vm, this, false, "resize")?;
    let Some(max) = with_buffer(&o, |b| b.max).flatten() else {
        return vm.type_error("Method ArrayBuffer.prototype.resize called on incompatible receiver");
    };
    let new_len = to_index(vm, &arg(args, 0))?;
    if byte_length(&o).is_none() {
        return vm.type_error("Cannot resize a detached ArrayBuffer");
    }
    if new_len > max {
        return vm.range_error("ArrayBuffer.prototype.resize: Invalid length parameter");
    }
    with_buffer(&o, |b| b.bytes.resize(new_len, 0));
    crate::builtins::typedarray::direct::bump_epoch();
    Ok(Value::Undefined)
}

fn relative(vm: &mut Vm, v: &Value, len: f64, default: f64) -> JsResult<f64> {
    if v.is_undefined() {
        return Ok(default);
    }
    let n = vm.to_integer_or_infinity(v)?;
    Ok(if n < 0.0 { (len + n).max(0.0) } else { n.min(len) })
}

pub fn slice_buffer(vm: &mut Vm, this: &Value, args: &[Value], shared: bool) -> JsResult<Value> {
    let o = this_buffer(vm, this, shared, "slice")?;
    let Some(len) = byte_length(&o) else {
        return vm.type_error("Cannot perform ArrayBuffer.prototype.slice on a detached ArrayBuffer");
    };
    let first = relative(vm, &arg(args, 0), len as f64, 0.0)?;
    let fin = relative(vm, &arg(args, 1), len as f64, len as f64)?;
    let new_len = (fin - first).max(0.0) as usize;
    let first = first as usize;
    let name = if shared { "SharedArrayBuffer" } else { "ArrayBuffer" };
    let default = vm.intr_ctor(name);
    let ctor = species_constructor(vm, &o, &default)?;
    let created = vm.construct(&ctor, &[Value::Num(new_len as f64)], None)?;
    let View::Obj(new) = (&created).view() else {
        return vm.type_error("Species constructor did not return an ArrayBuffer");
    };
    if with_buffer(new, |b| b.shared != shared).unwrap_or(true) {
        return vm.type_error(&format!("Species constructor did not return a {name}"));
    }
    let Some(new_actual) = byte_length(new) else {
        return vm.type_error("Species constructor returned a detached ArrayBuffer");
    };
    if with_buffer(new, |b| b.immutable).unwrap_or(false) {
        return vm.type_error("Species constructor returned an immutable ArrayBuffer");
    }
    if new.ptr_eq(&o) {
        return vm.type_error("Species constructor returned the same buffer");
    }
    if new_actual < new_len {
        return vm.type_error("Species constructor returned a too small buffer");
    }
    let Some(current) = byte_length(&o) else {
        return vm.type_error("ArrayBuffer was detached during slice");
    };
    if first < current {
        let count = new_len.min(current - first);
        let data = read_bytes(&o, first, count);
        write_bytes(new, 0, &data);
    }
    Ok(created)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Preserve,
    Fixed,
    Immutable,
}

fn new_buffer(vm: &mut Vm, bytes: Vec<u8>, max: Option<usize>, immutable: bool) -> Value {
    let proto = buffer_proto(vm);
    let data = super::BufferData { bytes, max, detached: false, shared: false, immutable, foreign: false, untransferable: false };
    Value::Obj(Obj::new(Some(proto), Class::ArrayBuffer(Box::new(data))))
}

fn copy_and_detach(vm: &mut Vm, this: &Value, args: &[Value], mode: Mode) -> JsResult<Value> {
    let method = match mode {
        Mode::Preserve => "transfer",
        Mode::Fixed => "transferToFixedLength",
        Mode::Immutable => "transferToImmutable",
    };
    let o = this_buffer(vm, this, false, method)?;
    let new_len = match arg(args, 0).view() {
        View::Undefined => byte_length(&o).unwrap_or(0),
        v => to_index(vm, &v.to_value())?,
    };
    let Some(old_len) = byte_length(&o) else {
        return vm.type_error(&format!("Cannot perform ArrayBuffer.prototype.{method} on a detached ArrayBuffer"));
    };
    if is_immutable(&o) {
        return vm.type_error(&format!("Cannot perform ArrayBuffer.prototype.{method} on an immutable ArrayBuffer"));
    }
    if with_buffer(&o, |b| b.untransferable).unwrap_or(false) {
        return vm.type_error("ArrayBuffer is not detachable and could not be cloned.");
    }
    let max = if mode == Mode::Preserve { with_buffer(&o, |b| b.max).flatten() } else { None };
    if max.is_some_and(|m| new_len > m) {
        return vm.range_error("Invalid array buffer length: exceeds maxByteLength");
    }
    let mut bytes = create_bytes(vm, new_len)?;
    let copy = new_len.min(old_len);
    with_buffer(&o, |b| bytes[..copy].copy_from_slice(&b.bytes[..copy]));
    detach(vm, this)?;
    Ok(new_buffer(vm, bytes, max, mode == Mode::Immutable))
}

fn slice_to_immutable(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let o = this_buffer(vm, this, false, "sliceToImmutable")?;
    let Some(len) = byte_length(&o) else {
        return vm.type_error("Cannot perform ArrayBuffer.prototype.sliceToImmutable on a detached ArrayBuffer");
    };
    let first = relative(vm, &arg(args, 0), len as f64, 0.0)?;
    let fin = relative(vm, &arg(args, 1), len as f64, len as f64)?;
    let new_len = (fin - first).max(0.0) as usize;
    let Some(current) = byte_length(&o) else {
        return vm.type_error("ArrayBuffer was detached during sliceToImmutable");
    };
    if (current as f64) < fin {
        return vm.range_error("ArrayBuffer was shrunk during sliceToImmutable");
    }
    let mut bytes = create_bytes(vm, new_len)?;
    let first = first as usize;
    with_buffer(&o, |b| bytes.copy_from_slice(&b.bytes[first..first + new_len]));
    Ok(new_buffer(vm, bytes, None, true))
}

fn init_getters(vm: &mut Vm, proto: &Obj) {
    def_getter(vm, proto, PropKey::name("byteLength"), "byteLength", |vm, this| {
        let o = this_buffer(vm, this, false, "byteLength")?;
        Ok(Value::Num(byte_length(&o).unwrap_or(0) as f64))
    });
    def_getter(vm, proto, PropKey::name("maxByteLength"), "maxByteLength", |vm, this| {
        let o = this_buffer(vm, this, false, "maxByteLength")?;
        let n = with_buffer(&o, |b| if b.detached { 0 } else { b.max.unwrap_or(b.bytes.len()) }).unwrap_or(0);
        Ok(Value::Num(n as f64))
    });
    def_getter(vm, proto, PropKey::name("resizable"), "resizable", |vm, this| {
        let o = this_buffer(vm, this, false, "resizable")?;
        Ok(Value::Bool(with_buffer(&o, |b| b.max.is_some()).unwrap_or(false)))
    });
    def_getter(vm, proto, PropKey::name("immutable"), "immutable", |vm, this| {
        let o = this_buffer(vm, this, false, "immutable")?;
        Ok(Value::Bool(is_immutable(&o)))
    });
    def_getter(vm, proto, PropKey::name("detached"), "detached", |vm, this| {
        let o = this_buffer(vm, this, false, "detached")?;
        Ok(Value::Bool(with_buffer(&o, |b| b.detached).unwrap_or(false)))
    });
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("ArrayBuffer", 1, |vm, _, args, nt| {
        let Some(nt) = nt else {
            return vm.type_error("Constructor ArrayBuffer requires 'new'");
        };
        construct_buffer(vm, args, nt, false)
    });
    link_constructor(vm, "ArrayBuffer", "ArrayBuffer.prototype", &ctor, &proto);
    vm.intr.abuf_proto = Some(proto.clone());
    gate!("ArrayBuffer__isView", vm, ctor, vm.def_fn(&ctor, "isView", 1, |_, _, args, _| {
        let is_view = match arg(args, 0).view() {
            View::Obj(o) => matches!(o.borrow().class, Class::TypedArray(_) | Class::DataView(_)),
            _ => false,
        };
        Ok(Value::Bool(is_view))
    }));
    def_species(vm, &ctor);
    init_getters(vm, &proto);
    gate!("ArrayBuffer_prototype__resize", vm, proto, vm.def_fn(&proto, "resize", 1, |vm, this, args, _| resize(vm, this, args)));
    gate!("ArrayBuffer_prototype__slice", vm, proto, vm.def_fn(&proto, "slice", 2, |vm, this, args, _| slice_buffer(vm, this, args, false)));
    gate!("ArrayBuffer_prototype__transfer", vm, proto, vm.def_fn(&proto, "transfer", 0, |vm, this, args, _| copy_and_detach(vm, this, args, Mode::Preserve)));
    gate!("ArrayBuffer_prototype__transferToFixedLength", vm, proto, vm.def_fn(&proto, "transferToFixedLength", 0, |vm, this, args, _| copy_and_detach(vm, this, args, Mode::Fixed)));
    gate!("ArrayBuffer_prototype__transferToImmutable", vm, proto, vm.def_fn(&proto, "transferToImmutable", 0, |vm, this, args, _| copy_and_detach(vm, this, args, Mode::Immutable)));
    gate!("ArrayBuffer_prototype__sliceToImmutable", vm, proto, vm.def_fn(&proto, "sliceToImmutable", 2, |vm, this, args, _| slice_to_immutable(vm, this, args)));
    def_tag(vm, &proto, "ArrayBuffer");
}
