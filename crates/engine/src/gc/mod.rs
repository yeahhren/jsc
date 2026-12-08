mod galloc;
mod heap;
mod mark;
mod marker;
mod raw;
mod sys;
pub mod trace;
pub mod capture;
pub mod roots;
pub mod weak;

pub use galloc::{alloc_nz, GcAlloc};

use std::sync::atomic::{AtomicBool, Ordering};

static OWNED: AtomicBool = AtomicBool::new(false);

pub fn init_engine_thread() -> bool {
    if OWNED.swap(true, Ordering::AcqRel) {
        return false;
    }
    #[cfg(windows)]
    if std::env::var_os("JSC_CRASH_TRACE").is_some() {
        crate::crash::install();
    }
    unsafe {
        let h = &mut *heap::HEAP.get();
        if !h.ready {
            let env = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(d).max(1);
            h.init(env("JSC_GC_MIN_MB", 64), env("JSC_GC_NURSERY_MB", 16));
            h.generational = std::env::var_os("JSC_GC_NO_GEN").is_none();
            h.concurrent = std::env::var_os("JSC_GC_NO_CONC").is_none();
            heap::TRACE.store(std::env::var_os("JSC_GC_TRACE").is_some(), Ordering::Relaxed);
        }
        if h.ready {
            h.stack_hi = sys::stack_high();
            galloc::set_engine(true);
            return true;
        }
    }
    OWNED.store(false, Ordering::Release);
    false
}

pub fn release_engine_thread() {
    if galloc::on_engine() {
        galloc::set_engine(false);
        OWNED.store(false, Ordering::Release);
    }
}

pub fn active() -> bool {
    galloc::on_engine()
}

pub fn collect() {
    if galloc::on_engine() {
        unsafe { (*heap::HEAP.get()).collect() };
    }
}

pub fn collections() -> usize {
    unsafe { (*heap::HEAP.get()).collections }
}

pub fn live_blocks() -> usize {
    unsafe { (*heap::HEAP.get()).in_use }
}

pub fn pin_addr(addr: usize, len: usize) {
    unsafe {
        let h = &mut *heap::HEAP.get();
        if !h.ready {
            return;
        }
        heap::lock_pins();
        if heap::contains(addr as *const u8) {
            h.pins.push(addr);
        } else {
            h.ranges.push((addr, len));
        }
        heap::unlock_pins();
    }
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
