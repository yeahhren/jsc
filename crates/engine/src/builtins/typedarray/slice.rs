use crate::value::View;
use super::{get_element, read, species_create, this_view, to_numeric_for, validate, validate_view, view_of, write};
use crate::builtins::array::{length_of, relative_index};
use crate::builtins::arraybuffer::{clone_buffer, with_buffer, ViewData};
use crate::native::arg;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn copy_bytes(src: &Obj, from: usize, dst: &Obj, to: usize, count: usize) {
    if src.ptr_eq(dst) {
        with_buffer(src, |b| {
            for i in 0..count {
                if let (Some(&x), true) = (b.bytes.get(from + i), to + i < b.bytes.len()) {
                    b.bytes[to + i] = x;
                }
            }
        });
        return;
    }
    let data = with_buffer(src, |b| b.bytes.get(from..from + count).map(|s| s.to_vec())).flatten();
    if let Some(data) = data {
        with_buffer(dst, |b| {
            if let Some(d) = b.bytes.get_mut(to..to + count) {
                d.copy_from_slice(&data);
            }
        });
    }
}

fn set_from_typed(vm: &mut Vm, target: &ViewData, offset: f64, src: &ViewData) -> JsResult<()> {
    let target_len = validate_view(vm, target)?;
    let src_len = validate_view(vm, src)?;
    if offset.is_infinite() || src_len as f64 + offset > target_len as f64 {
        return vm.range_error("offset is out of bounds");
    }
    if target.kind.is_bigint() != src.kind.is_bigint() {
        return vm.type_error("Cannot mix BigInt and other types, use explicit conversions");
    }
    let offset = offset as usize;
    let size = target.kind.size();
    if src.kind == target.kind {
        copy_bytes_snapshot(&src.buffer, src.offset, &target.buffer, target.offset + offset * size, src_len * size);
        return Ok(());
    }
    let source = if src.buffer.ptr_eq(&target.buffer) {
        let copy = clone_buffer(vm, &src.buffer, src.offset, src_len * src.kind.size())?;
        ViewData::new(src.kind, copy, 0, Some(src_len))
    } else {
        src.clone()
    };
    for i in 0..src_len {
        write(target, offset + i, &read(&source, i));
    }
    Ok(())
}

fn copy_bytes_snapshot(src: &Obj, from: usize, dst: &Obj, to: usize, count: usize) {
    let data = with_buffer(src, |b| b.bytes.get(from..from + count).map(|s| s.to_vec())).flatten();
    if let Some(data) = data {
        with_buffer(dst, |b| {
            if let Some(d) = b.bytes.get_mut(to..to + count) {
                d.copy_from_slice(&data);
            }
        });
    }
}

fn set_from_array_like(vm: &mut Vm, target: &ViewData, offset: f64, source: &Value) -> JsResult<()> {
    let target_len = validate_view(vm, target)?;
    let src = vm.to_object(source)?;
    let src_len = length_of(vm, &src)?;
    if offset.is_infinite() || src_len + offset > target_len as f64 {
        return vm.range_error("offset is out of bounds");
    }
    let mut k = 0.0;
    while k < src_len {
        let v = vm.get(&src, &crate::builtins::array::index_key(k))?;
        let num = to_numeric_for(vm, target.kind, &v)?;
        let index = offset + k;
        if super::is_valid_index(target, index) {
            write(target, index as usize, &num);
        }
        k += 1.0;
    }
    Ok(())
}

fn set(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (_, target) = this_view(vm, this, "set")?;
    super::check_mutable(vm, &target)?;
    let offset = vm.to_integer_or_infinity(&arg(args, 1))?;
    if offset < 0.0 {
        return vm.range_error("offset is out of bounds");
    }
    let source = arg(args, 0);
    match (&source).view() {
        View::Obj(o) if view_of(o).is_some() => {
            let src = view_of(o).expect("typed array view");
            set_from_typed(vm, &target, offset, &src)?;
        }
        _ => set_from_array_like(vm, &target, offset, &source)?,
    }
    Ok(Value::Undefined)
}

fn slice(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (o, v, len) = validate(vm, this, "slice")?;
    let lenf = len as f64;
    let start = relative_index(vm, &arg(args, 0), lenf, 0.0)?;
    let end = relative_index(vm, &arg(args, 1), lenf, lenf)?;
    let count = (end - start).max(0.0);
    let (a, av) = species_create(vm, &o, v.kind, &[Value::Num(count)], true)?;
    if count > 0.0 {
        let len = validate_view(vm, &v)?;
        let end = end.min(len as f64);
        let count = (end - start).max(0.0) as usize;
        let start = start as usize;
        if av.kind == v.kind {
            let size = v.kind.size();
            copy_bytes(&v.buffer, start * size + v.offset, &av.buffer, av.offset, count * size);
        } else {
            for n in 0..count {
                let value = get_element(&v, (start + n) as f64);
                vm.put(&a, PropKey::Index(n as u32), value)?;
            }
        }
    }
    Ok(Value::Obj(a))
}

fn subarray(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let (o, v) = this_view(vm, this, "subarray")?;
    let src_len = v.length_or_zero() as f64;
    let start = relative_index(vm, &arg(args, 0), src_len, 0.0)?;
    let size = v.kind.size();
    let begin = v.offset as f64 + start * size as f64;
    let end_arg = arg(args, 1);
    let buffer = Value::Obj(v.buffer.clone());
    let list = if v.length.is_none() && end_arg.is_undefined() {
        vec![buffer, Value::Num(begin)]
    } else {
        let end = relative_index(vm, &end_arg, src_len, src_len)?;
        let new_len = (end - start).max(0.0);
        vec![buffer, Value::Num(begin), Value::Num(new_len)]
    };
    let (a, _) = species_create(vm, &o, v.kind, &list, false)?;
    Ok(Value::Obj(a))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    gate!("TypedArray_prototype__set", vm, proto, vm.def_fn(proto, "set", 1, |vm, this, args, _| set(vm, this, args)));
    gate!("TypedArray_prototype__slice", vm, proto, vm.def_fn(proto, "slice", 2, |vm, this, args, _| slice(vm, this, args)));
    gate!("TypedArray_prototype__subarray", vm, proto, vm.def_fn(proto, "subarray", 2, |vm, this, args, _| subarray(vm, this, args)));
}
