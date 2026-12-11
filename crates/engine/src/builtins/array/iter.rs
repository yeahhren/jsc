use super::{get_index, length_of};
use crate::builtins::iterator::{define_iterator_proto, host_state};
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, HIDDEN};
use crate::value::{JsResult, Value, View};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;

#[derive(Clone, Copy)]
pub enum Kind {
    Keys,
    Values,
    Entries,
}

struct ArrayIter {
    target: Option<Obj>,
    index: f64,
    kind: Kind,
    internal: bool,
}

fn create(vm: &mut Vm, this: &Value, kind: Kind) -> JsResult<Value> {
    let target = vm.to_object(this)?;
    Ok(create_array_iterator(vm, target, kind))
}

pub fn create_array_iterator(vm: &mut Vm, target: Obj, kind: Kind) -> Value {
    let proto = vm.intr.protos.get("ArrayIterator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let state = ArrayIter { target: Some(target), index: 0.0, kind, internal: false };
    Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(state))))
}

fn next(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let Some((target, index, kind)) = host_state::<ArrayIter, _>(this, |s| (s.target.clone(), s.index, s.kind)) else {
        return vm.type_error("next method called on incompatible receiver");
    };
    let Some(target) = target else {
        return Ok(vm.create_iter_result(Value::Undefined, true));
    };
    let len = match crate::builtins::typedarray::iteration_length(vm, &target) {
        Some(Err(e)) => {
            host_state::<ArrayIter, _>(this, |s| s.target = None);
            return Err(e);
        }
        Some(Ok(n)) => n,
        None => length_of(vm, &target)?,
    };
    if index >= len {
        host_state::<ArrayIter, _>(this, |s| s.target = None);
        return Ok(vm.create_iter_result(Value::Undefined, true));
    }
    host_state::<ArrayIter, _>(this, |s| s.index = index + 1.0);
    let result = match kind {
        Kind::Keys => Value::Num(index),
        Kind::Values => get_index(vm, &target, index)?,
        Kind::Entries => {
            let v = get_index(vm, &target, index)?;
            Value::Obj(vm.new_array(vec![Value::Num(index), v]))
        }
    };
    Ok(vm.create_iter_result(result, false))
}

thread_local! {
    static ARRAY_NEXT: std::cell::Cell<Option<Obj>> = const { std::cell::Cell::new(None) };
    static ARRAY_VALUES: std::cell::Cell<Option<Obj>> = const { std::cell::Cell::new(None) };
}

pub fn pair_fast(vm: &mut Vm, v: &Value) -> Option<JsResult<crate::iter::IterRecord>> {
    let View::Obj(a) = v.view() else { return None };
    if !matches!(a.borrow().class, Class::Array) {
        return None;
    }
    let target = *a;
    let key = PropKey::Sym(vm.sym.iterator.clone());
    let m = match vm.get_v(v, &key) {
        Ok(m) => m,
        Err(e) => return Some(Err(e)),
    };
    let intrinsic = matches!(m.view(), View::Obj(f) if ARRAY_VALUES.with(|c| c.get()).is_some_and(|g| g.ptr_eq(f)));
    if !intrinsic {
        if !m.is_callable() {
            return Some(vm.type_error("object is not iterable"));
        }
        return Some(vm.iterator_from_method(v, &m));
    }
    let reused = vm.iter_pool.pop().filter(|o| {
        host_state::<ArrayIter, _>(&Value::Obj(*o), |s| {
            s.target = Some(target);
            s.index = 0.0;
            s.kind = Kind::Values;
            s.internal = true;
        })
        .is_some()
    });
    let iter = match reused {
        Some(o) => Value::Obj(o),
        None => {
            let it = create_array_iterator(vm, target, Kind::Values);
            host_state::<ArrayIter, _>(&it, |s| s.internal = true);
            it
        }
    };
    let next = match vm.get_v(&iter, &PropKey::name("next")) {
        Ok(n) => n,
        Err(e) => return Some(Err(e)),
    };
    Some(Ok(crate::iter::IterRecord { iter, next }))
}

pub fn recycle_iter(vm: &mut Vm, iter: &Value) {
    if vm.iter_pool.len() >= 8 {
        return;
    }
    if host_state::<ArrayIter, _>(iter, |s| std::mem::replace(&mut s.internal, false)) == Some(true) {
        if let View::Obj(o) = iter.view() {
            vm.iter_pool.push(*o);
        }
    }
}

#[inline]
pub fn step_values(vm: &Vm, iter: &Value, next_fn: &Value) -> Option<Value> {
    let (View::Obj(o), View::Obj(nf)) = (iter.view(), next_fn.view()) else { return None };
    if vm.arr_next != nf.0.word() {
        return None;
    }
    let d = unsafe { &mut *o.0.data.as_ptr() };
    let Class::Host(h) = &mut d.class else { return None };
    let s = h.downcast_mut::<ArrayIter>()?;
    if !matches!(s.kind, Kind::Values) {
        return None;
    }
    let t = s.target.as_ref()?;
    let td = unsafe { &*t.0.data.as_ptr() };
    if !matches!(td.class, Class::Array) {
        return None;
    }
    let i = s.index;
    if i >= td.props.array_len()? as f64 {
        return None;
    }
    let v = td.props.elems().get(i as usize)?;
    s.index = i + 1.0;
    Some(v)
}

pub fn step_fast(_vm: &mut Vm, iter: &Value, next_fn: &Value) -> Option<JsResult<Option<Value>>> {
    let View::Obj(nf) = next_fn.view() else { return None };
    if !ARRAY_NEXT.with(|c| c.get()).is_some_and(|g| g.ptr_eq(nf)) {
        return None;
    }
    host_state::<ArrayIter, _>(iter, |s| {
        if s.target.is_none() {
            return Some(None);
        }
        if !matches!(s.kind, Kind::Values) {
            return None;
        }
        let i = s.index;
        let r = {
            let d = s.target.as_ref()?.borrow();
            if !matches!(d.class, Class::Array) {
                return None;
            }
            let len = d.props.array_len()? as f64;
            if i >= len {
                Some(None)
            } else {
                Some(Some(d.props.elems().get(i as usize)?))
            }
        };
        match &r {
            Some(None) => s.target = None,
            Some(Some(_)) => s.index = i + 1.0,
            None => {}
        }
        r
    })
    .flatten()
    .map(Ok)
}

pub unsafe extern "C" fn next_fast(vm: *mut Vm, this: *const Value, _args: *const Value, _argc: u32, out: *mut Value) -> u32 {
    let r = host_state::<ArrayIter, _>(&*this, |s| {
        let Some(t) = s.target else { return Some(None) };
        if !matches!(s.kind, Kind::Values) {
            return None;
        }
        let i = s.index;
        let hit = {
            let d = t.borrow();
            if !matches!(d.class, Class::Array) {
                return None;
            }
            if i >= d.props.array_len()? as f64 {
                None
            } else {
                Some(d.props.elems().get(i as usize)?)
            }
        };
        match hit {
            None => s.target = None,
            Some(_) => s.index = i + 1.0,
        }
        Some(hit)
    })
    .flatten();
    let vm = &mut *vm;
    match r {
        None => 2,
        Some(None) => {
            std::ptr::write(out, vm.create_iter_result(Value::Undefined, true));
            0
        }
        Some(Some(v)) => {
            std::ptr::write(out, vm.create_iter_result(v, false));
            0
        }
    }
}

pub fn indexed_forof(vm: &Vm, a: &Obj) -> bool {
    {
        let d = a.borrow();
        if !matches!(d.class, Class::Array) || !d.proto.as_ref().is_some_and(|p| p.ptr_eq(&vm.intr.array_proto)) {
            return false;
        }
        if d.props.named_count() != 1 && d.props.get(&PropKey::Sym(vm.sym.iterator.clone())).is_some() {
            return false;
        }
    }
    pair_pristine(vm)
}

pub fn index_step(vm: &mut Vm, idx: &mut Value, arr: &Value) -> JsResult<Option<Value>> {
    let View::Obj(a) = arr.view() else { return Ok(None) };
    let a = *a;
    let i = idx.as_num().unwrap_or(f64::INFINITY);
    let len = length_of(vm, &a)?;
    if i >= len {
        return Ok(None);
    }
    *idx = if i < i32::MAX as f64 { Value::int(i as i32 + 1) } else { Value::Num(i + 1.0) };
    get_index(vm, &a, i).map(Some)
}

pub fn close_indexed(vm: &mut Vm, idx: &Value, arr: &Value, silent: bool) -> JsResult<()> {
    if pair_pristine(vm) {
        return Ok(());
    }
    let View::Obj(a) = arr.view() else { return Ok(()) };
    let it = create_array_iterator(vm, *a, Kind::Values);
    let i = idx.as_num().unwrap_or(0.0);
    host_state::<ArrayIter, _>(&it, |s| s.index = i);
    if silent {
        vm.iterator_close_silent(&it);
        Ok(())
    } else {
        vm.iterator_close(&it)
    }
}

thread_local! {
    static PAIR_AT: std::cell::Cell<[usize; 6]> = const { std::cell::Cell::new([0; 6]) };
}

fn slot_is(d: &crate::object::ObjData, i: usize, want: &Obj) -> bool {
    d.props.val_at(i).and_then(|p| p.val()).is_some_and(|v| matches!(v.view(), View::Obj(o) if o.ptr_eq(want)))
}

fn stored_is(d: &crate::object::ObjData, key: &PropKey, want: &Obj) -> bool {
    match d.props.get(key) {
        Some(crate::property::PropRef::Stored(p)) => p.val().is_some_and(|v| matches!(v.view(), View::Obj(o) if o.ptr_eq(want))),
        _ => false,
    }
}

pub fn pair_pristine(vm: &Vm) -> bool {
    let Some([aip, ip, vals, next]) = vm.intr.iter_fast.as_ref() else {
        return false;
    };
    let ap = vm.intr.array_proto.borrow();
    let ai = aip.borrow();
    let it = ip.borrow();
    let ob = vm.intr.object_proto.borrow();
    if !ai.proto.as_ref().is_some_and(|x| x.ptr_eq(ip)) || !it.proto.as_ref().is_some_and(|x| x.ptr_eq(&vm.intr.object_proto)) || ob.proto.is_some() {
        return false;
    }
    let shapes = [ap.props.shape_addr(), ai.props.shape_addr(), it.props.shape_addr(), ob.props.shape_addr()];
    let c = PAIR_AT.with(|c| c.get());
    let cacheable = shapes.iter().all(|s| *s > 1);
    if cacheable && c[0..4] == shapes && slot_is(&ap, c[4], vals) && slot_is(&ai, c[5], next) {
        return true;
    }
    let iter_key = PropKey::Sym(vm.sym.iterator.clone());
    let next_key = PropKey::name("next");
    let ret_key = PropKey::name("return");
    if !stored_is(&ap, &iter_key, vals) || !stored_is(&ai, &next_key, next) {
        return false;
    }
    if ai.props.get(&ret_key).is_some() || it.props.get(&ret_key).is_some() || ob.props.get(&ret_key).is_some() {
        return false;
    }
    if cacheable {
        if let (Some(i), Some(j)) = (ap.props.find_named(&iter_key), ai.props.find_named(&next_key)) {
            PAIR_AT.with(|c| c.set([shapes[0], shapes[1], shapes[2], shapes[3], i, j]));
        }
    }
    true
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    let ip = define_iterator_proto(vm, "ArrayIterator.prototype", "Array Iterator", next);
    if let Some(p) = ip.get_own(&PropKey::name("next")) {
        if let crate::property::Slot::Data(v) = p.into_slot() {
            if let View::Obj(f) = v.view() {
                vm.intr.protos.insert("ArrayIterator.next", f.clone());
                ARRAY_NEXT.with(|c| c.set(Some(*f)));
                vm.arr_next = f.0.word();
            }
        }
    }
    vm.def_fn(proto, "keys", 0, |vm, this, _, _| create(vm, this, Kind::Keys));
    vm.def_fn(proto, "entries", 0, |vm, this, _, _| create(vm, this, Kind::Entries));
    let values = vm.native_fn("values", 0, |vm, this, _, _| create(vm, this, Kind::Values));
    ARRAY_VALUES.with(|c| c.set(Some(values)));
    proto.set_raw("values", Value::Obj(values.clone()), HIDDEN);
    vm.intr.protos.insert("Array.prototype.values", values.clone());
    vm.intr.protos.insert("Array.values", values.clone());
    let p = &vm.intr.protos;
    if let (Some(aip), Some(ip), Some(next)) = (p.get("ArrayIterator.prototype"), p.get("Iterator.prototype"), p.get("ArrayIterator.next")) {
        vm.intr.iter_fast = Some([*aip, *ip, values, *next]);
    }
    let key = PropKey::Sym(vm.sym.iterator.clone());
    proto.borrow_mut().props.insert(key, Prop::data(Value::Obj(values), HIDDEN));
}

impl Trace for ArrayIter {
    fn trace(&self, t: &mut dyn Tracer) {
        self.target.trace(t);
    }
}

crate::host_traced!(ArrayIter);
