use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

#[derive(Clone)]
pub struct JsStr(Rc<[u16]>);

impl JsStr {
    pub fn new(units: Vec<u16>) -> Self {
        Self(units.into())
    }

    pub fn empty() -> Self {
        Self(Rc::from(Vec::new()))
    }

    pub fn units(&self) -> &[u16] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn concat(&self, other: &JsStr) -> JsStr {
        let mut units = Vec::with_capacity(self.len() + other.len());
        units.extend_from_slice(&self.0);
        units.extend_from_slice(&other.0);
        JsStr::new(units)
    }

    pub fn slice(&self, start: usize, end: usize) -> JsStr {
        JsStr::new(self.0[start..end].to_vec())
    }

    pub fn to_rust(&self) -> String {
        String::from_utf16_lossy(&self.0)
    }

    pub fn array_index(&self) -> Option<u32> {
        let units = &self.0;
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
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl From<&str> for JsStr {
    fn from(s: &str) -> Self {
        Self::new(s.encode_utf16().collect())
    }
}

impl From<String> for JsStr {
    fn from(s: String) -> Self {
        Self::from(s.as_str())
    }
}

impl PartialEq for JsStr {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || self.0 == other.0
    }
}

impl Eq for JsStr {}

impl Hash for JsStr {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl PartialOrd for JsStr {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for JsStr {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.cmp(&other.0)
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
