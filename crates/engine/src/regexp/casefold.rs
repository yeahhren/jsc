use super::charset::{canonicalize, CharSet};
use rustc_hash::FxHashMap;
use std::sync::OnceLock;

pub struct Fold {
    groups: Vec<Vec<u32>>,
    of: FxHashMap<u32, u32>,
}

const SKIP: [(u32, u32); 4] = [(0x3400, 0x9FFF), (0xAC00, 0xD7A3), (0xD800, 0xF8FF), (0x20000, 0x10FFFF)];

fn build(unicode: bool) -> Fold {
    let mut pre: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
    let mut c = 0u32;
    while c < 0x20000 {
        if let Some(&(_, hi)) = SKIP.iter().find(|(lo, hi)| *lo <= c && c <= *hi) {
            c = hi + 1;
            continue;
        }
        let k = canonicalize(c, unicode);
        if k != c {
            pre.entry(k).or_default().push(c);
        }
        c += 1;
    }
    let mut keys: Vec<u32> = pre.keys().copied().collect();
    keys.sort_unstable();
    let mut groups = Vec::new();
    let mut of = FxHashMap::default();
    for k in keys {
        let mut members = pre.remove(&k).unwrap_or_default();
        if canonicalize(k, unicode) == k {
            members.push(k);
        }
        if members.len() < 2 {
            continue;
        }
        members.sort_unstable();
        members.dedup();
        let id = groups.len() as u32;
        for &m in &members {
            of.insert(m, id);
        }
        groups.push(members);
    }
    Fold { groups, of }
}

pub fn fold(unicode: bool) -> &'static Fold {
    static U: OnceLock<Fold> = OnceLock::new();
    static N: OnceLock<Fold> = OnceLock::new();
    if unicode {
        U.get_or_init(|| build(true))
    } else {
        N.get_or_init(|| build(false))
    }
}

impl Fold {
    pub fn variants(&self, c: u32) -> Option<&[u32]> {
        self.of.get(&c).map(|&g| self.groups[g as usize].as_slice())
    }

    pub fn close(&self, set: &CharSet) -> CharSet {
        let mut extra: Vec<(u32, u32)> = Vec::new();
        for g in &self.groups {
            if g.iter().any(|&m| set.contains(m)) && !g.iter().all(|&m| set.contains(m)) {
                extra.extend(g.iter().map(|&m| (m, m)));
            }
        }
        if extra.is_empty() {
            return set.clone();
        }
        let mut out = set.clone();
        out.add_set(&CharSet::from_ranges(&extra));
        out
    }
}
