use super::handle::{self, Header, F_DEAD, HEADER};
use super::global::Global;
use super::sys;

pub const REGION_SHIFT: usize = 18;
pub const REGION: usize = 1 << REGION_SHIFT;
const RESERVE: usize = 16 << 30;
pub const MIN_HOLE: usize = 256;
const BITMAP: usize = REGION >> 7;

pub const R_FREE: u8 = 0;
pub const R_USED: u8 = 2;

pub const RF_PINNED: u8 = 1;
pub const RF_TOUCHED: u8 = 2;
pub const RF_UNSWEPT: u8 = 4;
pub const RF_QUEUED: u8 = 8;
pub const RF_LAZY: u8 = 16;
pub const LAZY_CHUNK: usize = 16 << 10;

#[derive(Clone, Copy)]
pub struct Region {
    pub kind: u8,
    pub flags: u8,
    pub top: u32,
    pub live: u32,
    pub sweep: u32,
}

pub struct Space {
    pub base: usize,
    pub starts: usize,
    pub regions: Vec<Region>,
    pub holes: Vec<Vec<(u32, u32)>>,
    pub lranges: Vec<Vec<(u32, u32)>>,
    pub free: Vec<u32>,
    pub recycle: Vec<u32>,
    pub touched: Vec<u32>,
    pub lazy: Vec<u32>,
    pub young: Vec<(usize, usize)>,
    pub committed_regions: usize,
    pub committed: Vec<bool>,
    pub cur: usize,
    pub lim: usize,
    pub buf_start: usize,
    pub buf_region: u32,
    pub buf_fresh: bool,
    pub used_regions: usize,
    pub young_budget: usize,
    pub young_bytes: usize,
    pub old_bytes: usize,
    pub ready: bool,
}

pub static SPACE: Global<Space> = Global::new(Space {
    base: 0,
    starts: 0,
    regions: Vec::new(),
    holes: Vec::new(),
    lranges: Vec::new(),
    free: Vec::new(),
    recycle: Vec::new(),
    touched: Vec::new(),
    lazy: Vec::new(),
    young: Vec::new(),
    committed_regions: 0,
    committed: Vec::new(),
    cur: 0,
    lim: 0,
    buf_start: 0,
    buf_region: u32::MAX,
    buf_fresh: false,
    used_regions: 0,
    young_budget: 8 << 20,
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
    let bm = sys::reserve(n * BITMAP);
    if bm.is_null() {
        std::process::abort();
    }
    s.starts = bm as usize;
    s.regions = vec![Region { kind: R_FREE, flags: 0, top: 0, live: 0, sweep: 0 }; n];
    s.committed = vec![false; n];
    s.holes = (0..n).map(|_| Vec::new()).collect();
    s.lranges = (0..n).map(|_| Vec::new()).collect();
    s.free = (0..n as u32).rev().collect();
    s.young_budget = (young_mb << 20).max(2 * REGION);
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

unsafe fn take_region(s: &mut Space) -> u32 {
    let i = match s.free.pop() {
        Some(i) => i,
        None => std::process::abort(),
    };
    let start = s.base + ((i as usize) << REGION_SHIFT);
    if !s.committed[i as usize] {
        let ok = sys::commit(start as *mut u8, REGION);
        if !ok {
            std::process::abort();
        }
        s.committed_regions = s.committed_regions.max(i as usize + 1);
        if !sys::commit((s.starts + (i as usize) * BITMAP) as *mut u8, BITMAP) {
            std::process::abort();
        }
        s.committed[i as usize] = true;
    }
    std::ptr::write_bytes((s.starts + (i as usize) * BITMAP) as *mut u8, 0, BITMAP);
    s.regions[i as usize] = Region { kind: R_USED, flags: 0, top: 0, live: 0, sweep: 0 };
    s.used_regions += 1;
    i
}

pub unsafe fn trim(keep: usize) -> usize {
    let s = &mut *SPACE.get();
    let n = s.free.len();
    let mut kept = 0usize;
    let mut freed = 0usize;
    for k in (0..n).rev() {
        let i = s.free[k] as usize;
        if !s.committed[i] {
            continue;
        }
        if kept < keep {
            kept += 1;
            continue;
        }
        let start = s.base + (i << REGION_SHIFT);
        if sys::decommit(start as *mut u8, REGION) {
            s.committed[i] = false;
            freed += 1;
        }
    }
    freed
}

pub unsafe fn release_region(i: u32) {
    let s = &mut *SPACE.get();
    let r = &mut s.regions[i as usize];
    if r.kind == R_FREE {
        return;
    }
    *r = Region { kind: R_FREE, flags: 0, top: 0, live: 0, sweep: 0 };
    s.used_regions -= 1;
    s.holes[i as usize].clear();
    s.lranges[i as usize].clear();
    if s.buf_region == i {
        s.buf_region = u32::MAX;
        s.cur = 0;
        s.lim = 0;
    }
    s.free.push(i);
}

#[inline(always)]
pub unsafe fn filler(addr: usize, size: usize) {
    (addr as *mut Header).write(Header::new(0, 0, F_DEAD, size));
}

pub unsafe fn close_alloc() {
    let s = &mut *SPACE.get();
    if s.buf_region == u32::MAX {
        return;
    }
    let start = s.base + ((s.buf_region as usize) << REGION_SHIFT);
    if s.buf_fresh {
        s.regions[s.buf_region as usize].top = (s.cur - start) as u32;
    } else if s.cur < s.lim {
        filler(s.cur, s.lim - s.cur);
        if s.lim - s.cur >= MIN_HOLE {
            let ri = s.buf_region as usize;
            s.holes[ri].push(((s.cur - start) as u32, (s.lim - start) as u32));
            if s.regions[ri].flags & RF_QUEUED == 0 {
                s.regions[ri].flags |= RF_QUEUED;
                s.recycle.push(ri as u32);
            }
        }
    }
    s.young_bytes += s.cur - s.buf_start;
    if s.cur > s.buf_start {
        s.young.push((s.buf_start, s.cur));
    }
    s.buf_region = u32::MAX;
    s.cur = 0;
    s.lim = 0;
}

unsafe fn open_buf(s: &mut Space, ri: u32, a: usize, b: usize, fresh: bool) {
    s.buf_region = ri;
    s.cur = a;
    s.lim = b;
    s.buf_start = a;
    s.buf_fresh = fresh;
    let r = &mut s.regions[ri as usize];
    if r.flags & RF_TOUCHED == 0 {
        r.flags |= RF_TOUCHED;
        s.touched.push(ri);
    }
}

#[inline(always)]
pub unsafe fn alloc_young(size: usize) -> *mut u8 {
    let s = &mut *SPACE.get();
    let p = s.cur;
    let e = p + size;
    if e <= s.lim {
        s.cur = e;
        return p as *mut u8;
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
    close_alloc();
    if s.young_bytes >= s.young_budget {
        GC_REQUESTED = true;
    }
    while let Some(&ri) = s.lazy.last() {
        let r = s.regions[ri as usize];
        if r.kind == R_FREE || r.flags & RF_LAZY == 0 {
            s.lazy.pop();
            continue;
        }
        match super::collect::lazy_next(ri, size) {
            Some((a, b, fresh)) => {
                open_buf(s, ri, a, b, fresh);
                let p = s.cur;
                s.cur += size;
                return p as *mut u8;
            }
            None => {
                s.lazy.pop();
            }
        }
    }
    while let Some(&ri) = s.recycle.last() {
        let r = s.regions[ri as usize];
        if r.kind == R_FREE || r.flags & RF_QUEUED == 0 {
            s.recycle.pop();
            continue;
        }
        let hv = &mut s.holes[ri as usize];
        let mut found = None;
        while let Some((a, b)) = hv.pop() {
            if (b - a) as usize >= size {
                found = Some((a as usize, b as usize));
                break;
            }
        }
        if hv.is_empty() {
            s.regions[ri as usize].flags &= !RF_QUEUED;
            s.recycle.pop();
        }
        if let Some((a, b)) = found {
            let start = s.base + ((ri as usize) << REGION_SHIFT);
            let fresh = b == REGION && a == s.regions[ri as usize].top as usize;
            open_buf(s, ri, start + a, start + b, fresh);
            let p = s.cur;
            s.cur += size;
            return p as *mut u8;
        }
    }
    let i = take_region(s);
    let start = s.base + ((i as usize) << REGION_SHIFT);
    open_buf(s, i, start, start + REGION, true);
    let p = s.cur;
    s.cur += size;
    p as *mut u8
}

pub unsafe fn rebuild_holes(ri: u32) -> usize {
    let s = &mut *SPACE.get();
    let start = s.base + ((ri as usize) << REGION_SHIFT);
    let top = s.regions[ri as usize].top as usize;
    let hv = &mut s.holes[ri as usize];
    hv.clear();
    let mut off = 0usize;
    let mut run = usize::MAX;
    let mut live = 0usize;
    while off < top {
        let h = (start + off) as *mut Header;
        let size = (*h).size as usize;
        if (*h).has(F_DEAD) {
            if run == usize::MAX {
                run = off;
            }
        } else {
            live += size;
            if run != usize::MAX {
                filler(start + run, off - run);
                if off - run >= MIN_HOLE {
                    hv.push((run as u32, off as u32));
                }
                run = usize::MAX;
            }
        }
        off += size;
    }
    let mut end = top;
    if run != usize::MAX {
        end = run;
        s.regions[ri as usize].top = run as u32;
    }
    if REGION - end >= MIN_HOLE {
        hv.push((end as u32, REGION as u32));
    }
    let r = &mut s.regions[ri as usize];
    r.live = live as u32;
    if !hv.is_empty() && r.flags & RF_QUEUED == 0 {
        r.flags |= RF_QUEUED;
        s.recycle.push(ri);
    }
    live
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
        (s.young_bytes, s.old_bytes)
    }
}

pub fn old_footprint() -> usize {
    unsafe {
        let s = &*SPACE.get();
        (s.used_regions * REGION).saturating_sub(s.young_budget).max(s.old_bytes)
    }
}

pub fn used_regions() -> usize {
    unsafe { (*SPACE.get()).used_regions }
}

pub fn handle_stats() -> usize {
    unsafe { handle::LIVE }
}

#[inline(always)]
pub unsafe fn set_start(p: usize) {
    let s = &*SPACE.get();
    let o = (p - s.base) >> 4;
    *(s.starts as *mut u64).add(o >> 6) |= 1u64 << (o & 63);
}

#[inline(always)]
pub unsafe fn clear_start(p: usize) {
    let s = &*SPACE.get();
    let o = (p - s.base) >> 4;
    *(s.starts as *mut u64).add(o >> 6) &= !(1u64 << (o & 63));
}

pub unsafe fn clear_starts(a: usize, b: usize) {
    let s = &*SPACE.get();
    let bm = s.starts as *mut u64;
    let mut o = (a + HEADER - s.base) >> 4;
    let e = (b - s.base) >> 4;
    while o < e {
        let w = o >> 6;
        let lo = o & 63;
        let n = (e - o).min(64 - lo);
        let m = if n == 64 { u64::MAX } else { ((1u64 << n) - 1) << lo };
        *bm.add(w) &= !m;
        o += n;
    }
}

pub unsafe fn lazy_dead(p: usize, h: &Header) -> bool {
    let s = &*SPACE.get();
    let i = region_index(p);
    if i >= s.regions.len() {
        return false;
    }
    let r = s.regions[i];
    if r.flags & RF_LAZY == 0 || h.has(super::handle::F_OLD) {
        return false;
    }
    let o = (p - HEADER - region_start(i)) as u32;
    s.lranges[i].iter().any(|&(a, b)| o >= a && o < b)
}

pub fn tail_owned(ri: u32) -> bool {
    unsafe { (&*SPACE.get()).holes[ri as usize].iter().any(|&(_, b)| b as usize == REGION) }
}

pub fn find_cell(a: usize) -> Option<usize> {
    unsafe {
        let s = &*SPACE.get();
        let i = a.wrapping_sub(s.base) >> REGION_SHIFT;
        if i >= s.regions.len() || s.regions[i].kind == R_FREE {
            return None;
        }
        let start = s.base + (i << REGION_SHIFT);
        if a >= start + s.regions[i].top as usize {
            return None;
        }
        let bm = s.starts as *const u64;
        let first = (start - s.base) >> 4;
        let mut o = (a + HEADER - s.base) >> 4;
        let lim = (start + s.regions[i].top as usize - s.base) >> 4;
        if o >= lim {
            o = lim - 1;
        }
        loop {
            let w = o >> 6;
            let m = if o & 63 == 63 { u64::MAX } else { (1u64 << ((o & 63) + 1)) - 1 };
            let bits = *bm.add(w) & m;
            if bits != 0 {
                let b = (w << 6) + 63 - bits.leading_zeros() as usize;
                if b < first {
                    return None;
                }
                let p = s.base + (b << 4);
                let h = &*(p as *const Header).sub(1);
                return if a + HEADER >= p && a < p - HEADER + h.size as usize { Some(p) } else { None };
            }
            if (w << 6) <= first {
                return None;
            }
            o = (w << 6) - 1;
        }
    }
}

#[inline]
pub fn is_cell_start(p: usize) -> bool {
    unsafe {
        let s = &*SPACE.get();
        let i = p.wrapping_sub(s.base) >> REGION_SHIFT;
        if p & 15 != 0 || i >= s.regions.len() || s.regions[i].kind == R_FREE {
            return false;
        }
        let o = (p - s.base) >> 4;
        *(s.starts as *const u64).add(o >> 6) & (1u64 << (o & 63)) != 0
    }
}
