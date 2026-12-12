use crate::gc::handle::{self, Header, K_OBJ, T_OBJ};
use crate::object::ObjCell;
use std::num::NonZeroU64;
use std::ops::Deref;

pub const MAX_INLINE: usize = 12;

#[repr(C)]
pub struct ObjBox {
    hdr: Header,
    cell: ObjCell,
    inline: [std::mem::MaybeUninit<crate::property::PSlot>; 0],
}

pub const HEADER: usize = std::mem::offset_of!(ObjBox, cell);
pub const OBJ_BASE: usize = std::mem::size_of::<ObjBox>();
pub const OBJ_INLINE: usize = std::mem::offset_of!(ObjBox, inline);

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct ObjRef(NonZeroU64);

pub struct ObjWeak {
    p: usize,
    serial: u32,
}

#[inline(always)]
pub unsafe fn alloc_cell(kind: u8, total: usize) -> *mut u8 {
    crate::gc::mm::alloc(kind, (total + 15) & !15)
}

#[inline(always)]
unsafe fn note_new(payload: usize) {
    let d = (*(payload as *const ObjCell)).data.as_ptr();
    if crate::gc::mm::DATA_OFF == 0 {
        crate::gc::mm::DATA_OFF = d as usize - payload;
    }
    (*d).props.adopt();
    if crate::object::class_owns(&(*d).class) || (*d).props.needs_final() {
        crate::gc::mm::own(payload);
    }
}

impl ObjRef {
    #[inline(always)]
    pub fn with_inline(cell: ObjCell, n: usize) -> ObjRef {
        let n = n.min(MAX_INLINE);
        unsafe {
            let prop = std::mem::size_of::<crate::property::PSlot>();
            let total = (std::mem::size_of::<ObjBox>() + n * prop + 15) & !15;
            let payload = alloc_cell(K_OBJ, total);
            let p = payload.sub(HEADER) as *mut ObjBox;
            std::ptr::addr_of_mut!((*p).cell).write(cell);
            let buf = std::ptr::addr_of_mut!((*p).inline) as *mut crate::property::PSlot;
            if n > 0 {
                std::ptr::write_bytes(buf as *mut u8, 0, n * prop);
                let d = (*p).cell.data.as_ptr();
                (*d).props.attach_inline(buf, n);
            }
            note_new(payload as usize);
            ObjRef::from_addr(payload as usize)
        }
    }

    #[inline(always)]
    pub fn with_inline_extra(cell: ObjCell, n: usize, extra: usize) -> (ObjRef, *mut u8) {
        let n = n.min(MAX_INLINE);
        unsafe {
            let prop = std::mem::size_of::<crate::property::PSlot>();
            let base = (std::mem::size_of::<ObjBox>() + n * prop + 7) & !7;
            let payload = alloc_cell(K_OBJ, base + extra);
            let p = payload.sub(HEADER) as *mut ObjBox;
            std::ptr::addr_of_mut!((*p).cell).write(cell);
            let buf = std::ptr::addr_of_mut!((*p).inline) as *mut crate::property::PSlot;
            if n > 0 {
                std::ptr::write_bytes(buf as *mut u8, 0, n * prop);
                let d = (*p).cell.data.as_ptr();
                (*d).props.attach_inline(buf, n);
            }
            note_new(payload as usize);
            (ObjRef::from_addr(payload as usize), (p as *mut u8).add(base))
        }
    }

    #[inline(always)]
    pub fn from_addr(p: usize) -> ObjRef {
        ObjRef(unsafe { NonZeroU64::new_unchecked(handle::word_of(T_OBJ, p)) })
    }

    #[inline(always)]
    pub fn addr(&self) -> usize {
        (self.0.get() & handle::PTR_MASK) as usize
    }

    #[inline(always)]
    pub fn from_word(w: u64) -> ObjRef {
        ObjRef(unsafe { NonZeroU64::new_unchecked(w) })
    }

    #[inline(always)]
    pub fn as_ptr(&self) -> *const ObjCell {
        self.addr() as *const ObjCell
    }

    #[inline(always)]
    pub fn word(&self) -> u64 {
        self.0.get()
    }

    #[inline(always)]
    pub fn raw_addr(&self) -> usize {
        self.as_ptr() as usize
    }

    #[inline]
    pub fn ptr_eq(a: &ObjRef, b: &ObjRef) -> bool {
        a.0 == b.0
    }

    pub fn downgrade(&self) -> ObjWeak {
        ObjWeak { p: self.addr(), serial: unsafe { (*handle::header(self.addr())).serial() } }
    }

    pub unsafe fn from_raw(cell: *const ObjCell) -> ObjRef {
        ObjRef::from_addr(cell as usize)
    }

    #[inline(always)]
    pub fn barrier(&self) {
        crate::gc::collect::barrier(self.addr());
    }
}

impl Deref for ObjRef {
    type Target = ObjCell;

    #[inline(always)]
    fn deref(&self) -> &ObjCell {
        unsafe { &*self.as_ptr() }
    }
}

impl ObjWeak {
    pub fn upgrade(&self) -> Option<ObjRef> {
        if self.is_alive() {
            crate::gc::collect::shade_weak(self.p);
            Some(ObjRef::from_addr(self.p))
        } else {
            None
        }
    }

    pub fn is_alive(&self) -> bool {
        self.p != 0
            && crate::gc::space::is_cell_start(self.p)
            && unsafe { (*handle::header(self.p)).serial() == self.serial }
            && !crate::gc::collect::pending_dead(self.p)
    }
}

impl Clone for ObjWeak {
    fn clone(&self) -> ObjWeak {
        ObjWeak { p: self.p, serial: self.serial }
    }
}
