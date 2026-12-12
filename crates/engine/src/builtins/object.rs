use crate::value::View;
use super::link_constructor;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Desc, Prop, PropKey, ALL, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

#[derive(Clone, Copy)]
enum Kind {
    Keys,
    Values,
    Entries,
}

pub fn desc_to_object(vm: &mut Vm, d: &Desc) -> Value {
    let o = vm.new_object();
    if let Some(v) = &d.value {
        o.set_raw("value", v.clone(), ALL);
    }
    if let Some(w) = d.writable {
        o.set_raw("writable", Value::Bool(w), ALL);
    }
    if let Some(g) = &d.get {
        o.set_raw("get", g.clone(), ALL);
    }
    if let Some(s) = &d.set {
        o.set_raw("set", s.clone(), ALL);
    }
    if let Some(e) = d.enumerable {
        o.set_raw("enumerable", Value::Bool(e), ALL);
    }
    if let Some(c) = d.configurable {
        o.set_raw("configurable", Value::Bool(c), ALL);
    }
    Value::Obj(o)
}

pub fn to_desc(vm: &mut Vm, v: &Value) -> JsResult<Desc> {
    let View::Obj(o) = v.view() else {
        return vm.type_error("Property description must be an object");
    };
    let mut d = Desc::default();
    let field = |vm: &mut Vm, name: &str| -> JsResult<Option<Value>> {
        let key = PropKey::name(name);
        if vm.has_property(o, &key)? {
            Ok(Some(vm.get(o, &key)?))
        } else {
            Ok(None)
        }
    };
    d.enumerable = field(vm, "enumerable")?.map(|v| v.to_boolean());
    d.configurable = field(vm, "configurable")?.map(|v| v.to_boolean());
    d.value = field(vm, "value")?;
    d.writable = field(vm, "writable")?.map(|v| v.to_boolean());
    d.get = field(vm, "get")?;
    d.set = field(vm, "set")?;
    if let Some(g) = &d.get {
        if !g.is_undefined() && !g.is_callable() {
            return vm.type_error("Getter must be a function");
        }
    }
    if let Some(s) = &d.set {
        if !s.is_undefined() && !s.is_callable() {
            return vm.type_error("Setter must be a function");
        }
    }
    if d.is_accessor() && d.is_data() {
        return vm.type_error(
            "Invalid property descriptor. Cannot both specify accessors and a value or writable attribute",
        );
    }
    Ok(d)
}

fn this_object(vm: &mut Vm, v: &Value) -> JsResult<Obj> {
    match v.view() {
        View::Obj(o) => Ok(o.clone()),
        _ => vm.type_error("Object.defineProperty called on non-object"),
    }
}

fn define_property_or_throw(vm: &mut Vm, o: &Obj, key: &PropKey, d: &Desc) -> JsResult<()> {
    if !vm.define_own_property(o, key, d)? {
        let name = key.as_jsstr().map(|s| s.to_rust()).unwrap_or_else(|| "symbol".into());
        return vm.type_error(&format!("Cannot redefine property: {name}"));
    }
    Ok(())
}

fn define_properties(vm: &mut Vm, o: &Obj, props: &Value) -> JsResult<()> {
    let src = vm.to_object(props)?;
    let mut pending = Vec::new();
    for key in vm.own_keys(&src)? {
        if let Some(p) = vm.get_own_property(&src, &key)? {
            if p.enumerable() {
                let dv = vm.get(&src, &key)?;
                pending.push((key, to_desc(vm, &dv)?));
            }
        }
    }
    for (key, d) in pending {
        define_property_or_throw(vm, o, &key, &d)?;
    }
    Ok(())
}

fn own_array_fast(vm: &mut Vm, o: &Obj, kind: Kind) -> Option<Value> {
    let en = {
        let d = o.borrow();
        if !matches!(d.class, Class::Ordinary) {
            return None;
        }
        d.props.enumerator()?
    };
    let n = en.len();
    if let Kind::Keys = kind {
        let names = en.names();
        return Some(Value::Obj(if n <= crate::elems::INLINE_MAX { vm.new_array_with(n, |i| names[i]) } else { vm.new_array(names.to_vec()) }));
    }
    if !en.data {
        return None;
    }
    let mut buf = [Value::Undefined; crate::elems::INLINE_MAX];
    let mut heap = Vec::new();
    let vals: &mut [Value] = if n <= crate::elems::INLINE_MAX {
        &mut buf[..n]
    } else {
        heap.resize(n, Value::Undefined);
        &mut heap[..]
    };
    {
        let d = o.borrow();
        for (v, &s) in vals.iter_mut().zip(en.slots()) {
            *v = *d.props.slot_at(s as usize)?.val()?;
        }
    }
    let arr = match kind {
        Kind::Values => {
            if n <= crate::elems::INLINE_MAX {
                vm.new_array_with(n, |i| vals[i])
            } else {
                vm.new_array(vals.to_vec())
            }
        }
        _ => {
            let names = en.names();
            if n <= crate::elems::INLINE_MAX {
                let mut pairs = [Value::Undefined; crate::elems::INLINE_MAX];
                for i in 0..n {
                    pairs[i] = Value::Obj(vm.new_pair(names[i], vals[i]));
                }
                vm.new_array_with(n, |i| pairs[i])
            } else {
                let pairs: Vec<Value> = (0..n).map(|i| Value::Obj(vm.new_pair(names[i], vals[i]))).collect();
                vm.new_array(pairs)
            }
        }
    };
    Some(Value::Obj(arr))
}

type FastFn = unsafe extern "C" fn(*mut Vm, *const Value, *const Value, u32, *mut Value) -> u32;

unsafe fn fast_own(vm: *mut Vm, args: *const Value, argc: u32, out: *mut Value, kind: Kind) -> u32 {
    if argc == 0 {
        return 2;
    }
    let View::Obj(o) = (&*args).view() else { return 2 };
    let o = *o;
    let Some(arr) = own_array_fast(&mut *vm, &o, kind) else { return 2 };
    std::ptr::write(out, arr);
    0
}

unsafe extern "C" fn fast_keys(vm: *mut Vm, _: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    fast_own(vm, args, argc, out, Kind::Keys)
}

unsafe extern "C" fn fast_values(vm: *mut Vm, _: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    fast_own(vm, args, argc, out, Kind::Values)
}

unsafe extern "C" fn fast_entries_of(vm: *mut Vm, _: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    fast_own(vm, args, argc, out, Kind::Entries)
}

pub(crate) fn own_list_fast(vm: &mut Vm, o: &Obj, kind: u8) -> Option<Value> {
    let k = match kind {
        0 => Kind::Keys,
        1 => Kind::Values,
        _ => Kind::Entries,
    };
    own_array_fast(vm, o, k)
}

pub fn fast_entries() -> [(&'static str, FastFn); 3] {
    [("keys", fast_keys as FastFn), ("values", fast_values as FastFn), ("entries", fast_entries_of as FastFn)]
}

fn enumerable_own(vm: &mut Vm, o: &Obj, kind: Kind) -> JsResult<Vec<Value>> {
    let mut out = crate::gc::root::Rooted::new(Vec::new());
    for key in vm.own_keys(o)? {
        if key.is_symbol() {
            continue;
        }
        let Some(p) = vm.get_own_property(o, &key)? else {
            continue;
        };
        if !p.enumerable() {
            continue;
        }
        let k = key.to_value();
        match kind {
            Kind::Keys => out.push(k),
            Kind::Values => out.push(vm.get(o, &key)?),
            Kind::Entries => {
                let v = vm.get(o, &key)?;
                out.push(Value::Obj(vm.new_pair(k, v)));
            }
        }
    }
    Ok(out.into_inner())
}

fn set_integrity(vm: &mut Vm, o: &Obj, frozen: bool) -> JsResult<bool> {
    if !vm.prevent_extensions(o)? {
        return Ok(false);
    }
    for key in vm.own_keys(o)? {
        let Some(p) = vm.get_own_property(o, &key)? else {
            continue;
        };
        let mut d = Desc { configurable: Some(false), ..Desc::default() };
        if frozen && !p.is_accessor() {
            d.writable = Some(false);
        }
        define_property_or_throw(vm, o, &key, &d)?;
    }
    Ok(true)
}

fn test_integrity(vm: &mut Vm, o: &Obj, frozen: bool) -> JsResult<bool> {
    if vm.is_extensible(o)? {
        return Ok(false);
    }
    for key in vm.own_keys(o)? {
        if let Some(p) = vm.get_own_property(o, &key)? {
            if p.configurable() || (frozen && !p.is_accessor() && p.writable()) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn keys_array(vm: &mut Vm, o: &Obj, symbols: bool) -> JsResult<Value> {
    let keys: Vec<Value> =
        vm.own_keys(o)?.into_iter().filter(|k| k.is_symbol() == symbols).map(|k| k.to_value()).collect();
    Ok(Value::Obj(vm.new_array(keys)))
}

fn init_statics(vm: &mut Vm, ctor: &Obj) {
    gate!("Object__getPrototypeOf", vm, ctor, vm.def_fn(ctor, "getPrototypeOf", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        Ok(vm.get_prototype_of(&o)?.map_or(Value::Null, Value::Obj))
    }));
    gate!("Object__setPrototypeOf", vm, ctor, vm.def_fn(ctor, "setPrototypeOf", 2, |vm, _, args, _| {
        let target = arg(args, 0);
        if target.is_nullish() {
            return vm.type_error("Object.setPrototypeOf called on null or undefined");
        }
        let binding = arg(args, 1);
        let proto = match binding.view() {
            View::Obj(p) => Some(p),
            View::Null => None,
            _ => return vm.type_error("Object prototype may only be an Object or null"),
        };
        if let View::Obj(o) = (&target).view() {
            if !vm.set_prototype_of(o, proto.copied())? {
                return vm.type_error("Cannot set prototype of this object");
            }
        }
        Ok(target)
    }));
    gate!("Object__create", vm, ctor, vm.def_fn(ctor, "create", 2, |vm, _, args, _| {
        let binding = arg(args, 0);
        let proto = match binding.view() {
            View::Obj(p) => Some(p),
            View::Null => None,
            _ => return vm.type_error("Object prototype may only be an Object or null"),
        };
        let o = Obj::new(proto.copied(), Class::Ordinary);
        if !arg(args, 1).is_undefined() {
            define_properties(vm, &o, &arg(args, 1))?;
        }
        Ok(Value::Obj(o))
    }));
    gate!("Object__defineProperty", vm, ctor, vm.def_fn(ctor, "defineProperty", 3, |vm, _, args, _| {
        let o = this_object(vm, &arg(args, 0))?;
        let key = vm.to_property_key(&arg(args, 1))?;
        let d = to_desc(vm, &arg(args, 2))?;
        define_property_or_throw(vm, &o, &key, &d)?;
        Ok(Value::Obj(o))
    }));
    gate!("Object__defineProperties", vm, ctor, vm.def_fn(ctor, "defineProperties", 2, |vm, _, args, _| {
        let o = this_object(vm, &arg(args, 0))?;
        define_properties(vm, &o, &arg(args, 1))?;
        Ok(Value::Obj(o))
    }));
    gate!("Object__getOwnPropertyDescriptor", vm, ctor, vm.def_fn(ctor, "getOwnPropertyDescriptor", 2, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        let key = vm.to_property_key(&arg(args, 1))?;
        match vm.get_own_property(&o, &key)? {
            Some(p) => Ok(desc_to_object(vm, &Desc::from_prop(&p))),
            None => Ok(Value::Undefined),
        }
    }));
    gate!("Object__getOwnPropertyDescriptors", vm, ctor, vm.def_fn(ctor, "getOwnPropertyDescriptors", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        let out = vm.new_object();
        for key in vm.own_keys(&o)? {
            if let Some(p) = vm.get_own_property(&o, &key)? {
                let d = desc_to_object(vm, &Desc::from_prop(&p));
                vm.create_data_property(&out, &key, d)?;
            }
        }
        Ok(Value::Obj(out))
    }));
    gate!("Object__getOwnPropertyNames", vm, ctor, vm.def_fn(ctor, "getOwnPropertyNames", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        keys_array(vm, &o, false)
    }));
    gate!("Object__getOwnPropertySymbols", vm, ctor, vm.def_fn(ctor, "getOwnPropertySymbols", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        keys_array(vm, &o, true)
    }));
    gate!("Object__keys", vm, ctor, vm.def_fn(ctor, "keys", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        if let Some(a) = own_array_fast(vm, &o, Kind::Keys) {
            return Ok(a);
        }
        let items = enumerable_own(vm, &o, Kind::Keys)?;
        Ok(Value::Obj(vm.new_array(items)))
    }));
    gate!("Object__values", vm, ctor, vm.def_fn(ctor, "values", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        if let Some(a) = own_array_fast(vm, &o, Kind::Values) {
            return Ok(a);
        }
        let items = enumerable_own(vm, &o, Kind::Values)?;
        Ok(Value::Obj(vm.new_array(items)))
    }));
    gate!("Object__entries", vm, ctor, vm.def_fn(ctor, "entries", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        if let Some(a) = own_array_fast(vm, &o, Kind::Entries) {
            return Ok(a);
        }
        let items = enumerable_own(vm, &o, Kind::Entries)?;
        Ok(Value::Obj(vm.new_array(items)))
    }));
    gate!("Object__assign", vm, ctor, vm.def_fn(ctor, "assign", 2, |vm, _, args, _| {
        let target = vm.to_object(&arg(args, 0))?;
        for src in args.iter().skip(1) {
            if src.is_nullish() {
                continue;
            }
            let from = vm.to_object(src)?;
            for key in vm.own_keys(&from)? {
                if let Some(p) = vm.get_own_property(&from, &key)? {
                    if p.enumerable() {
                        let v = vm.get(&from, &key)?;
                        let recv = Value::Obj(target.clone());
                        if !vm.set(&target, &key, v, &recv)? {
                            return vm.type_error("Cannot assign to read only property");
                        }
                    }
                }
            }
        }
        Ok(Value::Obj(target))
    }));
    gate!("Object__hasOwn", vm, ctor, vm.def_fn(ctor, "hasOwn", 2, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        let key = vm.to_property_key(&arg(args, 1))?;
        Ok(Value::Bool(vm.has_own_property(&o, &key)?))
    }));
    gate!("Object__is", vm, ctor, vm.def_fn(ctor, "is", 2, |_, _, args, _| Ok(Value::Bool(crate::convert::same_value(&arg(args, 0), &arg(args, 1))))));
    gate!("Object__freeze", vm, ctor, vm.def_fn(ctor, "freeze", 1, |vm, _, args, _| {
        if let View::Obj(o) = (&arg(args, 0)).view() {
            if !set_integrity(vm, o, true)? {
                return vm.type_error("Cannot freeze");
            }
        }
        Ok(arg(args, 0))
    }));
    gate!("Object__seal", vm, ctor, vm.def_fn(ctor, "seal", 1, |vm, _, args, _| {
        if let View::Obj(o) = (&arg(args, 0)).view() {
            if !set_integrity(vm, o, false)? {
                return vm.type_error("Cannot seal");
            }
        }
        Ok(arg(args, 0))
    }));
    gate!("Object__preventExtensions", vm, ctor, vm.def_fn(ctor, "preventExtensions", 1, |vm, _, args, _| {
        if let View::Obj(o) = (&arg(args, 0)).view() {
            if !vm.prevent_extensions(o)? {
                return vm.type_error("Cannot prevent extensions");
            }
        }
        Ok(arg(args, 0))
    }));
    gate!("Object__isFrozen", vm, ctor, vm.def_fn(ctor, "isFrozen", 1, |vm, _, args, _| match (&arg(args, 0)).view() {
        View::Obj(o) => Ok(Value::Bool(test_integrity(vm, o, true)?)),
        _ => Ok(Value::Bool(true)),
    }));
    gate!("Object__isSealed", vm, ctor, vm.def_fn(ctor, "isSealed", 1, |vm, _, args, _| match (&arg(args, 0)).view() {
        View::Obj(o) => Ok(Value::Bool(test_integrity(vm, o, false)?)),
        _ => Ok(Value::Bool(true)),
    }));
    gate!("Object__isExtensible", vm, ctor, vm.def_fn(ctor, "isExtensible", 1, |vm, _, args, _| match (&arg(args, 0)).view() {
        View::Obj(o) => Ok(Value::Bool(vm.is_extensible(o)?)),
        _ => Ok(Value::Bool(false)),
    }));
}

fn builtin_tag(vm: &mut Vm, o: &Obj) -> JsResult<&'static str> {
    let array = if o.is_proxy() { crate::proxy::is_array(vm, o)? } else { o.is_array() };
    if array {
        return Ok("Array");
    }
    Ok(match &o.borrow().class {
        Class::Error(_) => "Error",
        Class::Boolean(_) => "Boolean",
        Class::Number(_) => "Number",
        Class::String(_) => "String",
        Class::Date(_) => "Date",
        Class::RegExp(_) => "RegExp",
        Class::Arguments | Class::MappedArguments(_) => "Arguments",
        _ if o.is_callable() => "Function",
        _ => "Object",
    })
}

fn object_to_string(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let tag = match this.view() {
        View::Undefined => return Ok(Value::str("[object Undefined]")),
        View::Null => return Ok(Value::str("[object Null]")),
        other => {
            let o = vm.to_object(&other.to_value())?;
            let builtin = builtin_tag(vm, &o)?;
            match vm.get(&o, &PropKey::Sym(vm.sym.to_string_tag.clone()))?.view() {
                View::Str(s) => s.to_rust(),
                _ => builtin.to_string(),
            }
        }
    };
    Ok(Value::str(&format!("[object {tag}]")))
}

fn init_prototype(vm: &mut Vm, proto: &Obj) {
    gate!("Object_prototype__hasOwnProperty", vm, proto, vm.def_fn(proto, "hasOwnProperty", 1, |vm, this, args, _| {
        let key = vm.to_property_key(&arg(args, 0))?;
        if let View::Obj(o) = this.view() {
            let d = o.borrow();
            if matches!(d.class, Class::Ordinary | Class::Array | Class::Function(_)) {
                return Ok(Value::Bool(d.props.get(&key).is_some()));
            }
        }
        let o = vm.to_object(this)?;
        Ok(Value::Bool(vm.has_own_property(&o, &key)?))
    }));
    gate!("Object_prototype__isPrototypeOf", vm, proto, vm.def_fn(proto, "isPrototypeOf", 1, |vm, this, args, _| {
        let binding = arg(args, 0);
        let View::Obj(v) = binding.view() else {
            return Ok(Value::Bool(false));
        };
        let o = vm.to_object(this)?;
        let mut cur = vm.get_prototype_of(&v)?;
        while let Some(p) = cur {
            if p.ptr_eq(&o) {
                return Ok(Value::Bool(true));
            }
            cur = vm.get_prototype_of(&p)?;
        }
        Ok(Value::Bool(false))
    }));
    gate!("Object_prototype__propertyIsEnumerable", vm, proto, vm.def_fn(proto, "propertyIsEnumerable", 1, |vm, this, args, _| {
        let key = vm.to_property_key(&arg(args, 0))?;
        let o = vm.to_object(this)?;
        Ok(Value::Bool(vm.get_own_property(&o, &key)?.is_some_and(|p| p.enumerable())))
    }));
    gate!("Object_prototype__toString", vm, proto, vm.def_fn(proto, "toString", 0, |vm, this, _, _| object_to_string(vm, this)));
    gate!("Object_prototype__toLocaleString", vm, proto, vm.def_fn(proto, "toLocaleString", 0, |vm, this, _, _| vm.invoke(this, "toString", &[])));
    gate!("Object_prototype__valueOf", vm, proto, vm.def_fn(proto, "valueOf", 0, |vm, this, _, _| Ok(Value::Obj(vm.to_object(this)?))));

    let getter = vm.native_fn("get __proto__", 0, |vm, this, _, _| {
        let o = vm.to_object(this)?;
        Ok(vm.get_prototype_of(&o)?.map_or(Value::Null, Value::Obj))
    });
    let setter = vm.native_fn("set __proto__", 1, |vm, this, args, _| {
        if this.is_nullish() {
            return vm.type_error("Object.prototype.__proto__ called on null or undefined");
        }
        let binding = arg(args, 0);
        let proto = match binding.view() {
            View::Obj(p) => Some(p),
            View::Null => None,
            _ => return Ok(Value::Undefined),
        };
        if let View::Obj(o) = this.view() {
            if !vm.set_prototype_of(o, proto.copied())? {
                return vm.type_error("Cannot set prototype of this object");
            }
        }
        Ok(Value::Undefined)
    });
    proto
        .borrow_mut()
        .props
        .insert(PropKey::name("__proto__"), Prop::accessor(Some(getter), Some(setter), CONFIGURABLE));
}

pub fn init(vm: &mut Vm) {
    let proto = vm.intr.object_proto.clone();
    let ctor = vm.native_ctor("Object", 1, |vm, _, args, nt| {
        if let Some(nt) = nt {
            let is_object_ctor = vm.intr.ctors.get("Object").is_some_and(|c| c.ptr_eq(nt));
            if !is_object_ctor {
                let default = vm.intr.object_proto.clone();
                let proto = vm.proto_from_constructor(nt, &default)?;
                return Ok(Value::Obj(Obj::new(Some(proto), Class::Ordinary)));
            }
        }
        match arg(args, 0).view() {
            View::Undefined | View::Null => Ok(Value::Obj(vm.new_object())),
            v => Ok(Value::Obj(vm.to_object(&v.to_value())?)),
        }
    });
    link_constructor(vm, "Object", "Object.prototype", &ctor, &proto);
    init_statics(vm, &ctor);
    init_prototype(vm, &proto);
}
