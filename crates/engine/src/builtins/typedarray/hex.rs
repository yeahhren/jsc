use super::base64::{input_string, new_uint8, result_object, uint8_bytes, validate_uint8, Decoded};
use crate::builtins::arraybuffer::write_bytes;
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn hex_digit(u: u16) -> Option<u8> {
    char::from_u32(u as u32).and_then(|c| c.to_digit(16)).map(|d| d as u8)
}

fn from_hex(s: &[u16], max: usize) -> Decoded {
    let mut out = Decoded { read: 0, bytes: Vec::new(), error: false };
    if s.len() % 2 != 0 {
        out.error = true;
        return out;
    }
    while out.read < s.len() && out.bytes.len() < max {
        match (hex_digit(s[out.read]), hex_digit(s[out.read + 1])) {
            (Some(a), Some(b)) => {
                out.read += 2;
                out.bytes.push(a << 4 | b);
            }
            _ => {
                out.error = true;
                return out;
            }
        }
    }
    out
}

fn from_hex_static(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let s = input_string(vm, &arg(args, 0))?;
    let r = from_hex(&s.units(), usize::MAX);
    if r.error {
        return vm.syntax_error("Invalid hex string");
    }
    new_uint8(vm, &r.bytes)
}

fn set_from_hex(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, v) = validate_uint8(vm, this, "setFromHex")?;
    super::check_mutable(vm, &v)?;
    let s = input_string(vm, &arg(args, 0))?;
    let len = super::validate_view(vm, &v)?;
    let r = from_hex(&s.units(), len);
    write_bytes(&v.buffer, v.offset, &r.bytes);
    if r.error {
        return vm.syntax_error("Invalid hex string");
    }
    Ok(result_object(vm, r.read, r.bytes.len()))
}

fn to_hex(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let (_, v) = validate_uint8(vm, this, "toHex")?;
    let bytes = uint8_bytes(vm, &v)?;
    let text: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(Value::str(&text))
}

pub fn init(vm: &mut Vm, ctor: &Obj, proto: &Obj) {
    gate!("Uint8Array__fromHex", vm, ctor, vm.def_fn(ctor, "fromHex", 1, |vm, _, args, _| from_hex_static(vm, args)));
    gate!("Uint8Array_prototype__setFromHex", vm, proto, vm.def_fn(proto, "setFromHex", 1, |vm, this, args, _| set_from_hex(vm, this, args)));
    gate!("Uint8Array_prototype__toHex", vm, proto, vm.def_fn(proto, "toHex", 0, |vm, this, _, _| to_hex(vm, this)));
}
