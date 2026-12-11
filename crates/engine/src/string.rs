use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

use std::alloc::{alloc, dealloc, handle_alloc_error, Layout};
use std::cell::Cell;
use std::ptr::NonNull;

#[repr(C)]
struct Header {
    rc: Cell<usize>,
    used: Cell<u32>,
    cap: u32,
}

const HEADER: usize = std::mem::size_of::<Header>();
const GROW_MIN: usize = 32;

thread_local! {
    static SINGLES: Vec<JsStr> = (0..256u16).map(|u| JsStr::from_slice(&[u])).collect();
}

#[repr(C)]
struct Handle {
    rc: Cell<usize>,
    len: u32,
    meta: Cell<u32>,
    buf: NonNull<Header>,
}

const M_ATOM: u32 = 1;
const M_HASHED: u32 = 2;
const M_SHIFT: u32 = 2;

#[inline]
fn hash_units(units: &[u16]) -> u32 {
    let mut h: u64 = units.len() as u64;
    let mut chunks = units.chunks_exact(4);
    for c in &mut chunks {
        let w = c[0] as u64 | (c[1] as u64) << 16 | (c[2] as u64) << 32 | (c[3] as u64) << 48;
        h = (h.rotate_left(5) ^ w).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    for &u in chunks.remainder() {
        h = (h.rotate_left(5) ^ u as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    ((h >> 32) ^ h) as u32 >> M_SHIFT
}

struct Atoms {
    slots: std::mem::ManuallyDrop<Vec<usize>>,
    used: usize,
}

const TOMB: usize = 1;

thread_local! {
    static ATOMS: std::cell::UnsafeCell<Atoms> = const { std::cell::UnsafeCell::new(Atoms { slots: std::mem::ManuallyDrop::new(Vec::new()), used: 0 }) };
}

impl Atoms {
    #[inline]
    unsafe fn handle<'a>(p: usize) -> &'a Handle {
        &*(p as *const Handle)
    }

    unsafe fn find(&self, units: &[u16], hash: u32) -> Option<usize> {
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
                if h.meta.get() >> M_SHIFT == hash && h.len as usize == units.len() {
                    let data = std::slice::from_raw_parts((h.buf.as_ptr() as *const u8).add(HEADER) as *const u16, h.len as usize);
                    if data == units {
                        return Some(p);
                    }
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

use crate::value::{PTR_MASK, T_STR, TAG_SHIFT};

thread_local! {
    static FREE: Cell<*mut Handle> = const { Cell::new(std::ptr::null_mut()) };
}

fn new_handle(len: u32, buf: NonNull<Header>) -> NonNull<Handle> {
    let p = new_handle_raw(len, buf);
    unsafe { NonNull::new_unchecked((p.as_ptr() as u64 | (T_STR << TAG_SHIFT)) as *mut Handle) }
}

fn new_handle_raw(len: u32, buf: NonNull<Header>) -> NonNull<Handle> {
    let h = Handle { rc: Cell::new(1), len, meta: Cell::new(0), buf };
    let head = FREE.with(|f| f.get());
    unsafe {
        if head.is_null() {
            NonNull::new_unchecked(Box::into_raw(Box::new(h)))
        } else {
            FREE.with(|f| f.set(*(head as *mut *mut Handle)));
            std::ptr::write(head, h);
            NonNull::new_unchecked(head)
        }
    }
}

fn free_handle(h: NonNull<Handle>) {
    let p = h.as_ptr();
    FREE.with(|f| unsafe {
        *(p as *mut *mut Handle) = f.get();
        f.set(p);
    });
}

fn release_buf(b: NonNull<Header>) {
    unsafe {
        let h = b.as_ref();
        let n = h.rc.get() - 1;
        if n == 0 {
            dealloc(b.as_ptr() as *mut u8, layout_for(h.cap as usize));
        } else {
            h.rc.set(n);
        }
    }
}

#[repr(transparent)]
pub struct JsStr {
    ptr: NonNull<Handle>,
}

fn layout_for(cap: usize) -> Layout {
    Layout::from_size_align(HEADER + cap * 2, std::mem::align_of::<Header>()).expect("string too large")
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
    fn raw(&self) -> NonNull<Header> {
        self.h().buf
    }

    #[inline(always)]
    fn hdr(&self) -> &Header {
        unsafe { &*self.raw().as_ptr() }
    }

    #[inline(always)]
    fn n(&self) -> u32 {
        self.h().len
    }

    fn from_buf(buf: NonNull<Header>, len: u32) -> JsStr {
        JsStr { ptr: new_handle(len, buf) }
    }

    fn alloc(cap: usize) -> NonNull<Header> {
        assert!(cap <= u32::MAX as usize, "string too large");
        let layout = layout_for(cap);
        unsafe {
            let p = alloc(layout) as *mut Header;
            let Some(nn) = NonNull::new(p) else { handle_alloc_error(layout) };
            std::ptr::write(p, Header { rc: Cell::new(1), used: Cell::new(0), cap: cap as u32 });
            nn
        }
    }

    fn data(&self) -> *mut u16 {
        unsafe { (self.raw().as_ptr() as *mut u8).add(HEADER) as *mut u16 }
    }

    fn with_capacity(parts: &[&[u16]], cap: usize) -> JsStr {
        let ptr = Self::alloc(cap);
        let mut n = 0usize;
        unsafe {
            let d = (ptr.as_ptr() as *mut u8).add(HEADER) as *mut u16;
            for p in parts {
                std::ptr::copy_nonoverlapping(p.as_ptr(), d.add(n), p.len());
                n += p.len();
            }
            ptr.as_ref().used.set(n as u32);
        }
        Self::from_buf(ptr, n as u32)
    }

    pub fn new(units: Vec<u16>) -> Self {
        Self::with_capacity(&[&units], units.len())
    }

    pub fn from_slice(units: &[u16]) -> Self {
        Self::with_capacity(&[units], units.len())
    }

    pub fn build(len: usize, fill: impl FnOnce(&mut [u16])) -> Self {
        let ptr = Self::alloc(len);
        unsafe {
            let d = (ptr.as_ptr() as *mut u8).add(HEADER) as *mut u16;
            fill(std::slice::from_raw_parts_mut(d, len));
            ptr.as_ref().used.set(len as u32);
        }
        Self::from_buf(ptr, len as u32)
    }

    pub fn from_latin1(bytes: &[u8]) -> Self {
        match bytes.len() {
            0 => Self::empty(),
            1 => Self::single(bytes[0] as u16),
            n => Self::build(n, |d| {
                for (o, &b) in d.iter_mut().zip(bytes) {
                    *o = b as u16;
                }
            }),
        }
    }

    pub fn single(unit: u16) -> Self {
        if unit < 256 {
            SINGLES.with(|t| t[unit as usize].clone())
        } else {
            Self::from_slice(&[unit])
        }
    }

    pub fn empty() -> Self {
        Self::with_capacity(&[], 0)
    }

    pub fn units(&self) -> &[u16] {
        unsafe { std::slice::from_raw_parts(self.data(), self.n() as usize) }
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.n() as usize
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.n() == 0
    }

    pub fn concat(&self, other: &JsStr) -> JsStr {
        if other.n() == 0 {
            return self.clone();
        }
        if self.n() == 0 {
            return other.clone();
        }
        let total = self.len() + other.len();
        unsafe {
            let h = self.hdr();
            if h.used.get() == self.n() && total <= h.cap as usize {
                std::ptr::copy_nonoverlapping(other.data(), self.data().add(self.len()), other.len());
                h.used.set(total as u32);
                h.rc.set(h.rc.get() + 1);
                return Self::from_buf(self.raw(), total as u32);
            }
        }
        let cap = if total >= GROW_MIN && other.len() * 8 <= self.len() { total + total / 2 } else { total };
        Self::with_capacity(&[self.units(), other.units()], cap)
    }

    pub fn slice(&self, start: usize, end: usize) -> JsStr {
        if end == start + 1 {
            return Self::single(self.units()[start]);
        }
        Self::from_slice(&self.units()[start..end])
    }

    pub fn to_rust(&self) -> String {
        String::from_utf16_lossy(self.units())
    }

    pub fn array_index(&self) -> Option<u32> {
        let units = self.units();
        if units.is_empty() || units.len() > 10 {
            return None;
        }
        if units[0] == b'0' as u16 {
            return if units.len() == 1 { Some(0) } else { None };
        }
        let mut n: u64 = 0;
        for &u in units.iter() {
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
        self.raw() == other.raw() && self.n() == other.n()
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
        let h = hash_units(self.units());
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

    pub fn atomize(self) -> JsStr {
        if self.is_atom() {
            return self;
        }
        let hash = self.hash32();
        ATOMS.with(|a| unsafe {
            let a = &mut *a.get();
            if let Some(p) = a.find(self.units(), hash) {
                let h = Atoms::handle(p);
                h.rc.set(h.rc.get() + 1);
                return JsStr { ptr: NonNull::new_unchecked((p as u64 | (T_STR << TAG_SHIFT)) as *mut Handle) };
            }
            let m = self.h().meta.get();
            self.h().meta.set(m | M_ATOM);
            a.insert(self.addr());
            self
        })
    }

    pub fn intern(units: &[u16]) -> JsStr {
        let hash = hash_units(units);
        ATOMS.with(|a| unsafe {
            let a = &mut *a.get();
            if let Some(p) = a.find(units, hash) {
                let h = Atoms::handle(p);
                h.rc.set(h.rc.get() + 1);
                return JsStr { ptr: NonNull::new_unchecked((p as u64 | (T_STR << TAG_SHIFT)) as *mut Handle) };
            }
            let s = if units.len() == 1 && units[0] < 256 { Self::single(units[0]) } else { Self::from_slice(units) };
            if s.is_atom() {
                return s;
            }
            s.h().meta.set(M_ATOM | M_HASHED | (hash << M_SHIFT));
            a.insert(s.addr());
            s
        })
    }
}

struct Interned {
    key: Box<str>,
    val: JsStr,
}

thread_local! {
    static LITERALS: std::cell::RefCell<Vec<Option<Interned>>> = std::cell::RefCell::new((0..256).map(|_| None).collect());
}

impl From<&str> for JsStr {
    fn from(s: &str) -> Self {
        if s.len() > 24 || s.is_empty() {
            return Self::new(s.encode_utf16().collect::<Vec<u16>>());
        }
        let slot = ((s.as_ptr() as usize >> 3) ^ s.len().wrapping_mul(31)) & 255;
        LITERALS.with(|c| {
            let mut c = c.borrow_mut();
            if let Some(e) = &c[slot] {
                if &*e.key == s {
                    return e.val.clone();
                }
            }
            let v = Self::new(s.encode_utf16().collect::<Vec<u16>>());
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
        self.ptr_eq(other) || self.units() == other.units()
    }
}

impl Eq for JsStr {}

impl Hash for JsStr {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.units().hash(state);
    }
}

impl PartialOrd for JsStr {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for JsStr {
    fn cmp(&self, other: &Self) -> Ordering {
        self.units().cmp(other.units())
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

impl Clone for JsStr {
    #[inline(always)]
    fn clone(&self) -> Self {
        let h = self.h();
        h.rc.set(h.rc.get() + 1);
        JsStr { ptr: self.ptr }
    }
}

impl Drop for JsStr {
    #[inline]
    fn drop(&mut self) {
        let h = self.h();
        let n = h.rc.get() - 1;
        if n == 0 {
            let buf = h.buf;
            if h.meta.get() & M_ATOM != 0 {
                let p = self.addr();
                ATOMS.with(|a| unsafe { (*a.get()).remove(p) });
            }
            free_handle(unsafe { NonNull::new_unchecked((self.ptr.as_ptr() as u64 & PTR_MASK) as *mut Handle) });
            release_buf(buf);
        } else {
            h.rc.set(n);
        }
    }
}

pub fn single_table() -> *const crate::value::Value {
    thread_local! {
        static TABLE: &'static [crate::value::Value] =
            Box::leak((0..256u16).map(|u| crate::value::Value::Str(JsStr::single(u))).collect::<Vec<_>>().into_boxed_slice());
    }
    TABLE.with(|t| t.as_ptr())
}
