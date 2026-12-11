use super::charset::ClassTable;

#[derive(Clone, Copy, Debug, Default)]
pub struct Flags {
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub unicode_sets: bool,
    pub sticky: bool,
    pub has_indices: bool,
}

impl Flags {
    pub fn parse(text: &str) -> Option<Flags> {
        let mut f = Flags::default();
        for c in text.chars() {
            let slot = match c {
                'g' => &mut f.global,
                'i' => &mut f.ignore_case,
                'm' => &mut f.multiline,
                's' => &mut f.dot_all,
                'u' => &mut f.unicode,
                'v' => &mut f.unicode_sets,
                'y' => &mut f.sticky,
                'd' => &mut f.has_indices,
                _ => return None,
            };
            if *slot {
                return None;
            }
            *slot = true;
        }
        if f.unicode && f.unicode_sets {
            return None;
        }
        Some(f)
    }

    pub fn is_unicode(&self) -> bool {
        self.unicode || self.unicode_sets
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Mode {
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
}

#[derive(Clone, Debug)]
pub enum Inst {
    Unit { u: u16, back: bool },
    Unit2 { a: u16, b: u16, back: bool },
    Char { c: u32, back: bool },
    Any { dot_all: bool, back: bool },
    Class { id: usize, negate: bool, back: bool },
    Repeat { min: u64, max: Option<u64>, possessive: bool, cont: Option<usize> },
    Split { first: usize, second: usize },
    Jmp(usize),
    Save(usize),
    Bol { multiline: bool },
    Eol { multiline: bool },
    WordBoundary { negate: bool, ic: bool },
    BackRef { groups: Vec<usize>, ic: bool, back: bool },
    Look { ahead: bool, negate: bool, end: usize },
    LookEnd,
    ResetCaps { from: usize, to: usize },
    SetCounter { reg: usize },
    SetPos { reg: usize },
    Loop { counter: usize, min: u64, max: Option<u64>, greedy: bool, exit: usize },
    LoopEnd { counter: usize, pos_reg: usize, min: u64, head: usize },
    Match,
}

#[derive(Debug, Default)]
pub struct Info {
    pub first: Option<UnitSet>,
    pub first_small: Option<Vec<u16>>,
    pub ranges8: Option<Vec<(u8, u8)>>,
    pub ranges16: Option<Vec<(u16, u16)>>,
    pub bol: bool,
    pub anchored: bool,
    pub prefix: Vec<u16>,
    pub head: Vec<u16>,
    pub pure: bool,
    pub required: Vec<u16>,
    pub lead_run: Option<usize>,
    pub conts: Vec<UnitSet>,
    pub has_backref: bool,
}

#[derive(Debug)]
pub struct Program {
    pub insts: Vec<Inst>,
    pub sets: Vec<ClassTable>,
    pub group_count: usize,
    pub names: Vec<(String, usize)>,
    pub registers: usize,
    pub unicode: bool,
    pub info: Info,
    pub prefix_finder: Option<memchr::memmem::Finder<'static>>,
    pub required_finder: Option<memchr::memmem::Finder<'static>>,
    pub prefix_finder8: Option<memchr::memmem::Finder<'static>>,
    pub required_finder8: Option<memchr::memmem::Finder<'static>>,
    pub jit: [std::cell::Cell<Option<super::JitFn>>; 2],
    pub jit_hits: [std::cell::Cell<u32>; 2],
    pub jit_work: [std::cell::Cell<u64>; 2],
}

fn jit_policy() -> (u32, u64) {
    static P: std::sync::OnceLock<(u32, u64)> = std::sync::OnceLock::new();
    *P.get_or_init(|| {
        let o = overture_base::options();
        (o.regex_jit_hot.min(u32::MAX as usize - 1) as u32, o.regex_jit_work as u64)
    })
}

impl Program {
    #[inline(always)]
    pub fn jit_ready(&self, wide: bool) -> Option<super::JitFn> {
        self.jit[wide as usize].get()
    }

    pub fn charge(&self, wide: bool, steps: usize) -> Option<super::JitFn> {
        let k = wide as usize;
        if let Some(f) = self.jit[k].get() {
            return Some(f);
        }
        let n = self.jit_hits[k].get();
        if n == u32::MAX {
            return None;
        }
        let (hot, per) = jit_policy();
        let w = self.jit_work[k].get().saturating_add(steps as u64);
        self.jit_work[k].set(w);
        if n < hot || w < per.saturating_mul(self.insts.len() as u64) {
            self.jit_hits[k].set(n.saturating_add(1).min(u32::MAX - 1));
            return None;
        }
        self.jit_hits[k].set(u32::MAX);
        let f = super::jit_compile(self, wide);
        self.jit[k].set(f);
        f
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnitSet {
    pub lo: [u64; 4],
    pub hi: Vec<(u16, u16)>,
}

impl UnitSet {
    pub fn add(&mut self, a: u32, b: u32) {
        let (a, b) = (a.min(0xFFFF), b.min(0xFFFF));
        if a > b {
            return;
        }
        if a < 256 {
            for c in a..=b.min(255) {
                self.lo[(c >> 6) as usize] |= 1 << (c & 63);
            }
        }
        if b >= 256 {
            self.hi.push((a.max(256) as u16, b as u16));
            self.hi.sort_unstable();
            let mut merged: Vec<(u16, u16)> = Vec::with_capacity(self.hi.len());
            for &(lo, hi) in &self.hi {
                match merged.last_mut() {
                    Some(last) if lo as u32 <= last.1 as u32 + 1 => last.1 = last.1.max(hi),
                    _ => merged.push((lo, hi)),
                }
            }
            self.hi = merged;
        }
    }

    pub fn union(&mut self, o: &UnitSet) {
        for i in 0..4 {
            self.lo[i] |= o.lo[i];
        }
        for &(a, b) in &o.hi {
            self.add(a as u32, b as u32);
        }
    }

    #[inline(always)]
    pub fn contains(&self, u: u16) -> bool {
        if u < 256 {
            return self.lo[(u >> 6) as usize] >> (u & 63) & 1 != 0;
        }
        let i = self.hi.partition_point(|&(_, b)| b < u);
        i < self.hi.len() && self.hi[i].0 <= u
    }

    pub fn intersects(&self, o: &UnitSet) -> bool {
        if (0..4).any(|i| self.lo[i] & o.lo[i] != 0) {
            return true;
        }
        self.hi.iter().any(|&(a, b)| o.hi.iter().any(|&(c, d)| a <= d && c <= b))
    }

    pub fn is_full(&self) -> bool {
        self.lo.iter().all(|w| *w == u64::MAX) && self.hi.len() == 1 && self.hi[0] == (256, 0xFFFF)
    }

    pub fn is_empty(&self) -> bool {
        self.lo.iter().all(|w| *w == 0) && self.hi.is_empty()
    }

    pub fn units(&self, limit: usize) -> Option<Vec<u16>> {
        let mut out = Vec::new();
        for (i, w) in self.lo.iter().enumerate() {
            let mut w = *w;
            while w != 0 {
                out.push((i * 64) as u16 + w.trailing_zeros() as u16);
                w &= w - 1;
                if out.len() > limit {
                    return None;
                }
            }
        }
        for &(a, b) in &self.hi {
            for u in a..=b {
                out.push(u);
                if out.len() > limit {
                    return None;
                }
            }
        }
        Some(out)
    }
}
