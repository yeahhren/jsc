use crate::object::Obj;
use crate::vm::Vm;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

include!(concat!(env!("OUT_DIR"), "/gates.rs"));

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Entry {
    pub hash: u64,
    pub addr: usize,
}

static TABLE: AtomicPtr<Entry> = AtomicPtr::new(std::ptr::null_mut());
static COUNT: AtomicUsize = AtomicUsize::new(0);
static REMOVED: AtomicPtr<u8> = AtomicPtr::new(std::ptr::null_mut());
static REMOVED_LEN: AtomicUsize = AtomicUsize::new(0);

pub const fn key_hash(s: &str) -> u64 {
    let b = s.as_bytes();
    let mut h: u64 = 0xcbf29ce484222325;
    let mut i = 0;
    while i < b.len() {
        h ^= b[i] as u64;
        h = h.wrapping_mul(0x100000001b3);
        i += 1;
    }
    h
}

pub fn mangle(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

pub fn install(entries: &'static [Entry]) {
    TABLE.store(entries.as_ptr() as *mut Entry, Ordering::Release);
    COUNT.store(entries.len(), Ordering::Release);
}

pub fn install_removed(blob: &'static [u8]) {
    REMOVED.store(blob.as_ptr() as *mut u8, Ordering::Release);
    REMOVED_LEN.store(blob.len(), Ordering::Release);
}

pub fn install_all(mut entries: Vec<Entry>) {
    entries.sort_by_key(|e| e.hash);
    install(Box::leak(entries.into_boxed_slice()));
}

fn table() -> &'static [Entry] {
    let p = TABLE.load(Ordering::Acquire);
    if p.is_null() {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(p, COUNT.load(Ordering::Acquire)) }
}

pub fn find(h: u64) -> Option<usize> {
    let t = table();
    t.binary_search_by_key(&h, |e| e.hash).ok().map(|i| t[i].addr)
}

pub fn run(vm: &mut Vm, t: &Obj, h: u64) {
    if let Some(a) = find(h) {
        let f: fn(&mut Vm, &Obj) = unsafe { std::mem::transmute::<usize, fn(&mut Vm, &Obj)>(a) };
        f(vm, t);
    }
}

pub fn getter(prefix: &str, name: &str) -> Option<usize> {
    let a = find(key_hash(&format!("{prefix}__{}", mangle(name))))?;
    let f: fn() -> usize = unsafe { std::mem::transmute::<usize, fn() -> usize>(a) };
    Some(f())
}

fn removed() -> &'static str {
    let p = REMOVED.load(Ordering::Acquire);
    if p.is_null() {
        return "";
    }
    let b = unsafe { std::slice::from_raw_parts(p, REMOVED_LEN.load(Ordering::Acquire)) };
    std::str::from_utf8(b).unwrap_or("")
}

pub fn removed_owner(name: &str) -> Option<&'static str> {
    for group in removed().split(';') {
        let Some((fam, names)) = group.split_once(':') else { continue };
        if names.split(',').any(|n| n == name) {
            return Some(fam);
        }
    }
    None
}

pub fn removed_message(name: &str) -> Option<String> {
    let fam = removed_owner(name)?;
    Some(format!("{fam}.{name} was removed from this executable. Rebuild with --no-strip"))
}

#[inline]
pub fn check_elem(vm: &mut Vm, recv: &crate::value::Value, key: &crate::property::PropKey, v: &crate::value::Value) -> crate::value::JsResult<()> {
    if !v.is_undefined() || REMOVED_LEN.load(Ordering::Relaxed) == 0 {
        return Ok(());
    }
    removed_elem(vm, recv, key)
}

fn owner_obj(vm: &mut Vm, fam: &str) -> Option<crate::object::Obj> {
    let mut cur = vm.global.clone();
    for part in fam.split('.') {
        let v = vm.get_v(&crate::value::Value::from(cur.clone()), &crate::property::PropKey::from(part)).ok()?;
        cur = v.as_object()?.clone();
    }
    Some(cur)
}

fn reaches(vm: &mut Vm, recv: &crate::value::Value, owner: &crate::object::Obj) -> bool {
    let Ok(mut o) = vm.to_object(recv) else { return false };
    for _ in 0..64 {
        if o.ptr_eq(owner) {
            return true;
        }
        match vm.get_prototype_of(&o) {
            Ok(Some(p)) => o = p,
            _ => return false,
        }
    }
    false
}

#[cold]
fn removed_elem(vm: &mut Vm, recv: &crate::value::Value, key: &crate::property::PropKey) -> crate::value::JsResult<()> {
    let crate::property::PropKey::Str(s) = key else { return Ok(()) };
    let name = s.to_rust();
    let Some(fam) = removed_owner(&name) else { return Ok(()) };
    let Some(owner) = owner_obj(vm, fam) else { return Ok(()) };
    if reaches(vm, recv, &owner) {
        return vm.type_error(&format!("{fam}.{name} was removed from this executable. Rebuild with --no-strip"));
    }
    Ok(())
}
