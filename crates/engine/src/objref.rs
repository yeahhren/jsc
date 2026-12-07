use crate::object::ObjCell;
use std::cell::{Cell, UnsafeCell};
use std::ops::Deref;
use std::ptr::NonNull;

#[repr(C)]
pub struct ObjBox {
    strong: Cell<usize>,
    weak: Cell<usize>,
    cell: ObjCell,
}

pub const HEADER: usize = std::mem::offset_of!(ObjBox, cell);
const CHUNK: usize = 256;

struct Pool {
    free: *mut ObjBox,
    bump: *mut ObjBox,
    left: usize,
}

thread_local! {
    static POOL: UnsafeCell<Pool> = const { UnsafeCell::new(Pool { free: std::ptr::null_mut(), bump: std::ptr::null_mut(), left: 0 }) };
}

#[inline]
unsafe fn alloc_box() -> *mut ObjBox {
    POOL.with(|p| {
        let p = &mut *p.get();
        if !p.free.is_null() {
            let b = p.free;
            p.free = *(b as *mut *mut ObjBox);
            return b;
        }
        if p.left == 0 {
            let layout = std::alloc::Layout::array::<ObjBox>(CHUNK).unwrap();
            let mem = std::alloc::alloc(layout) as *mut ObjBox;
            if mem.is_null() {
                std::alloc::handle_alloc_error(layout);
            }
            p.bump = mem;
            p.left = CHUNK;
        }
        let b = p.bump;
        p.bump = p.bump.add(1);
        p.left -= 1;
        b
    })
}

#[inline]
unsafe fn free_box(b: *mut ObjBox) {
    let _ = POOL.try_with(|p| {
        let p = &mut *p.get();
        *(b as *mut *mut ObjBox) = p.free;
        p.free = b;
    });
}

pub struct ObjRef(NonNull<ObjBox>);
pub struct ObjWeak(NonNull<ObjBox>);

impl ObjRef {
    #[inline]
    pub fn new(cell: ObjCell) -> ObjRef {
        unsafe {
            let b = alloc_box();
            b.write(ObjBox { strong: Cell::new(1), weak: Cell::new(1), cell });
            ObjRef(NonNull::new_unchecked(b))
        }
    }

    #[inline]
    pub fn as_ptr(&self) -> *const ObjCell {
        unsafe { &(*self.0.as_ptr()).cell as *const ObjCell }
    }

    #[inline]
    pub fn ptr_eq(a: &ObjRef, b: &ObjRef) -> bool {
        a.0 == b.0
    }

    #[inline]
    pub fn strong_count(&self) -> usize {
        unsafe { self.0.as_ref().strong.get() }
    }

    pub fn downgrade(&self) -> ObjWeak {
        unsafe {
            let b = self.0.as_ref();
            b.weak.set(b.weak.get() + 1);
        }
        ObjWeak(self.0)
    }

    pub unsafe fn increment_strong_count(cell: *const ObjCell) {
        let b = (cell as *const u8).sub(HEADER) as *const ObjBox;
        (*b).strong.set((*b).strong.get() + 1);
    }

    pub unsafe fn from_raw(cell: *const ObjCell) -> ObjRef {
        ObjRef(NonNull::new_unchecked((cell as *mut u8).sub(HEADER) as *mut ObjBox))
    }
}

impl Deref for ObjRef {
    type Target = ObjCell;

    #[inline]
    fn deref(&self) -> &ObjCell {
        unsafe { &self.0.as_ref().cell }
    }
}

impl Clone for ObjRef {
    #[inline]
    fn clone(&self) -> ObjRef {
        unsafe {
            let b = self.0.as_ref();
            b.strong.set(b.strong.get() + 1);
        }
        ObjRef(self.0)
    }
}

impl Drop for ObjRef {
    #[inline]
    fn drop(&mut self) {
        unsafe {
            let b = self.0.as_ptr();
            let s = (*b).strong.get() - 1;
            (*b).strong.set(s);
            if s == 0 {
                std::ptr::drop_in_place(&mut (*b).cell);
                let w = (*b).weak.get() - 1;
                (*b).weak.set(w);
                if w == 0 {
                    free_box(b);
                }
            }
        }
    }
}

impl ObjWeak {
    pub fn upgrade(&self) -> Option<ObjRef> {
        unsafe {
            let b = self.0.as_ref();
            if b.strong.get() == 0 {
                return None;
            }
            b.strong.set(b.strong.get() + 1);
        }
        Some(ObjRef(self.0))
    }

    pub fn strong_count(&self) -> usize {
        unsafe { self.0.as_ref().strong.get() }
    }
}

impl Clone for ObjWeak {
    fn clone(&self) -> ObjWeak {
        unsafe {
            let b = self.0.as_ref();
            b.weak.set(b.weak.get() + 1);
        }
        ObjWeak(self.0)
    }
}

impl Drop for ObjWeak {
    fn drop(&mut self) {
        unsafe {
            let b = self.0.as_ptr();
            let w = (*b).weak.get() - 1;
            (*b).weak.set(w);
            if w == 0 {
                free_box(b);
            }
        }
    }
}
