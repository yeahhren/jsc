pub const MAX_CODE_POINT: u32 = 0x10FFFF;

#[derive(Clone, Default, Debug)]
pub struct CharSet {
    ranges: Vec<(u32, u32)>,
}

impl CharSet {
    pub fn new() -> CharSet {
        CharSet::default()
    }

    pub fn from_ranges(ranges: &[(u32, u32)]) -> CharSet {
        let mut s = CharSet { ranges: ranges.to_vec() };
        s.normalize();
        s
    }

    pub fn add(&mut self, lo: u32, hi: u32) {
        self.ranges.push((lo, hi));
        self.normalize();
    }

    pub fn add_set(&mut self, other: &CharSet) {
        self.ranges.extend_from_slice(&other.ranges);
        self.normalize();
    }

    fn normalize(&mut self) {
        self.ranges.sort_unstable();
        let mut merged: Vec<(u32, u32)> = Vec::with_capacity(self.ranges.len());
        for &(lo, hi) in &self.ranges {
            match merged.last_mut() {
                Some(last) if lo <= last.1.saturating_add(1) => last.1 = last.1.max(hi),
                _ => merged.push((lo, hi)),
            }
        }
        self.ranges = merged;
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub fn negate(&self) -> CharSet {
        let mut out = Vec::new();
        let mut next = 0u32;
        for &(lo, hi) in &self.ranges {
            if lo > next {
                out.push((next, lo - 1));
            }
            next = hi + 1;
        }
        if next <= MAX_CODE_POINT {
            out.push((next, MAX_CODE_POINT));
        }
        CharSet { ranges: out }
    }

    pub fn intersect(&self, other: &CharSet) -> CharSet {
        self.negate().union(&other.negate()).negate()
    }

    pub fn subtract(&self, other: &CharSet) -> CharSet {
        self.intersect(&other.negate())
    }

    pub fn union(&self, other: &CharSet) -> CharSet {
        let mut s = self.clone();
        s.add_set(other);
        s
    }

    pub fn contains(&self, c: u32) -> bool {
        self.ranges
            .binary_search_by(|&(lo, hi)| {
                if c < lo {
                    std::cmp::Ordering::Greater
                } else if c > hi {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
    }

    pub fn ranges(&self) -> &[(u32, u32)] {
        &self.ranges
    }

    pub fn single(&self) -> Option<u32> {
        match self.ranges.as_slice() {
            [(lo, hi)] if lo == hi => Some(*lo),
            _ => None,
        }
    }

    pub fn count(&self) -> u64 {
        self.ranges.iter().map(|(lo, hi)| (hi - lo + 1) as u64).sum()
    }
}

#[derive(Clone, Debug)]
pub struct ClassTable {
    pub lo: [u64; 4],
    pub hi: Box<[(u32, u32)]>,
}

impl ClassTable {
    pub fn new(set: &CharSet) -> ClassTable {
        let mut lo = [0u64; 4];
        let mut hi = Vec::new();
        for &(a, b) in set.ranges() {
            if a < 256 {
                for c in a..=b.min(255) {
                    lo[(c >> 6) as usize] |= 1 << (c & 63);
                }
            }
            if b >= 256 {
                hi.push((a.max(256), b));
            }
        }
        ClassTable { lo, hi: hi.into_boxed_slice() }
    }

    #[inline(always)]
    pub fn contains(&self, c: u32) -> bool {
        if c < 256 {
            return self.lo[(c >> 6) as usize] >> (c & 63) & 1 != 0;
        }
        self.contains_hi(c)
    }

    fn contains_hi(&self, c: u32) -> bool {
        let r = &self.hi;
        if r.len() <= 4 {
            return r.iter().any(|&(a, b)| a <= c && c <= b);
        }
        let i = r.partition_point(|&(_, b)| b < c);
        i < r.len() && r[i].0 <= c
    }
}

fn single_char(mut it: impl Iterator<Item = char>) -> Option<char> {
    let first = it.next()?;
    if it.next().is_some() {
        None
    } else {
        Some(first)
    }
}

pub fn canonicalize(c: u32, unicode: bool) -> u32 {
    let Some(ch) = char::from_u32(c) else {
        return c;
    };
    if unicode {
        match c {
            0x1FD3 => return 0x390,
            0x1FE3 => return 0x3B0,
            0xFB05 => return 0xFB06,
            _ => {}
        }
        let upper = single_char(ch.to_uppercase()).unwrap_or(ch);
        return single_char(upper.to_lowercase()).map_or(c, |l| l as u32);
    }
    match single_char(ch.to_uppercase()) {
        Some(u) if !(c >= 128 && (u as u32) < 128) => u as u32,
        _ => c,
    }
}

pub fn digits() -> CharSet {
    CharSet::from_ranges(&[(0x30, 0x39)])
}

pub fn word() -> CharSet {
    CharSet::from_ranges(&[(0x30, 0x39), (0x41, 0x5A), (0x5F, 0x5F), (0x61, 0x7A)])
}

pub fn space() -> CharSet {
    CharSet::from_ranges(&[
        (0x09, 0x0D),
        (0x20, 0x20),
        (0xA0, 0xA0),
        (0x1680, 0x1680),
        (0x2000, 0x200A),
        (0x2028, 0x2029),
        (0x202F, 0x202F),
        (0x205F, 0x205F),
        (0x3000, 0x3000),
        (0xFEFF, 0xFEFF),
    ])
}

pub fn is_line_terminator(c: u32) -> bool {
    matches!(c, 0x0A | 0x0D | 0x2028 | 0x2029)
}
