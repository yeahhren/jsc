use super::raw::RawVec;
use super::sys;
use std::cell::UnsafeCell;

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
    pub pad: u8,
    pub magic: u32,
    pub size: usize,
    pub head: u32,
    pub ncells: u32,
    pub marks: [u64; 32],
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
    pub limit: usize,
    pub min_limit: usize,
    pub stack_hi: usize,
    pub in_gc: bool,
    pub ready: bool,
    pub marks: RawVec<(usize, usize)>,
    pub pins: RawVec<usize>,
    pub ranges: RawVec<(usize, usize)>,
    pub collections: usize,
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
    limit: 0,
    min_limit: 2048,
    stack_hi: 0,
    in_gc: false,
    ready: false,
    marks: RawVec::empty(),
    pins: RawVec::empty(),
    ranges: RawVec::empty(),
    collections: 0,
});

pub static BASE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub static RESERVED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[inline(always)]
pub fn contains(p: *const u8) -> bool {
    (p as usize).wrapping_sub(BASE.load(std::sync::atomic::Ordering::Relaxed)) < RESERVED.load(std::sync::atomic::Ordering::Relaxed)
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

#[inline(always)]
unsafe fn zero(p: usize, size: usize) {
    std::ptr::write_bytes(p as *mut u8, 0, size);
}

impl Heap {
    pub unsafe fn init(&mut self, min_mb: usize) -> bool {
        if self.ready || !sys::SUPPORTED {
            return self.ready;
        }
        let mut gib = 16usize;
        let mut base = std::ptr::null_mut();
        while gib >= 1 {
            base = sys::reserve(gib << 30);
            if !base.is_null() {
                break;
            }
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
        if !self.marks.init(1 << 28) || !self.pins.init(1 << 24) || !self.ranges.init(1 << 24) {
            return false;
        }
        self.base = base as usize;
        self.reserved = reserved;
        self.max_blocks = max_blocks;
        self.meta = meta;
        self.free_map = fm;
        self.min_limit = (min_mb << 20) >> BLOCK_SHIFT;
        self.limit = self.min_limit;
        self.ready = true;
        BASE.store(self.base, std::sync::atomic::Ordering::Relaxed);
        RESERVED.store(self.reserved, std::sync::atomic::Ordering::Relaxed);
        true
    }

    #[inline(always)]
    pub unsafe fn meta(&self, b: usize) -> &mut Meta {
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
                if word >> (b & 63) & 1 == 1 {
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
            let tail = run;
            if tail > 0 {
                let start = self.high - tail;
                let need = n - tail;
                if start + n <= self.max_blocks && self.ensure_committed(start + n) {
                    for i in start..self.high {
                        *self.free_map.add(i >> 6) &= !(1u64 << (i & 63));
                    }
                    self.high = start + n;
                    let _ = need;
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
            let m = &mut *self.meta.add(b);
            m.kind = K_FREE;
            m.dirty = 1;
            m.marks = [0; 32];
            *self.free_map.add(b >> 6) |= 1u64 << (b & 63);
        }
        let w = start >> 6;
        if w < self.free_hint {
            self.free_hint = w;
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
    unsafe fn alloc_small(&mut self, ci: usize) -> *mut u8 {
        let c = self.classes.get_unchecked_mut(ci);
        let size = SIZES[ci] as usize;
        if c.free != 0 {
            let p = c.free;
            c.free = *(p as *const usize);
            zero(p, size);
            return p as *mut u8;
        }
        if c.bits != 0 {
            let t = c.bits.trailing_zeros() as usize;
            c.bits &= c.bits - 1;
            let p = c.wbase + t * size;
            if !c.clean {
                zero(p, size);
            }
            return p as *mut u8;
        }
        self.alloc_small_slow(ci)
    }

    #[cold]
    #[inline(never)]
    unsafe fn alloc_small_slow(&mut self, ci: usize) -> *mut u8 {
        let size = SIZES[ci] as usize;
        let mut collected = false;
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
            if !collected && self.should_collect(1) {
                collected = true;
                self.collect();
                let c = &mut self.classes[ci];
                if c.free != 0 {
                    let p = c.free;
                    c.free = *(p as *const usize);
                    zero(p, size);
                    return p as *mut u8;
                }
                continue;
            }
            let Some(b) = self.take_blocks(1) else {
                if !collected && !self.in_gc {
                    collected = true;
                    self.collect();
                    continue;
                }
                return std::ptr::null_mut();
            };
            let m = &mut *self.meta.add(b);
            let was_dirty = m.dirty != 0;
            m.kind = K_SMALL;
            m.class = ci as u8;
            m.magic = (((1u64 << 32) + size as u64 - 1) / size as u64) as u32;
            m.size = size;
            m.ncells = (BLOCK / size) as u32;
            m.head = NONE;
            m.marks = [0; 32];
            self.in_use += 1;
            let c = &mut self.classes[ci];
            c.blk = b as u32;
            c.widx = -1;
            c.clean = !was_dirty;
            c.bits = 0;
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
                let ncells = m.ncells as usize;
                let nw = ncells.div_ceil(64);
                let mut i = (widx + 1) as usize;
                while i < nw {
                    let mut w = !m.marks[i];
                    if (i + 1) * 64 > ncells {
                        let rem = ncells - i * 64;
                        w &= (1u64 << rem) - 1;
                    }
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
            let c = &mut self.classes[ci];
            c.partial = nxt;
            c.blk = p;
            c.widx = -1;
            c.clean = !dirty;
            c.bits = 0;
        }
    }

    #[inline(always)]
    fn should_collect(&self, add: usize) -> bool {
        self.ready && !self.in_gc && self.in_use + add >= self.limit
    }

    unsafe fn alloc_large(&mut self, size: usize, align: usize) -> *mut u8 {
        if align > BLOCK {
            return std::ptr::null_mut();
        }
        let n = size.div_ceil(BLOCK);
        let mut collected = false;
        if self.should_collect(n) {
            collected = true;
            self.collect();
        }
        let b = loop {
            match self.take_blocks(n) {
                Some(b) => break b,
                None => {
                    if collected || self.in_gc {
                        return std::ptr::null_mut();
                    }
                    collected = true;
                    self.collect();
                }
            }
        };
        let mut dirty = false;
        for i in 0..n {
            let m = self.meta(b + i);
            dirty |= m.dirty != 0;
            m.dirty = 0;
            m.marks = [0; 32];
            if i == 0 {
                m.kind = K_HEAD;
                m.size = size;
                m.ncells = n as u32;
                m.head = b as u32;
            } else {
                m.kind = K_CONT;
                m.head = b as u32;
            }
        }
        self.in_use += n;
        let p = self.block_addr(b);
        if dirty {
            zero(p, size);
        }
        p as *mut u8
    }

    #[inline(always)]
    pub unsafe fn free(&mut self, p: *mut u8, size: usize, align: usize) {
        match small_class(size, align) {
            Some(ci) => {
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

    pub unsafe fn collect(&mut self) {
        if self.in_gc || !self.ready {
            return;
        }
        self.in_gc = true;
        for c in self.classes.iter_mut() {
            c.free = 0;
            c.bits = 0;
            c.wbase = 0;
            c.blk = NONE;
            c.widx = -1;
            c.partial = NONE;
        }
        for b in 0..self.high {
            let m = &mut *self.meta.add(b);
            if m.kind == K_SMALL {
                m.marks = [0; 32];
            } else if m.kind == K_HEAD {
                m.marks[0] = 0;
            }
        }
        let before = self.in_use;
        super::mark::run(self);
        self.sweep();
        if TRACE.load(std::sync::atomic::Ordering::Relaxed) {
            eprintln!("gc #{}: blocks {} -> {} (high {}, hi {:#x})", self.collections, before, self.in_use, self.high, self.stack_hi);
        }
        self.collections += 1;
        self.in_gc = false;
    }

    unsafe fn sweep(&mut self) {
        let mut in_use = 0usize;
        let mut b = self.high;
        while b > 0 {
            b -= 1;
            let m = &mut *self.meta.add(b);
            match m.kind {
                K_SMALL => {
                    let mut live = 0u32;
                    for w in m.marks.iter() {
                        live += w.count_ones();
                    }
                    if live == 0 {
                        self.release_blocks(b, 1);
                    } else {
                        in_use += 1;
                        m.dirty = 1;
                        if live < m.ncells {
                            let c = &mut self.classes[m.class as usize];
                            m.head = c.partial;
                            c.partial = b as u32;
                        }
                    }
                }
                K_HEAD => {
                    let n = m.ncells as usize;
                    if m.marks[0] & 1 != 0 {
                        in_use += n;
                        m.dirty = 1;
                        m.marks[0] = 0;
                        for i in 1..n {
                            self.meta(b + i).dirty = 1;
                        }
                    } else {
                        self.release_blocks(b, n);
                    }
                }
                _ => {}
            }
        }
        self.in_use = in_use;
        self.limit = self.min_limit.max(in_use * 2);
    }
}

pub static PIN_LOCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn lock_pins() {
    while PIN_LOCK.compare_exchange_weak(false, true, std::sync::atomic::Ordering::Acquire, std::sync::atomic::Ordering::Relaxed).is_err() {
        std::hint::spin_loop();
    }
}

pub fn unlock_pins() {
    PIN_LOCK.store(false, std::sync::atomic::Ordering::Release);
}

pub static TRACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
