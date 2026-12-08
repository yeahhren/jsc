use super::raw::RawVec;
use super::sys;
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

pub const BLOCK_SHIFT: usize = 15;
pub const BLOCK: usize = 1 << BLOCK_SHIFT;
pub const MAX_SMALL: usize = 16384;
pub const NONE: u32 = u32::MAX;

pub const K_FREE: u8 = 0;
pub const K_SMALL: u8 = 1;
pub const K_HEAD: u8 = 2;
pub const K_CONT: u8 = 3;

pub const NCLASS: usize = 36;
pub const SIZES: [u32; NCLASS] = [
    16, 32, 48, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 640, 768, 896, 1024, 1280, 1536, 1792, 2048, 2560, 3072, 3584,
    4096, 5120, 6144, 7168, 8192, 10240, 12288, 14336, 16384,
];

const fn build_class_of() -> [u8; 1025] {
    let mut t = [0u8; 1025];
    let mut c = 0;
    let mut g = 0;
    while g <= 1024 {
        let sz = g * 16;
        while (SIZES[c] as usize) < sz {
            c += 1;
        }
        t[g] = c as u8;
        g += 1;
    }
    t
}

pub static CLASS_OF: [u8; 1025] = build_class_of();

#[repr(C)]
pub struct Meta {
    pub kind: u8,
    pub class: u8,
    pub dirty: u8,
    pub queued: u8,
    pub epoch: u32,
    pub magic: u32,
    pub size: usize,
    pub head: u32,
    pub ncells: u32,
    pub marks: [u64; 32],
    pub avail: [u64; 32],
}

pub struct Class {
    pub free: usize,
    pub bits: u64,
    pub wbase: usize,
    pub blk: u32,
    pub widx: isize,
    pub clean: bool,
    pub partial: u32,
}

pub struct Heap {
    pub base: usize,
    pub reserved: usize,
    pub max_blocks: usize,
    pub meta: *mut Meta,
    pub high: usize,
    pub committed: usize,
    pub free_map: *mut u64,
    pub free_hint: usize,
    pub classes: [Class; NCLASS],
    pub in_use: usize,
    pub stack_hi: usize,
    pub in_gc: bool,
    pub ready: bool,
    pub watch: bool,
    pub generational: bool,
    pub concurrent: bool,
    pub marking: bool,
    pub cycle_full: bool,
    pub marks: RawVec<(usize, usize)>,
    pub pins: RawVec<usize>,
    pub ranges: RawVec<(usize, usize)>,
    pub pending: RawVec<u64>,
    pub sweepq: RawVec<u64>,
    pub sweep_pos: usize,
    pub nursery: usize,
    pub alloc_since: usize,
    pub old_bytes: usize,
    pub old_limit: usize,
    pub min_old: usize,
    pub live_bytes: usize,
    pub collections: usize,
    pub minors: usize,
}

pub struct Global<T>(UnsafeCell<T>);
unsafe impl<T> Sync for Global<T> {}

impl<T> Global<T> {
    pub const fn new(v: T) -> Global<T> {
        Global(UnsafeCell::new(v))
    }

    #[inline(always)]
    pub fn get(&self) -> *mut T {
        self.0.get()
    }
}

const EMPTY_CLASS: Class = Class { free: 0, bits: 0, wbase: 0, blk: NONE, widx: -1, clean: false, partial: NONE };

pub static HEAP: Global<Heap> = Global::new(Heap {
    base: 0,
    reserved: 0,
    max_blocks: 0,
    meta: std::ptr::null_mut(),
    high: 0,
    committed: 0,
    free_map: std::ptr::null_mut(),
    free_hint: 0,
    classes: [EMPTY_CLASS; NCLASS],
    in_use: 0,
    stack_hi: 0,
    in_gc: false,
    ready: false,
    watch: false,
    generational: true,
    concurrent: true,
    marking: false,
    cycle_full: true,
    marks: RawVec::empty(),
    pins: RawVec::empty(),
    ranges: RawVec::empty(),
    pending: RawVec::empty(),
    sweepq: RawVec::empty(),
    sweep_pos: 0,
    nursery: 16 << 20,
    alloc_since: 0,
    old_bytes: 0,
    old_limit: 64 << 20,
    min_old: 64 << 20,
    live_bytes: 0,
    collections: 0,
    minors: 0,
});

pub static BASE: AtomicUsize = AtomicUsize::new(0);
pub static RESERVED: AtomicUsize = AtomicUsize::new(0);
pub static TRACE: AtomicBool = AtomicBool::new(false);
pub static PIN_LOCK: AtomicBool = AtomicBool::new(false);

#[inline(always)]
pub fn contains(p: *const u8) -> bool {
    (p as usize).wrapping_sub(BASE.load(Ordering::Relaxed)) < RESERVED.load(Ordering::Relaxed)
}

#[inline(always)]
pub fn small_class(size: usize, align: usize) -> Option<usize> {
    if size > MAX_SMALL {
        return None;
    }
    let mut c = CLASS_OF[(size + 15) >> 4] as usize;
    if align > 16 {
        while c < NCLASS && SIZES[c] as usize % align != 0 {
            c += 1;
        }
        if c >= NCLASS {
            return None;
        }
    }
    Some(c)
}

pub fn lock_pins() {
    while PIN_LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        std::hint::spin_loop();
    }
}

pub fn unlock_pins() {
    PIN_LOCK.store(false, Ordering::Release);
}

#[inline(always)]
unsafe fn zero(p: usize, size: usize) {
    std::ptr::write_bytes(p as *mut u8, 0, size);
}

#[inline(always)]
fn last_mask(i: usize, ncells: usize) -> u64 {
    if (i + 1) * 64 > ncells {
        let rem = ncells - i * 64;
        (1u64 << rem) - 1
    } else {
        u64::MAX
    }
}

impl Heap {
    pub unsafe fn init(&mut self, min_old_mb: usize, nursery_mb: usize) -> bool {
        if self.ready || !sys::SUPPORTED {
            return self.ready;
        }
        let mut gib = 16usize;
        let mut base = std::ptr::null_mut();
        let mut watch = true;
        while gib >= 1 {
            base = if std::env::var_os("JSC_GC_NO_WATCH").is_some() { std::ptr::null_mut() } else { sys::reserve_watch(gib << 30) };
            if base.is_null() {
                watch = false;
                base = sys::reserve(gib << 30);
            }
            if !base.is_null() {
                break;
            }
            watch = true;
            gib >>= 1;
        }
        if base.is_null() {
            return false;
        }
        let reserved = gib << 30;
        let max_blocks = reserved >> BLOCK_SHIFT;
        let meta = sys::reserve(max_blocks * std::mem::size_of::<Meta>()) as *mut Meta;
        let words = max_blocks.div_ceil(64);
        let fm = sys::reserve(words * 8) as *mut u64;
        if meta.is_null() || fm.is_null() || !sys::commit(fm as *mut u8, words * 8) {
            return false;
        }
        if !self.marks.init(1 << 28) || !self.pins.init(1 << 24) || !self.ranges.init(1 << 24) || !self.pending.init(1 << 22) || !self.sweepq.init(1 << 22) {
            return false;
        }
        self.base = base as usize;
        self.reserved = reserved;
        self.max_blocks = max_blocks;
        self.meta = meta;
        self.free_map = fm;
        self.watch = watch;
        self.min_old = min_old_mb << 20;
        self.old_limit = self.min_old;
        self.nursery = nursery_mb << 20;
        self.ready = true;
        BASE.store(self.base, Ordering::Relaxed);
        RESERVED.store(self.reserved, Ordering::Relaxed);
        true
    }

    #[inline(always)]
    pub unsafe fn meta<'a>(&self, b: usize) -> &'a mut Meta {
        &mut *self.meta.add(b)
    }

    #[inline(always)]
    pub fn block_addr(&self, b: usize) -> usize {
        self.base + (b << BLOCK_SHIFT)
    }

    unsafe fn ensure_committed(&mut self, upto: usize) -> bool {
        while self.committed < upto {
            let n = 64.min(self.max_blocks - self.committed);
            if n == 0 {
                return false;
            }
            let ms = std::mem::size_of::<Meta>();
            if !sys::commit(self.block_addr(self.committed) as *mut u8, n << BLOCK_SHIFT) {
                return false;
            }
            if !sys::commit(self.meta.add(self.committed) as *mut u8, n * ms) {
                return false;
            }
            self.committed += n;
        }
        true
    }

    unsafe fn take_blocks(&mut self, n: usize) -> Option<usize> {
        let words = self.high.div_ceil(64);
        if n == 1 {
            let mut w = self.free_hint.min(words);
            let mut tries = 0;
            while tries <= words {
                if w >= words {
                    w = 0;
                }
                let bits = *self.free_map.add(w);
                if bits != 0 {
                    let t = bits.trailing_zeros() as usize;
                    *self.free_map.add(w) = bits & (bits - 1);
                    self.free_hint = w;
                    let b = w * 64 + t;
                    if b < self.high {
                        return Some(b);
                    }
                }
                w += 1;
                tries += 1;
            }
        } else {
            let mut run = 0usize;
            let mut b = 0usize;
            while b < self.high {
                let word = *self.free_map.add(b >> 6);
                if word == 0 {
                    run = 0;
                    b = (b | 63) + 1;
                    continue;
                }
                if (word >> (b & 63)) & 1 == 1 {
                    run += 1;
                    if run == n {
                        let start = b + 1 - n;
                        for i in start..=b {
                            *self.free_map.add(i >> 6) &= !(1u64 << (i & 63));
                        }
                        return Some(start);
                    }
                } else {
                    run = 0;
                }
                b += 1;
            }
            if run > 0 {
                let start = self.high - run;
                if start + n <= self.max_blocks && self.ensure_committed(start + n) {
                    for i in start..self.high {
                        *self.free_map.add(i >> 6) &= !(1u64 << (i & 63));
                    }
                    self.high = start + n;
                    return Some(start);
                }
            }
        }
        if self.high + n > self.max_blocks || !self.ensure_committed(self.high + n) {
            return None;
        }
        let b = self.high;
        self.high += n;
        Some(b)
    }

    unsafe fn release_blocks(&mut self, start: usize, n: usize) {
        for b in start..start + n {
            let m = self.meta(b);
            std::ptr::write_volatile(&mut m.kind, K_FREE);
            m.queued = 0;
            m.epoch = m.epoch.wrapping_add(1);
            m.dirty = 1;
            m.marks = [0; 32];
            m.avail = [0; 32];
            *self.free_map.add(b >> 6) |= 1u64 << (b & 63);
        }
        let w = start >> 6;
        if w < self.free_hint {
            self.free_hint = w;
        }
    }

    #[inline(always)]
    unsafe fn pend(&mut self, b: usize) {
        let m = self.meta(b);
        if m.queued == 0 {
            m.queued = 1;
            self.pending.push(((m.epoch as u64) << 32) | b as u64);
        }
    }

    #[inline(always)]
    unsafe fn cell_bit(&self, p: usize) -> Option<(*mut u64, u64)> {
        let off = p.wrapping_sub(self.base);
        let m = self.meta(off >> BLOCK_SHIFT);
        if m.kind != K_SMALL {
            return None;
        }
        let idx = (((off & (BLOCK - 1)) as u64 * m.magic as u64) >> 32) as usize;
        Some((m.marks.as_mut_ptr().add(idx >> 6), 1u64 << (idx & 63)))
    }

    #[inline(always)]
    unsafe fn set_cell_mark(&self, p: usize) {
        if let Some((w, bit)) = self.cell_bit(p) {
            if self.marking {
                AtomicU64::from_ptr(w).fetch_or(bit, Ordering::Relaxed);
            } else {
                *w |= bit;
            }
        }
    }

    #[inline(always)]
    unsafe fn clear_cell_mark(&self, p: usize) {
        if self.meta((p - self.base) >> BLOCK_SHIFT).queued != 0 {
            return;
        }
        if let Some((w, bit)) = self.cell_bit(p) {
            if self.marking {
                AtomicU64::from_ptr(w).fetch_and(!bit, Ordering::Relaxed);
            } else {
                *w &= !bit;
            }
        }
    }

    #[inline(always)]
    pub unsafe fn alloc(&mut self, size: usize, align: usize) -> *mut u8 {
        match small_class(size, align) {
            Some(ci) => self.alloc_small(ci),
            None => self.alloc_large(size, align),
        }
    }

    #[inline(always)]
    pub unsafe fn alloc_nz(&mut self, size: usize, align: usize) -> *mut u8 {
        match small_class(size, align) {
            Some(ci) => {
                let c = self.classes.get_unchecked_mut(ci);
                if c.bits != 0 {
                    let t = c.bits.trailing_zeros() as usize;
                    c.bits &= c.bits - 1;
                    return (c.wbase + t * SIZES[ci] as usize) as *mut u8;
                }
                self.alloc_small(ci)
            }
            None => self.alloc_large(size, align),
        }
    }

    #[inline(always)]
    unsafe fn alloc_small(&mut self, ci: usize) -> *mut u8 {
        let c = self.classes.get_unchecked_mut(ci);
        let size = SIZES[ci] as usize;
        if c.bits != 0 {
            let t = c.bits.trailing_zeros() as usize;
            c.bits &= c.bits - 1;
            let p = c.wbase + t * size;
            if !c.clean {
                zero(p, size);
            }
            return p as *mut u8;
        }
        if c.free != 0 {
            let p = c.free;
            c.free = *(p as *const usize);
            self.clear_cell_mark(p);
            *(p as *mut usize) = 0;
            return p as *mut u8;
        }
        self.alloc_small_slow(ci)
    }

    #[cold]
    #[inline(never)]
    unsafe fn alloc_small_slow(&mut self, ci: usize) -> *mut u8 {
        let size = SIZES[ci] as usize;
        let mut tried = false;
        loop {
            if self.next_word(ci) {
                let c = &mut self.classes[ci];
                let t = c.bits.trailing_zeros() as usize;
                c.bits &= c.bits - 1;
                let p = c.wbase + t * size;
                if !c.clean {
                    zero(p, size);
                }
                return p as *mut u8;
            }
            if self.sweep_some(32) {
                continue;
            }
            if self.poll() {
                continue;
            }
            self.pace();
            match self.take_blocks(1) {
                Some(b) => {
                    let m = self.meta(b);
                    let was_dirty = m.dirty != 0;
                    m.class = ci as u8;
                    m.magic = (((1u64 << 32) + size as u64 - 1) / size as u64) as u32;
                    m.size = size;
                    let n = BLOCK / size;
                    m.ncells = n as u32;
                    m.head = NONE;
                    m.queued = 0;
                    m.marks = [0; 32];
                    for i in 0..n.div_ceil(64) {
                        m.avail[i] = last_mask(i, n);
                    }
                    std::sync::atomic::compiler_fence(Ordering::Release);
                    std::ptr::write_volatile(&mut m.kind, K_SMALL);
                    self.in_use += 1;
                    self.alloc_since += BLOCK;
                    self.pend(b);
                    let c = &mut self.classes[ci];
                    c.blk = b as u32;
                    c.widx = -1;
                    c.clean = !was_dirty;
                    c.bits = 0;
                }
                None => {
                    if !self.emergency(&mut tried) {
                        return std::ptr::null_mut();
                    }
                }
            }
        }
    }

    unsafe fn next_word(&mut self, ci: usize) -> bool {
        let size = SIZES[ci] as usize;
        loop {
            let (blk, widx) = {
                let c = &self.classes[ci];
                (c.blk, c.widx)
            };
            if blk != NONE {
                let m = self.meta(blk as usize);
                let nw = (m.ncells as usize).div_ceil(64);
                let mut i = (widx + 1) as usize;
                while i < nw {
                    let w = m.avail[i];
                    if w != 0 {
                        let base = self.block_addr(blk as usize);
                        let c = &mut self.classes[ci];
                        c.widx = i as isize;
                        c.bits = w;
                        c.wbase = base + i * 64 * size;
                        return true;
                    }
                    i += 1;
                }
                self.classes[ci].blk = NONE;
            }
            let p = self.classes[ci].partial;
            if p == NONE {
                return false;
            }
            let m = self.meta(p as usize);
            let dirty = m.dirty != 0;
            let nxt = m.head;
            let mut free = 0usize;
            for w in m.avail.iter() {
                free += w.count_ones() as usize;
            }
            self.alloc_since += free * size;
            self.pend(p as usize);
            let c = &mut self.classes[ci];
            c.partial = nxt;
            c.blk = p;
            c.widx = -1;
            c.clean = !dirty;
            c.bits = 0;
        }
    }

    unsafe fn alloc_large(&mut self, size: usize, align: usize) -> *mut u8 {
        self.alloc_large_z(size, align, true)
    }

    pub unsafe fn alloc_raw(&mut self, size: usize, align: usize) -> *mut u8 {
        match small_class(size, align) {
            Some(ci) => self.alloc_small(ci),
            None => self.alloc_large_z(size, align, false),
        }
    }

    unsafe fn alloc_large_z(&mut self, size: usize, align: usize, zeroed: bool) -> *mut u8 {
        if align > BLOCK {
            return std::ptr::null_mut();
        }
        let n = size.div_ceil(BLOCK);
        let mut tried = false;
        self.pace();
        let b = loop {
            if let Some(b) = self.take_blocks(n) {
                break b;
            }
            if self.sweep_some(256) || self.poll() {
                continue;
            }
            if !self.emergency(&mut tried) {
                return std::ptr::null_mut();
            }
        };
        let mut dirty = false;
        for i in 0..n {
            let m = self.meta(b + i);
            dirty |= m.dirty != 0;
            if zeroed {
                m.dirty = 0;
            }
            m.marks = [0; 32];
            m.queued = 0;
            if i == 0 {
                m.size = size;
                m.ncells = n as u32;
                m.head = b as u32;
                std::ptr::write_volatile(&mut m.kind, K_HEAD);
            } else {
                m.head = b as u32;
                std::ptr::write_volatile(&mut m.kind, K_CONT);
            }
        }
        self.in_use += n;
        self.alloc_since += n * BLOCK;
        self.pend(b);
        let p = self.block_addr(b);
        if dirty && zeroed {
            zero(p, size);
        }
        p as *mut u8
    }

    #[inline(always)]
    pub unsafe fn free(&mut self, p: *mut u8, size: usize, align: usize) {
        match small_class(size, align) {
            Some(ci) => {
                self.set_cell_mark(p as usize);
                zero(p as usize, size);
                let c = self.classes.get_unchecked_mut(ci);
                *(p as *mut usize) = c.free;
                c.free = p as usize;
            }
            None => self.free_large(p),
        }
    }

    unsafe fn free_large(&mut self, p: *mut u8) {
        let b = (p as usize - self.base) >> BLOCK_SHIFT;
        let n = self.meta(b).ncells as usize;
        self.in_use = self.in_use.saturating_sub(n);
        self.release_blocks(b, n);
    }

    unsafe fn extend_in_place(&mut self, b: usize, oldn: usize, newn: usize) -> bool {
        let end = b + newn;
        if end > self.max_blocks {
            return false;
        }
        for i in b + oldn..end.min(self.high) {
            if (*self.free_map.add(i >> 6) >> (i & 63)) & 1 == 0 {
                return false;
            }
        }
        if end > self.high && !self.ensure_committed(end) {
            return false;
        }
        let old_high = self.high;
        for i in b + oldn..end {
            if i < old_high {
                *self.free_map.add(i >> 6) &= !(1u64 << (i & 63));
            }
            let m = self.meta(i);
            let dirty = m.dirty != 0 && i < old_high;
            m.dirty = 0;
            m.marks = [0; 32];
            m.queued = 0;
            m.head = b as u32;
            std::ptr::write_volatile(&mut m.kind, K_CONT);
            if dirty {
                zero(self.block_addr(i), BLOCK);
            }
        }
        if end > self.high {
            self.high = end;
        }
        self.in_use += newn - oldn;
        self.alloc_since += (newn - oldn) * BLOCK;
        true
    }

    pub unsafe fn realloc(&mut self, p: *mut u8, old_size: usize, align: usize, new_size: usize) -> *mut u8 {
        let oc = small_class(old_size, align);
        let nc = small_class(new_size, align);
        match (oc, nc) {
            (Some(a), Some(b)) if a == b => return p,
            (None, None) => {
                let b = (p as usize - self.base) >> BLOCK_SHIFT;
                let m = self.meta(b);
                if new_size.div_ceil(BLOCK) == m.ncells as usize {
                    if new_size > m.size {
                        zero(p as usize + m.size, new_size - m.size);
                    }
                    m.size = new_size;
                    return p;
                }
                let oldn = m.ncells as usize;
                let newn = new_size.div_ceil(BLOCK);
                if newn > oldn && self.extend_in_place(b, oldn, newn) {
                    let m = self.meta(b);
                    let tail = (oldn << BLOCK_SHIFT).min(new_size);
                    if tail > m.size {
                        zero(p as usize + m.size, tail - m.size);
                    }
                    m.size = new_size;
                    m.ncells = newn as u32;
                    return p;
                }
            }
            _ => {}
        }
        let np = self.alloc(new_size, align);
        if np.is_null() {
            return np;
        }
        std::ptr::copy_nonoverlapping(p, np, old_size.min(new_size));
        self.free(p, old_size, align);
        np
    }

    unsafe fn sweep_some(&mut self, n: usize) -> bool {
        if self.marking && self.cycle_full {
            return false;
        }
        let mut did = false;
        for _ in 0..n {
            if self.sweep_pos >= self.sweepq.len() {
                self.sweepq.clear();
                self.sweep_pos = 0;
                break;
            }
            let e = self.sweepq.get(self.sweep_pos);
            self.sweep_pos += 1;
            self.sweep_block((e & 0xFFFF_FFFF) as usize, (e >> 32) as u32);
            did = true;
        }
        did
    }

    unsafe fn sweep_block(&mut self, b: usize, epoch: u32) {
        let m = self.meta(b);
        if m.queued == 0 || m.epoch != epoch {
            return;
        }
        match m.kind {
            K_SMALL => {
                let mut live = 0u32;
                for w in m.marks.iter() {
                    live += w.count_ones();
                }
                if live == 0 {
                    self.in_use = self.in_use.saturating_sub(1);
                    self.release_blocks(b, 1);
                    return;
                }
                let n = m.ncells as usize;
                for i in 0..n.div_ceil(64) {
                    m.avail[i] = !m.marks[i] & last_mask(i, n);
                }
                m.dirty = 1;
                m.queued = 0;
                if live < m.ncells {
                    let c = &mut self.classes[m.class as usize];
                    m.head = c.partial;
                    c.partial = b as u32;
                }
            }
            K_HEAD => {
                if m.marks[0] & 1 == 0 {
                    let n = m.ncells as usize;
                    self.in_use = self.in_use.saturating_sub(n);
                    self.release_blocks(b, n);
                } else {
                    m.queued = 0;
                    let n = m.ncells as usize;
                    for i in 0..n {
                        self.meta(b + i).dirty = 1;
                    }
                }
            }
            _ => m.queued = 0,
        }
    }

    #[inline(always)]
    unsafe fn poll(&mut self) -> bool {
        if self.marking && !super::marker::busy() {
            self.finish_cycle();
            return true;
        }
        false
    }

    unsafe fn pace(&mut self) {
        if !self.ready || self.in_gc {
            return;
        }
        let trig = if self.watch { self.nursery } else { self.nursery.max(self.old_bytes) };
        if !self.marking {
            if self.alloc_since >= trig {
                self.start_cycle(false);
            }
        } else if self.alloc_since >= trig * 2 {
            while super::marker::busy() {
                std::thread::yield_now();
            }
            self.finish_cycle();
        }
    }

    unsafe fn emergency(&mut self, tried: &mut bool) -> bool {
        if self.marking {
            while super::marker::busy() {
                std::thread::yield_now();
            }
            self.finish_cycle();
            while self.sweep_some(1 << 16) {}
            return true;
        }
        if *tried {
            return false;
        }
        *tried = true;
        self.collect();
        true
    }

    pub unsafe fn collect(&mut self) {
        if self.in_gc || !self.ready {
            return;
        }
        if self.marking {
            while super::marker::busy() {
                std::thread::yield_now();
            }
            self.finish_cycle();
        }
        self.start_cycle_with(true, true);
        while self.sweep_some(1 << 16) {}
    }

    unsafe fn start_cycle(&mut self, force_full: bool) {
        let sync = !self.concurrent;
        self.start_cycle_with(force_full, sync);
    }

    unsafe fn start_cycle_with(&mut self, force_full: bool, sync: bool) {
        let t0 = std::time::Instant::now();
        self.in_gc = true;
        let sync = sync || !self.watch;
        let mut acc = 0usize;
        self.marks.clear();
        let mut full = force_full || !self.watch || !self.generational || self.old_bytes + self.nursery >= self.old_limit;
        let span = self.high << BLOCK_SHIFT;
        if !full {
            let ok = super::mark::scan_dirty(self, true, &mut acc);
            if !ok {
                self.marks.clear();
                full = true;
            }
        }
        if self.watch {
            sys::reset_watch(self.base, span);
        }
        self.cycle_full = full;
        if full {
            for c in self.classes.iter_mut() {
                c.free = 0;
                c.bits = 0;
                c.wbase = 0;
                c.blk = NONE;
                c.widx = -1;
                c.partial = NONE;
            }
            self.sweepq.clear();
            self.sweep_pos = 0;
            self.pending.clear();
            for b in 0..self.high {
                let m = self.meta(b);
                match m.kind {
                    K_SMALL => {
                        m.marks = [0; 32];
                        m.queued = 1;
                        self.sweepq.push(((m.epoch as u64) << 32) | b as u64);
                    }
                    K_HEAD => {
                        m.marks[0] = 0;
                        m.queued = 1;
                        self.sweepq.push(((m.epoch as u64) << 32) | b as u64);
                    }
                    _ => {}
                }
            }
        }
        self.live_bytes = 0;
        super::marker::reset_acc();
        super::mark::roots(self, &mut acc);
        self.live_bytes += acc;
        self.marking = true;
        self.in_gc = false;
        let p1 = t0.elapsed();
        if sync || !super::marker::available() {
            let mut a2 = 0usize;
            super::mark::drain(self, &mut a2);
            self.live_bytes += a2;
            self.finish_cycle();
        } else {
            super::marker::kick();
        }
        if TRACE.load(Ordering::Relaxed) {
            eprintln!("gc start full={} pause1={:?} high={}", full, p1, self.high);
        }
    }

    unsafe fn finish_cycle(&mut self) {
        let t0 = std::time::Instant::now();
        self.in_gc = true;
        let mut acc = super::marker::take_acc();
        super::mark::roots(self, &mut acc);
        super::mark::scan_dirty(self, false, &mut acc);
        super::mark::drain(self, &mut acc);
        self.live_bytes += acc;
        super::weak::process(self);
        for c in self.classes.iter_mut() {
            c.bits = 0;
            c.blk = NONE;
            c.widx = -1;
        }
        for i in 0..self.pending.len() {
            let b = self.pending.get(i);
            self.sweepq.push(b);
        }
        self.pending.clear();
        if self.cycle_full {
            self.old_bytes = self.live_bytes;
            self.old_limit = self.min_old.max(self.old_bytes * 2);
        } else {
            self.old_bytes += self.live_bytes;
            self.minors += 1;
        }
        self.alloc_since = 0;
        self.marking = false;
        self.collections += 1;
        self.in_gc = false;
        if TRACE.load(Ordering::Relaxed) {
            eprintln!(
                "gc #{} {} pause2={:?} live+={}K old={}K blocks={} queued={}",
                self.collections,
                if self.cycle_full { "full" } else { "minor" },
                t0.elapsed(),
                self.live_bytes >> 10,
                self.old_bytes >> 10,
                self.in_use,
                self.sweepq.len() - self.sweep_pos
            );
        }
    }
}
