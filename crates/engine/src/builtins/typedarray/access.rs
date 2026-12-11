use crate::value::View;
use super::{
    create_same_type, get_element, is_valid_index, this_view, to_numeric_for, validate, validate_view, validate_write,
    view_of, write,
};
use crate::builtins::array::relative_index;
use crate::builtins::arraybuffer::{def_getter, with_buffer};
use crate::native::arg;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn at(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, v, len) = validate(vm, this, "at")?;
    let rel = vm.to_integer_or_infinity(&arg(args, 0))?;
    let k = if rel >= 0.0 { rel } else { len as f64 + rel };
    if k < 0.0 || k >= len as f64 {
        return Ok(Value::Undefined);
    }
    Ok(get_element(&v, k))
}

fn fill(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (o, v, len) = validate_write(vm, this, "fill")?;
    let value = to_numeric_for(vm, v.kind, &arg(args, 0))?;
    let start = relative_index(vm, &arg(args, 1), len as f64, 0.0)?;
    let end = relative_index(vm, &arg(args, 2), len as f64, len as f64)?;
    let len = validate_view(vm, &v)?;
    let end = end.min(len as f64);
    let mut k = start;
    while k < end {
        write(&v, k as usize, &value);
        k += 1.0;
    }
    Ok(Value::Obj(o))
}

fn with(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, v, len) = validate(vm, this, "with")?;
    let rel = vm.to_integer_or_infinity(&arg(args, 0))?;
    let actual = if rel >= 0.0 { rel } else { len as f64 + rel };
    let value = to_numeric_for(vm, v.kind, &arg(args, 1))?;
    if !is_valid_index(&v, actual) {
        return vm.range_error("Invalid typed array index");
    }
    let (a, av) = create_same_type(vm, v.kind, len)?;
    for k in 0..len {
        let from = if k as f64 == actual { value.clone() } else { get_element(&v, k as f64) };
        let num = to_numeric_for(vm, av.kind, &from)?;
        write(&av, k, &num);
    }
    Ok(Value::Obj(a))
}

fn reverse(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let (o, v, len) = validate_write(vm, this, "reverse")?;
    let (mut lower, mut upper) = (0usize, len);
    while upper > lower + 1 {
        upper -= 1;
        let a = get_element(&v, lower as f64);
        let b = get_element(&v, upper as f64);
        write(&v, lower, &b);
        write(&v, upper, &a);
        lower += 1;
    }
    Ok(Value::Obj(o))
}

fn to_reversed(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let (_, v, len) = validate(vm, this, "toReversed")?;
    let (a, av) = create_same_type(vm, v.kind, len)?;
    for k in 0..len {
        write(&av, k, &get_element(&v, (len - 1 - k) as f64));
    }
    Ok(Value::Obj(a))
}

fn copy_within(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (o, v, len) = validate_write(vm, this, "copyWithin")?;
    let lenf = len as f64;
    let to = relative_index(vm, &arg(args, 0), lenf, 0.0)?;
    let from = relative_index(vm, &arg(args, 1), lenf, 0.0)?;
    let fin = relative_index(vm, &arg(args, 2), lenf, lenf)?;
    let count = (fin - from).min(lenf - to);
    if count > 0.0 {
        let len = validate_view(vm, &v)?;
        let size = v.kind.size();
        let limit = len * size + v.offset;
        let to_byte = to as usize * size + v.offset;
        let from_byte = from as usize * size + v.offset;
        let count_bytes =
            (count as usize * size).min(limit.saturating_sub(from_byte)).min(limit.saturating_sub(to_byte));
        if count_bytes > 0 {
            with_buffer(&v.buffer, |b| b.bytes.copy_within(from_byte..from_byte + count_bytes, to_byte));
        }
    }
    Ok(Value::Obj(o))
}

fn init_getters(vm: &mut Vm, proto: &Obj) {
    def_getter(vm, proto, PropKey::name("buffer"), "buffer", |vm, this| {
        let (_, v) = this_view(vm, this, "buffer")?;
        Ok(Value::Obj(v.buffer))
    });
    def_getter(vm, proto, PropKey::name("byteLength"), "byteLength", |vm, this| {
        let (_, v) = this_view(vm, this, "byteLength")?;
        Ok(Value::Num((v.length_or_zero() * v.kind.size()) as f64))
    });
    def_getter(vm, proto, PropKey::name("byteOffset"), "byteOffset", |vm, this| {
        let (_, v) = this_view(vm, this, "byteOffset")?;
        Ok(Value::Num(if v.length().is_some() { v.offset as f64 } else { 0.0 }))
    });
    def_getter(vm, proto, PropKey::name("length"), "length", |vm, this| {
        let (_, v) = this_view(vm, this, "length")?;
        Ok(Value::Num(v.length_or_zero() as f64))
    });
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    def_getter(vm, proto, tag, "[Symbol.toStringTag]", |_, this| {
        Ok(match this.view() {
            View::Obj(o) => view_of(o).map_or(Value::Undefined, |v| Value::str(v.kind.name())),
            _ => Value::Undefined,
        })
    });
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    init_getters(vm, proto);
    gate!("TypedArray_prototype__at", vm, proto, vm.def_fn(proto, "at", 1, |vm, this, args, _| at(vm, this, args)));
    gate!("TypedArray_prototype__copyWithin", vm, proto, vm.def_fn(proto, "copyWithin", 2, |vm, this, args, _| copy_within(vm, this, args)));
    gate!("TypedArray_prototype__fill", vm, proto, vm.def_fn(proto, "fill", 1, |vm, this, args, _| fill(vm, this, args)));
    gate!("TypedArray_prototype__reverse", vm, proto, vm.def_fn(proto, "reverse", 0, |vm, this, _, _| reverse(vm, this)));
    gate!("TypedArray_prototype__toReversed", vm, proto, vm.def_fn(proto, "toReversed", 0, |vm, this, _, _| to_reversed(vm, this)));
    gate!("TypedArray_prototype__with", vm, proto, vm.def_fn(proto, "with", 2, |vm, this, args, _| with(vm, this, args)));
}
