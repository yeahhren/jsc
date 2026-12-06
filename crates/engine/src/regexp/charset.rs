use regex_syntax::hir::{Class, HirKind};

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

    pub fn matches(&self, c: u32, ignore_case: bool, unicode: bool) -> bool {
        if self.contains(c) {
            return true;
        }
        if !ignore_case {
            return false;
        }
        let canon = canonicalize(c, unicode);
        if self.contains(canon) {
            return true;
        }
        let Some(ch) = char::from_u32(c) else {
            return false;
        };
        let variants = ch.to_lowercase().chain(ch.to_uppercase());
        variants
            .filter_map(|v| single(v.to_string().chars()))
            .any(|v| canonicalize(v as u32, unicode) == canon && self.contains(v as u32))
    }
}

fn single(mut it: impl Iterator<Item = char>) -> Option<char> {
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
        let upper = single(ch.to_uppercase()).unwrap_or(ch);
        return single(upper.to_lowercase()).map_or(c, |l| l as u32);
    }
    match single(ch.to_uppercase()) {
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

pub fn property(name: &str, value: Option<&str>) -> Result<CharSet, String> {
    let query = match value {
        Some(v) => format!("\\p{{{name}={v}}}"),
        None => format!("\\p{{{name}}}"),
    };
    let hir = regex_syntax::ParserBuilder::new()
        .unicode(true)
        .utf8(false)
        .build()
        .parse(&query)
        .map_err(|_| format!("Invalid property name: {query}"))?;
    match hir.kind() {
        HirKind::Class(Class::Unicode(c)) => {
            let ranges: Vec<(u32, u32)> = c.iter().map(|r| (r.start() as u32, r.end() as u32)).collect();
            Ok(CharSet::from_ranges(&ranges))
        }
        _ => Err(format!("Invalid property name: {query}")),
    }
}
