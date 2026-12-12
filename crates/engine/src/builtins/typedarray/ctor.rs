use crate::value::View;
use super::{
    allocate_typed, create_from_constructor, make_typed, proto_for, read, to_numeric_for, view_of, write, Kind,
};
use crate::builtins::array::length_of;
use crate::builtins::arraybuffer::{
    byte_length, def_species, is_buffer, is_fixed_length, read_bytes, to_index, write_bytes, ViewData,
};
use crate::builtins::link_constructor;
use crate::native::arg;
use crate::object::Obj;
use crate::property::{PropKey, HIDDEN};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn from_typed(vm: &mut Vm, kind: Kind, proto: Obj, src: &ViewData) -> JsResult<Value> {
    let Some(len) = src.length() else {
        return vm.type_error("Cannot construct a TypedArray from a detached or out-of-bounds TypedArray");
    };
    if kind.is_bigint() != src.kind.is_bigint() {
        return vm.type_error("Cannot mix BigInt and other types, use explicit conversions");
    }
    let (o, view) = allocate_typed(vm, kind, proto, len)?;
    if kind == src.kind {
        let data = read_bytes(&src.buffer, src.offset, len * kind.size());
        write_bytes(&view.buffer, 0, &data);
    } else {
        for i in 0..len {
            write(&view, i, &read(src, i));
        }
    }
    Ok(Value::Obj(o))
}

fn from_buffer(vm: &mut Vm, kind: Kind, proto: Obj, buffer: &Obj, offset: &Value, length: &Value) -> JsResult<Value> {
    let size = kind.size();
    let offset = to_index(vm, offset)?;
    if offset % size != 0 {
        return vm.range_error(&format!("start offset of {} should be a multiple of {size}", kind.name()));
    }
    let fixed = is_fixed_length(buffer);
    let new_len = if length.is_undefined() { None } else { Some(to_index(vm, length)?) };
    let Some(buf_len) = byte_length(buffer) else {
        return vm.type_error("Cannot perform Construct on a detached ArrayBuffer");
    };
    let length = match new_len {
        None if !fixed => {
            if offset > buf_len {
                return vm.range_error(&format!("Start offset {offset} is outside the bounds of the buffer"));
            }
            None
        }
        None => {
            if buf_len % size != 0 {
                return vm.range_error(&format!("byte length of {} should be a multiple of {size}", kind.name()));
            }
            if offset > buf_len {
                return vm.range_error(&format!("Start offset {offset} is outside the bounds of the buffer"));
            }
            Some((buf_len - offset) / size)
        }
        Some(n) => {
            if offset as f64 + n as f64 * size as f64 > buf_len as f64 {
                return vm.range_error(&format!("Invalid typed array length: {n}"));
            }
            Some(n)
        }
    };
    let view = ViewData::new(kind, buffer.clone(), offset, length);
    Ok(Value::Obj(make_typed(proto, view)))
}

fn from_values(vm: &mut Vm, kind: Kind, proto: Obj, values: &[Value]) -> JsResult<Value> {
    let (o, view) = allocate_typed(vm, kind, proto, values.len())?;
    for (i, v) in values.iter().enumerate() {
        let num = to_numeric_for(vm, kind, v)?;
        write(&view, i, &num);
    }
    Ok(Value::Obj(o))
}

fn from_array_like(vm: &mut Vm, kind: Kind, proto: Obj, src: &Obj) -> JsResult<Value> {
    let len = length_of(vm, src)?;
    let (o, view) = allocate_typed(vm, kind, proto, len as usize)?;
    for i in 0..len as usize {
        let v = vm.get(src, &PropKey::Index(i as u32))?;
        let num = to_numeric_for(vm, kind, &v)?;
        if view.length().is_some_and(|n| i < n) {
            write(&view, i, &num);
        }
    }
    Ok(Value::Obj(o))
}

fn construct(vm: &mut Vm, kind: Kind, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error(&format!("Constructor {} requires 'new'", kind.name()));
    };
    let first = arg(args, 0);
    let default = proto_for(vm, kind);
    let View::Obj(src) = (&first).view() else {
        let len = to_index(vm, &first)?;
        let proto = vm.proto_from_constructor(nt, &default)?;
        return allocate_typed(vm, kind, proto, len).map(|(o, _)| Value::Obj(o));
    };
    let proto = vm.proto_from_constructor(nt, &default)?;
    if let Some(view) = view_of(src) {
        return from_typed(vm, kind, proto, &view);
    }
    if is_buffer(&first) {
        return from_buffer(vm, kind, proto, src, &arg(args, 1), &arg(args, 2));
    }
    let key = PropKey::Sym(vm.sym.iterator.clone());
    match vm.get_method(&first, &key)? {
        Some(method) => {
            let rec = vm.iterator_from_method(&first, &method)?;
            let mut values = crate::gc::root::Rooted::new(Vec::new());
            while let Some(v) = vm.iterator_step(&rec)? {
                values.push(v);
            }
            from_values(vm, kind, proto, &values)
        }
        None => from_array_like(vm, kind, proto, src),
    }
}

fn typed_from(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    if !matches!(this.view(), View::Obj(o) if o.is_constructor()) {
        return vm.type_error("%TypedArray%.from: this is not a constructor");
    }
    let source = arg(args, 0);
    let map_fn = arg(args, 1);
    let this_arg = arg(args, 2);
    if !map_fn.is_undefined() && !map_fn.is_callable() {
        return vm.type_error("%TypedArray%.from: when provided, the second argument must be a function");
    }
    let key = PropKey::Sym(vm.sym.iterator.clone());
    let using = vm.get_method(&source, &key)?;
    let (src, values) = match using {
        Some(method) => {
            let rec = vm.iterator_from_method(&source, &method)?;
            let mut values = Vec::new();
            while let Some(v) = vm.iterator_step(&rec)? {
                values.push(v);
            }
            (None, values)
        }
        None => (Some(vm.to_object(&source)?), Vec::new()),
    };
    let len = match &src {
        Some(o) => length_of(vm, o)?,
        None => values.len() as f64,
    };
    let (target, _) = create_from_constructor(vm, this, &[Value::Num(len)], true)?;
    for k in 0..len as usize {
        let v = match &src {
            Some(o) => vm.get(o, &PropKey::Index(k as u32))?,
            None => values[k].clone(),
        };
        let mapped = if map_fn.is_undefined() { v } else { vm.call(&map_fn, &this_arg, &[v, Value::Num(k as f64)])? };
        vm.put(&target, PropKey::Index(k as u32), mapped)?;
    }
    Ok(Value::Obj(target))
}

fn typed_of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    if !matches!(this.view(), View::Obj(o) if o.is_constructor()) {
        return vm.type_error("%TypedArray%.of: this is not a constructor");
    }
    let (target, _) = create_from_constructor(vm, this, &[Value::Num(args.len() as f64)], true)?;
    for (k, v) in args.iter().enumerate() {
        vm.put(&target, PropKey::Index(k as u32), v.clone())?;
    }
    Ok(Value::Obj(target))
}

fn init_concrete(vm: &mut Vm, kind: Kind, base_ctor: &Obj, base_proto: &Obj) {
    let proto = Obj::new(Some(base_proto.clone()), crate::object::Class::Ordinary);
    let ctor = vm.native_ctor(kind.name(), 3, move |vm, _, args, nt| construct(vm, kind, args, nt));
    ctor.borrow_mut().proto = Some(base_ctor.clone());
    link_constructor(vm, kind.name(), kind.proto_key(), &ctor, &proto);
    let bpe = Value::Num(kind.size() as f64);
    ctor.set_raw("BYTES_PER_ELEMENT", bpe.clone(), 0);
    proto.set_raw("BYTES_PER_ELEMENT", bpe, 0);
    if kind == Kind::Uint8 {
        super::base64::init(vm, &ctor, &proto);
        super::hex::init(vm, &ctor, &proto);
    }
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("TypedArray", 0, |vm, _, _, _| {
        vm.type_error("Abstract class TypedArray not directly constructable")
    });
    ctor.set_raw("prototype", Value::Obj(proto.clone()), 0);
    proto.set_raw("constructor", Value::Obj(ctor.clone()), HIDDEN);
    vm.intr.ctors.insert("TypedArray", ctor.clone());
    vm.intr.protos.insert("TypedArray.prototype", proto.clone());
    gate!("TypedArray__from", vm, ctor, vm.def_fn(&ctor, "from", 1, |vm, this, args, _| typed_from(vm, this, args)));
    gate!("TypedArray__of", vm, ctor, vm.def_fn(&ctor, "of", 0, |vm, this, args, _| typed_of(vm, this, args)));
    def_species(vm, &ctor);
    super::access::init(vm, &proto);
    super::iteration::init(vm, &proto);
    super::search::init(vm, &proto);
    super::sort::init(vm, &proto);
    super::slice::init(vm, &proto);
    for kind in Kind::ALL {
        init_concrete(vm, kind, &ctor, &proto);
    }
}
