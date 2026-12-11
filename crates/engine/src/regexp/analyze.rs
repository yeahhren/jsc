use super::charset::CharSet;
use super::program::{Info, Inst, UnitSet};

#[derive(Default)]
pub struct First {
    pub units: UnitSet,
    pub empty: bool,
    pub bol: bool,
}

fn lead(c: u32) -> u32 {
    0xD800 + ((c - 0x10000) >> 10)
}

fn set_units(out: &mut UnitSet, set: &CharSet, unicode: bool) {
    for &(a, b) in set.ranges() {
        if a <= 0xFFFF {
            out.add(a, b.min(0xFFFF));
        }
        if unicode && b > 0xFFFF {
            out.add(lead(a.max(0x10000)), lead(b));
        }
    }
}

pub fn atom_units(inst: &Inst, sets: &[CharSet], unicode: bool) -> Option<UnitSet> {
    let mut out = UnitSet::default();
    match inst {
        Inst::Unit { u, .. } => out.add(*u as u32, *u as u32),
        Inst::Unit2 { a, b, .. } => {
            out.add(*a as u32, *a as u32);
            out.add(*b as u32, *b as u32);
        }
        Inst::Char { c, .. } => {
            if *c > 0xFFFF {
                if unicode {
                    out.add(lead(*c), lead(*c));
                }
            } else {
                out.add(*c, *c);
            }
        }
        Inst::Any { dot_all, .. } => {
            out.add(0, 0xFFFF);
            if !dot_all {
                let mut keep = UnitSet::default();
                keep.add(0, 0x09);
                keep.add(0x0B, 0x0C);
                keep.add(0x0E, 0x2027);
                keep.add(0x202A, 0xFFFF);
                out = keep;
            }
        }
        Inst::Class { id, negate, .. } => {
            if *negate {
                set_units(&mut out, &sets[*id].negate(), unicode);
            } else {
                set_units(&mut out, &sets[*id], unicode);
            }
        }
        _ => return None,
    }
    Some(out)
}

pub fn first(insts: &[Inst], sets: &[CharSet], unicode: bool, start: usize) -> First {
    let mut out = First::default();
    let mut seen = vec![false; insts.len() + 1];
    let mut work = vec![start];
    while let Some(pc) = work.pop() {
        if pc >= insts.len() || seen[pc] {
            continue;
        }
        seen[pc] = true;
        match &insts[pc] {
            Inst::Unit { back: false, .. }
            | Inst::Unit2 { back: false, .. }
            | Inst::Char { back: false, .. }
            | Inst::Any { back: false, .. }
            | Inst::Class { back: false, .. } => match atom_units(&insts[pc], sets, unicode) {
                Some(u) => out.units.union(&u),
                None => out.empty = true,
            },
            Inst::Repeat { min, .. } => {
                match atom_units(&insts[pc + 1], sets, unicode) {
                    Some(u) => out.units.union(&u),
                    None => out.empty = true,
                }
                if *min == 0 {
                    work.push(pc + 2);
                }
            }
            Inst::Split { first, second } => {
                work.push(*second);
                work.push(*first);
            }
            Inst::Jmp(t) => work.push(*t),
            Inst::Save(_) | Inst::ResetCaps { .. } | Inst::SetPos { .. } | Inst::WordBoundary { .. } => work.push(pc + 1),
            Inst::SetCounter { reg } => match insts.get(pc + 1) {
                Some(Inst::Loop { counter, min, .. }) if counter == reg && *min > 0 => work.push(pc + 2),
                _ => work.push(pc + 1),
            },
            Inst::Bol { multiline: false } => out.bol = true,
            Inst::Bol { multiline: true } => work.push(pc + 1),
            Inst::Eol { multiline: false } => {}
            Inst::Eol { multiline: true } => {
                out.units.add(0x0A, 0x0A);
                out.units.add(0x0D, 0x0D);
                out.units.add(0x2028, 0x2029);
            }
            Inst::Look { end, .. } => work.push(*end),
            Inst::Loop { exit, .. } => {
                work.push(*exit);
                work.push(pc + 1);
            }
            Inst::LoopEnd { head, .. } => work.push(*head),
            _ => out.empty = true,
        }
    }
    out
}

pub fn unit_bytes(units: &[u16]) -> Vec<u8> {
    units.iter().flat_map(|u| u.to_ne_bytes()).collect()
}

fn skip_saves(insts: &[Inst], mut pc: usize) -> usize {
    while matches!(insts.get(pc), Some(Inst::Save(_))) {
        pc += 1;
    }
    pc
}

fn prefix(insts: &[Inst]) -> Vec<u16> {
    let mut out = Vec::new();
    let mut pc = 1;
    loop {
        pc = skip_saves(insts, pc);
        match insts.get(pc) {
            Some(Inst::Unit { u, back: false }) => {
                out.push(*u);
                pc += 1;
            }
            _ => return out,
        }
    }
}

fn anchored_head(insts: &[Inst]) -> Vec<u16> {
    let mut out = Vec::new();
    let mut pc = skip_saves(insts, 0);
    if !matches!(insts.get(pc), Some(Inst::Bol { multiline: false })) {
        return out;
    }
    pc += 1;
    loop {
        pc = skip_saves(insts, pc);
        match insts.get(pc) {
            Some(Inst::Unit { u, back: false }) => {
                out.push(*u);
                pc += 1;
            }
            _ => return out,
        }
    }
}

fn required(insts: &[Inst]) -> Vec<u16> {
    let mut best: Vec<u16> = Vec::new();
    let mut run: Vec<u16> = Vec::new();
    let mut pc = 1;
    let flush = |run: &mut Vec<u16>, best: &mut Vec<u16>| {
        if run.len() > best.len() {
            *best = std::mem::take(run);
        }
        run.clear();
    };
    while pc < insts.len() {
        match &insts[pc] {
            Inst::Save(_) | Inst::Bol { .. } | Inst::Eol { .. } | Inst::WordBoundary { .. } => pc += 1,
            Inst::Unit { u, back: false } => {
                run.push(*u);
                pc += 1;
            }
            Inst::Look { end, .. } => pc = *end,
            Inst::Repeat { min, .. } => {
                if let (true, Inst::Unit { u, .. }) = (*min >= 1, &insts[pc + 1]) {
                    run.push(*u);
                }
                flush(&mut run, &mut best);
                pc += 2;
            }
            Inst::SetCounter { .. } => match insts.get(pc + 1) {
                Some(Inst::Loop { exit, .. }) if *exit > pc => {
                    flush(&mut run, &mut best);
                    pc = *exit;
                }
                _ => break,
            },
            Inst::Split { second, .. } => match insts.get(second.wrapping_sub(1)) {
                Some(Inst::Jmp(end)) if *end > pc => {
                    flush(&mut run, &mut best);
                    pc = *end;
                }
                _ => break,
            },
            Inst::Unit2 { back: false, .. }
            | Inst::Char { back: false, .. }
            | Inst::Any { back: false, .. }
            | Inst::Class { back: false, .. }
            | Inst::BackRef { .. } => {
                flush(&mut run, &mut best);
                pc += 1;
            }
            _ => break,
        }
    }
    flush(&mut run, &mut best);
    best
}

pub fn run(insts: &mut [Inst], sets: &[CharSet], unicode: bool) -> Info {
    let mut info = Info { has_backref: insts.iter().any(|i| matches!(i, Inst::BackRef { .. })), ..Info::default() };
    for pc in 0..insts.len() {
        let Inst::Repeat { .. } = insts[pc] else { continue };
        let Some(atom) = atom_units(&insts[pc + 1], sets, unicode) else { continue };
        let cont = first(insts, sets, unicode, pc + 2);
        if cont.empty || cont.bol {
            continue;
        }
        let possessive = !cont.units.intersects(&atom);
        let id = if possessive {
            None
        } else {
            info.conts.push(cont.units);
            Some(info.conts.len() - 1)
        };
        if let Inst::Repeat { possessive: p, cont: c, .. } = &mut insts[pc] {
            *p = possessive;
            *c = id;
        }
    }
    let f = first(insts, sets, unicode, 0);
    info.bol = f.bol;
    info.anchored = f.bol && !f.empty && f.units.is_empty();
    if !f.empty && !f.units.is_full() {
        info.first_small = f.units.units(3);
        info.ranges8 = super::scan::ranges8(&f.units);
        info.ranges16 = super::scan::ranges16(&f.units);
        info.first = Some(f.units);
    }
    let pre = prefix(insts);
    info.pure = !pre.is_empty() && insts.len() == pre.len() + 3;
    let req = required(insts);
    if req.len() > pre.len() {
        info.required = req;
    }
    info.prefix = pre;
    if info.anchored {
        info.head = anchored_head(insts);
    }
    let lead = skip_saves(insts, 1);
    if let Some(Inst::Repeat { max: None, possessive: true, .. }) = insts.get(lead) {
        if !info.has_backref {
            info.lead_run = Some(lead);
        }
    }
    info
}
