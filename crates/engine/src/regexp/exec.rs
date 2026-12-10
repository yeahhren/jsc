use super::charset::{self, canonicalize, is_line_terminator};
use super::program::{Inst, Program, UnitSet};
use std::cell::RefCell;

pub const UNSET: usize = usize::MAX;
const NO_CONT: u32 = u32::MAX;

enum Bt {
    Branch { pc: usize, pos: usize },
    Repeat { pc: u32, cont: u32, floor: usize, cur: usize },
    Cap { slot: usize, old: usize },
    Reg { reg: usize, old: usize },
}

type Scratch = (Vec<Bt>, Vec<usize>, Vec<usize>);

thread_local! {
    static SCRATCH: RefCell<Option<Scratch>> = const { RefCell::new(None) };
}

struct Matcher<'a> {
    prog: &'a Program,
    input: &'a [u16],
    caps: Vec<usize>,
    regs: Vec<usize>,
    stack: Vec<Bt>,
    jstack: Vec<usize>,
    jit: Option<super::JitFn>,
}

#[inline(always)]
fn is_lead(u: u16) -> bool {
    (0xD800..0xDC00).contains(&u)
}

#[inline(always)]
fn is_trail(u: u16) -> bool {
    (0xDC00..0xE000).contains(&u)
}

impl<'a> Matcher<'a> {
    #[inline(always)]
    fn read(&self, pos: usize, back: bool) -> Option<(u32, usize)> {
        let u = self.input;
        if back {
            if pos == 0 {
                return None;
            }
            let c = u[pos - 1];
            if self.prog.unicode && is_trail(c) && pos >= 2 && is_lead(u[pos - 2]) {
                let hi = u[pos - 2] as u32;
                return Some((0x10000 + ((hi - 0xD800) << 10) + (c as u32 - 0xDC00), 2));
            }
            Some((c as u32, 1))
        } else {
            if pos >= u.len() {
                return None;
            }
            let c = u[pos];
            if self.prog.unicode && is_lead(c) && pos + 1 < u.len() && is_trail(u[pos + 1]) {
                let lo = u[pos + 1] as u32;
                return Some((0x10000 + ((c as u32 - 0xD800) << 10) + (lo - 0xDC00), 2));
            }
            Some((c as u32, 1))
        }
    }

    fn is_word(&self, pos: usize, back: bool, ic: bool) -> bool {
        let idx = if back {
            if pos == 0 {
                return false;
            }
            pos - 1
        } else {
            if pos >= self.input.len() {
                return false;
            }
            pos
        };
        let c = self.input[idx] as u32;
        charset::word().contains(c) || (ic && matches!(c, 0x17F | 0x212A))
    }

    #[inline(always)]
    fn step(pos: usize, width: usize, back: bool) -> usize {
        if back {
            pos - width
        } else {
            pos + width
        }
    }

    fn backtrack(&mut self, base: usize) -> Option<(usize, usize)> {
        while self.stack.len() > base {
            match self.stack.pop() {
                Some(Bt::Branch { pc, pos }) => return Some((pc, pos)),
                Some(Bt::Repeat { pc, cont, floor, cur }) => {
                    let input = self.input;
                    let unicode = self.prog.unicode;
                    let filter = (cont != NO_CONT).then(|| &self.prog.info.conts[cont as usize]);
                    let mut next = cur;
                    let found = loop {
                        let paired = unicode && next >= floor + 2 && is_trail(input[next - 1]) && is_lead(input[next - 2]);
                        next -= if paired { 2 } else { 1 };
                        if filter.is_none_or(|f| f.contains(input[next])) {
                            break true;
                        }
                        if next <= floor {
                            break false;
                        }
                    };
                    if !found {
                        continue;
                    }
                    if next > floor {
                        self.stack.push(Bt::Repeat { pc, cont, floor, cur: next });
                    }
                    return Some((pc as usize, next));
                }
                Some(Bt::Cap { slot, old }) => self.caps[slot] = old,
                Some(Bt::Reg { reg, old }) => self.regs[reg] = old,
                None => break,
            }
        }
        None
    }

    #[inline(always)]
    fn set_cap(&mut self, slot: usize, v: usize) {
        self.stack.push(Bt::Cap { slot, old: self.caps[slot] });
        self.caps[slot] = v;
    }

    fn set_reg(&mut self, reg: usize, v: usize) {
        self.stack.push(Bt::Reg { reg, old: self.regs[reg] });
        self.regs[reg] = v;
    }

    #[inline(always)]
    fn atom(&self, atom: &Inst, pos: usize) -> Option<usize> {
        let (ch, w) = self.read(pos, false)?;
        let hit = match atom {
            Inst::Unit { u, .. } => ch == *u as u32,
            Inst::Unit2 { a, b, .. } => ch == *a as u32 || ch == *b as u32,
            Inst::Char { c, .. } => ch == *c,
            Inst::Any { dot_all, .. } => *dot_all || !is_line_terminator(ch),
            Inst::Class { id, negate, .. } => self.prog.sets[*id].contains(ch) != *negate,
            _ => false,
        };
        hit.then_some(pos + w)
    }

    fn scan(&self, atom: &Inst, start: usize, min: u64, max: Option<u64>) -> (u64, usize, usize) {
        let input = self.input;
        let narrow = !self.prog.unicode || matches!(atom, Inst::Unit { .. } | Inst::Unit2 { .. });
        if narrow {
            let limit = match max {
                Some(m) => start.saturating_add(m.min(usize::MAX as u64) as usize).min(input.len()),
                None => input.len(),
            };
            let mut end = start;
            match atom {
                Inst::Unit { u, .. } => {
                    while end < limit && input[end] == *u {
                        end += 1;
                    }
                }
                Inst::Unit2 { a, b, .. } => {
                    while end < limit && (input[end] == *a || input[end] == *b) {
                        end += 1;
                    }
                }
                Inst::Char { c, .. } => {
                    while end < limit && input[end] as u32 == *c {
                        end += 1;
                    }
                }
                Inst::Any { dot_all: true, .. } => end = limit,
                Inst::Any { dot_all: false, .. } => {
                    while end < limit && !is_line_terminator(input[end] as u32) {
                        end += 1;
                    }
                }
                Inst::Class { id, negate, .. } => {
                    let t = &self.prog.sets[*id];
                    while end < limit && t.contains(input[end] as u32) != *negate {
                        end += 1;
                    }
                }
                _ => {}
            }
            let count = (end - start) as u64;
            let floor = if count >= min { start + min as usize } else { start };
            return (count, floor, end);
        }
        let mut count = 0u64;
        let mut floor = start;
        let mut end = start;
        while max.is_none_or(|m| count < m) {
            match self.atom(atom, end) {
                Some(next) => {
                    end = next;
                    count += 1;
                    if count == min {
                        floor = end;
                    }
                }
                None => break,
            }
        }
        (count, floor, end)
    }

    fn run(&mut self, mut pc: usize, mut pos: usize, base: usize) -> Option<usize> {
        let prog = self.prog;
        let input = self.input;
        loop {
            let ok = match &prog.insts[pc] {
                Inst::Unit { u, back } => {
                    if *back {
                        if pos > 0 && input[pos - 1] == *u {
                            pos -= 1;
                            pc += 1;
                            true
                        } else {
                            false
                        }
                    } else if pos < input.len() && input[pos] == *u {
                        pos += 1;
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::Unit2 { a, b, back } => {
                    let at = if *back { pos.checked_sub(1) } else { (pos < input.len()).then_some(pos) };
                    match at {
                        Some(i) if input[i] == *a || input[i] == *b => {
                            pos = if *back { i } else { i + 1 };
                            pc += 1;
                            true
                        }
                        _ => false,
                    }
                }
                Inst::Char { c, back } => match self.read(pos, *back) {
                    Some((ch, w)) if ch == *c => {
                        pos = Self::step(pos, w, *back);
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Any { dot_all, back } => match self.read(pos, *back) {
                    Some((ch, w)) if *dot_all || !is_line_terminator(ch) => {
                        pos = Self::step(pos, w, *back);
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Class { id, negate, back } => match self.read(pos, *back) {
                    Some((ch, w)) if prog.sets[*id].contains(ch) != *negate => {
                        pos = Self::step(pos, w, *back);
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Repeat { min, max, possessive, cont } => {
                    let (count, floor, end) = self.scan(&prog.insts[pc + 1], pos, *min, *max);
                    if count < *min {
                        false
                    } else {
                        if !*possessive && end > floor {
                            let cont = cont.map_or(NO_CONT, |c| c as u32);
                            self.stack.push(Bt::Repeat { pc: (pc + 2) as u32, cont, floor, cur: end });
                        }
                        pos = end;
                        pc += 2;
                        true
                    }
                }
                Inst::Split { first, second } => {
                    self.stack.push(Bt::Branch { pc: *second, pos });
                    pc = *first;
                    true
                }
                Inst::Jmp(t) => {
                    pc = *t;
                    true
                }
                Inst::Save(slot) => {
                    self.set_cap(*slot, pos);
                    pc += 1;
                    true
                }
                Inst::Bol { multiline } => {
                    let ok = pos == 0 || (*multiline && is_line_terminator(input[pos - 1] as u32));
                    pc += 1;
                    ok
                }
                Inst::Eol { multiline } => {
                    let ok = pos == input.len() || (*multiline && is_line_terminator(input[pos] as u32));
                    pc += 1;
                    ok
                }
                Inst::WordBoundary { negate, ic } => {
                    let boundary = self.is_word(pos, true, *ic) != self.is_word(pos, false, *ic);
                    pc += 1;
                    boundary != *negate
                }
                Inst::BackRef { groups, ic, back } => {
                    let found = groups.iter().find(|g| self.caps[2 * **g] != UNSET && self.caps[2 * **g + 1] != UNSET);
                    match found {
                        None => {
                            pc += 1;
                            true
                        }
                        Some(g) => {
                            let (s, e) = (self.caps[2 * g], self.caps[2 * g + 1]);
                            let len = e.saturating_sub(s);
                            let range = if *back {
                                pos.checked_sub(len).map(|start| (start, pos))
                            } else if pos + len <= input.len() {
                                Some((pos, pos + len))
                            } else {
                                None
                            };
                            match range {
                                Some((a, b)) if self.same_text(s, a, len, *ic) => {
                                    pos = if *back { a } else { b };
                                    pc += 1;
                                    true
                                }
                                _ => false,
                            }
                        }
                    }
                }
                Inst::Look { negate, end, .. } => {
                    let base_len = self.stack.len();
                    let matched = self.run(pc + 1, pos, base_len).is_some();
                    match (matched, *negate) {
                        (true, false) => {
                            let mut w = base_len;
                            for r in base_len..self.stack.len() {
                                if matches!(self.stack[r], Bt::Cap { .. } | Bt::Reg { .. }) {
                                    self.stack.swap(w, r);
                                    w += 1;
                                }
                            }
                            self.stack.truncate(w);
                            pc = *end;
                            true
                        }
                        (true, true) => {
                            while self.stack.len() > base_len {
                                match self.stack.pop() {
                                    Some(Bt::Cap { slot, old }) => self.caps[slot] = old,
                                    Some(Bt::Reg { reg, old }) => self.regs[reg] = old,
                                    _ => {}
                                }
                            }
                            false
                        }
                        (false, false) => false,
                        (false, true) => {
                            pc = *end;
                            true
                        }
                    }
                }
                Inst::LookEnd | Inst::Match => return Some(pos),
                Inst::ResetCaps { from, to } => {
                    for g in *from..*to {
                        for slot in [2 * g, 2 * g + 1] {
                            if self.caps[slot] != UNSET {
                                self.set_cap(slot, UNSET);
                            }
                        }
                    }
                    pc += 1;
                    true
                }
                Inst::SetCounter { reg } => {
                    self.set_reg(*reg, 0);
                    pc += 1;
                    true
                }
                Inst::SetPos { reg } => {
                    self.set_reg(*reg, pos);
                    pc += 1;
                    true
                }
                Inst::Loop { counter, min, max, greedy, exit } => {
                    let n = self.regs[*counter] as u64;
                    if n < *min {
                        pc += 1;
                    } else if max.is_some_and(|m| n >= m) {
                        pc = *exit;
                    } else if *greedy {
                        self.stack.push(Bt::Branch { pc: *exit, pos });
                        pc += 1;
                    } else {
                        self.stack.push(Bt::Branch { pc: pc + 1, pos });
                        pc = *exit;
                    }
                    true
                }
                Inst::LoopEnd { counter, pos_reg, min, head } => {
                    let n = self.regs[*counter];
                    if n as u64 >= *min && pos == self.regs[*pos_reg] {
                        false
                    } else {
                        self.set_reg(*counter, n + 1);
                        pc = *head;
                        true
                    }
                }
            };
            if !ok {
                let (npc, npos) = self.backtrack(base)?;
                pc = npc;
                pos = npos;
            }
        }
    }

    fn same_text(&self, from: usize, at: usize, len: usize, ic: bool) -> bool {
        (0..len).all(|i| {
            let a = self.input[from + i] as u32;
            let b = self.input[at + i] as u32;
            a == b || (ic && canonicalize(a, self.prog.unicode) == canonicalize(b, self.prog.unicode))
        })
    }

    fn attempt(&mut self, pos: usize) -> bool {
        if let Some(f) = self.jit {
            loop {
                self.caps.fill(UNSET);
                let r = unsafe {
                    f(
                        self.input.as_ptr(),
                        self.input.len(),
                        pos,
                        self.caps.as_mut_ptr(),
                        self.regs.as_mut_ptr(),
                        self.jstack.as_mut_ptr(),
                        self.jstack.len(),
                    )
                };
                if r == 2 {
                    let n = (self.jstack.len() * 4).max(768);
                    self.jstack.resize(n, 0);
                    continue;
                }
                return r == 1;
            }
        }
        self.caps.fill(UNSET);
        self.stack.clear();
        self.run(0, pos, 0).is_some()
    }
}

fn bytes(input: &[u16]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(input.as_ptr() as *const u8, input.len() * 2) }
}

fn find_lit(finder: &memchr::memmem::Finder<'_>, input: &[u16], from: usize) -> Option<usize> {
    let hay = bytes(input);
    let mut at = from * 2;
    while at <= hay.len() {
        let k = at + finder.find(&hay[at..])?;
        if k % 2 == 0 {
            return Some(k / 2);
        }
        at = k + 1;
    }
    None
}

fn find_bytes(input: &[u16], from: usize, find: impl Fn(&[u8]) -> Option<usize>, ok: impl Fn(u16) -> bool) -> Option<usize> {
    let hay = bytes(input);
    let mut at = from * 2;
    while at < hay.len() {
        let k = at + find(&hay[at..])?;
        if k % 2 == 0 && ok(input[k / 2]) {
            return Some(k / 2);
        }
        at = k + 1;
    }
    None
}

pub fn find_units(set: &UnitSet, small: Option<&[u16]>, input: &[u16], from: usize) -> Option<usize> {
    if from >= input.len() {
        return None;
    }
    match small {
        Some([]) => None,
        Some([u]) if *u as u8 != 0 => {
            let u = *u;
            find_bytes(input, from, |h| memchr::memchr(u as u8, h), |x| x == u)
        }
        Some([a, b]) if *a as u8 != 0 && *b as u8 != 0 => {
            find_bytes(input, from, |h| memchr::memchr2(*a as u8, *b as u8, h), |x| set.contains(x))
        }
        Some([a, b, c]) if *a as u8 != 0 && *b as u8 != 0 && *c as u8 != 0 => {
            find_bytes(input, from, |h| memchr::memchr3(*a as u8, *b as u8, *c as u8, h), |x| set.contains(x))
        }
        _ => input[from..].iter().position(|&u| set.contains(u)).map(|i| from + i),
    }
}

impl Program {
    fn width_at(&self, input: &[u16], i: usize) -> usize {
        if self.unicode && i + 1 < input.len() && is_lead(input[i]) && is_trail(input[i + 1]) {
            2
        } else {
            1
        }
    }

    pub fn rejects(&self, input: &[u16]) -> bool {
        let info = &self.info;
        if info.anchored {
            return !input.starts_with(&info.head);
        }
        !info.required.is_empty() && self.find_required(input, 0).is_none()
    }

    fn find_required(&self, input: &[u16], from: usize) -> Option<usize> {
        let req = &self.info.required;
        match &self.required_finder {
            Some(f) => find_lit(f, input, from),
            None => {
                let u = req[0];
                input.get(from..)?.iter().position(|&x| x == u).map(|i| from + i)
            }
        }
    }

    fn candidate(&self, input: &[u16], p: usize) -> Option<usize> {
        let info = &self.info;
        if let Some(f) = &self.prefix_finder {
            return find_lit(f, input, p);
        }
        match &info.first {
            None => Some(p),
            Some(set) => {
                if info.bol && p == 0 {
                    return Some(0);
                }
                Some(find_units(set, info.first_small.as_deref(), input, p).unwrap_or(input.len()))
            }
        }
    }

    pub fn exec(&self, input: &[u16], from: usize, sticky: bool, caps: &mut Vec<usize>) -> bool {
        let len = input.len();
        if from > len {
            return false;
        }
        let info = &self.info;
        if info.anchored && (from != 0 || !input.starts_with(&info.head)) {
            return false;
        }
        caps.clear();
        caps.resize(self.group_count * 2, UNSET);
        if info.pure {
            let pat = &info.prefix;
            let at = if sticky {
                input[from..].starts_with(pat).then_some(from)
            } else if let Some(f) = &self.prefix_finder {
                find_lit(f, input, from)
            } else {
                input[from..].iter().position(|&u| u == pat[0]).map(|i| from + i)
            };
            return match at {
                Some(p) => {
                    caps[0] = p;
                    caps[1] = p + pat.len();
                    true
                }
                None => false,
            };
        }
        let (stack, regs, jstack) = SCRATCH.with(|s| s.borrow_mut().take()).unwrap_or_default();
        let jit = self.jit_fn();
        let mut m = Matcher { prog: self, input, caps: std::mem::take(caps), regs, stack, jstack, jit };
        if m.regs.len() < self.registers.max(1) {
            m.regs.resize(self.registers.max(1), 0);
        }
        if jit.is_some() && m.jstack.len() < 768 {
            m.jstack.resize(768, 0);
        }
        let found = if sticky {
            m.attempt(from)
        } else if info.anchored {
            from == 0 && m.attempt(0)
        } else {
            self.search_loop(&mut m, from)
        };
        *caps = std::mem::take(&mut m.caps);
        let Matcher { stack, regs, jstack, .. } = m;
        SCRATCH.with(|s| *s.borrow_mut() = Some((stack, regs, jstack)));
        found
    }

    fn search_loop(&self, m: &mut Matcher<'_>, from: usize) -> bool {
        let input = m.input;
        let len = input.len();
        let info = &self.info;
        let need = !info.required.is_empty();
        let mut req_at = 0usize;
        if need {
            match self.find_required(input, from) {
                Some(r) => req_at = r,
                None => return false,
            }
        }
        let mut p = from;
        let mut tries = 0u32;
        while p <= len {
            let Some(q) = self.candidate(input, p) else { return false };
            if q > len {
                return false;
            }
            if self.unicode && q > p && q < len && is_trail(input[q]) && is_lead(input[q - 1]) {
                p = q + 1;
                continue;
            }
            if need && q > req_at {
                match self.find_required(input, q) {
                    Some(r) => req_at = r,
                    None => return false,
                }
            }
            if m.attempt(q) {
                return true;
            }
            tries += 1;
            if tries & 255 == 0 && m.jit.is_none() {
                m.jit = self.jit_fn();
                if m.jit.is_some() && m.jstack.len() < 768 {
                    m.jstack.resize(768, 0);
                }
            }
            if q == len {
                return false;
            }
            p = q + self.width_at(input, q);
            if let Some(rp) = info.lead_run {
                if let Inst::Repeat { min, max, .. } = &self.insts[rp] {
                    let (_, _, e) = m.scan(&self.insts[rp + 1], q, *min, *max);
                    if e >= p {
                        p = if e < len { e + self.width_at(input, e) } else { e + 1 };
                    }
                }
            }
        }
        false
    }

    pub fn search(&self, input: &[u16], from: usize, sticky: bool) -> Option<Vec<usize>> {
        let mut caps = Vec::new();
        self.exec(input, from, sticky, &mut caps).then_some(caps)
    }
}

pub fn find_text(hay: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.len() == 1 {
        let u = needle[0];
        if u as u8 != 0 {
            return find_bytes(hay, from, |h| memchr::memchr(u as u8, h), |x| x == u);
        }
        return hay[from..].iter().position(|&x| x == u).map(|i| from + i);
    }
    let hb = bytes(hay);
    let nb = bytes(needle);
    let mut at = from * 2;
    while at <= hb.len() {
        let k = at + memchr::memmem::find(&hb[at..], nb)?;
        if k % 2 == 0 {
            return Some(k / 2);
        }
        at = k + 1;
    }
    None
}
