use super::charset::{self, canonicalize, is_line_terminator};
use super::program::{Inst, Program, UnitSet};
use crate::string::{Repr, Unit};
use std::cell::RefCell;

pub const UNSET: usize = usize::MAX;
const NO_CONT: u32 = u32::MAX;

enum Bt {
    Branch { pc: usize, pos: usize },
    Repeat { pc: u32, cont: u32, floor: usize, cur: usize },
    Cap { slot: usize, old: usize },
    Reg { reg: usize, old: usize },
}

thread_local! {
    static SCRATCH: RefCell<Vec<Bt>> = const { RefCell::new(Vec::new()) };
}

const JBUF: usize = 256;
const RBUF: usize = 8;

struct Matcher<'a, 'c, T: Text> {
    prog: &'a Program,
    input: &'a [T],
    caps: &'c mut [usize],
    regs: &'c mut [usize],
    stack: Vec<Bt>,
    jptr: *mut usize,
    jcap: usize,
    jheap: Vec<usize>,
    jit: Option<super::JitFn>,
    steps: usize,
}

#[inline(always)]
fn is_lead(u: u16) -> bool {
    (0xD800..0xDC00).contains(&u)
}

#[inline(always)]
fn is_trail(u: u16) -> bool {
    (0xDC00..0xE000).contains(&u)
}

impl<'a, 'c, T: Text> Matcher<'a, 'c, T> {
    #[inline(always)]
    fn read(&self, pos: usize, back: bool) -> Option<(u32, usize)> {
        let u = self.input;
        if back {
            if pos == 0 {
                return None;
            }
            let c = u[pos - 1].w();
            if self.prog.unicode && is_trail(c) && pos >= 2 && is_lead(u[pos - 2].w()) {
                let hi = u[pos - 2].w() as u32;
                return Some((0x10000 + ((hi - 0xD800) << 10) + (c as u32 - 0xDC00), 2));
            }
            Some((c as u32, 1))
        } else {
            if pos >= u.len() {
                return None;
            }
            let c = u[pos].w();
            if self.prog.unicode && is_lead(c) && pos + 1 < u.len() && is_trail(u[pos + 1].w()) {
                let lo = u[pos + 1].w() as u32;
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
        let c = self.input[idx].w() as u32;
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
                        let paired = unicode && next >= floor + 2 && is_trail(input[next - 1].w()) && is_lead(input[next - 2].w());
                        next -= if paired { 2 } else { 1 };
                        if filter.is_none_or(|f| f.contains(input[next].w())) {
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
                    while end < limit && input[end].w() == *u {
                        end += 1;
                    }
                }
                Inst::Unit2 { a, b, .. } => {
                    while end < limit && (input[end].w() == *a || input[end].w() == *b) {
                        end += 1;
                    }
                }
                Inst::Char { c, .. } => {
                    while end < limit && input[end].w() as u32 == *c {
                        end += 1;
                    }
                }
                Inst::Any { dot_all: true, .. } => end = limit,
                Inst::Any { dot_all: false, .. } => {
                    while end < limit && !is_line_terminator(input[end].w() as u32) {
                        end += 1;
                    }
                }
                Inst::Class { id, negate, .. } => {
                    let t = &self.prog.sets[*id];
                    while end < limit && t.contains(input[end].w() as u32) != *negate {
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
            self.steps += 1;
            let ok = match &prog.insts[pc] {
                Inst::Unit { u, back } => {
                    if *back {
                        if pos > 0 && input[pos - 1].w() == *u {
                            pos -= 1;
                            pc += 1;
                            true
                        } else {
                            false
                        }
                    } else if pos < input.len() && input[pos].w() == *u {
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
                        Some(i) if input[i].w() == *a || input[i].w() == *b => {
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
                    self.steps += count as usize;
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
                    let ok = pos == 0 || (*multiline && is_line_terminator(input[pos - 1].w() as u32));
                    pc += 1;
                    ok
                }
                Inst::Eol { multiline } => {
                    let ok = pos == input.len() || (*multiline && is_line_terminator(input[pos].w() as u32));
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
            let a = self.input[from + i].w() as u32;
            let b = self.input[at + i].w() as u32;
            a == b || (ic && canonicalize(a, self.prog.unicode) == canonicalize(b, self.prog.unicode))
        })
    }

    #[inline]
    fn run_jit(&mut self, f: super::JitFn, pos: usize, last: usize) -> bool {
        loop {
            self.caps.fill(UNSET);
            let r = unsafe {
                f(
                    self.input.as_ptr() as *const u8,
                    self.input.len(),
                    pos,
                    self.caps.as_mut_ptr(),
                    self.regs.as_mut_ptr(),
                    self.jptr,
                    self.jcap,
                    last,
                )
            };
            if r == 2 {
                let n = (self.jcap * 4).max(4096);
                self.jheap = vec![0; n];
                self.jptr = self.jheap.as_mut_ptr();
                self.jcap = n;
                continue;
            }
            return r == 1;
        }
    }

    #[inline]
    fn attempt(&mut self, pos: usize) -> bool {
        if let Some(f) = self.jit {
            return self.run_jit(f, pos, pos);
        }
        self.caps.fill(UNSET);
        if self.stack.capacity() == 0 {
            self.stack = SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut()));
        }
        self.stack.clear();
        self.run(0, pos, 0).is_some()
    }

    fn finish(&mut self) {
        if self.stack.capacity() != 0 {
            let st = std::mem::take(&mut self.stack);
            SCRATCH.with(|s| {
                let mut s = s.borrow_mut();
                if s.capacity() < st.capacity() {
                    *s = st;
                }
            });
        }
    }
}

pub trait Text: Unit {
    const WIDE: bool;
    fn find_prefix(p: &Program, input: &[Self], from: usize) -> Option<usize>;
    fn find_required(p: &Program, input: &[Self], from: usize) -> Option<usize>;
    fn find_first(p: &Program, set: &UnitSet, input: &[Self], from: usize) -> Option<usize>;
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

impl Text for u16 {
    const WIDE: bool = true;

    fn find_prefix(p: &Program, input: &[u16], from: usize) -> Option<usize> {
        find_lit(p.prefix_finder.as_ref()?, input, from)
    }

    fn find_required(p: &Program, input: &[u16], from: usize) -> Option<usize> {
        match &p.required_finder {
            Some(f) => find_lit(f, input, from),
            None => {
                let u = p.info.required[0];
                input.get(from..)?.iter().position(|&x| x == u).map(|i| from + i)
            }
        }
    }

    fn find_first(p: &Program, set: &UnitSet, input: &[u16], from: usize) -> Option<usize> {
        let small = p.info.first_small.as_deref();
        if from < input.len() && !small.is_some_and(|s| s.len() <= 3 && s.iter().all(|u| *u as u8 != 0)) {
            if let Some(r) = &p.info.ranges16 {
                return super::scan::find16(r, &input[from..]).map(|i| from + i);
            }
        }
        find_units(set, small, input, from)
    }
}

impl Text for u8 {
    const WIDE: bool = false;

    fn find_prefix(p: &Program, input: &[u8], from: usize) -> Option<usize> {
        let f = p.prefix_finder8.as_ref()?;
        f.find(input.get(from..)?).map(|i| from + i)
    }

    fn find_required(p: &Program, input: &[u8], from: usize) -> Option<usize> {
        let hay = input.get(from..)?;
        match &p.required_finder8 {
            Some(f) => f.find(hay).map(|i| from + i),
            None => {
                let req = &p.info.required;
                if req.len() != 1 || req[0] >= 256 {
                    return None;
                }
                memchr::memchr(req[0] as u8, hay).map(|i| from + i)
            }
        }
    }

    fn find_first(p: &Program, set: &UnitSet, input: &[u8], from: usize) -> Option<usize> {
        if from >= input.len() {
            return None;
        }
        let small = p.info.first_small.as_deref();
        let hay = &input[from..];
        let mut few = [0u8; 3];
        let mut n = 0usize;
        let mut usable = small.is_some();
        if let Some(sm) = small {
            for &u in sm {
                if u < 256 {
                    if n == 3 {
                        usable = false;
                        break;
                    }
                    few[n] = u as u8;
                    n += 1;
                }
            }
        }
        let hit = match (usable, n) {
            (true, 0) => None,
            (true, 1) => memchr::memchr(few[0], hay),
            (true, 2) => memchr::memchr2(few[0], few[1], hay),
            (true, 3) => memchr::memchr3(few[0], few[1], few[2], hay),
            _ => match &p.info.ranges8 {
                Some(r) => super::scan::find8(r, hay),
                None if set.lo.iter().all(|w| *w == 0) => None,
                None => hay.iter().position(|&u| set.contains(u as u16)),
            },
        };
        hit.map(|i| from + i)
    }
}

fn head_matches<T: Text>(input: &[T], head: &[u16]) -> bool {
    input.len() >= head.len() && input.iter().zip(head).all(|(a, b)| a.w() == *b)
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
    fn width_at<T: Text>(&self, input: &[T], i: usize) -> usize {
        if self.unicode && i + 1 < input.len() && is_lead(input[i].w()) && is_trail(input[i + 1].w()) {
            2
        } else {
            1
        }
    }

    pub fn rejects<T: Text>(&self, input: &[T]) -> bool {
        let info = &self.info;
        if info.anchored {
            return !head_matches(input, &info.head);
        }
        !info.required.is_empty() && T::find_required(self, input, 0).is_none()
    }

    #[inline(always)]
    fn candidate<T: Text>(&self, input: &[T], p: usize) -> Option<usize> {
        let info = &self.info;
        if self.prefix_finder.is_some() {
            return T::find_prefix(self, input, p);
        }
        match &info.first {
            None => Some(p),
            Some(set) => {
                if info.bol && p == 0 {
                    return Some(0);
                }
                Some(T::find_first(self, set, input, p).unwrap_or(input.len()))
            }
        }
    }

    pub fn exec_repr(&self, input: Repr<'_>, from: usize, sticky: bool, caps: &mut Vec<usize>) -> bool {
        caps.clear();
        caps.resize(self.group_count * 2, UNSET);
        self.exec_repr_in(input, from, sticky, caps)
    }

    #[inline]
    pub fn exec_repr_in(&self, input: Repr<'_>, from: usize, sticky: bool, caps: &mut [usize]) -> bool {
        match input {
            Repr::L(s) => self.exec_in(s, from, sticky, caps),
            Repr::W(s) => self.exec_in(s, from, sticky, caps),
        }
    }

    pub fn exec<T: Text>(&self, input: &[T], from: usize, sticky: bool, caps: &mut Vec<usize>) -> bool {
        caps.clear();
        caps.resize(self.group_count * 2, UNSET);
        self.exec_in(input, from, sticky, caps)
    }

    pub fn exec_in<T: Text>(&self, input: &[T], from: usize, sticky: bool, caps: &mut [usize]) -> bool {
        let mut hit = false;
        self.exec_each(input, from, sticky, caps, |_| {
            hit = true;
            None
        });
        hit
    }

    #[inline]
    pub fn exec_each_repr(&self, input: Repr<'_>, from: usize, sticky: bool, caps: &mut [usize], each: impl FnMut(&[usize]) -> Option<usize>) {
        match input {
            Repr::L(s) => self.exec_each(s, from, sticky, caps, each),
            Repr::W(s) => self.exec_each(s, from, sticky, caps, each),
        }
    }

    pub fn exec_each<T: Text>(&self, input: &[T], mut from: usize, sticky: bool, caps: &mut [usize], mut each: impl FnMut(&[usize]) -> Option<usize>) {
        let len = input.len();
        if from > len {
            return;
        }
        let info = &self.info;
        if info.anchored && (from != 0 || !head_matches(input, &info.head)) {
            return;
        }
        if info.pure {
            let pat = &info.prefix;
            while from <= len {
                let at = if sticky {
                    (len - from >= pat.len() && input[from..from + pat.len()].iter().zip(pat).all(|(a, b)| a.w() == *b)).then_some(from)
                } else if self.prefix_finder.is_some() {
                    T::find_prefix(self, input, from)
                } else {
                    input[from..].iter().position(|&u| u.w() == pat[0]).map(|i| from + i)
                };
                let Some(p) = at else { return };
                caps[0] = p;
                caps[1] = p + pat.len();
                match each(caps) {
                    Some(n) => from = n,
                    None => return,
                }
            }
            return;
        }
        let mut jbuf = std::mem::MaybeUninit::<[usize; JBUF]>::uninit();
        let mut rbuf = [0usize; RBUF];
        let mut rheap = Vec::new();
        let regs: &mut [usize] = if self.registers <= RBUF {
            &mut rbuf[..]
        } else {
            rheap.resize(self.registers, 0);
            &mut rheap[..]
        };
        let jit = self.jit_ready(T::WIDE);
        let mut m = Matcher {
            prog: self,
            input,
            caps,
            regs,
            stack: Vec::new(),
            jptr: jbuf.as_mut_ptr() as *mut usize,
            jcap: JBUF,
            jheap: Vec::new(),
            jit,
            steps: 0,
        };
        let mut rounds = 0u32;
        while from <= len {
            let found = if sticky {
                m.attempt(from)
            } else if info.anchored {
                from == 0 && m.attempt(0)
            } else {
                self.search_loop(&mut m, from)
            };
            if !found {
                break;
            }
            match each(m.caps) {
                Some(n) => from = n,
                None => break,
            }
            rounds += 1;
            if rounds & 63 == 0 && m.jit.is_none() {
                m.jit = self.charge(T::WIDE, std::mem::take(&mut m.steps));
            }
        }
        if m.jit.is_none() {
            self.charge(T::WIDE, m.steps);
        }
        m.finish();
    }

    fn search_loop<T: Text>(&self, m: &mut Matcher<'_, '_, T>, from: usize) -> bool {
        let input = m.input;
        let len = input.len();
        let info = &self.info;
        let need = !info.required.is_empty();
        let mut req_at = 0usize;
        if need {
            match T::find_required(self, input, from) {
                Some(r) => req_at = r,
                None => return false,
            }
        }
        let mut p = from;
        let mut tries = 0u32;
        let jit_scan = !self.unicode && self.prefix_finder.is_none() && !info.first_small.as_ref().is_some_and(|s| s.len() <= 3);
        while p <= len {
            let Some(q) = self.candidate(input, p) else { return false };
            if q > len {
                return false;
            }
            if let (Some(f), true) = (m.jit, jit_scan) {
                if need && q > req_at {
                    match T::find_required(self, input, q) {
                        Some(r) => req_at = r,
                        None => return false,
                    }
                }
                let last = if need { req_at } else { len };
                if m.run_jit(f, q, last) {
                    return true;
                }
                if !need || last >= len {
                    return false;
                }
                p = last + 1;
                continue;
            }
            if self.unicode && q > p && q < len && is_trail(input[q].w()) && is_lead(input[q - 1].w()) {
                p = q + 1;
                continue;
            }
            if need && q > req_at {
                match T::find_required(self, input, q) {
                    Some(r) => req_at = r,
                    None => return false,
                }
            }
            if m.attempt(q) {
                return true;
            }
            tries += 1;
            if tries & 255 == 0 && m.jit.is_none() {
                m.jit = self.charge(T::WIDE, std::mem::take(&mut m.steps));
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
