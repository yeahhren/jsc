pub mod abi;
mod global;
pub mod capture;
pub mod collect;
pub mod handle;
pub mod leaf;
pub mod mm;
pub mod root;
pub mod roots;
pub mod space;
pub(crate) mod sys;
pub mod trace;

use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicBool, Ordering};

static MI: mimalloc::MiMalloc = mimalloc::MiMalloc;

thread_local! {
    static MALLOC: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    static ENGINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline(always)]
pub fn on_engine() -> bool {
    ENGINE.try_with(|e| e.get()).unwrap_or(false)
}

#[inline(always)]
fn count(d: isize) {
    let _ = MALLOC.try_with(|m| {
        let v = m.get() + d;
        m.set(v);
        if d > 0 {
            let _ = MALLOC_PEAK.try_with(|p| {
                if v > p.get() {
                    p.set(v)
                }
            });
        }
    });
}

thread_local! {
    static MALLOC_PEAK: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

pub fn malloc_peak_reset() -> isize {
    let cur = MALLOC.try_with(|m| m.get()).unwrap_or(0);
    let _ = MALLOC_PEAK.try_with(|p| p.set(cur));
    cur
}

pub fn malloc_peak() -> isize {
    MALLOC_PEAK.try_with(|p| p.get()).unwrap_or(0)
}

extern "C" {
    fn mi_collect(force: bool);
}

pub fn trim_malloc() {
    unsafe { mi_collect(false) }
}

pub fn release_malloc() {
    unsafe { mi_collect(true) }
}

pub fn malloc_bytes_signed() -> isize {
    MALLOC.try_with(|m| m.get()).unwrap_or(0)
}

pub fn malloc_adjust(d: isize) {
    count(d)
}

pub fn malloc_bytes() -> usize {
    MALLOC.try_with(|m| m.get().max(0) as usize).unwrap_or(0)
}

pub struct GcAlloc;

unsafe impl GlobalAlloc for GcAlloc {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        MI.alloc(layout)
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        MI.alloc_zeroed(layout)
    }

    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        MI.dealloc(ptr, layout)
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size as isize - layout.size() as isize);
        MI.realloc(ptr, layout, new_size)
    }
}

static OWNED: AtomicBool = AtomicBool::new(false);

pub fn init_engine_thread() -> bool {
    if OWNED.swap(true, Ordering::AcqRel) {
        return false;
    }
    ENGINE.with(|e| e.set(true));
    #[cfg(windows)]
    if overture_base::options().crash_trace {
        crate::crash::install();
    }
    let o = overture_base::options();
    collect::init(o.gc_nursery_mb.max(1), o.gc_min_mb.max(1));
    crate::inline_alloc::init();
    true
}

pub fn release_engine_thread() {
    let _ = ENGINE.try_with(|e| e.set(false));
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
