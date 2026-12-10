use super::handle::{self, Header, HEADER};
use super::global::Global;
use super::sys;

pub const REGION_SHIFT: usize = 18;
pub const REGION: usize = 1 << REGION_SHIFT;
const RESERVE: usize = 16 << 30;

pub const R_FREE: u8 = 0;
pub const R_YOUNG: u8 = 1;
pub const R_OLD: u8 = 2;

pub const RF_PINNED: u8 = 1;
pub const RF_EVAC: u8 = 2;
pub const RF_UNSWEPT: u8 = 4;

#[derive(Clone, Copy)]
pub struct Region {
    pub kind: u8,
    pub flags: u8,
    pub top: u32,
    pub live: u32,
}

pub struct Space {
    pub base: usize,
    pub regions: Vec<Region>,
    pub free: Vec<u32>,
    pub committed_regions: usize,
    pub young_cur: u32,
    pub old_cur: u32,
    pub young_regions: usize,
    pub old_regions: usize,
    pub young_budget: usize,
    pub young_bytes: usize,
    pub old_bytes: usize,
    pub ready: bool,
}

pub static SPACE: Global<Space> = Global::new(Space {
    base: 0,
    regions: Vec::new(),
    free: Vec::new(),
    committed_regions: 0,
    young_cur: u32::MAX,
    old_cur: u32::MAX,
    young_regions: 0,
    old_regions: 0,
    young_budget: 32,
    young_bytes: 0,
    old_bytes: 0,
    ready: false,
});

pub static mut GC_REQUESTED: bool = false;

#[inline(always)]
pub fn requested() -> bool {
    unsafe { GC_REQUESTED }
}

#[cold]
pub unsafe fn init(young_mb: usize) {
    let s = &mut *SPACE.get();
    if s.ready {
        return;
    }
    let mut size = RESERVE;
    let mut p = sys::reserve(size);
    while p.is_null() && size > (256 << 20) {
        size >>= 1;
        p = sys::reserve(size);
    }
    if p.is_null() {
        std::process::abort();
    }
    let aligned = (p as usize + REGION - 1) & !(REGION - 1);
    s.base = aligned;
    let n = (size - (aligned - p as usize)) >> REGION_SHIFT;
    s.regions = vec![Region { kind: R_FREE, flags: 0, top: 0, live: 0 }; n];
    s.free = (0..n as u32).rev().collect();
    s.young_budget = ((young_mb << 20) >> REGION_SHIFT).max(2);
    s.ready = true;
}

#[inline(always)]
pub fn region_index(addr: usize) -> usize {
    unsafe { (addr.wrapping_sub((*SPACE.get()).base)) >> REGION_SHIFT }
}

#[inline(always)]
pub fn region_start(i: usize) -> usize {
    unsafe { (*SPACE.get()).base + (i << REGION_SHIFT) }
}

#[inline]
pub fn contains(addr: usize) -> bool {
    unsafe {
        let s = &*SPACE.get();
        let i = addr.wrapping_sub(s.base) >> REGION_SHIFT;
        i < s.regions.len() && s.regions[i].kind != R_FREE
    }
}

#[inline]
pub fn kind_of(addr: usize) -> u8 {
    unsafe {
        let s = &*SPACE.get();
        let i = addr.wrapping_sub(s.base) >> REGION_SHIFT;
        if i < s.regions.len() {
            s.regions[i].kind
        } else {
            R_FREE
        }
    }
}

unsafe fn take_region(s: &mut Space, kind: u8) -> u32 {
    let i = match s.free.pop() {
        Some(i) => i,
        None => std::process::abort(),
    };
    let start = s.base + ((i as usize) << REGION_SHIFT);
    if (i as usize) >= s.committed_regions {
        let ok = sys::commit(start as *mut u8, REGION);
        if !ok {
            std::process::abort();
        }
        s.committed_regions = s.committed_regions.max(i as usize + 1);
    }
    s.regions[i as usize] = Region { kind, flags: 0, top: 0, live: 0 };
    match kind {
        R_YOUNG => s.young_regions += 1,
        _ => s.old_regions += 1,
    }
    i
}

pub unsafe fn release_region(i: u32) {
    let s = &mut *SPACE.get();
    let r = &mut s.regions[i as usize];
    match r.kind {
        R_YOUNG => s.young_regions -= 1,
        R_OLD => s.old_regions -= 1,
        _ => return,
    }
    *r = Region { kind: R_FREE, flags: 0, top: 0, live: 0 };
    if s.young_cur == i {
        s.young_cur = u32::MAX;
    }
    if s.old_cur == i {
        s.old_cur = u32::MAX;
    }
    s.free.push(i);
}

#[inline(always)]
unsafe fn bump(s: &mut Space, cur: u32, size: usize) -> *mut u8 {
    if cur == u32::MAX {
        return std::ptr::null_mut();
    }
    let r = &mut *s.regions.as_mut_ptr().add(cur as usize);
    let top = r.top as usize;
    if top + size > REGION {
        return std::ptr::null_mut();
    }
    r.top = (top + size) as u32;
    (s.base + ((cur as usize) << REGION_SHIFT) + top) as *mut u8
}

#[inline(always)]
pub unsafe fn alloc_young(size: usize) -> *mut u8 {
    let s = &mut *SPACE.get();
    let p = bump(s, s.young_cur, size);
    if !p.is_null() {
        return p;
    }
    alloc_young_slow(size)
}

#[cold]
#[inline(never)]
unsafe fn alloc_young_slow(size: usize) -> *mut u8 {
    let s = &mut *SPACE.get();
    if !s.ready {
        init(8);
    }
    if s.young_regions >= s.young_budget {
        GC_REQUESTED = true;
    }
    let i = take_region(s, R_YOUNG);
    s.young_cur = i;
    bump(s, i, size)
}

pub unsafe fn alloc_old(size: usize) -> *mut u8 {
    let s = &mut *SPACE.get();
    let p = bump(s, s.old_cur, size);
    if !p.is_null() {
        return p;
    }
    let i = take_region(s, R_OLD);
    s.old_cur = i;
    bump(s, i, size)
}

#[inline]
pub unsafe fn for_each_cell<F: FnMut(*mut u8, &mut Header)>(region: u32, mut f: F) {
    let s = &*SPACE.get();
    let start = s.base + ((region as usize) << REGION_SHIFT);
    let top = s.regions[region as usize].top as usize;
    let mut off = 0usize;
    while off < top {
        let h = (start + off) as *mut Header;
        let size = (*h).size as usize;
        f((start + off + HEADER) as *mut u8, &mut *h);
        off += size;
    }
}

pub fn account() -> (usize, usize) {
    unsafe {
        let s = &*SPACE.get();
        (s.young_regions << REGION_SHIFT, s.old_regions << REGION_SHIFT)
    }
}

pub fn handle_stats() -> usize {
    unsafe { (*handle::HANDLES.get()).live }
}
