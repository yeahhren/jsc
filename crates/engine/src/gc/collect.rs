use super::handle::*;
use super::global::Global;
use super::sys;
use super::trace::{trace_env_data, Trace, Tracer};
use crate::env::EnvData;
use crate::object::ObjCell;
use crate::vm::Vm;
use std::cell::RefCell;

pub struct Collector {
    pub remset: Vec<usize>,
    pub stack_hi: usize,
    pub ranges: Vec<(usize, usize)>,
}

pub static COLL: Global<Collector> = Global::new(Collector { remset: Vec::new(), stack_hi: 0, ranges: Vec::new() });

pub static mut MARKING: bool = false;

#[inline(always)]
pub fn marking() -> bool {
    false
}

#[inline(always)]
fn coll() -> &'static mut Collector {
    unsafe { &mut *COLL.get() }
}

pub fn init(young_mb: usize, min_old_mb: usize) {
    coll().stack_hi = unsafe { sys::stack_high() };
    super::mm::init(young_mb, min_old_mb);
}

#[inline(always)]
pub fn barrier(p: usize) {
    unsafe {
        let f = (*header(p)).flags();
        if f & (F_OLD | F_REMEMBERED) == F_OLD {
            barrier_slow(p);
        }
    }
}

#[cold]
#[inline(never)]
pub fn barrier_slow(p: usize) {
    unsafe {
        let h = header(p);
        if (*h).has(F_OLD) && !(*h).has(F_REMEMBERED) {
            (*h).set_flag(F_REMEMBERED);
            coll().remset.push(p);
        }
    }
}

pub fn take_remset() -> Vec<usize> {
    std::mem::take(&mut coll().remset)
}

pub fn shade_weak(_p: usize) {}

pub fn pending_dead(_p: usize) -> bool {
    false
}

pub fn shade_value(_v: &crate::value::Value) {}

pub fn shade_env(_w: usize) {}

pub fn shade_obj(_p: usize) {}

pub(super) unsafe fn trace_cell(p: usize, t: &mut dyn Tracer) {
    let h = header(p);
    match (*h).kind() {
        K_OBJ => {
            let cell = &*(p as *const ObjCell);
            (*cell.data.as_ptr()).trace(t);
        }
        K_ENV => {
            let cell = &*(p as *const RefCell<EnvData>);
            trace_env_data(&*cell.as_ptr(), t);
        }
        K_SYM => crate::symbol::trace_cell(p, t),
        K_STR => crate::string::trace_cell(p, t),
        _ => {}
    }
}

pub(super) unsafe fn release_dead(p: usize) {
    let h = header(p);
    match (*h).kind() {
        K_OBJ => {
            let d = (*(p as *mut ObjCell)).data.as_ptr();
            if !(matches!((*d).class, crate::object::Class::Ordinary | crate::object::Class::Array) && (*d).props.release_fast()) {
                std::ptr::drop_in_place(p as *mut ObjCell);
            }
        }
        K_ENV => std::ptr::drop_in_place(p as *mut RefCell<EnvData>),
        K_SYM => crate::symbol::finalize_cell(p),
        K_BIG => crate::bigint::finalize_cell(p),
        K_STR => crate::string::release_cell(p),
        _ => {}
    }
}

pub(super) unsafe fn scan_words(lo: usize, hi: usize, f: &mut dyn FnMut(u64)) {
    let mut p = (lo + 7) & !7;
    while p + 8 <= hi {
        f(*(p as *const u64));
        p += 8;
    }
}

pub(super) unsafe fn scan_stack(f: &mut dyn FnMut(u64)) {
    let c = coll();
    let mut ctx = sys::Context::new();
    sys::capture(&mut ctx);
    let ctx = std::hint::black_box(&mut ctx);
    let sp = ctx as *mut sys::Context as usize;
    scan_words(sp, c.stack_hi, f);
}

pub(super) unsafe fn scan_ranges(f: &mut dyn FnMut(u64)) {
    let c = coll();
    for i in 0..c.ranges.len() {
        let (a, n) = c.ranges[i];
        scan_words(a, a + n, &mut |w| {
            if w >> TAG_SHIFT == 0 && super::space::is_cell_start(w as usize) {
                f(word_of(T_OBJ, w as usize));
            } else {
                f(w);
            }
        });
    }
}

pub fn add_range(addr: usize, len: usize) {
    coll().ranges.push((addr, len));
}

pub(super) unsafe fn trace_vm_roots(vm: &Vm, t: &mut dyn Tracer, minor: bool) {
    super::roots::trace_vm(vm, t, minor);
    for f in vm.frames.iter() {
        (*f.0).trace(t);
    }
    for o in vm.temp_roots.iter() {
        o.trace(t);
    }
    crate::aot::trace_roots(t);
    super::root::trace(t);
    super::root::trace_perm(t, minor);
    super::roots::trace_caches(t);
}

pub(super) unsafe fn handle_roots(w: u64, f: &mut dyn FnMut(usize)) {
    if let Some(p) = cell_word(w) {
        f(p);
    } else if w >> TAG_SHIFT == 0 {
        if let Some(p) = super::space::find_cell(w as usize) {
            f(p);
        }
    }
}

pub fn poll(vm: &mut Vm) {
    super::mm::poll(vm)
}

pub fn collect_full(vm: &mut Vm) {
    super::mm::collect_full(vm)
}

pub fn heap_stats() -> (usize, usize, usize) {
    super::mm::heap_stats()
}

pub fn stats() -> (usize, usize, u64, u64) {
    super::mm::stats()
}
