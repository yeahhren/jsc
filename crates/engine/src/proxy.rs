use crate::value::View;
use crate::builtins::object::{desc_to_object, to_desc};
use crate::object::{Class, Obj};
use crate::ops::apply_desc;
use crate::property::{Desc, Prop, PropKey, SlotRef};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

struct Parts {
    target: Obj,
    handler: Obj,
    trap: Option<Value>,
}

fn parts(vm: &mut Vm, o: &Obj, name: &str) -> JsResult<Parts> {
    let (target, handler) = match &o.borrow().class {
        Class::Proxy(p) => (p.target.clone(), p.handler.clone()),
        _ => (None, None),
    };
    let (Some(target), Some(handler)) = (target, handler) else {
        return vm.type_error(&format!("Cannot perform '{name}' on a proxy that has been revoked"));
    };
    let trap = vm.get_method(&Value::Obj(handler.clone()), &PropKey::name(name))?;
    Ok(Parts { target, handler, trap })
}

fn same_prop_value(a: &Value, b: &Value) -> bool {
    crate::convert::same_value(a, b)
}

fn prop_compatible(extensible: bool, desc: &Desc, current: Option<&Prop>) -> bool {
    apply_desc(current, desc, extensible).is_some()
}

pub fn get_prototype_of(vm: &mut Vm, o: &Obj) -> JsResult<Option<Obj>> {
    let p = parts(vm, o, "getPrototypeOf")?;
    let Some(trap) = p.trap else {
        return vm.get_prototype_of(&p.target);
    };
    let r = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone())])?;
    let proto = match r.view() {
        View::Obj(x) => Some(x),
        View::Null => None,
        _ => return vm.type_error("'getPrototypeOf' on proxy: trap returned neither object nor null"),
    };
    if vm.is_extensible(&p.target)? {
        return Ok(proto.copied());
    }
    let actual = vm.get_prototype_of(&p.target)?;
    if actual != proto.copied() {
        return vm.type_error("'getPrototypeOf' on proxy: proxy target is non-extensible but the trap did not return its actual prototype");
    }
    Ok(proto.copied())
}

pub fn set_prototype_of(vm: &mut Vm, o: &Obj, proto: Option<Obj>) -> JsResult<bool> {
    let p = parts(vm, o, "setPrototypeOf")?;
    let Some(trap) = p.trap else {
        return vm.set_prototype_of(&p.target, proto);
    };
    let pv = proto.clone().map_or(Value::Null, Value::Obj);
    let ok = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone()), pv])?.to_boolean();
    if !ok {
        return Ok(false);
    }
    if vm.is_extensible(&p.target)? {
        return Ok(true);
    }
    let actual = vm.get_prototype_of(&p.target)?;
    if actual != proto {
        return vm.type_error("'setPrototypeOf' on proxy: trap returned truish for setting a new prototype on the non-extensible proxy target");
    }
    Ok(true)
}

pub fn is_extensible(vm: &mut Vm, o: &Obj) -> JsResult<bool> {
    let p = parts(vm, o, "isExtensible")?;
    let Some(trap) = p.trap else {
        return vm.is_extensible(&p.target);
    };
    let r = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone())])?.to_boolean();
    if r != vm.is_extensible(&p.target)? {
        return vm.type_error("'isExtensible' on proxy: trap result does not reflect extensibility of proxy target");
    }
    Ok(r)
}

pub fn prevent_extensions(vm: &mut Vm, o: &Obj) -> JsResult<bool> {
    let p = parts(vm, o, "preventExtensions")?;
    let Some(trap) = p.trap else {
        return vm.prevent_extensions(&p.target);
    };
    let r = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone())])?.to_boolean();
    if r && vm.is_extensible(&p.target)? {
        return vm.type_error("'preventExtensions' on proxy: trap returned truish but the proxy target is extensible");
    }
    Ok(r)
}

pub fn get_own_property(vm: &mut Vm, o: &Obj, k: &PropKey) -> JsResult<Option<Prop>> {
    let p = parts(vm, o, "getOwnPropertyDescriptor")?;
    let Some(trap) = p.trap else {
        return vm.get_own_property(&p.target, k);
    };
    let r = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone()), k.to_value()])?;
    if !r.is_object() && !r.is_undefined() {
        return vm.type_error("'getOwnPropertyDescriptor' on proxy: trap returned neither object nor undefined");
    }
    let target_desc = vm.get_own_property(&p.target, k)?;
    if r.is_undefined() {
        let Some(td) = target_desc else {
            return Ok(None);
        };
        if !td.configurable() {
            return vm.type_error(
                "'getOwnPropertyDescriptor' on proxy: trap returned undefined for a non-configurable property",
            );
        }
        if !vm.is_extensible(&p.target)? {
            return vm.type_error("'getOwnPropertyDescriptor' on proxy: trap returned undefined for a property of a non-extensible target");
        }
        return Ok(None);
    }
    let extensible = vm.is_extensible(&p.target)?;
    let mut desc = to_desc(vm, &r)?;
    if !desc.is_accessor() {
        desc.value.get_or_insert(Value::Undefined);
        desc.writable.get_or_insert(false);
    } else {
        desc.get.get_or_insert(Value::Undefined);
        desc.set.get_or_insert(Value::Undefined);
    }
    desc.enumerable.get_or_insert(false);
    desc.configurable.get_or_insert(false);
    if !prop_compatible(extensible, &desc, target_desc.as_ref()) {
        return vm.type_error(
            "'getOwnPropertyDescriptor' on proxy: trap returned descriptor incompatible with the target property",
        );
    }
    let result = apply_desc(None, &desc, true);
    if desc.configurable == Some(false) {
        match &target_desc {
            None => {
                return vm.type_error(
                    "'getOwnPropertyDescriptor' on proxy: trap reported non-configurability for a missing property",
                )
            }
            Some(td) if td.configurable() => {
                return vm.type_error("'getOwnPropertyDescriptor' on proxy: trap reported non-configurability for a configurable property");
            }
            Some(td) if !td.is_accessor() && td.writable() && desc.writable == Some(false) => {
                return vm.type_error("'getOwnPropertyDescriptor' on proxy: trap reported non-writability for a writable property");
            }
            _ => {}
        }
    }
    Ok(result)
}

pub fn define_own_property(vm: &mut Vm, o: &Obj, k: &PropKey, d: &Desc) -> JsResult<bool> {
    let p = parts(vm, o, "defineProperty")?;
    let Some(trap) = p.trap else {
        return vm.define_own_property(&p.target, k, d);
    };
    let dobj = desc_to_object(vm, d);
    let ok = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone()), k.to_value(), dobj])?.to_boolean();
    if !ok {
        return Ok(false);
    }
    let target_desc = vm.get_own_property(&p.target, k)?;
    let extensible = vm.is_extensible(&p.target)?;
    let setting_non_configurable = d.configurable == Some(false);
    match &target_desc {
        None => {
            if !extensible {
                return vm.type_error("'defineProperty' on proxy: trap returned truish for adding a property to the non-extensible target");
            }
            if setting_non_configurable {
                return vm.type_error("'defineProperty' on proxy: trap returned truish for defining non-configurable property which does not exist on the target");
            }
        }
        Some(td) => {
            if !prop_compatible(extensible, d, Some(td)) {
                return vm.type_error("'defineProperty' on proxy: trap returned truish for adding a property incompatible with the existing property of the target");
            }
            if setting_non_configurable && td.configurable() {
                return vm.type_error("'defineProperty' on proxy: trap returned truish for defining non-configurable property which is configurable in the target");
            }
            if !td.is_accessor() && !td.configurable() && td.writable() && d.writable == Some(false) {
                return vm.type_error("'defineProperty' on proxy: trap returned truish for defining non-writable property which is writable in the target");
            }
        }
    }
    Ok(true)
}

pub fn has(vm: &mut Vm, o: &Obj, k: &PropKey) -> JsResult<bool> {
    let p = parts(vm, o, "has")?;
    let Some(trap) = p.trap else {
        return vm.has_property(&p.target, k);
    };
    let r = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone()), k.to_value()])?.to_boolean();
    if !r {
        if let Some(td) = vm.get_own_property(&p.target, k)? {
            if !td.configurable() {
                return vm
                    .type_error("'has' on proxy: trap returned falsish for a non-configurable property of the target");
            }
            if !vm.is_extensible(&p.target)? {
                return vm
                    .type_error("'has' on proxy: trap returned falsish for a property of a non-extensible target");
            }
        }
    }
    Ok(r)
}

pub fn get(vm: &mut Vm, o: &Obj, k: &PropKey, receiver: &Value) -> JsResult<Value> {
    let p = parts(vm, o, "get")?;
    let Some(trap) = p.trap else {
        return vm.get_with_receiver(&p.target, k, receiver);
    };
    let v = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone()), k.to_value(), receiver.clone()])?;
    if let Some(td) = vm.get_own_property(&p.target, k)? {
        if !td.configurable() {
            match td.slot() {
                SlotRef::Data(tv) if !td.writable() && !same_prop_value(tv, &v) => {
                    return vm.type_error("'get' on proxy: property is a read-only and non-configurable data property on the proxy target but the proxy did not return its actual value");
                }
                SlotRef::Accessor(a) if a.get.is_none() && !v.is_undefined() => {
                    return vm.type_error("'get' on proxy: property is a non-configurable accessor property on the proxy target and does not have a getter function, but the trap did not return 'undefined'");
                }
                _ => {}
            }
        }
    }
    Ok(v)
}

pub fn set(vm: &mut Vm, o: &Obj, k: &PropKey, v: Value, receiver: &Value) -> JsResult<bool> {
    let p = parts(vm, o, "set")?;
    let Some(trap) = p.trap else {
        return vm.set(&p.target, k, v, receiver);
    };
    let args = [Value::Obj(p.target.clone()), k.to_value(), v.clone(), receiver.clone()];
    let ok = vm.call(&trap, &Value::Obj(p.handler), &args)?.to_boolean();
    if !ok {
        return Ok(false);
    }
    if let Some(td) = vm.get_own_property(&p.target, k)? {
        if !td.configurable() {
            match td.slot() {
                SlotRef::Data(tv) if !td.writable() && !same_prop_value(tv, &v) => {
                    return vm.type_error("'set' on proxy: trap returned truish for property which exists in the proxy target as a non-configurable and non-writable data property with a different value");
                }
                SlotRef::Accessor(a) if a.set.is_none() => {
                    return vm.type_error("'set' on proxy: trap returned truish for property which exists in the proxy target as a non-configurable and non-writable accessor property without a setter");
                }
                _ => {}
            }
        }
    }
    Ok(true)
}

pub fn delete(vm: &mut Vm, o: &Obj, k: &PropKey) -> JsResult<bool> {
    let p = parts(vm, o, "deleteProperty")?;
    let Some(trap) = p.trap else {
        return vm.delete(&p.target, k);
    };
    let ok = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone()), k.to_value()])?.to_boolean();
    if !ok {
        return Ok(false);
    }
    if let Some(td) = vm.get_own_property(&p.target, k)? {
        if !td.configurable() {
            return vm.type_error("'deleteProperty' on proxy: trap returned truish for property which is non-configurable in the proxy target");
        }
        if !vm.is_extensible(&p.target)? {
            return vm.type_error(
                "'deleteProperty' on proxy: trap returned truish for a property of a non-extensible proxy target",
            );
        }
    }
    Ok(true)
}

pub fn own_keys(vm: &mut Vm, o: &Obj) -> JsResult<Vec<PropKey>> {
    let p = parts(vm, o, "ownKeys")?;
    let Some(trap) = p.trap else {
        return vm.own_keys(&p.target).map(|k| k.into_inner());
    };
    let r = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone())])?;
    let View::Obj(ro) = (&r).view() else {
        return vm.type_error("CreateListFromArrayLike called on non-object");
    };
    let items = crate::gc::root::Rooted::new(vm.array_like_to_vec(ro)?);
    let mut keys = crate::gc::root::Rooted::new(Vec::<PropKey>::with_capacity(items.len()));
    for item in &items {
        if !matches!(item.view(), View::Str(_) | View::Sym(_)) {
            return vm
                .type_error("proxy [[OwnPropertyKeys]] must return an array with only string and symbol elements");
        }
        let key = vm.to_property_key(item)?;
        if keys.contains(&key) {
            return vm.type_error("'ownKeys' on proxy: trap returned duplicate entries");
        }
        keys.push(key);
    }
    let extensible = vm.is_extensible(&p.target)?;
    let target_keys = vm.own_keys(&p.target)?;
    let mut configurable_keys = Vec::new();
    let mut nonconfigurable_keys = Vec::new();
    for k in target_keys {
        match vm.get_own_property(&p.target, &k)? {
            Some(pr) if !pr.configurable() => nonconfigurable_keys.push(k),
            _ => configurable_keys.push(k),
        }
    }
    if extensible && nonconfigurable_keys.is_empty() {
        return Ok(keys.into_inner());
    }
    let mut unchecked: Vec<&PropKey> = keys.iter().collect();
    for k in &nonconfigurable_keys {
        match unchecked.iter().position(|u| *u == k) {
            Some(i) => {
                unchecked.remove(i);
            }
            None => {
                return vm
                    .type_error("'ownKeys' on proxy: trap result did not include a non-configurable key of the target")
            }
        }
    }
    if extensible {
        return Ok(keys.into_inner());
    }
    for k in &configurable_keys {
        match unchecked.iter().position(|u| *u == k) {
            Some(i) => {
                unchecked.remove(i);
            }
            None => {
                return vm.type_error(
                    "'ownKeys' on proxy: trap result did not include all keys of the non-extensible target",
                )
            }
        }
    }
    if !unchecked.is_empty() {
        return vm.type_error("'ownKeys' on proxy: trap returned extra keys but proxy target is non-extensible");
    }
    Ok(keys.into_inner())
}

pub fn is_array(vm: &mut Vm, o: &Obj) -> JsResult<bool> {
    let target = match &o.borrow().class {
        Class::Proxy(p) if p.handler.is_some() => p.target.clone(),
        _ => None,
    };
    let Some(target) = target else {
        return vm.type_error("Cannot perform 'IsArray' on a proxy that has been revoked");
    };
    if target.is_proxy() {
        return is_array(vm, &target);
    }
    Ok(target.is_array())
}

pub fn call(vm: &mut Vm, o: &Obj, this: &Value, args: &[Value]) -> JsResult<Value> {
    let p = parts(vm, o, "apply")?;
    let Some(trap) = p.trap else {
        return vm.call_obj(&p.target, this, args);
    };
    let list = Value::Obj(vm.new_array(args.to_vec()));
    vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone()), this.clone(), list])
}

pub fn construct(vm: &mut Vm, o: &Obj, args: &[Value], nt: &Obj) -> JsResult<Value> {
    let p = parts(vm, o, "construct")?;
    let Some(trap) = p.trap else {
        let nt = if nt.ptr_eq(o) { p.target.clone() } else { nt.clone() };
        return vm.construct(&Value::Obj(p.target.clone()), args, Some(&nt));
    };
    let list = Value::Obj(vm.new_array(args.to_vec()));
    let r = vm.call(&trap, &Value::Obj(p.handler), &[Value::Obj(p.target.clone()), list, Value::Obj(nt.clone())])?;
    if !r.is_object() {
        return vm.type_error("proxy [[Construct]] must return an object");
    }
    Ok(r)
}
