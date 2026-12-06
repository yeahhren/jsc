use super::charset::CharSet;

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
    Char { c: u32, ic: bool, back: bool },
    Any { dot_all: bool, back: bool },
    Class { id: usize, negate: bool, ic: bool, back: bool },
    Repeat { min: u64, max: Option<u64> },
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

#[derive(Debug)]
pub struct Program {
    pub insts: Vec<Inst>,
    pub sets: Vec<CharSet>,
    pub group_count: usize,
    pub names: Vec<(String, usize)>,
    pub registers: usize,
    pub unicode: bool,
}
