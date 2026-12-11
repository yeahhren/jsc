use super::*;
use crate::property::{PropKey, PropRef, WRITABLE};
use std::cell::Cell;
use std::rc::Rc;

const ERROR: [u16; 5] = [101, 114, 114, 111, 114];

pub struct Named {
    key: PropKey,
    at: Cell<(usize, usize)>,
    add: Cell<Option<(usize, usize)>>,
    pat: Cell<(usize, usize)>,
}

fn chain_allows_add(mut cur: Option<Obj>, key: &PropKey) -> bool {
    while let Some(p) = cur {
        let d = p.borrow();
        if !matches!(d.class, Class::Ordinary | Class::Function(_)) {
            return false;
        }
        match d.props.get(key) {
            Some(PropRef::Stored(pr)) => return pr.val().is_some() && pr.flags & WRITABLE != 0,
            Some(PropRef::Elem(_)) => return false,
            None => {}
        }
        cur = d.proto.clone();
    }
    true
}

impl Named {
    pub fn new(s: &str) -> Named {
        Named { key: PropKey::from_jsstr(crate::string::JsStr::from(s).atomize()), at: Cell::new((0, 0)), add: Cell::new(None), pat: Cell::new((0, 0)) }
    }

    fn index(&self, d: &crate::object::ObjData) -> Option<usize> {
        let sa = d.props.shape_addr();
        if sa <= 1 {
            return None;
        }
        let (cs, ci) = self.at.get();
        if sa == cs && d.props.shaped_key_at(ci).is_some_and(|k| *k == self.key) {
            return Some(ci);
        }
        let i = d.props.find_named(&self.key)?;
        self.at.set((sa, i));
        Some(i)
    }

    fn from_proto(&self, d: &crate::object::ObjData) -> Option<Value> {
        let p = d.proto.as_ref()?;
        let pd = p.borrow();
        if !matches!(pd.class, Class::Ordinary | Class::Function(_)) {
            return None;
        }
        let sa = pd.props.shape_addr();
        if sa <= 1 {
            return None;
        }
        let (cs, ci) = self.pat.get();
        let i = if sa == cs && pd.props.shaped_key_at(ci).is_some_and(|k| *k == self.key) {
            ci
        } else {
            let i = pd.props.find_named(&self.key)?;
            self.pat.set((sa, i));
            i
        };
        pd.props.val_at(i).and_then(|p| p.val()).cloned()
    }

    pub fn get(&self, vm: &mut Vm, this: &Value) -> JsResult<Value> {
        if let View::Obj(o) = this.view() {
            let d = o.borrow();
            if matches!(d.class, Class::Ordinary) {
                if let Some(i) = self.index(&d) {
                    if let Some(v) = d.props.val_at(i).and_then(|p| p.val()) {
                        return Ok(v.clone());
                    }
                } else {
                    let sa = d.props.shape_addr();
                    if sa > 1 || d.props.get(&self.key).is_none() {
                        if let Some(v) = self.from_proto(&d) {
                            return Ok(v);
                        }
                    }
                }
            }
        }
        vm.get_v(this, &self.key)
    }

    fn chain_ok(&self, proto: &Option<Obj>) -> bool {
        let Some(p) = proto else { return true };
        {
            let pd = p.borrow();
            if matches!(pd.class, Class::Ordinary | Class::Function(_)) {
                let sa = pd.props.shape_addr();
                let (cs, ci) = self.pat.get();
                if sa > 1 && sa == cs && pd.props.shaped_key_at(ci).is_some_and(|k| *k == self.key) {
                    return pd.props.val_at(ci).is_some_and(|pr| pr.val().is_some() && pr.flags & WRITABLE != 0);
                }
            }
        }
        chain_allows_add(Some(p.clone()), &self.key)
    }

    pub fn set(&self, vm: &mut Vm, this: &Value, v: Value) -> JsResult<()> {
        if let View::Obj(o) = this.view() {
            let mut d = o.borrow_mut();
            if matches!(d.class, Class::Ordinary) {
                if let Some((b, t)) = self.add.get() {
                    if d.props.shape_word() == b && !d.props.has_dict() && d.props.extensible && self.chain_ok(&d.proto) {
                        unsafe { d.props.push_with_shape(t, crate::property::Prop::data(v, crate::property::ALL)) };
                        return Ok(());
                    }
                }
                if let Some(i) = self.index(&d) {
                    if let Some(p) = d.props.val_at_mut(i) {
                        if p.flags & WRITABLE != 0 {
                            if let Some(slot) = p.val_mut() {
                                *slot = v;
                                return Ok(());
                            }
                        }
                    }
                } else if d.props.extensible && !d.props.has_dict() && d.props.get(&self.key).is_none() && self.chain_ok(&d.proto) {
                    let before = d.props.shape_word();
                    let linked_from = d.props.shape_addr();
                    d.props.insert(self.key.clone(), crate::property::Prop::data(v, crate::property::ALL));
                    let after = d.props.shape_addr();
                    if linked_from != 0 && after > 1 && !d.props.has_dict() && d.props.shaped_key_at(d.props.named_count() - 1).is_some_and(|k| *k == self.key) {
                        self.add.set(Some((before, after)));
                    }
                    return Ok(());
                }
            }
        }
        crate::exec::put_value(vm, this, &self.key, v, true)
    }
}

thread_local! {
    static EVENTS: Named = Named::new("_events");
    static COUNT: Named = Named::new("_eventsCount");
    static MAX: Named = Named::new("_maxListeners");
    static NEW_LISTENER: PropKey = PropKey::name("newListener");
    static REMOVE_LISTENER: PropKey = PropKey::name("removeListener");
    static LISTENER: PropKey = PropKey::name("listener");
    static DEFAULT_MAX: PropKey = PropKey::name("defaultMaxListeners");
    static REMOVE_METHOD: PropKey = PropKey::name("removeListener");
    static CLOSE: PropKey = PropKey::name("close");
}

fn shape_sym(vm: &Vm) -> Option<Value> {
    let h = vm.intr.protos.get("events.shapeKey")?;
    let d = h.borrow();
    d.props.val_at(0).and_then(|p| p.val()).cloned()
}

fn shape_key(vm: &mut Vm, _: &Value, _: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    if let Some(v) = shape_sym(vm) {
        return Ok(v);
    }
    let v = Value::Sym(crate::symbol::Symbol::new(Some(crate::string::JsStr::from("shapeMode"))));
    let holder = vm.new_object();
    holder.set_raw("s", v.clone(), crate::property::ALL);
    vm.intr.protos.insert("events.shapeKey", holder);
    Ok(v)
}

fn shape_mode(vm: &mut Vm, this: &Value, eo: &Obj) -> JsResult<bool> {
    if !CLOSE.with(|k| eo.borrow().props.get(k).is_some()) {
        return Ok(false);
    }
    let Some(s) = shape_sym(vm) else { return Ok(false) };
    let k = vm.to_property_key(&s)?;
    Ok(vm.get_v(this, &k)?.to_boolean())
}

pub fn str_key(s: &crate::string::JsStr) -> PropKey {
    match (!s.is_empty()).then(|| s.at(0)) {
        Some(c) if (48..=57).contains(&c) => PropKey::from_jsstr(s.clone()),
        _ => PropKey::Str(s.clone()),
    }
}

fn key_of(vm: &mut Vm, v: &Value) -> JsResult<PropKey> {
    match v.view() {
        View::Str(s) => Ok(str_key(s)),
        _ => vm.to_property_key(v),
    }
}

thread_local! {
    static OWN_AT: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

pub fn own_get(vm: &mut Vm, o: &Obj, key: &PropKey) -> JsResult<Value> {
    {
        let d = o.borrow();
        if matches!(d.class, Class::Ordinary) {
            let sa = d.props.shape_addr();
            if sa > 1 {
                let (cs, ci) = OWN_AT.with(|c| c.get());
                let i = if cs == sa && d.props.shaped_key_at(ci).is_some_and(|k| k == key) {
                    Some(ci)
                } else {
                    let i = d.props.find_named(key);
                    if let Some(i) = i {
                        OWN_AT.with(|c| c.set((sa, i)));
                    }
                    i
                };
                if let Some(i) = i {
                    if let Some(v) = d.props.val_at(i).and_then(|p| p.val()) {
                        return Ok(v.clone());
                    }
                }
            }
            match d.props.get(key) {
                Some(PropRef::Stored(p)) => {
                    if let Some(v) = p.val() {
                        return Ok(v.clone());
                    }
                }
                Some(PropRef::Elem(v)) => return Ok(v),
                None if d.proto.is_none() => return Ok(Value::Undefined),
                None => {}
            }
        }
    }
    vm.get(o, key)
}

fn null_proto_plain(o: &Obj) -> bool {
    let d = o.borrow();
    matches!(d.class, Class::Ordinary) && d.proto.is_none() && d.props.extensible
}

fn plain_array(vm: &Vm, o: &Obj) -> bool {
    let d = o.borrow();
    matches!(d.class, Class::Array) && d.props.array_plain() && d.proto.as_ref().is_some_and(|p| p.ptr_eq(&vm.intr.array_proto))
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undefined)
}

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "events.setup" => (setup, 2, "setup"),
        "events.init" => (init, 2, "init"),
        "events.onceWrap" => (once_wrap, 3, "onceWrap"),
        "events.shapeKey" => (shape_key, 0, "shapeKey"),
        _ => return None,
    })
}

pub fn make(vm: &mut Vm, name: &str) -> Option<Obj> {
    let (o, f) = match name {
        "events.emit" => (vm.native_fn("emit", 1, |vm, this, args, _| emit(vm, this, args)), emit_fast as *const () as usize),
        "events.addListener" => (vm.native_fn("addListener", 2, |vm, this, args, _| add(vm, this, args, false)), add_fast as *const () as usize),
        "events.prependListener" => (vm.native_fn("prependListener", 2, |vm, this, args, _| add(vm, this, args, true)), prepend_fast as *const () as usize),
        "events.removeListener" => (vm.native_fn("removeListener", 2, |vm, this, args, _| remove(vm, this, args)), remove_fast as *const () as usize),
        "events.listenerCount" => (vm.native_fn("listenerCount", 2, |vm, this, args, _| count(vm, this, args)), count_fast as *const () as usize),
        "events.removeAllListeners" => (vm.native_fn("removeAllListeners", 1, |vm, this, args, _| remove_all(vm, this, args)), remove_all_fast as *const () as usize),
        _ => return None,
    };
    set_fast(&o, f);
    Some(o)
}

fn set_fast(o: &Obj, f: usize) {
    if let Class::Function(k) = &o.borrow().class {
        if let crate::object::FuncKind::Native(n) = &**k {
            n.fast.set(f);
        }
    }
}

fn slot_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "emit" => "events.emit",
        "afterResult" => "events.afterResult",
        "add" => "events.add",
        "remove" => "events.remove",
        "count" => "events.count",
        "removeAll" => "events.removeAll",
        "init" => "events.init",
        "EventEmitter" => "events.EventEmitter",
        _ => return None,
    })
}

thread_local! {
    static CAPTURE: std::cell::RefCell<(usize, Option<PropKey>)> = const { std::cell::RefCell::new((0, None)) };
}

fn capture_key(vm: &Vm) -> Option<PropKey> {
    CAPTURE.with(|c| {
        let c = c.borrow();
        if c.0 == vm as *const Vm as usize {
            c.1.clone()
        } else {
            None
        }
    })
}

fn setup(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let name = vm.to_string(&arg(args, 0))?.to_rust();
    if name == "kCapture" {
        if let View::Sym(s) = arg(args, 1).view() {
            let k = PropKey::Sym(s.clone());
            CAPTURE.with(|c| *c.borrow_mut() = (vm as *const Vm as usize, Some(k)));
        }
        return Ok(Value::Undefined);
    }
    if let (Some(k), Some(f)) = (slot_name(&name), args.get(1).and_then(|v| v.as_object())) {
        vm.intr.protos.insert(k, f.clone());
    }
    Ok(Value::Undefined)
}

fn slow(vm: &mut Vm, which: &'static str, this: &Value, args: &[Value]) -> JsResult<Value> {
    match vm.intr.protos.get(which).cloned() {
        Some(f) => vm.call_obj(&f, this, args),
        None => vm.type_error("events: fallback missing"),
    }
}

fn after(vm: &mut Vm, this: &Value, result: Value, args: &[Value]) -> JsResult<()> {
    if result.is_nullish() {
        return Ok(());
    }
    if let Some(k) = capture_key(vm) {
        if !vm.get_v(this, &k)?.to_boolean() {
            return Ok(());
        }
    }
    let Some(f) = vm.intr.protos.get("events.afterResult").cloned() else { return Ok(()) };
    let mut a = Vec::with_capacity(args.len() + 2);
    a.push(this.clone());
    a.push(result);
    a.extend_from_slice(args);
    vm.call_obj(&f, &Value::Undefined, &a)?;
    Ok(())
}

fn emit(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let ty = arg(args, 0);
    if let View::Str(s) = ty.view() {
        if s.repr().eq_units(&ERROR) {
            return slow(vm, "events.emit", this, args);
        }
    }
    let events = EVENTS.with(|k| k.get(vm, this))?;
    let Some(eo) = events.as_object() else {
        if events.is_undefined() {
            return Ok(Value::Bool(false));
        }
        return slow(vm, "events.emit", this, args);
    };
    let key = key_of(vm, &ty)?;
    let handler = own_get(vm, eo, &key)?;
    let rest = if args.is_empty() { args } else { &args[1..] };
    let Some(h) = handler.as_object() else {
        if handler.is_undefined() {
            return Ok(Value::Bool(false));
        }
        return slow(vm, "events.emit", this, args);
    };
    if h.is_callable() {
        let r = vm.call_obj(h, this, rest)?;
        after(vm, this, r, args)?;
        return Ok(Value::Bool(true));
    }
    if !plain_array(vm, h) {
        return slow(vm, "events.emit", this, args);
    }
    let held = [handler.clone()];
    let _root = crate::gc::root::ArgsRoot::args(&held);
    let n = h.borrow().props.elems().len();
    for i in 0..n {
        let f = h.borrow().props.elems().get(i).unwrap_or(Value::Undefined);
        let r = vm.call(&f, this, rest)?;
        after(vm, this, r, args)?;
    }
    Ok(Value::Bool(true))
}

fn max_listeners(vm: &mut Vm, this: &Value) -> JsResult<Option<f64>> {
    let m = MAX.with(|k| k.get(vm, this))?;
    let m = if m.is_undefined() {
        let Some(ctor) = vm.intr.protos.get("events.EventEmitter").cloned() else { return Ok(None) };
        DEFAULT_MAX.with(|k| own_get(vm, &ctor, k))?
    } else {
        m
    };
    Ok(m.as_num())
}

fn add(vm: &mut Vm, this: &Value, args: &[Value], prepend: bool) -> JsResult<Value> {
    let ty = arg(args, 0);
    let listener = arg(args, 1);
    let fallback = |vm: &mut Vm| slow(vm, "events.add", &Value::Undefined, &[this.clone(), ty.clone(), listener.clone(), Value::Bool(prepend)]);
    if !listener.is_callable() {
        return fallback(vm);
    }
    let events = EVENTS.with(|k| k.get(vm, this))?;
    let Some(eo) = events.as_object().cloned() else { return fallback(vm) };
    if !null_proto_plain(&eo) {
        return fallback(vm);
    }
    let has_new = {
        let d = eo.borrow();
        NEW_LISTENER.with(|k| d.props.get(k).is_some())
    };
    if has_new {
        return fallback(vm);
    }
    let key = key_of(vm, &ty)?;
    let existing = own_get(vm, &eo, &key)?;
    if existing.is_undefined() {
        let filled = {
            let mut d = eo.borrow_mut();
            match d.props.get_mut(&key) {
                Some(p) if p.flags & WRITABLE != 0 && p.val().is_some() => {
                    *p.val_mut().unwrap() = listener.clone();
                    Some(true)
                }
                Some(_) => Some(false),
                None => None,
            }
        };
        match filled {
            Some(false) => return fallback(vm),
            Some(true) => {}
            None => vm.define_value_prop(&eo, &key, listener.clone())?,
        }
        let c = COUNT.with(|k| k.get(vm, this))?;
        let Some(n) = c.as_num() else {
            let n = vm.op_inc(c, 1.0)?;
            COUNT.with(|k| k.set(vm, this, n))?;
            return Ok(this.clone());
        };
        COUNT.with(|k| k.set(vm, this, Value::Num(n + 1.0)))?;
        return Ok(this.clone());
    }
    let Some(ex) = existing.as_object().cloned() else { return fallback(vm) };
    if ex.is_callable() {
        let m = max_listeners(vm, this)?;
        if !m.is_some_and(|m| !(m > 0.0 && 2.0 > m)) {
            return fallback(vm);
        }
        let pair = if prepend { vec![listener.clone(), existing.clone()] } else { vec![existing.clone(), listener.clone()] };
        let arr = vm.new_array(pair);
        crate::exec::put_value(vm, &events, &key, Value::Obj(arr), true)?;
        return Ok(this.clone());
    }
    if !plain_array(vm, &ex) {
        return fallback(vm);
    }
    let len = ex.borrow().props.elems().len();
    let m = max_listeners(vm, this)?;
    if !m.is_some_and(|m| !(m > 0.0 && (len + 1) as f64 > m)) {
        return fallback(vm);
    }
    let mut items = Vec::with_capacity(len + 1);
    if prepend {
        items.push(listener.clone());
    }
    {
        let d = ex.borrow();
        let e = d.props.elems();
        for i in 0..len {
            items.push(e.get(i).unwrap_or(Value::Undefined));
        }
    }
    if !prepend {
        items.push(listener.clone());
    }
    let arr = vm.new_array(items);
    crate::exec::put_value(vm, &events, &key, Value::Obj(arr), true)?;
    Ok(this.clone())
}

fn listener_of(vm: &mut Vm, f: &Value) -> JsResult<Value> {
    match f.view() {
        View::Obj(o) => LISTENER.with(|k| vm.get(o, k)),
        _ => Ok(Value::Undefined),
    }
}

fn remove(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let ty = arg(args, 0);
    let listener = arg(args, 1);
    let fallback = |vm: &mut Vm| slow(vm, "events.remove", this, &[ty.clone(), listener.clone()]);
    if !listener.is_callable() {
        return fallback(vm);
    }
    let events = EVENTS.with(|k| k.get(vm, this))?;
    let Some(eo) = events.as_object().cloned() else {
        if events.is_undefined() {
            return Ok(this.clone());
        }
        return fallback(vm);
    };
    if !null_proto_plain(&eo) {
        return fallback(vm);
    }
    let has_remove = {
        let d = eo.borrow();
        REMOVE_LISTENER.with(|k| d.props.get(k).is_some())
    };
    if has_remove {
        return fallback(vm);
    }
    let key = key_of(vm, &ty)?;
    let list = own_get(vm, &eo, &key)?;
    let Some(lo) = list.as_object().cloned() else {
        if list.is_undefined() {
            return Ok(this.clone());
        }
        return fallback(vm);
    };
    let matches = crate::convert::strict_equals(&list, &listener) || crate::convert::strict_equals(&listener_of(vm, &list)?, &listener);
    if matches {
        let c = COUNT.with(|k| k.get(vm, this))?;
        let Some(n) = c.as_num() else { return fallback(vm) };
        COUNT.with(|k| k.set(vm, this, Value::Num(n - 1.0)))?;
        if shape_mode(vm, this, &eo)? {
            crate::exec::put_value(vm, &events, &key, Value::Undefined, true)?;
        } else if n - 1.0 == 0.0 {
            let fresh = Obj::new(None, Class::Ordinary);
            EVENTS.with(|k| k.set(vm, this, Value::Obj(fresh)))?;
        } else {
            vm.delete(&eo, &key)?;
        }
        return Ok(this.clone());
    }
    if lo.is_callable() {
        return Ok(this.clone());
    }
    if !plain_array(vm, &lo) {
        return fallback(vm);
    }
    let items: Vec<Value> = {
        let d = lo.borrow();
        let e = d.props.elems();
        let mut v = Vec::with_capacity(e.len());
        for i in 0..e.len() {
            match e.get(i) {
                Some(x) => v.push(x),
                None => {
                    drop(d);
                    return fallback(vm);
                }
            }
        }
        v
    };
    let items = crate::gc::root::Rooted::new(items);
    let mut position = None;
    for i in (0..items.len()).rev() {
        if crate::convert::strict_equals(&items[i], &listener) || crate::convert::strict_equals(&listener_of(vm, &items[i])?, &listener) {
            position = Some(i);
            break;
        }
    }
    let Some(pos) = position else { return Ok(this.clone()) };
    if !plain_array(vm, &lo) || lo.borrow().props.elems().len() != items.len() {
        return fallback(vm);
    }
    let mut rest = items.into_inner();
    rest.remove(pos);
    let next = if rest.len() == 1 { rest.pop().unwrap() } else { Value::Obj(vm.new_array(rest)) };
    crate::exec::put_value(vm, &events, &key, next, true)?;
    Ok(this.clone())
}

fn remove_all(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let events = EVENTS.with(|k| k.get(vm, this))?;
    let Some(eo) = events.as_object().cloned() else {
        if events.is_undefined() {
            return Ok(this.clone());
        }
        return slow(vm, "events.removeAll", this, args);
    };
    if !null_proto_plain(&eo) || REMOVE_LISTENER.with(|k| eo.borrow().props.get(k).is_some()) || shape_mode(vm, this, &eo)? {
        return slow(vm, "events.removeAll", this, args);
    }
    if args.is_empty() {
        EVENTS.with(|k| k.set(vm, this, Value::Obj(Obj::new(None, Class::Ordinary))))?;
        COUNT.with(|k| k.set(vm, this, Value::Num(0.0)))?;
        return Ok(this.clone());
    }
    let key = key_of(vm, &args[0])?;
    if own_get(vm, &eo, &key)?.is_undefined() {
        return Ok(this.clone());
    }
    let c = COUNT.with(|k| k.get(vm, this))?;
    let Some(n) = c.as_num() else { return slow(vm, "events.removeAll", this, args) };
    COUNT.with(|k| k.set(vm, this, Value::Num(n - 1.0)))?;
    if n - 1.0 == 0.0 {
        EVENTS.with(|k| k.set(vm, this, Value::Obj(Obj::new(None, Class::Ordinary))))?;
    } else {
        vm.delete(&eo, &key)?;
    }
    Ok(this.clone())
}

fn count(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let ty = arg(args, 0);
    let listener = arg(args, 1);
    let fallback = |vm: &mut Vm| slow(vm, "events.count", this, args);
    let events = EVENTS.with(|k| k.get(vm, this))?;
    let Some(eo) = events.as_object().cloned() else {
        if events.is_undefined() {
            return Ok(Value::Num(0.0));
        }
        return fallback(vm);
    };
    let key = key_of(vm, &ty)?;
    let l = own_get(vm, &eo, &key)?;
    let Some(lo) = l.as_object() else {
        if l.is_undefined() {
            return Ok(Value::Num(0.0));
        }
        return fallback(vm);
    };
    if !listener.is_nullish() {
        return fallback(vm);
    }
    if lo.is_callable() {
        return Ok(Value::Num(1.0));
    }
    if plain_array(vm, lo) {
        return Ok(Value::Num(lo.borrow().props.elems().len() as f64));
    }
    fallback(vm)
}

fn init(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let this = arg(args, 0);
    let opts = arg(args, 1);
    let ordinary = this.as_object().is_some_and(|o| matches!(o.borrow().class, Class::Ordinary));
    if !ordinary || opts.to_boolean() {
        return slow(vm, "events.init", &this, &[opts]);
    }
    let o = this.as_object().unwrap().clone();
    let events = EVENTS.with(|k| k.get(vm, &this))?;
    let fresh = events.is_undefined() || {
        let Some(p) = o.borrow().proto.clone() else { return slow(vm, "events.init", &this, &[opts]) };
        let pe = EVENTS.with(|k| k.get(vm, &Value::Obj(p)))?;
        crate::convert::strict_equals(&events, &pe)
    };
    if fresh {
        let e = Obj::new(None, Class::Ordinary);
        EVENTS.with(|k| k.set(vm, &this, Value::Obj(e)))?;
        COUNT.with(|k| k.set(vm, &this, Value::Num(0.0)))?;
    }
    let m = MAX.with(|k| k.get(vm, &this))?;
    let m = if m.to_boolean() { m } else { Value::Undefined };
    MAX.with(|k| k.set(vm, &this, m))?;
    Ok(Value::Undefined)
}

fn once_wrap(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let target = arg(args, 0);
    let ty = arg(args, 1);
    let listener = arg(args, 2);
    let me: Rc<std::cell::RefCell<Value>> = Rc::new(std::cell::RefCell::new(Value::Undefined));
    let fired = Rc::new(Cell::new(false));
    let roots = Rc::new(vec![target.clone(), ty.clone(), listener.clone()]);
    let (me2, l2) = (me.clone(), listener.clone());
    let f = vm.native_fn_rooted("wrapper", 0, roots, move |vm, _, args, _| {
        if fired.get() {
            return Ok(Value::Undefined);
        }
        fired.set(true);
        let wrap = me2.borrow().clone();
        let rm = REMOVE_METHOD.with(|k| vm.get_v(&target, k))?;
        if !rm.is_callable() {
            return vm.type_error("target.removeListener is not a function");
        }
        vm.call(&rm, &target, &[ty.clone(), wrap])?;
        vm.call(&l2, &target, args)
    });
    *me.borrow_mut() = Value::Obj(f.clone());
    LISTENER.with(|k| vm.define_value_prop(&f, k, listener))?;
    Ok(Value::Obj(f))
}

macro_rules! fast_entry {
    ($name:ident, $body:expr) => {
        unsafe extern "C" fn $name(vm: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
            let args = if argc == 0 { &[][..] } else { std::slice::from_raw_parts(args, argc as usize) };
            let f: fn(&mut Vm, &Value, &[Value]) -> JsResult<Value> = $body;
            match f(&mut *vm, &*this, args) {
                Ok(v) => {
                    std::ptr::write(out, v);
                    0
                }
                Err(e) => {
                    std::ptr::write(out, e);
                    1
                }
            }
        }
    };
}

fast_entry!(emit_fast, emit);
fast_entry!(add_fast, |vm, this, args| add(vm, this, args, false));
fast_entry!(prepend_fast, |vm, this, args| add(vm, this, args, true));
fast_entry!(remove_fast, remove);
fast_entry!(count_fast, count);
fast_entry!(remove_all_fast, remove_all);
