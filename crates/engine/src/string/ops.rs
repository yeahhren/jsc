use super::{JsStr, Repr};
use crate::value::Value;

fn lower_l1(b: u8) -> u8 {
    match b {
        b'A'..=b'Z' | 0xC0..=0xD6 | 0xD8..=0xDE => b + 32,
        _ => b,
    }
}

fn upper_l1(b: u8) -> u8 {
    match b {
        b'a'..=b'z' | 0xE0..=0xF6 | 0xF8..=0xFE => b - 32,
        _ => b,
    }
}

pub fn ascii_case(s: &JsStr, upper: bool) -> Option<JsStr> {
    match s.repr() {
        Repr::L(b) => {
            if upper && b.iter().any(|&c| c == 0xDF || c == 0xFF || c == 0xB5) {
                return None;
            }
            let f = if upper { upper_l1 } else { lower_l1 };
            let Some(first) = b.iter().position(|&c| f(c) != c) else { return Some(s.clone()) };
            let mut out = Vec::with_capacity(b.len());
            out.extend_from_slice(&b[..first]);
            out.extend(b[first..].iter().map(|&c| f(c)));
            Some(JsStr::from_latin1(&out))
        }
        Repr::W(u) => {
            if u.iter().any(|&c| c >= 128) {
                return None;
            }
            let hit = |c: u16| if upper { (b'a' as u16..=b'z' as u16).contains(&c) } else { (b'A' as u16..=b'Z' as u16).contains(&c) };
            if !u.iter().any(|&c| hit(c)) {
                return Some(s.clone());
            }
            let v: Vec<u16> = u.iter().map(|&c| if hit(c) { c ^ 32 } else { c }).collect();
            Some(JsStr::new(v))
        }
    }
}

impl JsStr {
    pub fn repeat(&self, n: usize) -> JsStr {
        let len = self.len();
        if n == 0 || len == 0 {
            return JsStr::empty();
        }
        if n == 1 {
            return self.clone();
        }
        let wide = self.is_wide();
        let w = wide as usize;
        let total = len * n;
        let (s, d) = JsStr::fresh(total, total, wide);
        unsafe {
            super::write_repr(d, wide, self.repr());
            let mut filled = len << w;
            let all = total << w;
            while filled < all {
                let k = filled.min(all - filled);
                std::ptr::copy_nonoverlapping(d, d.add(filled), k);
                filled += k;
            }
        }
        s
    }
}

pub fn split_values(s: &JsStr, sep: &JsStr, lim: u32) -> Vec<Value> {
    let lim = lim as usize;
    let h = s.repr();
    let p = sep.repr();
    let mut parts: Vec<Value> = Vec::new();
    if lim == 0 {
        return parts;
    }
    if p.is_empty() {
        for i in 0..h.len().min(lim) {
            parts.push(Value::Str(JsStr::single(h.at(i))));
        }
        return parts;
    }
    if h.is_empty() {
        parts.push(Value::Str(s.clone()));
        return parts;
    }
    let mut start = 0;
    while let Some(at) = h.find(p, start) {
        parts.push(Value::Str(s.slice(start, at)));
        if parts.len() >= lim {
            return parts;
        }
        start = at + p.len();
    }
    parts.push(Value::Str(if start == 0 { s.clone() } else { s.slice(start, h.len()) }));
    parts
}
