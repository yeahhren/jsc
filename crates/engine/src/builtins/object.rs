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
    let Value::Obj(o) = v else {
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
    match v {
        Value::Obj(o) => Ok(o.clone()),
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

fn enumerable_own(vm: &mut Vm, o: &Obj, kind: Kind) -> JsResult<Vec<Value>> {
    let mut out = Vec::new();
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
                out.push(Value::Obj(vm.new_array(vec![k, v])));
            }
        }
    }
    Ok(out)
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
    vm.def_fn(ctor, "getPrototypeOf", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        Ok(vm.get_prototype_of(&o)?.map_or(Value::Null, Value::Obj))
    });
    vm.def_fn(ctor, "setPrototypeOf", 2, |vm, _, args, _| {
        let target = arg(args, 0);
        if target.is_nullish() {
            return vm.type_error("Object.setPrototypeOf called on null or undefined");
        }
        let proto = match arg(args, 1) {
            Value::Obj(p) => Some(p),
            Value::Null => None,
            _ => return vm.type_error("Object prototype may only be an Object or null"),
        };
        if let Value::Obj(o) = &target {
            if !vm.set_prototype_of(o, proto)? {
                return vm.type_error("Cannot set prototype of this object");
            }
        }
        Ok(target)
    });
    vm.def_fn(ctor, "create", 2, |vm, _, args, _| {
        let proto = match arg(args, 0) {
            Value::Obj(p) => Some(p),
            Value::Null => None,
            _ => return vm.type_error("Object prototype may only be an Object or null"),
        };
        let o = Obj::new(proto, Class::Ordinary);
        if !arg(args, 1).is_undefined() {
            define_properties(vm, &o, &arg(args, 1))?;
        }
        Ok(Value::Obj(o))
    });
    vm.def_fn(ctor, "defineProperty", 3, |vm, _, args, _| {
        let o = this_object(vm, &arg(args, 0))?;
        let key = vm.to_property_key(&arg(args, 1))?;
        let d = to_desc(vm, &arg(args, 2))?;
        define_property_or_throw(vm, &o, &key, &d)?;
        Ok(Value::Obj(o))
    });
    vm.def_fn(ctor, "defineProperties", 2, |vm, _, args, _| {
        let o = this_object(vm, &arg(args, 0))?;
        define_properties(vm, &o, &arg(args, 1))?;
        Ok(Value::Obj(o))
    });
    vm.def_fn(ctor, "getOwnPropertyDescriptor", 2, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        let key = vm.to_property_key(&arg(args, 1))?;
        match vm.get_own_property(&o, &key)? {
            Some(p) => Ok(desc_to_object(vm, &Desc::from_prop(&p))),
            None => Ok(Value::Undefined),
        }
    });
    vm.def_fn(ctor, "getOwnPropertyDescriptors", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        let out = vm.new_object();
        for key in vm.own_keys(&o)? {
            if let Some(p) = vm.get_own_property(&o, &key)? {
                let d = desc_to_object(vm, &Desc::from_prop(&p));
                vm.create_data_property(&out, &key, d)?;
            }
        }
        Ok(Value::Obj(out))
    });
    vm.def_fn(ctor, "getOwnPropertyNames", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        keys_array(vm, &o, false)
    });
    vm.def_fn(ctor, "getOwnPropertySymbols", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        keys_array(vm, &o, true)
    });
    vm.def_fn(ctor, "keys", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        let items = enumerable_own(vm, &o, Kind::Keys)?;
        Ok(Value::Obj(vm.new_array(items)))
    });
    vm.def_fn(ctor, "values", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        let items = enumerable_own(vm, &o, Kind::Values)?;
        Ok(Value::Obj(vm.new_array(items)))
    });
    vm.def_fn(ctor, "entries", 1, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        let items = enumerable_own(vm, &o, Kind::Entries)?;
        Ok(Value::Obj(vm.new_array(items)))
    });
    vm.def_fn(ctor, "assign", 2, |vm, _, args, _| {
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
    });
    vm.def_fn(ctor, "fromEntries", 1, |vm, _, args, _| {
        let out = vm.new_object();
        for entry in vm.iterate_to_vec(&arg(args, 0))? {
            if !entry.is_object() {
                return vm.type_error("Iterator value is not an entry object");
            }
            let k = vm.get_v(&entry, &PropKey::Index(0))?;
            let v = vm.get_v(&entry, &PropKey::Index(1))?;
            let key = vm.to_property_key(&k)?;
            vm.create_data_property(&out, &key, v)?;
        }
        Ok(Value::Obj(out))
    });
    vm.def_fn(ctor, "hasOwn", 2, |vm, _, args, _| {
        let o = vm.to_object(&arg(args, 0))?;
        let key = vm.to_property_key(&arg(args, 1))?;
        Ok(Value::Bool(vm.has_own_property(&o, &key)?))
    });
    vm.def_fn(ctor, "is", 2, |_, _, args, _| Ok(Value::Bool(crate::convert::same_value(&arg(args, 0), &arg(args, 1)))));
    vm.def_fn(ctor, "freeze", 1, |vm, _, args, _| {
        if let Value::Obj(o) = &arg(args, 0) {
            if !set_integrity(vm, o, true)? {
                return vm.type_error("Cannot freeze");
            }
        }
        Ok(arg(args, 0))
    });
    vm.def_fn(ctor, "seal", 1, |vm, _, args, _| {
        if let Value::Obj(o) = &arg(args, 0) {
            if !set_integrity(vm, o, false)? {
                return vm.type_error("Cannot seal");
            }
        }
        Ok(arg(args, 0))
    });
    vm.def_fn(ctor, "preventExtensions", 1, |vm, _, args, _| {
        if let Value::Obj(o) = &arg(args, 0) {
            if !vm.prevent_extensions(o)? {
                return vm.type_error("Cannot prevent extensions");
            }
        }
        Ok(arg(args, 0))
    });
    vm.def_fn(ctor, "isFrozen", 1, |vm, _, args, _| match &arg(args, 0) {
        Value::Obj(o) => Ok(Value::Bool(test_integrity(vm, o, true)?)),
        _ => Ok(Value::Bool(true)),
    });
    vm.def_fn(ctor, "isSealed", 1, |vm, _, args, _| match &arg(args, 0) {
        Value::Obj(o) => Ok(Value::Bool(test_integrity(vm, o, false)?)),
        _ => Ok(Value::Bool(true)),
    });
    vm.def_fn(ctor, "isExtensible", 1, |vm, _, args, _| match &arg(args, 0) {
        Value::Obj(o) => Ok(Value::Bool(vm.is_extensible(o)?)),
        _ => Ok(Value::Bool(false)),
    });
}

fn builtin_tag(o: &Obj) -> &'static str {
    match &o.borrow().class {
        Class::Array => "Array",
        Class::Error => "Error",
        Class::Boolean(_) => "Boolean",
        Class::Number(_) => "Number",
        Class::BigInt(_) => "BigInt",
        Class::String(_) => "String",
        Class::Date(_) => "Date",
        Class::Arguments => "Arguments",
        Class::Function(_) => "Function",
        _ => "Object",
    }
}

fn object_to_string(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let tag = match this {
        Value::Undefined => return Ok(Value::str("[object Undefined]")),
        Value::Null => return Ok(Value::str("[object Null]")),
        other => {
            let o = vm.to_object(other)?;
            let builtin = builtin_tag(&o);
            match vm.get(&o, &PropKey::Sym(vm.sym.to_string_tag.clone()))? {
                Value::Str(s) => s.to_rust(),
                _ => builtin.to_string(),
            }
        }
    };
    Ok(Value::str(&format!("[object {tag}]")))
}

fn init_prototype(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "hasOwnProperty", 1, |vm, this, args, _| {
        let key = vm.to_property_key(&arg(args, 0))?;
        let o = vm.to_object(this)?;
        Ok(Value::Bool(vm.has_own_property(&o, &key)?))
    });
    vm.def_fn(proto, "isPrototypeOf", 1, |vm, this, args, _| {
        let Value::Obj(v) = arg(args, 0) else {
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
    });
    vm.def_fn(proto, "propertyIsEnumerable", 1, |vm, this, args, _| {
        let key = vm.to_property_key(&arg(args, 0))?;
        let o = vm.to_object(this)?;
        Ok(Value::Bool(vm.get_own_property(&o, &key)?.is_some_and(|p| p.enumerable())))
    });
    vm.def_fn(proto, "toString", 0, |vm, this, _, _| object_to_string(vm, this));
    vm.def_fn(proto, "toLocaleString", 0, |vm, this, _, _| vm.invoke(this, "toString", &[]));
    vm.def_fn(proto, "valueOf", 0, |vm, this, _, _| Ok(Value::Obj(vm.to_object(this)?)));

    let getter = vm.native_fn("get __proto__", 0, |vm, this, _, _| {
        let o = vm.to_object(this)?;
        Ok(vm.get_prototype_of(&o)?.map_or(Value::Null, Value::Obj))
    });
    let setter = vm.native_fn("set __proto__", 1, |vm, this, args, _| {
        if this.is_nullish() {
            return vm.type_error("Object.prototype.__proto__ called on null or undefined");
        }
        let proto = match arg(args, 0) {
            Value::Obj(p) => Some(p),
            Value::Null => None,
            _ => return Ok(Value::Undefined),
        };
        if let Value::Obj(o) = this {
            if !vm.set_prototype_of(o, proto)? {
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
        match arg(args, 0) {
            Value::Undefined | Value::Null => Ok(Value::Obj(vm.new_object())),
            v => Ok(Value::Obj(vm.to_object(&v)?)),
        }
    });
    link_constructor(vm, "Object", "Object.prototype", &ctor, &proto);
    init_statics(vm, &ctor);
    init_prototype(vm, &proto);
}
