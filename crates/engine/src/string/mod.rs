mod buf;
mod ops;
mod repr;

pub use buf::StrBuf;
pub use ops::{ascii_case, split_values};
pub use repr::{narrow_ok, Repr, ReprIter, Unit};

use std::alloc::{alloc, dealloc, handle_alloc_error, Layout};
use std::borrow::Cow;
use std::cell::Cell;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ptr::NonNull;

use crate::value::{PTR_MASK, T_STR, TAG_SHIFT};

const NARROW: bool = true;

#[repr(C)]
struct Header {
    shares: Cell<usize>,
    used: Cell<u32>,
    cap: u32,
}

const HEADER: usize = std::mem::size_of::<Header>();
const GROW_MIN: usize = 32;
const VIEW_MIN: usize = 16;
const RETAIN_BIG: usize = 64 * 1024;
const ROPE_MIN: usize = 32;

#[repr(C)]
struct Handle {
    len: u32,
    meta: Cell<u32>,
    data: Cell<*const u8>,
    owner: Cell<usize>,
    inline: [u8; 0],
}

const BASE: usize = std::mem::size_of::<Handle>();
const INLINE: usize = 24;
const M_INLINE: u32 = 16;

pub const LEN_OFF: i32 = std::mem::offset_of!(Handle, len) as i32;
pub const META_OFF: i32 = std::mem::offset_of!(Handle, meta) as i32;
pub const DATA_OFF: i32 = std::mem::offset_of!(Handle, data) as i32;
pub const M_ATOM: u32 = 1;
const M_HASHED: u32 = 2;
pub const M_WIDE: u32 = 4;
pub const M_ROPE: u32 = 8;
const M_SHIFT: u32 = 5;

const HASH_K: u64 = 0x51_7c_c1_b7_27_22_0a_95;

#[inline]
fn hash_of<T: Unit>(units: &[T]) -> u32 {
    let mut h: u64 = units.len() as u64;
    let mut chunks = units.chunks_exact(4);
    for c in &mut chunks {
        let w = c[0].w() as u64 | (c[1].w() as u64) << 16 | (c[2].w() as u64) << 32 | (c[3].w() as u64) << 48;
        h = (h.rotate_left(5) ^ w).wrapping_mul(HASH_K);
    }
    for &u in chunks.remainder() {
        h = (h.rotate_left(5) ^ u.w() as u64).wrapping_mul(HASH_K);
    }
    ((h >> 32) ^ h) as u32 >> M_SHIFT
}

fn hash_repr(r: Repr<'_>) -> u32 {
    crate::repr_map!(r, s => hash_of(s))
}

thread_local! {
    static WIDE_SINGLES: std::cell::RefCell<Vec<Option<JsStr>>> = std::cell::RefCell::new((0..256).map(|_| None).collect());
    static SINGLES: Vec<JsStr> = (0..256u16).map(|u| JsStr::fresh_single(u).perm()).collect();
    static EMPTY: JsStr = JsStr::fresh(0, 0, false).0.perm();
}

struct Atoms {
    slots: std::mem::ManuallyDrop<Vec<usize>>,
    used: usize,
}

const TOMB: usize = 1;

thread_local! {
    static ATOMS: std::cell::UnsafeCell<Atoms> = const { std::cell::UnsafeCell::new(Atoms { slots: std::mem::ManuallyDrop::new(Vec::new()), used: 0 }) };
}

#[inline(always)]
unsafe fn handle_repr<'a>(h: &'a Handle) -> Repr<'a> {
    let d = h.data.get();
    let n = h.len as usize;
    if h.meta.get() & M_WIDE != 0 {
        Repr::W(std::slice::from_raw_parts(d as *const u16, n))
    } else {
        Repr::L(std::slice::from_raw_parts(d, n))
    }
}

impl Atoms {
    #[inline]
    unsafe fn handle<'a>(p: usize) -> &'a Handle {
        &*(p as *const Handle)
    }

    unsafe fn find(&self, units: Repr<'_>, hash: u32) -> Option<usize> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut i = hash as usize & mask;
        loop {
            let p = *self.slots.get_unchecked(i);
            if p == 0 {
                return None;
            }
            if p != TOMB {
                let h = Self::handle(p);
                if h.meta.get() >> M_SHIFT == hash && h.len as usize == units.len() && handle_repr(h).eq(units) {
                    return Some(p);
                }
            }
            i = (i + 1) & mask;
        }
    }

    unsafe fn grow(&mut self) {
        let live = self.slots.iter().filter(|p| **p > TOMB).count();
        let cap = ((live + 1) * 2).next_power_of_two().max(256);
        let old = std::mem::replace(&mut *self.slots, vec![0; cap]);
        self.used = 0;
        for p in old {
            if p > TOMB {
                self.put(p);
            }
        }
    }

    unsafe fn put(&mut self, p: usize) {
        let mask = self.slots.len() - 1;
        let mut i = (Self::handle(p).meta.get() >> M_SHIFT) as usize & mask;
        while *self.slots.get_unchecked(i) > TOMB {
            i = (i + 1) & mask;
        }
        if *self.slots.get_unchecked(i) == 0 {
            self.used += 1;
        }
        *self.slots.get_unchecked_mut(i) = p;
    }

    unsafe fn insert(&mut self, p: usize) {
        if (self.used + 1) * 4 >= self.slots.len() * 3 {
            self.grow();
        }
        self.put(p);
        if crate::gc::space::contains(p) && !(*crate::gc::handle::header(p)).has(crate::gc::handle::F_OLD) {
            YOUNG_ATOMS.with(|y| (*y.get()).push(p));
        }
    }

    unsafe fn remove(&mut self, p: usize) {
        if self.slots.is_empty() {
            return;
        }
        let mask = self.slots.len() - 1;
        let mut i = (Self::handle(p).meta.get() >> M_SHIFT) as usize & mask;
        loop {
            let q = *self.slots.get_unchecked(i);
            if q == 0 {
                return;
            }
            if q == p {
                *self.slots.get_unchecked_mut(i) = TOMB;
                return;
            }
            i = (i + 1) & mask;
        }
    }
}

thread_local! {
    static YOUNG_ATOMS: std::cell::UnsafeCell<std::mem::ManuallyDrop<Vec<usize>>> = const { std::cell::UnsafeCell::new(std::mem::ManuallyDrop::new(Vec::new())) };
}

#[inline]
fn new_handle(len: usize, meta: u32, data: *const u8, owner: usize, inline: usize) -> NonNull<Handle> {
    let size = BASE + inline;
    unsafe {
        let p = if crate::gc::on_engine() {
            crate::objref::alloc_cell(crate::gc::handle::K_STR, size + crate::gc::handle::HEADER) as *mut Handle
        } else {
            let layout = Layout::from_size_align(size, 16).expect("string handle");
            let p = alloc(layout) as *mut Handle;
            if p.is_null() {
                handle_alloc_error(layout);
            }
            p
        };
        std::ptr::write(p, Handle { len: len as u32, meta: Cell::new(meta), data: Cell::new(data), owner: Cell::new(owner), inline: [] });
        if meta & (M_ROPE | M_INLINE) == 0 && crate::gc::on_engine() && !crate::gc::mm::in_heap(owner) {
            crate::gc::mm::own(p as usize);
        }
        NonNull::new_unchecked((p as u64 | (T_STR << TAG_SHIFT)) as *mut Handle)
    }
}

#[inline(always)]
fn cell_of(p: usize) -> u64 {
    p as u64 | (T_STR << TAG_SHIFT)
}

pub(crate) unsafe fn trace_cell(p: usize, t: &mut dyn crate::gc::trace::Tracer) {
    let h = &*(p as *const Handle);
    let m = h.meta.get();
    if m & M_ROPE != 0 {
        crate::gc::trace::trace_word(t, cell_of(h.data.get() as usize));
        crate::gc::trace::trace_word(t, cell_of(h.owner.get()));
    } else if m & M_INLINE == 0 && crate::gc::mm::in_heap(h.owner.get()) {
        t.leaf(h.owner.get());
    }
}

pub(crate) unsafe fn cell_owns(p: usize) -> bool {
    let h = &*(p as *const Handle);
    h.meta.get() & (M_ROPE | M_INLINE) == 0 && !crate::gc::mm::in_heap(h.owner.get())
}

pub(crate) unsafe fn release_cell(p: usize) {
    let h = &*(p as *const Handle);
    if h.meta.get() & (M_ROPE | M_INLINE) == 0 {
        release_buf(h.owner.get() as *const Header);
    }
}

pub(crate) unsafe fn purge_atoms(minor: bool) {
    let _ = ATOMS.try_with(|a| {
        let a = &mut *a.get();
        let young = YOUNG_ATOMS.with(|y| std::mem::take(&mut **y.get()));
        if minor {
            for p in young {
                if !crate::gc::space::is_cell_start(p) {
                    a.remove(p);
                }
            }
            return;
        }
        for i in 0..a.slots.len() {
            let p = a.slots[i];
            if p > TOMB && crate::gc::space::contains(p) && !crate::gc::space::is_cell_start(p) {
                a.slots[i] = TOMB;
            }
        }
    });
}

pub(crate) fn trace_caches(t: &mut dyn crate::gc::trace::Tracer) {
    use crate::gc::trace::Trace;
    let _ = WIDE_SINGLES.try_with(|w| {
        if let Ok(w) = w.try_borrow() {
            w.trace(t);
        }
    });
    let _ = LITERALS.try_with(|c| {
        if let Ok(c) = c.try_borrow() {
            for e in c.iter().flatten() {
                e.val.trace(t);
            }
        }
    });
}

fn buf_layout(bytes: usize) -> Layout {
    Layout::from_size_align(HEADER + bytes, std::mem::align_of::<Header>()).expect("string too large")
}

fn alloc_buf(bytes: usize) -> NonNull<Header> {
    assert!(bytes <= u32::MAX as usize, "string too large");
    let layout = buf_layout(bytes);
    unsafe {
        let p = if crate::gc::on_engine() { crate::gc::mm::alloc_buf(HEADER + bytes) as *mut Header } else { alloc(layout) as *mut Header };
        let Some(nn) = NonNull::new(p) else { handle_alloc_error(layout) };
        std::ptr::write(p, Header { shares: Cell::new(1), used: Cell::new(0), cap: bytes as u32 });
        nn
    }
}

#[inline(always)]
fn buf_data(b: *const Header) -> *mut u8 {
    unsafe { (b as *mut u8).add(HEADER) }
}

fn release_buf(b: *const Header) {
    if crate::gc::mm::in_heap(b as usize) {
        return;
    }
    unsafe {
        let h = &*b;
        let n = h.shares.get() - 1;
        if n == 0 {
            dealloc(b as *mut u8, buf_layout(h.cap as usize));
        } else {
            h.shares.set(n);
        }
    }
}

unsafe fn write_repr(dst: *mut u8, wide: bool, r: Repr<'_>) {
    match (wide, r) {
        (false, Repr::L(s)) => std::ptr::copy_nonoverlapping(s.as_ptr(), dst, s.len()),
        (true, Repr::W(s)) => std::ptr::copy_nonoverlapping(s.as_ptr(), dst as *mut u16, s.len()),
        (true, Repr::L(s)) => {
            let d = dst as *mut u16;
            for (i, &b) in s.iter().enumerate() {
                *d.add(i) = b as u16;
            }
        }
        (false, Repr::W(s)) => {
            for (i, &u) in s.iter().enumerate() {
                *dst.add(i) = u as u8;
            }
        }
    }
}

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct JsStr {
    ptr: NonNull<Handle>,
}

impl JsStr {
    #[inline(always)]
    fn h(&self) -> &Handle {
        unsafe { &*((self.ptr.as_ptr() as u64 & PTR_MASK) as *const Handle) }
    }

    #[inline(always)]
    pub fn word(&self) -> u64 {
        self.ptr.as_ptr() as u64
    }

    #[inline(always)]
    fn n(&self) -> u32 {
        self.h().len
    }

    #[inline(always)]
    pub fn is_wide(&self) -> bool {
        self.h().meta.get() & M_WIDE != 0
    }

    fn fresh(len: usize, cap: usize, wide: bool) -> (JsStr, *mut u8) {
        let w = wide as usize;
        let meta = if wide { M_WIDE } else { 0 };
        if cap << w <= INLINE {
            let ptr = new_handle(len, meta | M_INLINE, std::ptr::null(), 0, ((cap << w) + 7) & !7);
            let hp = (ptr.as_ptr() as u64 & PTR_MASK) as *mut Handle;
            unsafe {
                let d = std::ptr::addr_of_mut!((*hp).inline) as *mut u8;
                (*hp).data.set(d);
                return (JsStr { ptr }, d);
            }
        }
        let buf = alloc_buf(cap << w);
        let d = buf_data(buf.as_ptr());
        unsafe { buf.as_ref().used.set((len << w) as u32) };
        let s = JsStr { ptr: new_handle(len, meta, d, buf.as_ptr() as usize, 0) };
        (s, d)
    }

    fn fresh_single(u: u16) -> JsStr {
        let wide = !NARROW || u >= 256;
        let (s, d) = Self::fresh(1, 1, wide);
        unsafe { write_repr(d, wide, Repr::W(&[u])) };
        s
    }

    pub fn from_repr(r: Repr<'_>) -> JsStr {
        let n = r.len();
        if n == 0 {
            return Self::empty();
        }
        if n == 1 {
            return Self::single(r.at(0));
        }
        let wide = match r {
            Repr::L(_) => !NARROW,
            Repr::W(u) => !NARROW || !narrow_ok(u),
        };
        let (s, d) = Self::fresh(n, n, wide);
        unsafe { write_repr(d, wide, r) };
        s
    }

    pub fn new(units: Vec<u16>) -> Self {
        Self::from_repr(Repr::W(&units))
    }

    pub fn from_slice(units: &[u16]) -> Self {
        Self::from_repr(Repr::W(units))
    }

    pub fn from_latin1(bytes: &[u8]) -> Self {
        Self::from_repr(Repr::L(bytes))
    }

    pub fn build(len: usize, fill: impl FnOnce(&mut [u16])) -> Self {
        let mut v = vec![0u16; len];
        fill(&mut v);
        Self::from_slice(&v)
    }

    pub fn single(unit: u16) -> Self {
        if unit < 256 {
            SINGLES.with(|t| t[unit as usize].clone())
        } else {
            WIDE_SINGLES.with(|t| {
                let mut t = t.borrow_mut();
                let slot = &mut t[unit as usize & 255];
                match slot {
                    Some(s) if s.at(0) == unit => s.clone(),
                    _ => {
                        let s = Self::fresh_single(unit);
                        *slot = Some(s.clone());
                        s
                    }
                }
            })
        }
    }

    pub fn empty() -> Self {
        EMPTY.with(|e| e.clone())
    }

    #[inline]
    pub fn repr(&self) -> Repr<'_> {
        let h = self.h();
        if h.meta.get() & M_ROPE != 0 {
            self.flatten();
        }
        unsafe { handle_repr(h) }
    }

    #[inline(always)]
    pub fn is_rope(&self) -> bool {
        self.h().meta.get() & M_ROPE != 0
    }

    fn rope(&self, other: &JsStr, wide: bool, total: usize) -> JsStr {
        let meta = M_ROPE | if wide { M_WIDE } else { 0 };
        JsStr { ptr: new_handle(total, meta, self.addr() as *const u8, other.addr(), 0) }
    }

    #[cold]
    #[inline(never)]
    fn flatten(&self) {
        let h = self.h();
        let wide = h.meta.get() & M_WIDE != 0;
        let w = wide as usize;
        let n = h.len as usize;
        let (l, r) = (h.data.get() as usize, h.owner.get());
        let ll = unsafe { (*(l as *const Handle)).len as usize };
        let cap = if n >= GROW_MIN && (n - ll) * 8 <= ll { n + n / 2 } else { n };
        let buf = alloc_buf(cap << w);
        let d = buf_data(buf.as_ptr());
        unsafe {
            buf.as_ref().used.set((n << w) as u32);
            let mut work: Vec<(usize, usize)> = vec![(l, 0), (r, ll)];
            while let Some((p, off)) = work.pop() {
                let c = &*(p as *const Handle);
                if c.meta.get() & M_ROPE != 0 {
                    let cl = c.data.get() as usize;
                    let cll = (*(cl as *const Handle)).len as usize;
                    work.push((cl, off));
                    work.push((c.owner.get(), off + cll));
                } else {
                    write_repr(d.add(off << w), wide, handle_repr(c));
                }
            }
        }
        h.data.set(d);
        h.owner.set(buf.as_ptr() as usize);
        h.meta.set(h.meta.get() & !M_ROPE);
        let hp = h as *const Handle as usize;
        if crate::gc::space::contains(hp) {
            if crate::gc::mm::in_heap(buf.as_ptr() as usize) {
                crate::gc::collect::barrier(hp);
            } else {
                unsafe { crate::gc::mm::own(hp) };
            }
        }
    }

    pub fn units(&self) -> Cow<'_, [u16]> {
        match self.repr() {
            Repr::W(w) => Cow::Borrowed(w),
            Repr::L(l) => Cow::Owned(l.iter().map(|&b| b as u16).collect()),
        }
    }

    #[inline]
    pub fn at(&self, i: usize) -> u16 {
        self.repr().at(i)
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.n() as usize
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.n() == 0
    }

    pub fn concat_values(parts: &[crate::value::Value]) -> Option<JsStr> {
        thread_local! {
            static SCRATCH: std::cell::Cell<(Vec<u8>, Vec<usize>)> = const { std::cell::Cell::new((Vec::new(), Vec::new())) };
        }
        let (mut scratch, mut ends) = SCRATCH.with(|c| c.take());
        scratch.clear();
        ends.clear();
        let r = Self::concat_with(parts, &mut scratch, &mut ends);
        SCRATCH.with(|c| c.set((scratch, ends)));
        r
    }

    fn concat_with(parts: &[crate::value::Value], scratch: &mut Vec<u8>, ends: &mut Vec<usize>) -> Option<JsStr> {
        use crate::value::View;
        let mut total = 0usize;
        let mut wide = false;
        let mut only: Option<&JsStr> = None;
        let mut nonempty = 0usize;
        let mut biggest = 0usize;
        for p in parts {
            match p.view() {
                View::Str(s) => {
                    if !s.is_empty() {
                        total += s.len();
                        wide |= s.is_wide();
                        nonempty += 1;
                        only = Some(s);
                        biggest = biggest.max(s.len());
                    }
                }
                View::Num(n) => {
                    crate::convert::push_number(n, scratch);
                    ends.push(scratch.len());
                }
                View::Bool(b) => {
                    scratch.extend_from_slice(if *b { b"true" } else { b"false" });
                    ends.push(scratch.len());
                }
                View::Null => {
                    scratch.extend_from_slice(b"null");
                    ends.push(scratch.len());
                }
                View::Undefined => {
                    scratch.extend_from_slice(b"undefined");
                    ends.push(scratch.len());
                }
                _ => {}
            }
        }
        total += scratch.len();
        if total > 536870888 {
            return None;
        }
        if scratch.is_empty() {
            match (nonempty, only) {
                (0, _) | (_, None) => return Some(Self::empty()),
                (1, Some(s)) => return Some(s.clone()),
                _ => {}
            }
        }
        if total == 0 {
            return Some(Self::empty());
        }
        if total >= ROPE_MIN * 4 && biggest * 2 >= total {
            let mut acc = Self::empty();
            let mut sc = 0usize;
            let mut ends = ends.iter();
            for p in parts {
                let piece = match p.view() {
                    View::Str(x) => x.clone(),
                    View::Num(_) | View::Bool(_) | View::Null | View::Undefined => {
                        let start = sc;
                        sc = ends.next().copied().unwrap_or(start);
                        Self::from_latin1(&scratch[start..sc])
                    }
                    _ => continue,
                };
                acc = acc.concat(&piece);
            }
            return Some(acc);
        }
        let wide = wide || !NARROW;
        let w = wide as usize;
        let (s, d) = Self::fresh(total, total, wide);
        let mut off = 0usize;
        let mut sc = 0usize;
        let mut ends = ends.iter();
        for p in parts {
            let r = match p.view() {
                View::Str(x) => x.repr(),
                View::Num(_) | View::Bool(_) | View::Null | View::Undefined => {
                    let start = sc;
                    sc = ends.next().copied().unwrap_or(start);
                    Repr::L(&scratch[start..sc])
                }
                _ => continue,
            };
            unsafe { write_repr(d.add(off << w), wide, r) };
            off += r.len();
        }
        Some(s)
    }

    pub fn concat_number(&self, n: f64, number_first: bool) -> JsStr {
        crate::convert::with_number_ascii(n, |digits| {
            let total = self.len() + digits.len();
            if total >= ROPE_MIN || self.is_rope() {
                let ns = JsStr::from_latin1(digits);
                return if number_first { ns.concat(self) } else { self.concat(&ns) };
            }
            let wide = self.is_wide() || !NARROW;
            let w = wide as usize;
            let (s, d) = Self::fresh(total, total, wide);
            let (first, second) = if number_first { (Repr::L(digits), self.repr()) } else { (self.repr(), Repr::L(digits)) };
            unsafe {
                write_repr(d, wide, first);
                write_repr(d.add(first.len() << w), wide, second);
            }
            s
        })
    }

    pub fn concat(&self, other: &JsStr) -> JsStr {
        if other.n() == 0 {
            return self.clone();
        }
        if self.n() == 0 {
            return other.clone();
        }
        let wide = self.is_wide() || other.is_wide();
        let total = self.len() + other.len();
        let w = wide as usize;
        let sh = self.h();
        if self.is_wide() == wide && sh.meta.get() & (M_ROPE | M_INLINE) == 0 && (crate::gc::on_engine() || !crate::gc::mm::in_heap(sh.owner.get())) {
            let buf = sh.owner.get() as *const Header;
            unsafe {
                let b = &*buf;
                let off = sh.data.get() as usize - buf_data(buf) as usize;
                let used = b.used.get() as usize;
                if off + (self.len() << w) == used && off + (total << w) <= b.cap as usize {
                    write_repr(buf_data(buf).add(used), wide, other.repr());
                    b.used.set((off + (total << w)) as u32);
                    b.shares.set(b.shares.get() + 1);
                    let meta = if wide { M_WIDE } else { 0 };
                    return JsStr { ptr: new_handle(total, meta, sh.data.get(), buf as usize, 0) };
                }
            }
        }
        if total >= ROPE_MIN {
            return self.rope(other, wide, total);
        }
        let cap = if total >= GROW_MIN && other.len() * 8 <= self.len() { total + total / 2 } else { total };
        let (s, d) = Self::fresh(total, cap, wide);
        unsafe {
            write_repr(d, wide, self.repr());
            write_repr(d.add(self.len() << w), wide, other.repr());
        }
        s
    }

    pub fn slice(&self, start: usize, end: usize) -> JsStr {
        let n = end.saturating_sub(start);
        if n == self.len() && start == 0 {
            return self.clone();
        }
        let r = self.repr();
        let h = self.h();
        if n < VIEW_MIN || h.meta.get() & M_INLINE != 0 || (!crate::gc::on_engine() && crate::gc::mm::in_heap(h.owner.get())) {
            return Self::from_repr(r.sub(start, end));
        }
        let w = r.is_wide() as usize;
        let buf = h.owner.get() as *const Header;
        unsafe {
            let b = &*buf;
            if b.cap as usize >= RETAIN_BIG && (n << w) * 16 < b.cap as usize {
                return Self::from_repr(r.sub(start, end));
            }
            assert!(end <= self.len());
            b.shares.set(b.shares.get() + 1);
            let meta = h.meta.get() & M_WIDE;
            JsStr { ptr: new_handle(n, meta, h.data.get().add(start << w), buf as usize, 0) }
        }
    }

    pub fn to_rust(&self) -> String {
        self.repr().to_rust()
    }

    pub fn eq_str(&self, s: &str) -> bool {
        self.repr().eq_str(s)
    }

    pub fn array_index(&self) -> Option<u32> {
        let r = self.repr();
        if r.is_empty() || r.len() > 10 {
            return None;
        }
        if r.at(0) == b'0' as u16 {
            return if r.len() == 1 { Some(0) } else { None };
        }
        let mut n: u64 = 0;
        for u in r.iter() {
            if !(b'0' as u16..=b'9' as u16).contains(&u) {
                return None;
            }
            n = n * 10 + (u - b'0' as u16) as u64;
        }
        if n < u32::MAX as u64 {
            Some(n as u32)
        } else {
            None
        }
    }

    pub fn ident(&self) -> usize {
        self.ptr.as_ptr() as usize
    }

    pub fn ptr_eq(&self, other: &JsStr) -> bool {
        let (a, b) = (self.h(), other.h());
        std::ptr::eq(a, b) || ((a.meta.get() | b.meta.get()) & M_ROPE == 0 && a.data.get() == b.data.get() && a.len == b.len && a.meta.get() & M_WIDE == b.meta.get() & M_WIDE)
    }

    #[inline(always)]
    pub fn data_addr(&self) -> usize {
        self.repr();
        self.h().data.get() as usize
    }

    #[inline(always)]
    fn addr(&self) -> usize {
        (self.ptr.as_ptr() as u64 & PTR_MASK) as usize
    }

    pub fn probe_layout() -> [u32; 5] {
        [std::mem::offset_of!(Handle, len) as u32, std::mem::offset_of!(Handle, meta) as u32, M_ATOM, M_HASHED, M_SHIFT]
    }

    #[inline]
    pub fn hash32(&self) -> u32 {
        let m = self.h().meta.get();
        if m & M_HASHED != 0 {
            return m >> M_SHIFT;
        }
        self.hash_slow()
    }

    #[cold]
    fn hash_slow(&self) -> u32 {
        let h = hash_repr(self.repr());
        let m = self.h().meta.get();
        self.h().meta.set(m | M_HASHED | (h << M_SHIFT));
        h
    }

    #[inline(always)]
    pub fn is_atom(&self) -> bool {
        self.h().meta.get() & M_ATOM != 0
    }

    #[inline(always)]
    pub fn same(&self, other: &JsStr) -> bool {
        self.ptr == other.ptr
    }

    unsafe fn from_atom(p: usize) -> JsStr {
        JsStr { ptr: NonNull::new_unchecked(cell_of(p) as *mut Handle) }
    }

    #[inline]
    pub fn perm(self) -> JsStr {
        crate::gc::root::perm(self.word());
        self
    }

    pub fn atomize(self) -> JsStr {
        if self.is_atom() || self.array_index().is_some() {
            return self;
        }
        let hash = self.hash32();
        ATOMS.with(|a| unsafe {
            let a = &mut *a.get();
            if let Some(p) = a.find(self.repr(), hash) {
                return Self::from_atom(p);
            }
            let m = self.h().meta.get();
            self.h().meta.set(m | M_ATOM);
            a.insert(self.addr());
            self
        })
    }

    pub fn intern(units: &[u16]) -> JsStr {
        Self::intern_repr(Repr::W(units))
    }

    pub fn intern_repr(r: Repr<'_>) -> JsStr {
        let hash = hash_repr(r);
        ATOMS.with(|a| unsafe {
            let a = &mut *a.get();
            if let Some(p) = a.find(r, hash) {
                return Self::from_atom(p);
            }
            let s = Self::from_repr(r);
            if s.is_atom() || s.array_index().is_some() {
                return s;
            }
            let m = s.h().meta.get();
            s.h().meta.set((m & (M_SHIFT_MASK)) | M_ATOM | M_HASHED | (hash << M_SHIFT));
            a.insert(s.addr());
            s
        })
    }
}

const M_SHIFT_MASK: u32 = (1 << M_SHIFT) - 1;

pub fn measure_header() -> Option<[u32; 8]> {
    let s = JsStr::from_latin1(b"layout-probe-key").atomize();
    let p = s.addr();
    let h = s.hash32();
    let (len, meta, data) = unsafe {
        (
            *((p + LEN_OFF as usize) as *const u32),
            *((p + META_OFF as usize) as *const u32),
            *((p + DATA_OFF as usize) as *const usize),
        )
    };
    if len != 16 || meta & M_ATOM == 0 || meta & M_HASHED == 0 || meta & (M_WIDE | M_ROPE) != 0 || meta >> M_SHIFT != h || data != s.h().data.get() as usize {
        return None;
    }
    Some([LEN_OFF as u32, META_OFF as u32, DATA_OFF as u32, M_ATOM, M_HASHED, M_WIDE, M_ROPE, M_SHIFT])
}

struct Interned {
    key: Box<str>,
    val: JsStr,
}

thread_local! {
    static LITERALS: std::cell::RefCell<Vec<Option<Interned>>> = std::cell::RefCell::new((0..256).map(|_| None).collect());
}

fn from_rust(s: &str) -> JsStr {
    if s.is_ascii() {
        JsStr::from_latin1(s.as_bytes())
    } else {
        JsStr::new(s.encode_utf16().collect::<Vec<u16>>())
    }
}

impl From<&str> for JsStr {
    fn from(s: &str) -> Self {
        if s.len() > 24 || s.is_empty() {
            return from_rust(s);
        }
        let slot = ((s.as_ptr() as usize >> 3) ^ s.len().wrapping_mul(31)) & 255;
        LITERALS.with(|c| {
            let mut c = c.borrow_mut();
            if let Some(e) = &c[slot] {
                if &*e.key == s {
                    return e.val.clone();
                }
            }
            let v = from_rust(s);
            c[slot] = Some(Interned { key: s.into(), val: v.clone() });
            v
        })
    }
}

impl From<String> for JsStr {
    fn from(s: String) -> Self {
        Self::from(s.as_str())
    }
}

impl PartialEq for JsStr {
    fn eq(&self, other: &Self) -> bool {
        if self.ptr == other.ptr {
            return true;
        }
        let (a, b) = (self.h(), other.h());
        if a.len != b.len {
            return false;
        }
        let (ma, mb) = (a.meta.get(), b.meta.get());
        if ma & mb & M_ATOM != 0 {
            return false;
        }
        if ma & mb & M_HASHED != 0 && (ma ^ mb) >> M_SHIFT != 0 {
            return false;
        }
        self.repr().eq(other.repr())
    }
}

impl Eq for JsStr {}

impl Hash for JsStr {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u32(self.hash32());
    }
}

impl PartialOrd for JsStr {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for JsStr {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.ptr == other.ptr {
            return Ordering::Equal;
        }
        self.repr().cmp(other.repr())
    }
}

impl fmt::Display for JsStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rust())
    }
}

impl fmt::Debug for JsStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.to_rust())
    }
}

pub fn single_table() -> *const crate::value::Value {
    thread_local! {
        static TABLE: &'static [crate::value::Value] =
            Box::leak((0..256u16).map(|u| crate::value::Value::Str(JsStr::single(u))).collect::<Vec<_>>().into_boxed_slice());
    }
    TABLE.with(|t| t.as_ptr())
}
