use super::charset::{self, canonicalize, is_line_terminator};
use super::program::{Inst, Program};

pub const UNSET: usize = usize::MAX;

enum Bt {
    Branch { pc: usize, pos: usize },
    Repeat { pc: usize, floor: usize, cur: usize },
    Cap { slot: usize, old: usize },
    Reg { reg: usize, old: usize },
}

struct Matcher<'a> {
    prog: &'a Program,
    input: &'a [u16],
    caps: Vec<usize>,
    regs: Vec<usize>,
    stack: Vec<Bt>,
}

impl<'a> Matcher<'a> {
    fn read(&self, pos: usize, back: bool) -> Option<(u32, usize)> {
        let u = self.input;
        if back {
            if pos == 0 {
                return None;
            }
            let c = u[pos - 1] as u32;
            if self.prog.unicode
                && (0xDC00..0xE000).contains(&c)
                && pos >= 2
                && (0xD800..0xDC00).contains(&(u[pos - 2] as u32))
            {
                let hi = u[pos - 2] as u32;
                return Some((0x10000 + ((hi - 0xD800) << 10) + (c - 0xDC00), 2));
            }
            Some((c, 1))
        } else {
            if pos >= u.len() {
                return None;
            }
            let c = u[pos] as u32;
            if self.prog.unicode
                && (0xD800..0xDC00).contains(&c)
                && pos + 1 < u.len()
                && (0xDC00..0xE000).contains(&(u[pos + 1] as u32))
            {
                let lo = u[pos + 1] as u32;
                return Some((0x10000 + ((c - 0xD800) << 10) + (lo - 0xDC00), 2));
            }
            Some((c, 1))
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

    fn step(&self, pos: usize, width: usize, back: bool) -> usize {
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
                Some(Bt::Repeat { pc, floor, cur }) => {
                    let paired = self.prog.unicode
                        && cur >= floor + 2
                        && (0xDC00..0xE000).contains(&(self.input[cur - 1] as u32))
                        && (0xD800..0xDC00).contains(&(self.input[cur - 2] as u32));
                    let next = cur - if paired { 2 } else { 1 };
                    if next > floor {
                        self.stack.push(Bt::Repeat { pc, floor, cur: next });
                    }
                    return Some((pc, next));
                }
                Some(Bt::Cap { slot, old }) => self.caps[slot] = old,
                Some(Bt::Reg { reg, old }) => self.regs[reg] = old,
                None => break,
            }
        }
        None
    }

    fn set_cap(&mut self, slot: usize, v: usize) {
        self.stack.push(Bt::Cap { slot, old: self.caps[slot] });
        self.caps[slot] = v;
    }

    fn set_reg(&mut self, reg: usize, v: usize) {
        self.stack.push(Bt::Reg { reg, old: self.regs[reg] });
        self.regs[reg] = v;
    }

    fn advance(&self, atom: &Inst, pos: usize) -> Option<usize> {
        let (ch, w) = self.read(pos, false)?;
        let hit = match atom {
            Inst::Char { c, ic, .. } => {
                ch == *c || (*ic && canonicalize(ch, self.prog.unicode) == canonicalize(*c, self.prog.unicode))
            }
            Inst::Any { dot_all, .. } => *dot_all || !is_line_terminator(ch),
            Inst::Class { id, negate, ic, .. } => self.prog.sets[*id].matches(ch, *ic, self.prog.unicode) != *negate,
            _ => false,
        };
        hit.then_some(pos + w)
    }

    fn run(&mut self, mut pc: usize, mut pos: usize, base: usize) -> Option<usize> {
        let prog = self.prog;
        loop {
            let ok = match &prog.insts[pc] {
                Inst::Char { c, ic, back } => match self.read(pos, *back) {
                    Some((ch, w))
                        if ch == *c || (*ic && canonicalize(ch, prog.unicode) == canonicalize(*c, prog.unicode)) =>
                    {
                        pos = self.step(pos, w, *back);
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Any { dot_all, back } => match self.read(pos, *back) {
                    Some((ch, w)) if *dot_all || !is_line_terminator(ch) => {
                        pos = self.step(pos, w, *back);
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Class { id, negate, ic, back } => match self.read(pos, *back) {
                    Some((ch, w)) if prog.sets[*id].matches(ch, *ic, prog.unicode) != *negate => {
                        pos = self.step(pos, w, *back);
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Repeat { min, max } => {
                    let atom = &prog.insts[pc + 1];
                    let mut count = 0u64;
                    let mut floor = pos;
                    let mut end = pos;
                    while max.is_none_or(|m| count < m) {
                        match self.advance(atom, end) {
                            Some(next) => {
                                end = next;
                                count += 1;
                                if count == *min {
                                    floor = end;
                                }
                            }
                            None => break,
                        }
                    }
                    if count < *min {
                        false
                    } else {
                        if end > floor {
                            self.stack.push(Bt::Repeat { pc: pc + 2, floor, cur: end });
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
                    let ok = pos == 0 || (*multiline && is_line_terminator(self.input[pos - 1] as u32));
                    pc += 1;
                    ok
                }
                Inst::Eol { multiline } => {
                    let ok = pos == self.input.len() || (*multiline && is_line_terminator(self.input[pos] as u32));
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
                            } else if pos + len <= self.input.len() {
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
                            let tail: Vec<Bt> =
                                self.stack.drain(base_len..).filter(|b| matches!(b, Bt::Cap { .. } | Bt::Reg { .. })).collect();
                            self.stack.extend(tail);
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
}

impl Program {
    pub fn match_at(&self, input: &[u16], start: usize) -> Option<Vec<usize>> {
        let mut m = Matcher {
            prog: self,
            input,
            caps: vec![UNSET; self.group_count * 2],
            regs: vec![0; self.registers],
            stack: Vec::new(),
        };
        m.run(0, start, 0)?;
        Some(m.caps)
    }

    pub fn search(&self, input: &[u16], from: usize, sticky: bool) -> Option<Vec<usize>> {
        let mut i = from;
        while i <= input.len() {
            if let Some(caps) = self.match_at(input, i) {
                return Some(caps);
            }
            if sticky {
                return None;
            }
            i += if self.unicode
                && i + 1 < input.len()
                && (0xD800..0xDC00).contains(&input[i])
                && (0xDC00..0xE000).contains(&input[i + 1])
            {
                2
            } else {
                1
            };
        }
        None
    }
}
