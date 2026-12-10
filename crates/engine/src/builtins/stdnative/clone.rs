use super::*;
use crate::builtins::collections;
use crate::property::{Prop, PropKey, SlotRef, ALL};
use crate::shape::Shape;
use rustc_hash::FxHashMap;


pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "web.cloneFast" => (clone_fast, 1, "cloneFast"),
        "web.uncloneable" => (uncloneable, 1, "uncloneable"),
        "web.structuredClone" => (structured_clone, 2, "structuredClone"),
        "web.setCloneSlow" => (set_clone_slow, 1, "setCloneSlow"),
        _ => return None,
    })
}

const SLOW_KEY: &str = "structuredClone.slow";

fn set_clone_slow(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    if let Some(o) = args.first().and_then(|v| v.as_object()) {
        vm.intr.ctors.insert(SLOW_KEY, o.clone());
    }
    Ok(Value::Undefined)
}

fn structured_clone(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let Some(v) = args.first() else {
        return throw_code(vm, ErrorKind::Type, "ERR_MISSING_ARGS", "The \"The value argument must be specified\" argument must be specified");
    };
    let plain = args.get(1).map_or(true, |o| o.is_undefined());
    match v.view() {
        View::Obj(o) => {
            if plain && !o.is_callable() {
                let mut cx = Cx { seen: FxHashMap::default(), depth: 0 };
                if let Some(r) = clone_obj(vm, &mut cx, o) {
                    return Ok(r);
                }
            }
        }
        View::Sym(_) => {}
        _ if plain => return Ok(v.clone()),
        _ => {}
    }
    let Some(slow) = vm.intr.ctors.get(SLOW_KEY).cloned() else { return Ok(Value::Undefined) };
    vm.call(&Value::Obj(slow), &Value::Undefined, args)
}

fn data_prop(o: &Obj, key: &PropKey) -> Option<Value> {
    let mut cur = o.clone();
    for _ in 0..10000 {
        if cur.is_proxy() || cur.is_namespace() {
            return None;
        }
        let next = {
            let d = cur.borrow();
            match d.props.get(key) {
                Some(crate::property::PropRef::Elem(v)) => return Some(v),
                Some(crate::property::PropRef::Stored(p)) => {
                    return match p.slot() {
                        SlotRef::Data(v) => Some(v.clone()),
                        SlotRef::Accessor(_) => None,
                    }
                }
                None => d.proto.clone(),
            }
        };
        cur = next?;
    }
    None
}

fn class_tag(o: &Obj) -> &'static str {
    match &o.borrow().class {
        Class::Arguments | Class::MappedArguments(_) => "Arguments",
        Class::Error(_) => "Error",
        Class::Boolean(_) => "Boolean",
        Class::Number(_) => "Number",
        Class::String(_) => "String",
        Class::Date(_) => "Date",
        Class::RegExp(_) => "RegExp",
        Class::Array => "Array",
        Class::Function(_) => "Function",
        _ => "Object",
    }
}

fn describe(vm: &mut Vm, o: &Obj) -> JsStr {
    let to_string = PropKey::name("toString");
    let default = data_prop(&vm.intr.object_proto, &to_string);
    let own = data_prop(o, &to_string);
    let same = match (own.as_ref().and_then(|v| v.as_object()), default.as_ref().and_then(|v| v.as_object())) {
        (Some(a), Some(b)) => a.ptr_eq(b),
        _ => false,
    };
    if same {
        let ctor = data_prop(o, &PropKey::name("constructor"));
        if let Some(c) = ctor.as_ref().and_then(|v| v.as_object()) {
            {
                if c.is_callable() {
                    if let Some(name) = data_prop(c, &PropKey::name("name")) {
                        if let View::Str(s) = name.view() {
                            if !s.units().is_empty() {
                                let mut u: Vec<u16> = "#<".encode_utf16().collect();
                                u.extend_from_slice(&*s.units());
                                u.push(b'>' as u16);
                                return JsStr::new(u);
                            }
                        }
                    }
                }
            }
        }
    }
    let tag_key = PropKey::Sym(vm.sym.to_string_tag.clone());
    let mut u: Vec<u16> = "[object ".encode_utf16().collect();
    match data_prop(o, &tag_key).as_ref().map(|v| v.view()) {
        Some(View::Str(s)) => u.extend_from_slice(&*s.units()),
        _ => u.extend(class_tag(o).encode_utf16()),
    }
    u.push(b']' as u16);
    JsStr::new(u)
}

fn uncloneable(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let Some(mut o) = args.first().and_then(|v| v.as_object()).cloned() else { return Ok(Value::Undefined) };
    let mut proxied = false;
    for _ in 0..10000 {
        let target = match &o.borrow().class {
            Class::Proxy(p) => Some(if p.handler.is_some() { p.target.clone() } else { None }),
            _ => None,
        };
        match target {
            Some(Some(t)) => {
                proxied = true;
                o = t;
            }
            Some(None) => return Ok(Value::Str(JsStr::from("null"))),
            None => break,
        }
    }
    let ok = match &o.borrow().class {
        Class::Ordinary | Class::Array | Class::Error(_) | Class::Boolean(_) | Class::Number(_) | Class::BigInt(_) | Class::String(_) | Class::Date(_) | Class::RegExp(_) | Class::ArrayBuffer(_) | Class::TypedArray(_) | Class::DataView(_) => !proxied,
        Class::Host(h) => !proxied && (h.is::<collections::MapData>() || h.is::<collections::SetData>()),
        _ => false,
    };
    if ok {
        return Ok(Value::Undefined);
    }
    Ok(Value::Str(describe(vm, &o)))
}

struct Cx {
    seen: FxHashMap<usize, Value>,
    depth: u32,
}

fn clone_fast(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let v = args.first().cloned().unwrap_or(Value::Undefined);
    let mut cx = Cx { seen: FxHashMap::default(), depth: 0 };
    Ok(clone_val(vm, &mut cx, &v).unwrap_or(Value::Undefined))
}

fn clone_val(vm: &mut Vm, cx: &mut Cx, v: &Value) -> Option<Value> {
    match v.view() {
        View::Obj(o) => clone_obj(vm, cx, o),
        View::Sym(_) => None,
        _ => Some(v.clone()),
    }
}

fn clone_obj(vm: &mut Vm, cx: &mut Cx, o: &Obj) -> Option<Value> {
    if let Some(v) = cx.seen.get(&o.id()) {
        return Some(v.clone());
    }
    if o.is_proxy() || o.is_namespace() || o.is_callable() || cx.depth >= 512 {
        return None;
    }
    let kind = match o.borrow().class {
        Class::Ordinary => 0,
        Class::Array => 1,
        Class::Host(_) => 2,
        _ => return None,
    };
    if kind != 1 && !o.borrow().proto.as_ref().is_some_and(|p| p.ptr_eq(&vm.intr.object_proto)) && super::url::kind_of(vm, o) != 0 {
        return None;
    }
    cx.depth += 1;
    let r = match kind {
        0 => clone_plain(vm, cx, o),
        1 => clone_array(vm, cx, o),
        _ => clone_collection(vm, cx, o),
    };
    cx.depth -= 1;
    r
}

fn clone_collection(vm: &mut Vm, cx: &mut Cx, o: &Obj) -> Option<Value> {
    let (is_map, entries) = collections::snapshot_entries(o)?;
    let proto = vm.intr.protos.get(if is_map { "Map.prototype" } else { "Set.prototype" }).cloned()?;
    let out = if is_map {
        Obj::new(Some(proto), Class::Host(Box::new(collections::MapData(Default::default()))))
    } else {
        Obj::new(Some(proto), Class::Host(Box::new(collections::SetData(Default::default()))))
    };
    cx.seen.insert(o.id(), Value::Obj(out.clone()));
    let mut cloned = Vec::with_capacity(entries.len());
    for (k, v) in &entries {
        let k = clone_val(vm, cx, k)?;
        let v = if is_map { clone_val(vm, cx, v)? } else { Value::Undefined };
        cloned.push((k, v));
    }
    collections::with_table(&out, is_map, |t| {
        for (k, v) in cloned {
            t.set(k, v);
        }
    })?;
    Some(Value::Obj(out))
}

fn clone_plain(vm: &mut Vm, cx: &mut Cx, o: &Obj) -> Option<Value> {
    let (shape, entries): (Option<&'static Shape>, Vec<(PropKey, Value)>) = {
        let d = o.borrow();
        if d.props.is_sparse() || d.props.elems().len() != 0 {
            return None;
        }
        let mut all = true;
        let mut entries = Vec::new();
        for (k, p) in d.props.named_iter() {
            match k {
                PropKey::Index(_) => return None,
                PropKey::Str(_) if p.enumerable() => match p.slot() {
                    SlotRef::Data(val) => entries.push((k.clone(), val.clone())),
                    SlotRef::Accessor(_) => return None,
                },
                _ => all = false,
            }
        }
        (if all { d.props.shaped() } else { None }, entries)
    };
    let out = Obj::with_inline(Some(vm.intr.object_proto.clone()), Class::Ordinary, entries.len().max(2));
    cx.seen.insert(o.id(), Value::Obj(out.clone()));
    let mut vals = Vec::with_capacity(entries.len());
    for (_, v) in &entries {
        vals.push(clone_val(vm, cx, v)?);
    }
    {
        let mut d = out.borrow_mut();
        match shape {
            Some(sh) => d.props.init_shaped(sh, vals.into_iter().map(|v| Prop::data(v, ALL))),
            None => {
                for ((k, _), v) in entries.into_iter().zip(vals) {
                    d.props.insert(k, Prop::data(v, ALL));
                }
            }
        }
    }
    Some(Value::Obj(out))
}

fn clone_array(vm: &mut Vm, cx: &mut Cx, o: &Obj) -> Option<Value> {
    let items: Vec<Value> = {
        let d = o.borrow();
        if d.props.is_sparse() {
            return None;
        }
        let len = d.props.array_len()? as usize;
        let e = d.props.elems();
        if e.len() != len {
            return None;
        }
        for (k, p) in d.props.named_iter() {
            if p.enumerable() && !matches!(k, PropKey::Sym(_)) {
                return None;
            }
        }
        (0..len).map(|i| e.get(i)).collect::<Option<Vec<Value>>>()?
    };
    if !items.iter().any(|v| matches!(v.view(), View::Obj(_) | View::Sym(_))) {
        let out = vm.new_array(items);
        cx.seen.insert(o.id(), Value::Obj(out.clone()));
        return Some(Value::Obj(out));
    }
    let out = vm.new_array(vec![Value::Undefined; items.len()]);
    cx.seen.insert(o.id(), Value::Obj(out.clone()));
    let mut vals = Vec::with_capacity(items.len());
    for v in &items {
        vals.push(clone_val(vm, cx, v)?);
    }
    {
        let mut d = out.borrow_mut();
        for (i, v) in vals.into_iter().enumerate() {
            d.props.elems_mut().replace(i, v);
        }
    }
    Some(Value::Obj(out))
}
