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

#[repr(C, packed(4))]
pub struct JsStr {
    len: u32,
    ptr: NonNull<Header>,
}

fn layout_for(cap: usize) -> Layout {
    Layout::from_size_align(HEADER + cap * 2, std::mem::align_of::<Header>()).expect("string too large")
}

impl JsStr {
    fn raw(&self) -> NonNull<Header> {
        self.ptr
    }

    fn hdr(&self) -> &Header {
        unsafe { &*self.raw().as_ptr() }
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
        JsStr { ptr, len: n as u32 }
    }

    pub fn new(units: Vec<u16>) -> Self {
        Self::with_capacity(&[&units], units.len())
    }

    pub fn from_slice(units: &[u16]) -> Self {
        Self::with_capacity(&[units], units.len())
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
        unsafe { std::slice::from_raw_parts(self.data(), self.len as usize) }
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn concat(&self, other: &JsStr) -> JsStr {
        if other.len == 0 {
            return self.clone();
        }
        if self.len == 0 {
            return other.clone();
        }
        let total = self.len() + other.len();
        unsafe {
            let h = self.hdr();
            if h.used.get() == self.len && total <= h.cap as usize {
                std::ptr::copy_nonoverlapping(other.data(), self.data().add(self.len()), other.len());
                h.used.set(total as u32);
                h.rc.set(h.rc.get() + 1);
                return JsStr { ptr: self.ptr, len: total as u32 };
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

    pub fn ptr_eq(&self, other: &JsStr) -> bool {
        self.raw() == other.raw() && self.len == other.len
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
    fn clone(&self) -> Self {
        let h = self.hdr();
        h.rc.set(h.rc.get() + 1);
        JsStr { ptr: self.ptr, len: self.len }
    }
}

impl Drop for JsStr {
    fn drop(&mut self) {
        unsafe {
            let h = self.hdr();
            let n = h.rc.get() - 1;
            if n == 0 {
                let cap = h.cap as usize;
                dealloc(self.raw().as_ptr() as *mut u8, layout_for(cap));
            } else {
                h.rc.set(n);
            }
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
