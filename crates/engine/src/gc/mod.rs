mod global;
pub mod capture;
pub mod collect;
pub mod handle;
pub mod roots;
pub mod space;
mod sys;
pub mod trace;

use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicBool, Ordering};

static MI: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub struct GcAlloc;

unsafe impl GlobalAlloc for GcAlloc {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MI.alloc(layout)
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        MI.alloc_zeroed(layout)
    }

    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        MI.dealloc(ptr, layout)
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        MI.realloc(ptr, layout, new_size)
    }
}

static OWNED: AtomicBool = AtomicBool::new(false);

pub fn init_engine_thread() -> bool {
    if OWNED.swap(true, Ordering::AcqRel) {
        return false;
    }
    #[cfg(windows)]
    if std::env::var_os("OVERTURE_CRASH_TRACE").is_some() {
        crate::crash::install();
    }
    let env = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(d).max(1);
    collect::init(env("OVERTURE_GC_NURSERY_MB", 8), env("OVERTURE_GC_MIN_MB", 64));
    true
}

pub fn release_engine_thread() {
    OWNED.store(false, Ordering::Release);
}

pub fn active() -> bool {
    OWNED.load(Ordering::Acquire)
}

pub fn collections() -> usize {
    let (minors, majors, _, _) = collect::stats();
    minors + majors
}

pub fn live_blocks() -> usize {
    space::handle_stats()
}

pub fn pin_addr(addr: usize, len: usize) {
    collect::add_range(addr, len);
}

pub fn pin<T>(b: Box<T>) -> *mut T {
    let p = Box::into_raw(b);
    pin_addr(p as usize, std::mem::size_of::<T>());
    p
}

pub fn pin_slice<T>(b: Box<[T]>) -> *mut [T] {
    let p = Box::into_raw(b);
    pin_addr(p as *mut u8 as usize, std::mem::size_of_val(unsafe { &*p }));
    p
}
