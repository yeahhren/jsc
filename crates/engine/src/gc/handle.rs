use super::global::Global;
use super::sys;

pub const MAX_HANDLES: usize = 1 << 27;
const COMMIT_STEP: usize = 1 << 17;

pub const TAG_SHIFT: u32 = 48;
pub const T_OBJ: u64 = 0xFFFE;
pub const T_ENV: u64 = 0xFFFF;
pub const IDX_MASK: u64 = 0xFFFF_FFFF;

pub const K_OBJ: u8 = 1;
pub const K_ENV: u8 = 2;

pub const F_MARK: u8 = 1;
pub const F_OLD: u8 = 2;
pub const F_REMEMBERED: u8 = 4;
pub const F_GRAY: u8 = 8;
pub const F_PINNED: u8 = 16;
pub const F_DEAD: u8 = 32;

pub const HEADER: usize = 16;

pub struct Handles {
    pub base: *mut u64,
    pub gens: *mut u32,
    pub next: u32,
    pub free_head: u32,
    pub committed: usize,
    pub live: usize,
}

pub static HANDLES: Global<Handles> =
    Global::new(Handles { base: std::ptr::null_mut(), gens: std::ptr::null_mut(), next: 1, free_head: 0, committed: 0, live: 0 });

#[no_mangle]
pub static mut OVERTURE_HANDLE_BASE: *mut u64 = std::ptr::null_mut();

pub fn ensure_init() {
    unsafe {
        if OVERTURE_HANDLE_BASE.is_null() {
            init();
        }
    }
}

#[inline(always)]
pub fn base() -> *mut u64 {
    unsafe { OVERTURE_HANDLE_BASE }
}

#[cold]
unsafe fn init() {
    let h = &mut *HANDLES.get();
    let entries = sys::reserve(MAX_HANDLES * 8) as *mut u64;
    let gens = sys::reserve(MAX_HANDLES * 4) as *mut u32;
    if entries.is_null() || gens.is_null() {
        std::process::abort();
    }
    h.base = entries;
    h.gens = gens;
    OVERTURE_HANDLE_BASE = entries;
}

#[cold]
unsafe fn grow(h: &mut Handles) {
    let want = h.committed + COMMIT_STEP;
    if want > MAX_HANDLES {
        std::process::abort();
    }
    let ok = sys::commit(h.base.add(h.committed) as *mut u8, COMMIT_STEP * 8) && sys::commit(h.gens.add(h.committed) as *mut u8, COMMIT_STEP * 4);
    if !ok {
        std::process::abort();
    }
    h.committed = want;
}

#[inline]
pub unsafe fn alloc(payload: *mut u8) -> u32 {
    let h = &mut *HANDLES.get();
    if h.base.is_null() {
        init();
    }
    h.live += 1;
    if h.free_head != 0 {
        let idx = h.free_head;
        let e = *h.base.add(idx as usize);
        h.free_head = (e >> 1) as u32;
        *h.base.add(idx as usize) = payload as u64;
        return idx;
    }
    let idx = h.next as usize;
    if idx >= h.committed {
        grow(h);
    }
    h.next += 1;
    *h.base.add(idx) = payload as u64;
    idx as u32
}

#[inline]
pub unsafe fn free(idx: u32) {
    let h = &mut *HANDLES.get();
    h.live -= 1;
    let g = h.gens.add(idx as usize);
    *g = (*g).wrapping_add(1);
    *h.base.add(idx as usize) = ((h.free_head as u64) << 1) | 1;
    h.free_head = idx;
}

#[inline(always)]
pub unsafe fn payload(idx: u32) -> *mut u8 {
    *base().add(idx as usize) as *mut u8
}

#[inline(always)]
pub unsafe fn set_payload(idx: u32, p: *mut u8) {
    *base().add(idx as usize) = p as u64;
}

#[inline]
pub unsafe fn generation(idx: u32) -> u32 {
    let h = &*HANDLES.get();
    *h.gens.add(idx as usize)
}

#[inline]
pub fn is_live_index(idx: u32) -> bool {
    unsafe {
        let h = &*HANDLES.get();
        if h.base.is_null() || idx == 0 || idx >= h.next {
            return false;
        }
        *h.base.add(idx as usize) & 1 == 0
    }
}

#[inline]
pub fn high_water() -> u32 {
    unsafe { (*HANDLES.get()).next }
}

#[repr(C)]
pub struct Header {
    pub w0: u64,
    pub size: u64,
}

impl Header {
    #[inline(always)]
    pub fn idx(&self) -> u32 {
        self.w0 as u32
    }

    #[inline(always)]
    pub fn flags(&self) -> u8 {
        (self.w0 >> 32) as u8
    }

    #[inline(always)]
    pub fn kind(&self) -> u8 {
        (self.w0 >> 40) as u8
    }

    #[inline(always)]
    pub fn set_flag(&mut self, f: u8) {
        self.w0 |= (f as u64) << 32;
    }

    #[inline(always)]
    pub fn clear_flag(&mut self, f: u8) {
        self.w0 &= !((f as u64) << 32);
    }

    #[inline(always)]
    pub fn has(&self, f: u8) -> bool {
        (self.w0 >> 32) as u8 & f != 0
    }

    #[inline(always)]
    pub fn new(idx: u32, kind: u8, flags: u8, size: usize) -> Header {
        Header { w0: idx as u64 | (flags as u64) << 32 | (kind as u64) << 40, size: size as u64 }
    }
}

#[inline(always)]
pub unsafe fn header_of(payload: *mut u8) -> *mut Header {
    payload.sub(HEADER) as *mut Header
}

#[inline(always)]
pub unsafe fn header(idx: u32) -> *mut Header {
    header_of(payload(idx))
}

#[inline(always)]
pub fn word_of(tag: u64, idx: u32) -> u64 {
    (tag << TAG_SHIFT) | idx as u64
}

#[inline(always)]
pub fn is_handle_word(w: u64) -> Option<(u64, u32)> {
    let tag = w >> TAG_SHIFT;
    if tag < T_OBJ {
        return None;
    }
    if w & 0x0000_FFFF_0000_0000 != 0 {
        return None;
    }
    let idx = (w & IDX_MASK) as u32;
    if is_live_index(idx) {
        Some((tag, idx))
    } else {
        None
    }
}
