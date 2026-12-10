use crate::value::View;
use crate::builtins::typedarray::exotic as typed;
use crate::convert::same_value;
use crate::object::{Class, Obj};
use crate::property::{Desc, Prop, PropKey, Slot, SlotRef, ALL, CONFIGURABLE, ENUMERABLE, WRITABLE};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

thread_local! {
    static LENGTH: PropKey = PropKey::name("length");
}

pub fn length_key() -> PropKey {
    LENGTH.with(|k| k.clone())
}

pub fn is_length_key(key: &PropKey) -> bool {
    const LENGTH_UNITS: [u16; 6] = [108, 101, 110, 103, 116, 104];
    matches!(key, PropKey::Str(s) if s.units() == LENGTH_UNITS.as_slice())
}

#[inline]
pub fn uint32_of(v: &Value) -> Option<u32> {
    if let Some(i) = v.as_i32() {
        return u32::try_from(i).ok();
    }
    let n = v.as_num()?;
    if n >= 0.0 && n <= u32::MAX as f64 && n.trunc() == n {
        Some(n as u32)
    } else {
        None
    }
}

fn accessor_fn(v: &Option<Value>) -> Option<Option<Obj>> {
    match v {
        None => None,
        Some(v) => Some(v.as_object().cloned()),
    }
}

pub fn apply_desc(current: Option<&Prop>, desc: &Desc, extensible: bool) -> Option<Prop> {
    let Some(cur) = current else {
        if !extensible {
            return None;
        }
        let mut flags = 0;
        if desc.enumerable == Some(true) {
            flags |= ENUMERABLE;
        }
        if desc.configurable == Some(true) {
            flags |= CONFIGURABLE;
        }
        if desc.is_accessor() {
            let get = accessor_fn(&desc.get).flatten();
            let set = accessor_fn(&desc.set).flatten();
            return Some(Prop::accessor(get, set, flags));
        }
        if desc.writable == Some(true) {
            flags |= WRITABLE;
        }
        return Some(Prop::data(desc.value.clone().unwrap_or(Value::Undefined), flags));
    };
    if desc.is_generic() && desc.enumerable.is_none() && desc.configurable.is_none() {
        return Some(cur.clone());
    }
    if !cur.configurable() {
        if desc.configurable == Some(true) {
            return None;
        }
        if desc.enumerable.is_some_and(|e| e != cur.enumerable()) {
            return None;
        }
        if !desc.is_generic() && desc.is_accessor() != cur.is_accessor() {
            return None;
        }
        match cur.slot() {
            SlotRef::Accessor(a) => {
                let (get, set) = (&a.get, &a.set);
                if let Some(g) = accessor_fn(&desc.get) {
                    if g.as_ref() != get.as_ref() {
                        return None;
                    }
                }
                if let Some(s) = accessor_fn(&desc.set) {
                    if s.as_ref() != set.as_ref() {
                        return None;
                    }
                }
            }
            SlotRef::Data(v) => {
                if !cur.writable() {
                    if desc.writable == Some(true) {
                        return None;
                    }
                    if desc.value.as_ref().is_some_and(|nv| !same_value(nv, v)) {
                        return None;
                    }
                }
            }
        }
    }
    let mut flags = cur.flags;
    if let Some(e) = desc.enumerable {
        flags = if e { flags | ENUMERABLE } else { flags & !ENUMERABLE };
    }
    if let Some(c) = desc.configurable {
        flags = if c { flags | CONFIGURABLE } else { flags & !CONFIGURABLE };
    }
    let slot = if desc.is_accessor() {
        let (og, os) = match cur.slot() {
            SlotRef::Accessor(a) => (a.get.clone(), a.set.clone()),
            SlotRef::Data(_) => (None, None),
        };
        if !cur.is_accessor() {
            flags &= !WRITABLE;
        }
        Slot::Accessor(Box::new(crate::property::Accessor { get: accessor_fn(&desc.get).unwrap_or(og), set: accessor_fn(&desc.set).unwrap_or(os) }))
    } else if desc.is_data() {
        let (ov, ow) = match cur.slot() {
            SlotRef::Data(v) => (v.clone(), cur.writable()),
            SlotRef::Accessor(_) => (Value::Undefined, false),
        };
        let writable = desc.writable.unwrap_or(ow);
        flags = if writable { flags | WRITABLE } else { flags & !WRITABLE };
        Slot::Data(desc.value.clone().unwrap_or(ov))
    } else {
        cur.clone().into_slot()
    };
    let mut p = Prop::data(Value::Undefined, flags);
    p.set_slot(slot);
    Some(p)
}

impl Vm {
    pub fn get_prototype_of(&mut self, o: &Obj) -> JsResult<Option<Obj>> {
        if o.is_proxy() {
            return crate::proxy::get_prototype_of(self, o);
        }
        Ok(o.proto())
    }

    pub fn set_prototype_of(&mut self, o: &Obj, proto: Option<Obj>) -> JsResult<bool> {
        if o.is_proxy() {
            return crate::proxy::set_prototype_of(self, o, proto);
        }
        let current = o.proto();
        if current == proto {
            return Ok(true);
        }
        if o.ptr_eq(&self.intr.object_proto) || !o.borrow().props.extensible {
            return Ok(false);
        }
        let mut p = proto.clone();
        while let Some(x) = p {
            if x.ptr_eq(o) {
                return Ok(false);
            }
            if x.is_proxy() {
                break;
            }
            p = x.proto();
        }
        let w = o.borrow().props.wbits;
        if w != 0 {
            crate::property::touch_watch(w);
        }
        o.borrow_mut().proto = proto;
        crate::watch::on_proto(o);
        Ok(true)
    }

    pub fn is_extensible(&mut self, o: &Obj) -> JsResult<bool> {
        if o.is_proxy() {
            return crate::proxy::is_extensible(self, o);
        }
        Ok(o.borrow().props.extensible)
    }

    pub fn prevent_extensions(&mut self, o: &Obj) -> JsResult<bool> {
        if o.is_proxy() {
            return crate::proxy::prevent_extensions(self, o);
        }
        if !typed::can_prevent_extensions(o) {
            return Ok(false);
        }
        o.borrow_mut().props.extensible = false;
        Ok(true)
    }

    pub fn ordinary_get_own(&self, o: &Obj, key: &PropKey) -> Option<Prop> {
        let d = o.borrow();
        if let (Class::String(s), PropKey::Index(i)) = (&d.class, key) {
            if (*i as usize) < s.len() {
                let ch = s.slice(*i as usize, *i as usize + 1);
                return Some(Prop::data(Value::Str(ch), ENUMERABLE));
            }
        }
        let found = d.props.get(key).map(|p| p.to_prop());
        if let (Class::Function(_), Some(fp)) = (&d.class, &found) {
            if fp.val().is_some_and(|v| v.is_empty()) {
                drop(d);
                let flags = fp.flags;
                return match self.materialize_proto(o) {
                    Some(p) => Some(Prop::data(Value::Obj(p), flags)),
                    None => found,
                };
            }
        }
        if let (Class::MappedArguments(m), PropKey::Index(i), Some(fp)) = (&d.class, key, &found) {
            if fp.val().is_none() {
                return found;
            }
            if let Some(Some(slot)) = m.slots.get(*i as usize) {
                return Some(Prop::data(m.env.get(*slot as usize), fp.flags));
            }
        }
        found
    }

    pub fn get_own_property(&mut self, o: &Obj, key: &PropKey) -> JsResult<Option<Prop>> {
        if o.is_namespace() {
            return crate::module::namespace::get_own_property(self, o, key);
        }
        if o.is_proxy() {
            return crate::proxy::get_own_property(self, o, key);
        }
        if let Some(index) = typed::typed_index(o, key) {
            return Ok(typed::own_element(o, index));
        }
        Ok(self.ordinary_get_own(o, key))
    }

    pub fn define_own_property(&mut self, o: &Obj, key: &PropKey, desc: &Desc) -> JsResult<bool> {
        if let Some(index) = typed::typed_index(o, key) {
            return typed::define(self, o, index, desc);
        }
        let kind = match &o.borrow().class {
            Class::Proxy(_) => 1,
            Class::Namespace(_) => 4,
            Class::MappedArguments(_) => 5,
            Class::Array => 2,
            Class::String(_) => 3,
            _ => 0,
        };
        match kind {
            1 => crate::proxy::define_own_property(self, o, key, desc),
            4 => crate::module::namespace::define_own_property(self, o, key, desc),
            5 => Ok(self.mapped_define(o, key, desc)),
            2 => match key {
                k if is_length_key(k) => self.array_set_length(o, desc),
                PropKey::Index(i) => self.array_define_index(o, key, *i, desc),
                _ => Ok(self.ordinary_define(o, key, desc)),
            },
            _ => Ok(self.ordinary_define(o, key, desc)),
        }
    }

    fn mapped_slot(o: &Obj, key: &PropKey) -> Option<(crate::env::Env, u32)> {
        let PropKey::Index(i) = key else { return None };
        match &o.borrow().class {
            Class::MappedArguments(m) => m.slots.get(*i as usize).copied().flatten().map(|s| (m.env.clone(), s)),
            _ => None,
        }
    }

    fn mapped_define(&mut self, o: &Obj, key: &PropKey, desc: &Desc) -> bool {
        let mapped = Self::mapped_slot(o, key);
        let mut adjusted = desc.clone();
        if let Some((env, slot)) = &mapped {
            if !desc.is_accessor() && desc.value.is_none() && desc.writable == Some(false) {
                adjusted.value = Some(env.get(*slot as usize));
            }
        }
        if !self.ordinary_define(o, key, &adjusted) {
            return false;
        }
        if let (Some((env, slot)), PropKey::Index(i)) = (mapped, key) {
            let mut unmap = desc.is_accessor();
            if !unmap {
                if let Some(v) = &desc.value {
                    env.set(slot as usize, v.clone());
                }
                unmap = desc.writable == Some(false);
            }
            if unmap {
                if let Class::MappedArguments(m) = &mut o.borrow_mut().class {
                    m.slots[*i as usize] = None;
                }
            }
        }
        true
    }

    pub fn ordinary_define(&mut self, o: &Obj, key: &PropKey, desc: &Desc) -> bool {
        let current = self.ordinary_get_own(o, key);
        let extensible = o.borrow().props.extensible;
        let virtual_prop = matches!(&o.borrow().class, Class::String(s) if matches!(key, PropKey::Index(i) if (*i as usize) < s.len()));
        match apply_desc(current.as_ref(), desc, extensible) {
            Some(p) => {
                if !virtual_prop {
                    let mut d = o.borrow_mut();
                    if !matches!(key, PropKey::Index(_)) && current.as_ref().is_some_and(|c| c.is_accessor() != p.is_accessor()) {
                        d.props.force_dict();
                    }
                    d.props.insert(key.clone(), p);
                }
                true
            }
            None => false,
        }
    }

    fn append_index(&mut self, o: &Obj, key: &PropKey, index: u32, v: &Value) -> bool {
        {
            let d = o.borrow();
            if !matches!(d.class, Class::Array) || !d.props.extensible || d.props.get(key).is_some() {
                return false;
            }
        }
        let (len, writable) = self.array_length(o);
        if index >= len && !writable {
            return false;
        }
        let mut cur = o.proto();
        while let Some(p) = cur {
            if p.is_proxy() {
                return false;
            }
            let d = p.borrow();
            if !matches!(d.class, Class::Ordinary | Class::Array) || d.props.get(key).is_some() {
                return false;
            }
            let next = d.proto.clone();
            drop(d);
            cur = next;
        }
        let mut d = o.borrow_mut();
        d.props.insert(key.clone(), Prop::data(v.clone(), ALL));
        if index >= len {
            if let Some(p) = d.props.get_mut(&length_key()) {
                p.set_slot(Slot::Data(Value::Num(index as f64 + 1.0)));
            }
        }
        true
    }

    fn array_length(&self, o: &Obj) -> (u32, bool) {
        match o.borrow().props.get(&length_key()) {
            Some(crate::property::PropRef::Stored(p)) if p.num().is_some() => (p.num().unwrap() as u32, p.flags & WRITABLE != 0),
            _ => (0, true),
        }
    }

    fn array_define_index(&mut self, o: &Obj, key: &PropKey, index: u32, desc: &Desc) -> JsResult<bool> {
        let (len, writable) = self.array_length(o);
        if index >= len && !writable {
            return Ok(false);
        }
        if !self.ordinary_define(o, key, desc) {
            return Ok(false);
        }
        if index >= len {
            if let Some(p) = o.borrow_mut().props.get_mut(&length_key()) {
                p.set_slot(Slot::Data(Value::Num(index as f64 + 1.0)));
            }
        }
        Ok(true)
    }

    fn array_set_length(&mut self, o: &Obj, desc: &Desc) -> JsResult<bool> {
        let key = length_key();
        let Some(value) = desc.value.clone() else {
            return Ok(self.ordinary_define(o, &key, desc));
        };
        let new_len = self.to_uint32(&value)?;
        let number_len = self.to_number(&value)?;
        if new_len as f64 != number_len {
            return self.range_error("Invalid array length");
        }
        let (old_len, old_writable) = self.array_length(o);
        let mut new_desc = desc.clone();
        new_desc.value = Some(Value::Num(new_len as f64));
        if new_len >= old_len {
            return Ok(self.ordinary_define(o, &key, &new_desc));
        }
        if !old_writable {
            return Ok(false);
        }
        let new_writable = desc.writable != Some(false);
        if !new_writable {
            new_desc.writable = Some(true);
        }
        if !self.ordinary_define(o, &key, &new_desc) {
            return Ok(false);
        }
        let mut indices: Vec<u32> = o.borrow().props.index_keys().into_iter().filter(|i| *i >= new_len).collect();
        indices.sort_unstable_by(|a, b| b.cmp(a));
        for i in indices {
            let k = PropKey::Index(i);
            let configurable = o.borrow().props.get(&k).is_some_and(|p| p.configurable());
            if configurable {
                o.borrow_mut().props.shift_remove(&k);
            } else {
                let mut d = Desc::default();
                d.value = Some(Value::Num(i as f64 + 1.0));
                if !new_writable {
                    d.writable = Some(false);
                }
                self.ordinary_define(o, &key, &d);
                return Ok(false);
            }
        }
        if !new_writable {
            let mut d = Desc::default();
            d.writable = Some(false);
            self.ordinary_define(o, &key, &d);
        }
        Ok(true)
    }

    pub fn has_property(&mut self, o: &Obj, key: &PropKey) -> JsResult<bool> {
        let mut cur = o.clone();
        loop {
            if cur.is_namespace() {
                return crate::module::namespace::has(self, &cur, key);
            }
            if cur.is_proxy() {
                return crate::proxy::has(self, &cur, key);
            }
            if let Some(index) = typed::typed_index(&cur, key) {
                return Ok(typed::has_element(&cur, index));
            }
            if self.ordinary_get_own(&cur, key).is_some() {
                return Ok(true);
            }
            match cur.proto() {
                Some(p) => cur = p,
                None => return Ok(false),
            }
        }
    }

    pub fn has_own_property(&mut self, o: &Obj, key: &PropKey) -> JsResult<bool> {
        Ok(self.get_own_property(o, key)?.is_some())
    }

    pub fn get(&mut self, o: &Obj, key: &PropKey) -> JsResult<Value> {
        let recv = Value::Obj(o.clone());
        self.get_with_receiver(o, key, &recv)
    }

    pub fn get_with_receiver(&mut self, o: &Obj, key: &PropKey, receiver: &Value) -> JsResult<Value> {
        let mut cur = o.clone();
        loop {
            if cur.is_namespace() {
                return crate::module::namespace::get_value(self, &cur, key);
            }
            if cur.is_proxy() {
                return crate::proxy::get(self, &cur, key, receiver);
            }
            if let Some(index) = typed::typed_index(&cur, key) {
                return Ok(typed::get(&cur, index));
            }
            match self.ordinary_get_own(&cur, key).map(|p| p.into_slot()) {
                Some(Slot::Data(v)) => return Ok(v),
                Some(Slot::Accessor(a)) => {
                    return match a.get {
                        Some(g) => self.call(&Value::Obj(g), receiver, &[]),
                        None => Ok(Value::Undefined),
                    };
                }
                None => match cur.proto() {
                    Some(p) => cur = p,
                    None => return Ok(Value::Undefined),
                },
            }
        }
    }

    pub fn get_str(&mut self, o: &Obj, name: &str) -> JsResult<Value> {
        self.get(o, &PropKey::name(name))
    }

    pub fn get_v(&mut self, v: &Value, key: &PropKey) -> JsResult<Value> {
        match v.view() {
            View::Obj(o) => self.get(o, key),
            View::Str(s) => {
                match key {
                    PropKey::Index(i) if (*i as usize) < s.len() => {
                        return Ok(Value::Str(s.slice(*i as usize, *i as usize + 1)));
                    }
                    k if is_length_key(k) => return Ok(Value::Num(s.len() as f64)),
                    _ => {}
                }
                let proto = self.intr.string_proto.clone();
                self.get_with_receiver(&proto, key, v)
            }
            View::Undefined | View::Null | View::Empty => {
                let name = match key {
                    PropKey::Sym(_) => "symbol".to_string(),
                    k => k.as_jsstr().map(|s| s.to_rust()).unwrap_or_default(),
                };
                let what = if v.is_null() { "null" } else { "undefined" };
                self.type_error(&format!("Cannot read properties of {what} (reading '{name}')"))
            }
            _ => {
                let proto = self.proto_for_primitive(v);
                self.get_with_receiver(&proto, key, v)
            }
        }
    }

    pub fn proto_for_primitive(&self, v: &Value) -> Obj {
        match v.view() {
            View::Num(_) => self.intr.number_proto.clone(),
            View::Bool(_) => self.intr.boolean_proto.clone(),
            View::Sym(_) => self.intr.symbol_proto.clone(),
            View::Str(_) => self.intr.string_proto.clone(),
            View::BigInt(_) => {
                self.intr.protos.get("BigInt.prototype").cloned().unwrap_or_else(|| self.intr.object_proto.clone())
            }
            _ => self.intr.object_proto.clone(),
        }
    }

    pub fn set(&mut self, o: &Obj, key: &PropKey, v: Value, receiver: &Value) -> JsResult<bool> {
        if let View::Obj(r) = receiver.view() {
            if r.ptr_eq(o) && !o.is_proxy() {
                let fast = {
                    let mut d = o.borrow_mut();
                    let is_array = matches!(d.class, Class::Array);
                    let mapped = matches!(d.class, Class::MappedArguments(_));
                    if is_array && is_length_key(key) {
                        uint32_of(&v).is_some_and(|n| d.props.array_set_len(n))
                    } else {
                        !mapped && d.props.set_data(key, v.clone())
                    }
                };
                if fast {
                    return Ok(true);
                }
                if let PropKey::Index(i) = key {
                    if self.append_index(o, key, *i, &v) {
                        return Ok(true);
                    }
                }
            }
        }
        let mut cur = o.clone();
        let own = loop {
            if cur.is_namespace() {
                return Ok(false);
            }
            if cur.is_proxy() {
                return crate::proxy::set(self, &cur, key, v, receiver);
            }
            if let Some(index) = typed::typed_index(&cur, key) {
                match typed::set(self, &cur, index, &v, receiver)? {
                    Ok(p) => break p,
                    Err(done) => return Ok(done),
                }
            }
            match self.ordinary_get_own(&cur, key) {
                Some(p) => break p,
                None => match cur.proto() {
                    Some(p) => cur = p,
                    None => break Prop::data(Value::Undefined, ALL),
                },
            }
        };
        let own_writable = own.writable();
        match own.into_slot() {
            Slot::Data(_) => {
                if !own_writable {
                    return Ok(false);
                }
                let View::Obj(r) = receiver.view() else {
                    return Ok(false);
                };
                match self.get_own_property(r, key)? {
                    Some(existing) => {
                        if existing.is_accessor() || !existing.writable() {
                            return Ok(false);
                        }
                        let d = Desc { value: Some(v), ..Desc::default() };
                        self.define_own_property(r, key, &d)
                    }
                    None => self.define_own_property(r, key, &Desc::data(v, ALL)),
                }
            }
            Slot::Accessor(a) => match a.set {
                Some(s) => {
                    self.call(&Value::Obj(s), receiver, &[v])?;
                    Ok(true)
                }
                None => Ok(false),
            },
        }
    }

    pub fn put(&mut self, o: &Obj, key: impl Into<PropKey>, v: Value) -> JsResult<()> {
        let key = key.into();
        let recv = Value::Obj(o.clone());
        if !self.set(o, &key, v, &recv)? {
            let name = key.as_jsstr().map(|s| s.to_rust()).unwrap_or_else(|| "symbol".into());
            return self.type_error(&format!("Cannot assign to read only property '{name}'"));
        }
        Ok(())
    }

    pub fn delete(&mut self, o: &Obj, key: &PropKey) -> JsResult<bool> {
        if o.is_namespace() {
            return crate::module::namespace::delete(self, o, key);
        }
        if o.is_proxy() {
            return crate::proxy::delete(self, o, key);
        }
        if let Some(index) = typed::typed_index(o, key) {
            return Ok(typed::delete(o, index));
        }
        let Some(p) = self.ordinary_get_own(o, key) else {
            return Ok(true);
        };
        if !p.configurable() {
            return Ok(false);
        }
        o.borrow_mut().props.shift_remove(key);
        if let (Class::MappedArguments(m), PropKey::Index(i)) = (&mut o.borrow_mut().class, key) {
            if let Some(slot) = m.slots.get_mut(*i as usize) {
                *slot = None;
            }
        }
        Ok(true)
    }

    pub fn own_keys(&mut self, o: &Obj) -> JsResult<Vec<PropKey>> {
        if o.is_namespace() {
            return crate::module::namespace::own_keys(self, o);
        }
        if o.is_proxy() {
            return crate::proxy::own_keys(self, o);
        }
        self.materialize_proto(o);
        let d = o.borrow();
        let mut indices: Vec<u32> = Vec::new();
        if let Class::String(s) = &d.class {
            indices.extend(0..s.len() as u32);
        }
        if let Some(n) = typed::element_count(o) {
            indices.extend(0..n);
        }
        let mut extra: Vec<u32> = d.props.index_keys();
        extra.sort_unstable();
        indices.extend(extra);
        let mut keys: Vec<PropKey> = indices.into_iter().map(PropKey::Index).collect();
        keys.extend(d.props.named_keys().filter(|k| matches!(k, PropKey::Str(_))).cloned());
        keys.extend(d.props.named_keys().filter(|k| matches!(k, PropKey::Sym(s) if !s.is_private())).cloned());
        Ok(keys)
    }

    pub fn create_data_property(&mut self, o: &Obj, key: &PropKey, v: Value) -> JsResult<bool> {
        self.define_own_property(o, key, &Desc::data(v, ALL))
    }

    pub fn define_hidden(&mut self, o: &Obj, key: impl Into<PropKey>, v: Value) {
        o.set_raw(key, v, crate::property::HIDDEN);
    }

    pub fn jsstr_key(&self, s: &JsStr) -> PropKey {
        PropKey::from_jsstr(s.clone())
    }
}
