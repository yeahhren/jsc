use super::heap::{contains, HEAP};
use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;

thread_local! {
    static IS_ENGINE: Cell<bool> = const { Cell::new(false) };
}

static MI: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[inline(always)]
pub fn on_engine() -> bool {
    IS_ENGINE.with(|e| e.get())
}

pub fn set_engine(v: bool) {
    IS_ENGINE.with(|e| e.set(v));
}

pub struct GcAlloc;

unsafe impl GlobalAlloc for GcAlloc {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if on_engine() {
            let h = &mut *HEAP.get();
            if !h.in_gc {
                let p = h.alloc_raw(layout.size(), layout.align());
                if !p.is_null() {
                    return p;
                }
            }
        }
        MI.alloc(layout)
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if on_engine() {
            let h = &mut *HEAP.get();
            if !h.in_gc {
                let p = h.alloc(layout.size(), layout.align());
                if !p.is_null() {
                    return p;
                }
            }
        }
        MI.alloc_zeroed(layout)
    }

    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if contains(ptr) {
            if on_engine() {
                (*HEAP.get()).free(ptr, layout.size(), layout.align());
            }
        } else {
            MI.dealloc(ptr, layout)
        }
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if contains(ptr) {
            if on_engine() {
                let h = &mut *HEAP.get();
                if !h.in_gc {
                    let p = h.realloc(ptr, layout.size(), layout.align(), new_size);
                    if !p.is_null() {
                        return p;
                    }
                }
            }
            let nl = Layout::from_size_align_unchecked(new_size, layout.align());
            let np = MI.alloc(nl);
            if !np.is_null() {
                std::ptr::copy_nonoverlapping(ptr, np, layout.size().min(new_size));
            }
            np
        } else {
            MI.realloc(ptr, layout, new_size)
        }
    }
}

#[inline]
pub unsafe fn alloc_nz(layout: Layout) -> *mut u8 {
    if on_engine() {
        let h = &mut *HEAP.get();
        if !h.in_gc {
            let p = h.alloc_nz(layout.size(), layout.align());
            if !p.is_null() {
                return p;
            }
        }
    }
    std::alloc::alloc(layout)
}
