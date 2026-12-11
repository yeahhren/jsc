use std::cmp::Ordering;

pub trait Unit: Copy + Eq + Ord + 'static {
    fn w(self) -> u16;
    fn repr_of(s: &[Self]) -> Repr<'_>;
}

impl Unit for u8 {
    #[inline(always)]
    fn w(self) -> u16 {
        self as u16
    }

    #[inline(always)]
    fn repr_of(s: &[u8]) -> Repr<'_> {
        Repr::L(s)
    }
}

impl Unit for u16 {
    #[inline(always)]
    fn w(self) -> u16 {
        self
    }

    #[inline(always)]
    fn repr_of(s: &[u16]) -> Repr<'_> {
        Repr::W(s)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Repr<'a> {
    L(&'a [u8]),
    W(&'a [u16]),
}

#[macro_export]
macro_rules! repr_map {
    ($r:expr, $s:ident => $e:expr) => {
        match $r {
            $crate::string::Repr::L($s) => $e,
            $crate::string::Repr::W($s) => $e,
        }
    };
}

pub enum ReprIter<'a> {
    L(std::slice::Iter<'a, u8>),
    W(std::slice::Iter<'a, u16>),
}

impl Iterator for ReprIter<'_> {
    type Item = u16;

    #[inline]
    fn next(&mut self) -> Option<u16> {
        match self {
            ReprIter::L(i) => i.next().map(|&b| b as u16),
            ReprIter::W(i) => i.next().copied(),
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            ReprIter::L(i) => i.size_hint(),
            ReprIter::W(i) => i.size_hint(),
        }
    }
}

impl DoubleEndedIterator for ReprIter<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<u16> {
        match self {
            ReprIter::L(i) => i.next_back().map(|&b| b as u16),
            ReprIter::W(i) => i.next_back().copied(),
        }
    }
}

impl ExactSizeIterator for ReprIter<'_> {}

pub fn narrow_ok(units: &[u16]) -> bool {
    units.iter().fold(0u16, |a, &u| a | (u & 0xFF00)) == 0
}

fn mixed_eq(a: &[u8], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| x as u16 == y)
}

fn mixed_cmp(a: &[u8], b: &[u16]) -> Ordering {
    for (&x, &y) in a.iter().zip(b) {
        match (x as u16).cmp(&y) {
            Ordering::Equal => {}
            o => return o,
        }
    }
    a.len().cmp(&b.len())
}

fn find_bytes(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.len() == 1 {
        return memchr::memchr(needle[0], &hay[from..]).map(|i| i + from);
    }
    memchr::memmem::find(&hay[from..], needle).map(|i| i + from)
}

impl<'a> Repr<'a> {
    #[inline(always)]
    pub fn len(&self) -> usize {
        match self {
            Repr::L(s) => s.len(),
            Repr::W(s) => s.len(),
        }
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline(always)]
    pub fn at(&self, i: usize) -> u16 {
        match self {
            Repr::L(s) => s[i] as u16,
            Repr::W(s) => s[i],
        }
    }

    #[inline]
    pub fn get(&self, i: usize) -> Option<u16> {
        match self {
            Repr::L(s) => s.get(i).map(|&b| b as u16),
            Repr::W(s) => s.get(i).copied(),
        }
    }

    #[inline]
    pub fn sub(&self, a: usize, b: usize) -> Repr<'a> {
        match self {
            Repr::L(s) => Repr::L(&s[a..b]),
            Repr::W(s) => Repr::W(&s[a..b]),
        }
    }

    #[inline]
    pub fn iter(&self) -> ReprIter<'a> {
        match self {
            Repr::L(s) => ReprIter::L(s.iter()),
            Repr::W(s) => ReprIter::W(s.iter()),
        }
    }

    pub fn to_vec(&self) -> Vec<u16> {
        match self {
            Repr::L(s) => s.iter().map(|&b| b as u16).collect(),
            Repr::W(s) => s.to_vec(),
        }
    }

    pub fn extend_into(&self, out: &mut Vec<u16>) {
        match self {
            Repr::L(s) => out.extend(s.iter().map(|&b| b as u16)),
            Repr::W(s) => out.extend_from_slice(s),
        }
    }

    pub fn is_wide(&self) -> bool {
        matches!(self, Repr::W(_))
    }

    pub fn eq(&self, other: Repr<'_>) -> bool {
        match (*self, other) {
            (Repr::L(a), Repr::L(b)) => a == b,
            (Repr::W(a), Repr::W(b)) => a == b,
            (Repr::L(a), Repr::W(b)) | (Repr::W(b), Repr::L(a)) => mixed_eq(a, b),
        }
    }

    pub fn eq_units(&self, other: &[u16]) -> bool {
        self.eq(Repr::W(other))
    }

    pub fn eq_str(&self, other: &str) -> bool {
        match self {
            Repr::L(a) if other.is_ascii() => *a == other.as_bytes(),
            _ => self.len() <= other.len() * 2 && self.iter().eq(other.encode_utf16()),
        }
    }

    pub fn cmp(&self, other: Repr<'_>) -> Ordering {
        match (*self, other) {
            (Repr::L(a), Repr::L(b)) => a.cmp(b),
            (Repr::W(a), Repr::W(b)) => a.cmp(b),
            (Repr::L(a), Repr::W(b)) => mixed_cmp(a, b),
            (Repr::W(a), Repr::L(b)) => mixed_cmp(b, a).reverse(),
        }
    }

    pub fn starts_with(&self, needle: Repr<'_>, at: usize) -> bool {
        at <= self.len() && needle.len() <= self.len() - at && self.sub(at, at + needle.len()).eq(needle)
    }

    pub fn position(&self, from: usize, f: impl Fn(u16) -> bool) -> Option<usize> {
        match self {
            Repr::L(s) => s[from..].iter().position(|&b| f(b as u16)).map(|i| i + from),
            Repr::W(s) => s[from..].iter().position(|&u| f(u)).map(|i| i + from),
        }
    }

    pub fn find(&self, needle: Repr<'_>, from: usize) -> Option<usize> {
        let (h, n) = (self.len(), needle.len());
        if n == 0 {
            return (from <= h).then_some(from);
        }
        if n > h || from > h - n {
            return None;
        }
        match (*self, needle) {
            (Repr::L(a), Repr::L(b)) => find_bytes(a, b, from),
            (Repr::W(a), Repr::W(b)) => crate::regexp::find_text(a, b, from),
            (Repr::L(a), Repr::W(b)) => {
                if !narrow_ok(b) {
                    return None;
                }
                let mut st = [0u8; 32];
                if n <= 32 {
                    for (d, &u) in st.iter_mut().zip(b) {
                        *d = u as u8;
                    }
                    return find_bytes(a, &st[..n], from);
                }
                let nb: Vec<u8> = b.iter().map(|&u| u as u8).collect();
                find_bytes(a, &nb, from)
            }
            (Repr::W(a), Repr::L(b)) => {
                let mut st = [0u16; 32];
                if n <= 32 {
                    for (d, &u) in st.iter_mut().zip(b) {
                        *d = u as u16;
                    }
                    return crate::regexp::find_text(a, &st[..n], from);
                }
                let nw: Vec<u16> = b.iter().map(|&u| u as u16).collect();
                crate::regexp::find_text(a, &nw, from)
            }
        }
    }

    pub fn rfind(&self, needle: Repr<'_>, from: usize) -> Option<usize> {
        let (h, n) = (self.len(), needle.len());
        if n > h {
            return None;
        }
        let start = from.min(h - n);
        match (*self, needle) {
            (Repr::L(a), Repr::L(b)) => {
                if n == 0 {
                    return Some(start);
                }
                if n == 1 {
                    return memchr::memrchr(b[0], &a[..start + 1]);
                }
                if start + n > 4096 {
                    return memchr::memmem::rfind(&a[..start + n], b);
                }
                let mut end = start + 1;
                while let Some(i) = memchr::memrchr(b[0], &a[..end]) {
                    if &a[i..i + n] == b {
                        return Some(i);
                    }
                    end = i;
                }
                None
            }
            _ => (0..=start).rev().find(|&i| self.sub(i, i + n).eq(needle)),
        }
    }

    pub fn to_rust(&self) -> String {
        match self {
            Repr::L(s) => s.iter().map(|&b| b as char).collect(),
            Repr::W(s) => String::from_utf16_lossy(s),
        }
    }
}
