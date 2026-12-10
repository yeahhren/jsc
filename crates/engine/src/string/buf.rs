use super::{JsStr, Repr, NARROW};

pub enum StrBuf {
    L(Vec<u8>),
    W(Vec<u16>),
}

impl Default for StrBuf {
    fn default() -> Self {
        Self::new()
    }
}

impl StrBuf {
    pub fn new() -> Self {
        Self::with_capacity(0)
    }

    pub fn with_capacity(n: usize) -> Self {
        if NARROW {
            StrBuf::L(Vec::with_capacity(n))
        } else {
            StrBuf::W(Vec::with_capacity(n))
        }
    }

    pub fn len(&self) -> usize {
        match self {
            StrBuf::L(v) => v.len(),
            StrBuf::W(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[cold]
    fn widen(&mut self, extra: usize) -> &mut Vec<u16> {
        if let StrBuf::L(v) = self {
            let mut w = Vec::with_capacity(v.len() + extra.max(v.len() / 2));
            w.extend(v.iter().map(|&b| b as u16));
            *self = StrBuf::W(w);
        }
        match self {
            StrBuf::W(w) => w,
            StrBuf::L(_) => unreachable!(),
        }
    }

    #[inline]
    pub fn push(&mut self, u: u16) {
        match self {
            StrBuf::L(v) if u < 256 => v.push(u as u8),
            StrBuf::W(v) => v.push(u),
            StrBuf::L(_) => self.widen(1).push(u),
        }
    }

    pub fn push_repr(&mut self, r: Repr<'_>) {
        match (&mut *self, r) {
            (StrBuf::L(v), Repr::L(s)) => v.extend_from_slice(s),
            (StrBuf::W(v), Repr::W(s)) => v.extend_from_slice(s),
            (StrBuf::W(v), Repr::L(s)) => v.extend(s.iter().map(|&b| b as u16)),
            (StrBuf::L(_), Repr::W(s)) => self.push_units(s),
        }
    }

    pub fn push_str(&mut self, s: &JsStr) {
        self.push_repr(s.repr());
    }

    pub fn push_units(&mut self, u: &[u16]) {
        match self {
            StrBuf::W(v) => v.extend_from_slice(u),
            StrBuf::L(v) => {
                if super::repr::narrow_ok(u) {
                    v.extend(u.iter().map(|&x| x as u8));
                } else {
                    self.widen(u.len()).extend_from_slice(u);
                }
            }
        }
    }

    pub fn push_latin1(&mut self, b: &[u8]) {
        match self {
            StrBuf::L(v) => v.extend_from_slice(b),
            StrBuf::W(v) => v.extend(b.iter().map(|&x| x as u16)),
        }
    }

    pub fn push_rust(&mut self, s: &str) {
        if s.is_ascii() {
            self.push_latin1(s.as_bytes());
        } else {
            for u in s.encode_utf16() {
                self.push(u);
            }
        }
    }

    pub fn repr(&self) -> Repr<'_> {
        match self {
            StrBuf::L(v) => Repr::L(v),
            StrBuf::W(v) => Repr::W(v),
        }
    }

    pub fn truncate(&mut self, n: usize) {
        match self {
            StrBuf::L(v) => v.truncate(n),
            StrBuf::W(v) => v.truncate(n),
        }
    }

    pub fn finish(self) -> JsStr {
        match self {
            StrBuf::L(v) => JsStr::from_latin1(&v),
            StrBuf::W(v) => JsStr::from_slice(&v),
        }
    }
}
