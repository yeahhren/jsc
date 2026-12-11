use crate::value::View;
use super::install_global;
use super::object::{desc_to_object, to_desc};
use crate::native::arg;
use crate::object::Obj;
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn target(vm: &mut Vm, args: &[Value], name: &str) -> JsResult<Obj> {
    match arg(args, 0).view() {
        View::Obj(o) => Ok(*o),
        _ => vm.type_error(&format!("Reflect.{name} called on non-object")),
    }
}

fn list_from(vm: &mut Vm, v: &Value) -> JsResult<Vec<Value>> {
    match v.view() {
        View::Obj(o) => vm.array_like_to_vec(o),
        _ => vm.type_error("CreateListFromArrayLike called on non-object"),
    }
}

fn proto_arg(vm: &mut Vm, v: Value) -> JsResult<Option<Obj>> {
    match v.view() {
        View::Obj(o) => Ok(Some(*o)),
        View::Null => Ok(None),
        _ => vm.type_error("Object prototype may only be an Object or null"),
    }
}

pub fn init(vm: &mut Vm) {
    let reflect = vm.new_object();
    gate!("Reflect__apply", vm, reflect, vm.def_fn(&reflect, "apply", 3, |vm, _, args, _| {
        let f = arg(args, 0);
        if !f.is_callable() {
            return vm.type_error("Function.prototype.apply was called on a non-function");
        }
        let list = list_from(vm, &arg(args, 2))?;
        vm.call(&f, &arg(args, 1), &list)
    }));
    gate!("Reflect__construct", vm, reflect, vm.def_fn(&reflect, "construct", 2, |vm, _, args, _| {
        let f = arg(args, 0);
        if !matches!((&f).view(), View::Obj(o) if o.is_constructor()) {
            return vm.type_error("target is not a constructor");
        }
        let nt = match args.get(2) {
            None => None,
            Some(v) if v.as_object().is_some_and(|o| o.is_constructor()) => v.as_object().cloned(),
            Some(_) => return vm.type_error("newTarget is not a constructor"),
        };
        let list = list_from(vm, &arg(args, 1))?;
        vm.construct(&f, &list, nt.as_ref())
    }));
    gate!("Reflect__defineProperty", vm, reflect, vm.def_fn(&reflect, "defineProperty", 3, |vm, _, args, _| {
        let o = target(vm, args, "defineProperty")?;
        let key = vm.to_property_key(&arg(args, 1))?;
        let desc = to_desc(vm, &arg(args, 2))?;
        Ok(Value::Bool(vm.define_own_property(&o, &key, &desc)?))
    }));
    gate!("Reflect__deleteProperty", vm, reflect, vm.def_fn(&reflect, "deleteProperty", 2, |vm, _, args, _| {
        let o = target(vm, args, "deleteProperty")?;
        let key = vm.to_property_key(&arg(args, 1))?;
        Ok(Value::Bool(vm.delete(&o, &key)?))
    }));
    gate!("Reflect__get", vm, reflect, vm.def_fn(&reflect, "get", 2, |vm, _, args, _| {
        let o = target(vm, args, "get")?;
        let key = vm.to_property_key(&arg(args, 1))?;
        let receiver = args.get(2).cloned().unwrap_or_else(|| Value::Obj(o.clone()));
        vm.get_with_receiver(&o, &key, &receiver)
    }));
    gate!("Reflect__getOwnPropertyDescriptor", vm, reflect, vm.def_fn(&reflect, "getOwnPropertyDescriptor", 2, |vm, _, args, _| {
        let o = target(vm, args, "getOwnPropertyDescriptor")?;
        let key = vm.to_property_key(&arg(args, 1))?;
        match vm.get_own_property(&o, &key)? {
            Some(p) => Ok(desc_to_object(vm, &crate::property::Desc::from_prop(&p))),
            None => Ok(Value::Undefined),
        }
    }));
    gate!("Reflect__getPrototypeOf", vm, reflect, vm.def_fn(&reflect, "getPrototypeOf", 1, |vm, _, args, _| {
        let o = target(vm, args, "getPrototypeOf")?;
        Ok(vm.get_prototype_of(&o)?.map_or(Value::Null, Value::Obj))
    }));
    gate!("Reflect__has", vm, reflect, vm.def_fn(&reflect, "has", 2, |vm, _, args, _| {
        let o = target(vm, args, "has")?;
        let key = vm.to_property_key(&arg(args, 1))?;
        Ok(Value::Bool(vm.has_property(&o, &key)?))
    }));
    gate!("Reflect__isExtensible", vm, reflect, vm.def_fn(&reflect, "isExtensible", 1, |vm, _, args, _| {
        let o = target(vm, args, "isExtensible")?;
        Ok(Value::Bool(vm.is_extensible(&o)?))
    }));
    gate!("Reflect__ownKeys", vm, reflect, vm.def_fn(&reflect, "ownKeys", 1, |vm, _, args, _| {
        let o = target(vm, args, "ownKeys")?;
        let keys: Vec<Value> = vm.own_keys(&o)?.iter().map(PropKey::to_value).collect();
        Ok(Value::Obj(vm.new_array(keys)))
    }));
    gate!("Reflect__preventExtensions", vm, reflect, vm.def_fn(&reflect, "preventExtensions", 1, |vm, _, args, _| {
        let o = target(vm, args, "preventExtensions")?;
        Ok(Value::Bool(vm.prevent_extensions(&o)?))
    }));
    gate!("Reflect__set", vm, reflect, vm.def_fn(&reflect, "set", 3, |vm, _, args, _| {
        let o = target(vm, args, "set")?;
        let key = vm.to_property_key(&arg(args, 1))?;
        let receiver = args.get(3).cloned().unwrap_or_else(|| Value::Obj(o.clone()));
        Ok(Value::Bool(vm.set(&o, &key, arg(args, 2), &receiver)?))
    }));
    gate!("Reflect__setPrototypeOf", vm, reflect, vm.def_fn(&reflect, "setPrototypeOf", 2, |vm, _, args, _| {
        let o = target(vm, args, "setPrototypeOf")?;
        let proto = proto_arg(vm, arg(args, 1))?;
        Ok(Value::Bool(vm.set_prototype_of(&o, proto)?))
    }));
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    reflect.borrow_mut().props.insert(tag, Prop::data(Value::str("Reflect"), CONFIGURABLE));
    install_global(vm, "Reflect", Value::Obj(reflect));
}
