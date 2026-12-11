use crate::value::View;
use crate::object::{Class, Obj};
use crate::property::{Desc, Prop, PropKey, ALL, CONFIGURABLE, HIDDEN, WRITABLE};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;
use crate::enumerator::Enumerator;

fn copy_plain(target: &Obj, from: &Obj, excluded: &[PropKey]) -> bool {
    if from.ptr_eq(target) {
        return false;
    }
    let src = from.borrow();
    if !matches!(src.class, Class::Ordinary) {
        return false;
    }
    let p = &src.props;
    if p.has_dict() || p.is_sparse() || !p.elems().is_empty() {
        return false;
    }
    let Some(shape) = p.shaped() else { return p.len() == 0 };
    if !p.shape_linear() {
        return false;
    }
    let keys = shape.keys();
    let mut skip = 0usize;
    for (i, k) in keys.iter().enumerate() {
        let Some(pr) = p.val_at(i) else { return false };
        if pr.val().is_none() || !pr.enumerable() {
            return false;
        }
        if excluded.contains(k) {
            skip += 1;
        }
    }
    let mut dst = target.borrow_mut();
    if !matches!(dst.class, Class::Ordinary) || !dst.props.extensible {
        return false;
    }
    let t = &mut dst.props;
    if skip == 0 && t.shaped().is_none() && !t.has_dict() && t.len() == 0 {
        t.init_shaped(shape, (0..keys.len()).map(|i| Prop::data(p.val_at(i).and_then(|x| x.val()).cloned().unwrap_or(Value::Undefined), ALL)));
        return true;
    }
    for k in keys {
        if let Some(old) = t.get(k) {
            if !old.configurable() {
                return false;
            }
        }
    }
    for (i, k) in keys.iter().enumerate() {
        if skip != 0 && excluded.contains(k) {
            continue;
        }
        let v = p.val_at(i).and_then(|x| x.val()).cloned().unwrap_or(Value::Undefined);
        t.insert(k.clone(), Prop::data(v, ALL));
    }
    true
}

#[repr(C)]
pub struct ForInState {
    pub index: usize,
    pub len: usize,
    pub keys_ptr: *const JsStr,
    pub shape: usize,
    pub obj: Obj,
    pub hshape: usize,
    pub slots_ptr: *const u32,
    pub keys: Vec<JsStr>,
    pub en: Option<&'static Enumerator>,
    pub pooled: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ForInHint {
    pub shape: usize,
    pub key: u64,
    pub slot: u64,
}

impl ForInState {
    fn generic(obj: Obj, keys: Vec<JsStr>) -> ForInState {
        ForInState { index: 0, len: 0, keys_ptr: std::ptr::null(), shape: 0, obj, hshape: 0, slots_ptr: std::ptr::null(), keys, en: None, pooled: false }
    }

    fn fast(obj: Obj, en: &'static Enumerator) -> ForInState {
        ForInState {
            index: 0,
            len: en.len,
            keys_ptr: en.keys_ptr,
            shape: en.shape,
            obj,
            hshape: if en.direct { en.shape } else { 0 },
            slots_ptr: en.slots_ptr,
            keys: Vec::new(),
            en: Some(en),
            pooled: false,
        }
    }
}

fn adopt_plain(target: &Obj, src: &Obj) -> bool {
    if target.ptr_eq(src) {
        return false;
    }
    let (shape, vals) = {
        let d = src.borrow();
        if !matches!(d.class, Class::Ordinary) || !d.props.no_indexed() {
            return false;
        }
        let Some(shape) = d.props.shaped() else { return false };
        let mut vals = Vec::with_capacity(shape.len());
        for (k, i) in shape.keys().iter().zip(0..) {
            let Some(p) = d.props.val_at(i) else { return false };
            if !matches!(k, PropKey::Str(_)) || !p.enumerable() {
                return false;
            }
            match p.val() {
                Some(v) => vals.push(v.clone()),
                None => return false,
            }
        }
        (shape, vals)
    };
    let mut t = target.borrow_mut();
    if !matches!(t.class, Class::Ordinary) || !t.props.extensible {
        return false;
    }
    t.props.adopt_shape(shape, vals.into_iter().map(|v| Prop::data(v, ALL)))
}

pub fn forin_hint(vm: &Vm, o: &Obj, k: &JsStr) -> Option<Value> {
    let ForInHint { shape: sh, key: kw, slot } = vm.forin_hint;
    if sh == 0 || kw != k.word() {
        return None;
    }
    let d = o.borrow();
    if !matches!(d.class, Class::Ordinary) || d.props.has_dict() || d.props.shape_word() != sh || !d.props.str_key_at(slot as usize, k) {
        return None;
    }
    d.props.val_at(slot as usize)?.val().cloned()
}

pub fn forin_state(it: &Value) -> *mut ForInState {
    let View::Obj(o) = it.view() else { return std::ptr::null_mut() };
    let mut d = o.borrow_mut();
    let Class::Host(h) = &mut d.class else { return std::ptr::null_mut() };
    match h.downcast_mut::<ForInState>() {
        Some(st) if st.en.is_some() => st as *mut ForInState,
        _ => std::ptr::null_mut(),
    }
}

pub fn forin_enum(o: &Obj) -> Option<&'static Enumerator> {
    let (en, mut proto) = {
        let d = o.borrow();
        if !matches!(d.class, Class::Ordinary) {
            return None;
        }
        (d.props.enumerator()?, d.proto)
    };
    while let Some(p) = proto {
        let d = p.borrow();
        if !matches!(d.class, Class::Ordinary) || d.props.has_enum_string_keys() {
            return None;
        }
        proto = d.proto;
    }
    Some(en)
}

impl Vm {
    pub fn key_to_value(&self, k: &PropKey) -> Value {
        k.to_value()
    }

    pub fn array_len(&self, arr: &Obj) -> u32 {
        if let Some(n) = arr.borrow().props.array_len() {
            return n;
        }
        match arr.borrow().props.get(&PropKey::name("length")) {
            Some(crate::property::PropRef::Stored(p)) if p.num().is_some() => p.num().unwrap() as u32,
            _ => 0,
        }
    }

    pub fn array_append(&mut self, arr: &Obj, v: Value) {
        let Some(v) = arr.borrow_mut().props.array_push_or(v) else { return };
        let len = self.array_len(arr);
        let mut d = arr.borrow_mut();
        d.props.insert(PropKey::Index(len), Prop::data(v, ALL));
        d.props.insert(PropKey::name("length"), Prop::data(Value::Num(len as f64 + 1.0), WRITABLE));
    }

    pub fn array_append_hole(&mut self, arr: &Obj) {
        if arr.borrow_mut().props.array_push_hole() { return; }
        let len = self.array_len(arr);
        arr.borrow_mut().props.insert(PropKey::name("length"), Prop::data(Value::Num(len as f64 + 1.0), WRITABLE));
    }

    pub fn copy_data_properties(&mut self, target: &Obj, src: &Value, excluded: &[PropKey]) -> JsResult<()> {
        if src.is_nullish() {
            return Ok(());
        }
        if let View::Obj(so) = src.view() {
            if excluded.is_empty() && adopt_plain(target, so) {
                return Ok(());
            }
            if copy_plain(target, so, excluded) {
                return Ok(());
            }
        }
        let from = self.to_object(src)?;
        for key in self.own_keys(&from)? {
            if excluded.contains(&key) {
                continue;
            }
            if let Some(p) = self.get_own_property(&from, &key)? {
                if p.enumerable() {
                    let v = self.get(&from, &key)?;
                    self.create_data_property(target, &key, v)?;
                }
            }
        }
        Ok(())
    }

    pub fn freeze_object(&mut self, o: &Obj) {
        o.borrow_mut().props.integrity(true);
    }

    pub fn template_object(&mut self, code: &crate::bytecode::FuncCode, idx: u32) -> Obj {
        let key = (code as *const _ as usize, idx);
        if let Some(o) = self.template_cache.get(&key) {
            return o.clone();
        }
        let t = &code.templates[idx as usize];
        let cooked: Vec<Value> = t.cooked.iter().map(|c| c.clone().map_or(Value::Undefined, Value::Str)).collect();
        let raw: Vec<Value> = t.raw.iter().map(|c| Value::Str(c.clone())).collect();
        let arr = self.new_array(cooked);
        let raw_arr = self.new_array(raw);
        self.freeze_object(&raw_arr);
        arr.set_raw("raw", Value::Obj(raw_arr), 0);
        self.freeze_object(&arr);
        self.template_cache.insert(key, arr.clone());
        arr
    }

    pub fn for_in_start(&mut self, v: &Value) -> JsResult<Value> {
        if let View::Obj(o) = v.view() {
            if let Some(en) = forin_enum(o) {
                return Ok(self.forin_obj(ForInState::fast(*o, en)).0);
            }
        }
        let mut keys = crate::gc::root::Rooted::new(Vec::<JsStr>::new());
        let obj = if v.is_nullish() { self.new_object() } else { self.to_object(v)? };
        if !v.is_nullish() {
            let mut seen = crate::gc::root::Rooted::new(rustc_hash::FxHashSet::<PropKey>::default());
            let mut cur = Some(obj.clone());
            while let Some(o) = cur {
                let barren = {
                    let d = o.borrow();
                    d.proto.is_none()
                        && matches!(d.class, Class::Ordinary)
                        && d.props.no_indexed()
                        && d.props.named_iter().all(|(k, p)| k.is_symbol() || !p.enumerable())
                };
                if barren {
                    break;
                }
                for k in self.own_keys(&o)? {
                    if k.is_symbol() || !seen.insert(k.clone()) {
                        continue;
                    }
                    if let Some(p) = self.get_own_property(&o, &k)? {
                        if p.enumerable() {
                            if let Some(s) = k.as_jsstr() {
                                keys.push(s);
                            }
                        }
                    }
                }
                cur = self.get_prototype_of(&o)?;
            }
        }
        Ok(self.forin_obj(ForInState::generic(obj, keys.into_inner())).0)
    }

    pub fn for_in_fast(&mut self, o: &Obj) -> Option<(Value, *mut ForInState)> {
        let en = forin_enum(o)?;
        Some(self.forin_obj(ForInState::fast(*o, en)))
    }

    fn forin_obj(&mut self, state: ForInState) -> (Value, *mut ForInState) {
        while let Some(o) = self.forin_pool.pop() {
            let mut d = o.borrow_mut();
            if let Class::Host(h) = &mut d.class {
                if let Some(s) = h.downcast_mut::<ForInState>() {
                    *s = state;
                    let p = s as *mut ForInState;
                    drop(d);
                    return (Value::Obj(o), p);
                }
            }
        }
        let o = Obj::new(None, Class::Host(Box::new(state)));
        let p = {
            let mut d = o.borrow_mut();
            match &mut d.class {
                Class::Host(h) => h.downcast_mut::<ForInState>().map_or(std::ptr::null_mut(), |s| s as *mut ForInState),
                _ => std::ptr::null_mut(),
            }
        };
        (Value::Obj(o), p)
    }

    pub fn forin_release(&mut self, it: &Value) {
        let View::Obj(o) = it.view() else { return };
        let fresh = {
            let mut d = o.borrow_mut();
            match &mut d.class {
                Class::Host(h) => h.downcast_mut::<ForInState>().is_some_and(|s| !std::mem::replace(&mut s.pooled, true)),
                _ => false,
            }
        };
        if fresh && self.forin_pool.len() < 8 {
            self.forin_pool.push(*o);
        }
    }

    pub fn for_in_next(&mut self, it: &Value) -> JsResult<Option<Value>> {
        let r = self.for_in_step(it);
        if let Ok(None) = &r {
            self.forin_release(it);
        }
        r
    }

    fn for_in_step(&mut self, it: &Value) -> JsResult<Option<Value>> {
        let View::Obj(o) = it.view() else {
            return Ok(None);
        };
        loop {
            let next = {
                let mut d = o.borrow_mut();
                let Class::Host(h) = &mut d.class else {
                    return Ok(None);
                };
                let Some(st) = h.downcast_mut::<ForInState>() else {
                    return Ok(None);
                };
                if let Some(en) = st.en {
                    if st.index >= en.len() {
                        return Ok(None);
                    }
                    let i = st.index;
                    let k = en.keys()[i];
                    st.index += 1;
                    let same = {
                        let od = st.obj.borrow();
                        !od.props.has_dict() && od.props.shape_word() == st.shape
                    };
                    if same {
                        self.forin_hint = ForInHint { shape: st.shape, key: k.word(), slot: en.slots()[i] as u64 };
                        return Ok(Some(Value::Str(k)));
                    }
                    Some((st.obj, k))
                } else if st.index >= st.keys.len() {
                    None
                } else {
                    let k = st.keys[st.index].clone();
                    st.index += 1;
                    Some((st.obj.clone(), k))
                }
            };
            let Some((obj, k)) = next else {
                return Ok(None);
            };
            if self.has_property(&obj, &PropKey::from_jsstr(k.clone()))? {
                return Ok(Some(Value::Str(k)));
            }
        }
    }

    pub fn set_function_name(&mut self, f: &Obj, key: &PropKey, prefix: &str) {
        let base = match key {
            PropKey::Sym(s) => match s.description() {
                Some(d) => format!("[{d}]"),
                None => String::new(),
            },
            other => other.as_jsstr().map(|s| s.to_rust()).unwrap_or_default(),
        };
        let name = if prefix.is_empty() { base } else { format!("{prefix} {base}") };
        let has_name = matches!(f.get_own(&PropKey::name("name")), Some(p) if p.val().and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty()));
        if !has_name {
            f.borrow_mut().props.insert(PropKey::name("name"), Prop::data(Value::str(&name), CONFIGURABLE));
        }
    }

    pub fn define_value_prop(&mut self, o: &Obj, key: &PropKey, v: Value) -> JsResult<()> {
        {
            let mut d = o.borrow_mut();
            if matches!(d.class, Class::Ordinary) && d.props.extensible && !matches!(key, PropKey::Index(_)) {
                let replace = match d.props.get(key) {
                    None => true,
                    Some(p) => p.configurable() && !p.is_accessor(),
                };
                if replace {
                    d.props.insert(key.clone(), Prop::data(v, ALL));
                    return Ok(());
                }
            }
        }
        if !self.create_data_property(o, key, v)? {
            return self.type_error("Cannot define property");
        }
        Ok(())
    }

    pub fn define_getter_setter(&mut self, o: &Obj, key: &PropKey, f: Obj, getter: bool) -> JsResult<()> {
        let mut d = Desc { enumerable: Some(true), configurable: Some(true), ..Desc::default() };
        if getter {
            d.get = Some(Value::Obj(f));
        } else {
            d.set = Some(Value::Obj(f));
        }
        if !self.define_own_property(o, key, &d)? {
            return self.type_error("Cannot define accessor property");
        }
        Ok(())
    }

    pub fn create_arguments(&mut self, args: &[Value], callee: Option<Obj>, strict: bool) -> Obj {
        if let Some(o) = self.create_arguments_shaped(args, &callee, strict) {
            return o;
        }
        self.create_arguments_slow(args, callee, strict)
    }

    fn args_intrinsics(&mut self) -> Option<(Obj, Obj, &'static crate::shape::Shape)> {
        if self.intr.args_cache.is_none() {
            let values = self.intr.protos.get("Array.prototype.values").cloned()?;
            let thrower = self.intr.protos.get("ThrowTypeError").cloned()?;
            let shape = crate::shape::Shape::root()
                .add_always_attr(&PropKey::name("length"), HIDDEN)
                .add_always_attr(&PropKey::Sym(self.sym.iterator.clone()), HIDDEN)
                .add_always_attr(&PropKey::name("callee"), HIDDEN);
            self.intr.args_cache = Some((values, thrower, shape));
        }
        self.intr.args_cache
    }

    fn create_arguments_shaped(&mut self, args: &[Value], callee: &Option<Obj>, strict: bool) -> Option<Obj> {
        let (values, thrower, shape) = self.args_intrinsics()?;
        let callee_prop = match (strict, callee) {
            (false, Some(f)) => Prop::data(Value::Obj(f.clone()), HIDDEN),
            _ => Prop::accessor(Some(thrower.clone()), Some(thrower), 0),
        };
        let o = Obj::new(Some(self.intr.object_proto.clone()), Class::Arguments);
        {
            let mut b = o.borrow_mut();
            if !args.is_empty() {
                *b.props.elems_mut() = crate::elems::Elems::from_values(args.to_vec());
            }
            b.props.init_shaped(shape, [Prop::data(Value::Num(args.len() as f64), HIDDEN), Prop::data(Value::Obj(values), HIDDEN), callee_prop]);
        }
        Some(o)
    }

    fn create_arguments_slow(&mut self, args: &[Value], callee: Option<Obj>, strict: bool) -> Obj {
        let o = Obj::new(Some(self.intr.object_proto.clone()), Class::Arguments);
        for (i, v) in args.iter().enumerate() {
            o.set_raw(PropKey::Index(i as u32), v.clone(), ALL);
        }
        o.set_raw("length", Value::Num(args.len() as f64), HIDDEN);
        let iter_key = PropKey::Sym(self.sym.iterator.clone());
        if let Some(f) = self.intr.protos.get("Array.prototype.values").cloned() {
            o.borrow_mut().props.insert(iter_key, Prop::data(Value::Obj(f), HIDDEN));
        } else if let Some(p) = self.intr.array_proto.get_own(&PropKey::name("values")) {
            o.borrow_mut().props.insert(iter_key, p);
        }
        match (strict, callee) {
            (false, Some(f)) => o.set_raw("callee", Value::Obj(f), HIDDEN),
            _ => {
                if let Some(thrower) = self.intr.protos.get("ThrowTypeError").cloned()
                {
                    let d = Prop::accessor(Some(thrower.clone()), Some(thrower), 0);
                    o.borrow_mut().props.insert(PropKey::name("callee"), d);
                }
            }
        }
        o
    }
}

impl Trace for ForInState {
    fn trace(&self, t: &mut dyn Tracer) {
        self.obj.trace(t);
        self.keys.trace(t);
        if let Some(en) = self.en {
            en.keys().trace(t);
        }
    }
}

crate::host_traced!(ForInState);
