use super::{MapData, SetData, Table};
use crate::object::Class;
use crate::value::{Value, View};
use crate::vm::Vm;

const DONE: u32 = 0;
const DECLINE: u32 = 2;

pub type Fast = unsafe extern "C" fn(*mut Vm, *const Value, *const Value, u32, *mut Value) -> u32;

#[inline(always)]
pub(crate) unsafe fn table_of<'a, T: 'static>(this: *const Value, f: impl Fn(&T) -> &Table) -> Option<&'a Table> {
    let View::Obj(o) = (&*this).view() else { return None };
    let d = &*o.0.data.as_ptr();
    let Class::Host(h) = &d.class else { return None };
    h.downcast_ref::<T>().map(|m| &*(f(m) as *const Table))
}

#[inline(always)]
pub(crate) unsafe fn table_mut<'a, T: 'static>(this: *const Value, f: impl Fn(&mut T) -> &mut Table) -> Option<&'a mut Table> {
    let View::Obj(o) = (&*this).view() else { return None };
    o.0.barrier();
    let d = &mut *o.0.data.as_ptr();
    let Class::Host(h) = &mut d.class else { return None };
    h.downcast_mut::<T>().map(|m| &mut *(f(m) as *mut Table))
}

#[inline(always)]
unsafe fn key<'a>(args: *const Value, argc: u32, i: u32) -> &'a Value {
    static UNDEF: Value = Value::Undefined;
    if i < argc {
        &*args.add(i as usize)
    } else {
        &UNDEF
    }
}

#[inline(always)]
unsafe fn put(out: *mut Value, v: Value) -> u32 {
    std::ptr::write(out, v);
    DONE
}

#[no_mangle]
pub unsafe extern "C" fn ov_map_lookup(this: *const Value, k: *const Value, out: *mut Value) -> u32 {
    let Some(t) = table_of::<MapData>(this, |m| &m.0) else { return DECLINE };
    put(out, t.get(&*k).cloned().unwrap_or(Value::Undefined))
}

unsafe extern "C" fn map_get(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(t) = table_of::<MapData>(this, |m| &m.0) else { return DECLINE };
    put(out, t.get(key(args, argc, 0)).cloned().unwrap_or(Value::Undefined))
}

unsafe extern "C" fn map_has(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(t) = table_of::<MapData>(this, |m| &m.0) else { return DECLINE };
    put(out, Value::Bool(t.has(key(args, argc, 0))))
}

unsafe extern "C" fn map_set(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(t) = table_mut::<MapData>(this, |m| &mut m.0) else { return DECLINE };
    t.set(key(args, argc, 0).clone(), key(args, argc, 1).clone());
    put(out, (*this).clone())
}

unsafe extern "C" fn map_delete(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(t) = table_mut::<MapData>(this, |m| &mut m.0) else { return DECLINE };
    put(out, Value::Bool(t.delete(key(args, argc, 0))))
}

unsafe extern "C" fn set_has(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(t) = table_of::<SetData>(this, |m| &m.0) else { return DECLINE };
    put(out, Value::Bool(t.has(key(args, argc, 0))))
}

unsafe extern "C" fn set_add(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(t) = table_mut::<SetData>(this, |m| &mut m.0) else { return DECLINE };
    t.set(key(args, argc, 0).clone(), Value::Undefined);
    put(out, (*this).clone())
}

unsafe extern "C" fn set_delete(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(t) = table_mut::<SetData>(this, |m| &mut m.0) else { return DECLINE };
    put(out, Value::Bool(t.delete(key(args, argc, 0))))
}

pub fn entries() -> [(&'static str, &'static str, Fast); 7] {
    [
        ("Map.prototype", "get", map_get as Fast),
        ("Map.prototype", "has", map_has),
        ("Map.prototype", "set", map_set),
        ("Map.prototype", "delete", map_delete),
        ("Set.prototype", "has", set_has),
        ("Set.prototype", "add", set_add),
        ("Set.prototype", "delete", set_delete),
    ]
}
