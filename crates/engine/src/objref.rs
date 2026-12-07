use crate::object::ObjCell;
use std::ops::Deref;
use std::ptr::NonNull;

pub const MAX_INLINE: usize = 12;

#[repr(C)]
pub struct ObjBox {
    pad: [usize; 2],
    cell: ObjCell,
    inline: [std::mem::MaybeUninit<crate::property::Prop>; 0],
}

pub const HEADER: usize = std::mem::offset_of!(ObjBox, cell);

#[derive(Clone, Copy)]
pub struct ObjRef(NonNull<ObjBox>);

pub struct ObjWeak(u32);

impl ObjRef {
    #[inline(always)]
    pub fn with_inline(cell: ObjCell, n: usize) -> ObjRef {
        let n = n.min(MAX_INLINE);
        unsafe {
            let prop = std::mem::size_of::<crate::property::Prop>();
            let size = std::mem::size_of::<ObjBox>() + n * prop;
            let layout = std::alloc::Layout::from_size_align_unchecked(size, std::mem::align_of::<ObjBox>());
            let p = crate::gc::alloc_nz(layout) as *mut ObjBox;
            if p.is_null() {
                std::alloc::handle_alloc_error(layout);
            }
            std::ptr::addr_of_mut!((*p).pad).write([1 << 62, 0]);
            std::ptr::addr_of_mut!((*p).cell).write(cell);
            let buf = std::ptr::addr_of_mut!((*p).inline) as *mut crate::property::Prop;
            if n > 0 {
                std::ptr::write_bytes(buf as *mut u8, 0, n * prop);
                let d = (*p).cell.data.as_ptr();
                (*d).props.attach_inline(buf, n);
            }
            ObjRef(NonNull::new_unchecked(p))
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
