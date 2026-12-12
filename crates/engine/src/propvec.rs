use crate::property::PSlot;
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

#[repr(C)]
pub struct PVec {
    ptr: *mut PSlot,
    len: usize,
    cap: usize,
    inl: bool,
}

pub const PTR_OFF: u32 = std::mem::offset_of!(PVec, ptr) as u32;
pub const LEN_OFF: u32 = std::mem::offset_of!(PVec, len) as u32;
pub const CAP_OFF: u32 = std::mem::offset_of!(PVec, cap) as u32;

impl Default for PVec {
    fn default() -> PVec {
        PVec { ptr: NonNull::<PSlot>::dangling().as_ptr(), len: 0, cap: 0, inl: false }
    }
}

impl PVec {
    pub fn from_vec(v: Vec<PSlot>) -> PVec {
        let mut v = std::mem::ManuallyDrop::new(v);
        PVec { ptr: v.as_mut_ptr(), len: v.len(), cap: v.capacity(), inl: false }
    }

    pub fn into_vec(mut self) -> Vec<PSlot> {
        unsafe {
            if self.inl || self.on_gc() {
                let mut v = Vec::with_capacity(self.len);
                std::ptr::copy_nonoverlapping(self.ptr, v.as_mut_ptr(), self.len);
                v.set_len(self.len);
                self.len = 0;
                self.cap = 0;
                self.inl = false;
                v
            } else {
                let v = Vec::from_raw_parts(self.ptr, self.len, self.cap);
                self.ptr = NonNull::<PSlot>::dangling().as_ptr();
                self.len = 0;
                self.cap = 0;
                v
            }
        }
    }

    #[inline(always)]
    pub unsafe fn attach_inline(&mut self, buf: *mut PSlot, cap: usize) {
        if self.len == 0 && self.cap == 0 && !self.inl {
            self.ptr = buf;
            self.cap = cap;
            self.inl = true;
            return;
        }
        if self.inl || self.len > cap {
            return;
        }
        std::ptr::copy_nonoverlapping(self.ptr, buf, self.len);
        self.free_raw();
        self.ptr = buf;
        self.cap = cap;
        self.inl = true;
    }

    #[inline]
    pub unsafe fn relocate_inline(&mut self, buf: *mut PSlot) {
        if self.inl {
            self.ptr = buf;
        }
    }

    #[inline(always)]
    fn on_gc(&self) -> bool {
        !self.inl && self.cap > 0 && crate::gc::mm::in_heap(self.ptr as usize)
    }

    #[inline]
    pub fn on_malloc(&self) -> bool {
        !self.inl && self.cap > 0 && !crate::gc::mm::in_heap(self.ptr as usize)
    }

    #[inline]
    pub fn gc_buf(&self) -> Option<usize> {
        self.on_gc().then_some(self.ptr as usize)
    }

    #[inline]
    unsafe fn free_raw(&mut self) {
        if self.on_malloc() {
            drop(Vec::from_raw_parts(self.ptr, 0, self.cap));
        }
    }

    #[inline]
    fn owner(&self) -> Option<usize> {
        unsafe { crate::gc::mm::props_owner(self as *const PVec as usize - crate::property::PropMap::VALS_OFF) }
    }

    unsafe fn install(&mut self, cap: usize) {
        let owner = self.owner();
        let p = match owner {
            Some(_) => crate::gc::mm::alloc_buf(cap * std::mem::size_of::<PSlot>()) as *mut PSlot,
            None => {
                let mut v = std::mem::ManuallyDrop::new(Vec::<PSlot>::with_capacity(cap));
                v.as_mut_ptr()
            }
        };
        std::ptr::copy_nonoverlapping(self.ptr, p, self.len);
        self.free_raw();
        self.ptr = p;
        self.cap = cap;
        self.inl = false;
        match owner {
            Some(o) => crate::gc::collect::barrier(o),
            None => crate::property::PropMap::note_vals(self as *const PVec as usize),
        }
    }

    #[cold]
    #[inline(never)]
    fn grow(&mut self, min: usize) {
        let new_cap = min.max(self.cap * 2).max(4);
        unsafe { self.install(new_cap) };
    }

    pub unsafe fn adopt(&mut self) {
        if self.on_malloc() && self.owner().is_some() {
            self.install(self.len.max(1));
        }
    }

    pub fn has_accessor(&self) -> bool {
        self.iter().any(|p| p.is_accessor())
    }

    #[inline]
    pub fn push(&mut self, p: PSlot) {
        if self.len == self.cap {
            self.grow(self.len + 1);
        }
        if p.is_accessor() {
            crate::property::PropMap::note_acc(self as *const PVec as usize);
        }
        unsafe { self.ptr.add(self.len).write(p) };
        self.len += 1;
    }

    #[inline]
    pub fn pop(&mut self) -> Option<PSlot> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(unsafe { self.ptr.add(self.len).read() })
    }

    pub fn reserve_exact(&mut self, n: usize) {
        if self.len + n > self.cap {
            self.grow(self.len + n);
        }
    }
}

impl Deref for PVec {
    type Target = [PSlot];

    #[inline]
    fn deref(&self) -> &[PSlot] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl DerefMut for PVec {
    #[inline]
    fn deref_mut(&mut self) -> &mut [PSlot] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl IntoIterator for PVec {
    type Item = PSlot;
    type IntoIter = std::vec::IntoIter<PSlot>;

    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

#[inline(always)]
pub fn word_needs_drop(w: u64) -> bool {
    let t = w >> 48;
    t >= crate::value::T_STR && t != crate::value::T_OBJ
}

impl PVec {
    #[inline]
    pub unsafe fn release(&mut self) {
        if self.inl || self.on_gc() {
            for i in 0..self.len {
                let p = self.ptr.add(i);
                if word_needs_drop(*(p as *const u64)) {
                    std::ptr::drop_in_place(p);
                }
            }
        } else if self.cap > 0 {
            drop(Vec::from_raw_parts(self.ptr, self.len, self.cap));
        }
    }
}

impl Drop for PVec {
    fn drop(&mut self) {
        unsafe {
            if self.inl || self.on_gc() {
                for i in 0..self.len {
                    std::ptr::drop_in_place(self.ptr.add(i));
                }
            } else if self.cap > 0 {
                drop(Vec::from_raw_parts(self.ptr, self.len, self.cap));
            }
        }
    }
}
