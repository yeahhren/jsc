use crate::object::ObjCell;
use std::ops::Deref;
use std::ptr::NonNull;

#[repr(C)]
pub struct ObjBox {
    pad: [usize; 2],
    cell: ObjCell,
}

pub const HEADER: usize = std::mem::offset_of!(ObjBox, cell);

#[derive(Clone, Copy)]
pub struct ObjRef(NonNull<ObjBox>);

pub struct ObjWeak(u32);

impl ObjRef {
    #[inline]
    pub fn new(cell: ObjCell) -> ObjRef {
        let b = Box::new(ObjBox { pad: [1 << 62, 0], cell });
        ObjRef(NonNull::from(Box::leak(b)))
    }

    #[inline]
    pub fn as_ptr(&self) -> *const ObjCell {
        unsafe { &(*self.0.as_ptr()).cell as *const ObjCell }
    }

    #[inline]
    pub fn ptr_eq(a: &ObjRef, b: &ObjRef) -> bool {
        a.0 == b.0
    }

    pub fn downgrade(&self) -> ObjWeak {
        ObjWeak(crate::gc::weak::new(self.0.as_ptr() as usize))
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

impl ObjWeak {
    pub fn upgrade(&self) -> Option<ObjRef> {
        let a = crate::gc::weak::get(self.0);
        NonNull::new(a as *mut ObjBox).map(ObjRef)
    }

    pub fn is_alive(&self) -> bool {
        crate::gc::weak::get(self.0) != 0
    }
}

impl Clone for ObjWeak {
    fn clone(&self) -> ObjWeak {
        crate::gc::weak::retain(self.0);
        ObjWeak(self.0)
    }
}

impl Drop for ObjWeak {
    fn drop(&mut self) {
        crate::gc::weak::release(self.0);
    }
}
