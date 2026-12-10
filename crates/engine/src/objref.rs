use crate::gc::handle::{self, Header, K_OBJ, T_OBJ};
use crate::object::ObjCell;
use std::num::NonZeroU64;
use std::ops::Deref;

pub const MAX_INLINE: usize = 12;

#[repr(C)]
pub struct ObjBox {
    hdr: Header,
    cell: ObjCell,
    inline: [std::mem::MaybeUninit<crate::property::Prop>; 0],
}

pub const HEADER: usize = std::mem::offset_of!(ObjBox, cell);

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct ObjRef(NonZeroU64);

pub struct ObjWeak {
    idx: u32,
    gen: u32,
}

#[inline(always)]
pub unsafe fn alloc_cell(kind: u8, total: usize) -> (*mut u8, u32) {
    let total = (total + 15) & !15;
    let p = crate::gc::space::alloc_young(total);
    let idx = handle::alloc(p.add(handle::HEADER));
    (p as *mut Header).write(Header::new(idx, kind, 0, total));
    (p.add(handle::HEADER), idx)
}

pub unsafe fn relocate_cell(payload: *mut u8) {
    let p = payload.sub(HEADER) as *mut ObjBox;
    let buf = std::ptr::addr_of_mut!((*p).inline) as *mut crate::property::Prop;
    let d = (*p).cell.data.as_ptr();
    (*d).props.relocate_inline(buf);
}

impl ObjRef {
    #[inline(always)]
    pub fn with_inline(cell: ObjCell, n: usize) -> ObjRef {
        let n = n.min(MAX_INLINE);
        unsafe {
            let prop = std::mem::size_of::<crate::property::Prop>();
            let total = (std::mem::size_of::<ObjBox>() + n * prop + 15) & !15;
            let (payload, idx) = alloc_cell(K_OBJ, total);
            let p = payload.sub(HEADER) as *mut ObjBox;
            std::ptr::addr_of_mut!((*p).cell).write(cell);
            let buf = std::ptr::addr_of_mut!((*p).inline) as *mut crate::property::Prop;
            if n > 0 {
                std::ptr::write_bytes(buf as *mut u8, 0, n * prop);
                let d = (*p).cell.data.as_ptr();
                (*d).props.attach_inline(buf, n);
            }
            ObjRef::from_idx(idx)
        }
    }

    #[inline(always)]
    pub fn from_idx(idx: u32) -> ObjRef {
        ObjRef(unsafe { NonZeroU64::new_unchecked(handle::word_of(T_OBJ, idx)) })
    }

    #[inline(always)]
    pub fn idx(&self) -> u32 {
        self.0.get() as u32
    }

    #[inline(always)]
    pub fn from_word(w: u64) -> ObjRef {
        ObjRef(unsafe { NonZeroU64::new_unchecked(w) })
    }

    #[inline(always)]
    pub fn as_ptr(&self) -> *const ObjCell {
        unsafe { *handle::base().add(self.idx() as usize) as *const ObjCell }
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
        ObjWeak { idx: self.idx(), gen: unsafe { handle::generation(self.idx()) } }
    }

    pub unsafe fn from_raw(cell: *const ObjCell) -> ObjRef {
        let h = handle::header_of(cell as *mut u8);
        ObjRef::from_idx((*h).idx())
    }

    #[inline(always)]
    pub fn barrier(&self) {
        crate::gc::collect::barrier(self.idx());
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
            crate::gc::collect::shade_weak(self.idx);
            Some(ObjRef::from_idx(self.idx))
        } else {
            None
        }
    }

    pub fn is_alive(&self) -> bool {
        self.idx != 0 && handle::is_live_index(self.idx) && unsafe { handle::generation(self.idx) } == self.gen && !crate::gc::collect::pending_dead(self.idx)
    }
}

impl Clone for ObjWeak {
    fn clone(&self) -> ObjWeak {
        ObjWeak { idx: self.idx, gen: self.gen }
    }
}
