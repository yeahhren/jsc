use super::osr_exit::OsrExitDescriptor;
use overture_b3::opcode::*;
use overture_b3::stackmap::ConstrainedValue;
use overture_b3::value_rep::{ValueRep, ValueRepKind};
use overture_b3::{BlockId, HeapRange, InsertionSet, Kind, Origin, Procedure, StackSlotId, Type, ValueId, VariableId, Width};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Hints {
    pub exits: HashMap<usize, Arc<OsrExitDescriptor>>,
    pub precise_pp: HashSet<usize>,
    pub precise_cc: HashSet<ValueId>,
}

pub(super) fn gen_key(g: &overture_b3::stackmap::StackmapGenerator) -> usize {
    Arc::as_ptr(g) as *const () as usize
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum P {
    No,
    Fk(i64),
    Fr(i64),
    Sl(u32),
    Top,
}

fn join(a: P, b: P) -> P {
    match (a, b) {
        (P::No, x) | (x, P::No) => x,
        (P::Top, _) | (_, P::Top) => P::Top,
        (P::Fk(x), P::Fk(y)) => {
            if x == y {
                P::Fk(x)
            } else {
                P::Fr(x.min(y))
            }
        }
        (P::Fk(x) | P::Fr(x), P::Fk(y) | P::Fr(y)) => P::Fr(x.min(y)),
        (P::Sl(x), P::Sl(y)) => {
            if x == y {
                P::Sl(x)
            } else {
                P::Top
            }
        }
        _ => P::Top,
    }
}

fn is_frame(p: P) -> bool {
    matches!(p, P::Fk(_) | P::Fr(_))
}

#[derive(Clone, PartialEq)]
struct Bits(Vec<u64>);

impl Bits {
    fn new(n: usize) -> Bits {
        Bits(vec![0; n.div_ceil(64).max(1)])
    }
    fn full(n: usize) -> Bits {
        let mut b = Bits::new(n);
        for i in 0..n {
            b.set(i);
        }
        b
    }
    fn set(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
    fn clear(&mut self, i: usize) {
        self.0[i / 64] &= !(1 << (i % 64));
    }
    fn has(&self, i: usize) -> bool {
        self.0[i / 64] >> (i % 64) & 1 != 0
    }
    fn or(&mut self, o: &Bits) {
        for (a, b) in self.0.iter_mut().zip(o.0.iter()) {
            *a |= *b;
        }
    }
    fn and(&mut self, o: &Bits) {
        for (a, b) in self.0.iter_mut().zip(o.0.iter()) {
            *a &= *b;
        }
    }
    fn sub(&mut self, o: &Bits) {
        for (a, b) in self.0.iter_mut().zip(o.0.iter()) {
            *a &= !*b;
        }
    }
    fn iter(&self, n: usize) -> impl Iterator<Item = usize> + '_ {
        (0..n).filter(move |i| self.has(*i))
    }
    fn any(&self) -> bool {
        self.0.iter().any(|w| *w != 0)
    }
}

#[derive(Clone)]
enum Ev {
    Use(usize, ValueId, usize, usize),
    Def(usize, ValueId, usize, bool, usize),
    Esc(usize, ValueId, Bits, Bits, bool),
    Exit(usize, ValueId, usize),
}

impl Ev {
    fn at(&self) -> usize {
        match self {
            Ev::Use(a, ..) | Ev::Def(a, ..) | Ev::Esc(a, ..) | Ev::Exit(a, ..) => *a,
        }
    }
}

struct Cx<'p> {
    proc: &'p mut Procedure,
    slot: StackSlotId,
    lat: Vec<P>,
    vlat: Vec<P>,
    taint: HashMap<u32, i64>,
}

impl Cx<'_> {
    fn lat(&self, v: ValueId) -> P {
        self.lat.get(v.index()).copied().unwrap_or(P::No)
    }

    fn eval(&self, v: ValueId) -> P {
        let val = self.proc.value(v);
        let op = val.opcode();
        match op {
            SlotBase => {
                let s = val.slot();
                if s == self.slot {
                    P::Fk(0)
                } else {
                    P::Sl(s.0)
                }
            }
            Get => self.vlat.get(val.variable().index()).copied().unwrap_or(P::No),
            Identity | Opaque | Depend => self.lat(val.child(0)),
            Add | Sub => {
                let (a, b) = (val.child(0), val.child(1));
                let (pa, pb) = (self.lat(a), self.lat(b));
                let ka = self.proc.value(a).has_int().then(|| self.proc.value(a).as_int());
                let kb = self.proc.value(b).has_int().then(|| self.proc.value(b).as_int());
                match (pa, pb) {
                    (P::No, P::No) => P::No,
                    (P::Fk(o), P::No) => match kb {
                        Some(k) => P::Fk(if op == Add { o + k } else { o - k }),
                        None => P::Fr(o.min(0)),
                    },
                    (P::No, P::Fk(o)) if op == Add => match ka {
                        Some(k) => P::Fk(o + k),
                        None => P::Fr(o.min(0)),
                    },
                    (P::Fr(o), P::No) => P::Fr(o.min(0)),
                    (P::No, P::Fr(o)) if op == Add => P::Fr(o.min(0)),
                    (P::Sl(s), P::No) => P::Sl(s),
                    (P::No, P::Sl(s)) if op == Add => P::Sl(s),
                    _ => P::Top,
                }
            }
            Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual | EqualOrUnordered => P::No,
            Load | Load8Z | Load8S | Load16Z | Load16S => {
                if let P::Sl(s) = self.lat(val.child(0)) {
                    if let Some(m) = self.taint.get(&s) {
                        return P::Fr(*m);
                    }
                }
                P::No
            }
            CCall | Patchpoint | Check | CheckAdd | CheckSub | CheckMul | Set | Store | Store8 | Store16 | Jump | Branch | Switch | Return | Oops => P::No,
            _ => {
                let mut p = P::No;
                for i in 0..val.num_children() {
                    let c = self.lat(val.child(i));
                    if c != P::No {
                        p = join(p, if is_frame(c) { P::Fr(match c { P::Fk(o) | P::Fr(o) => o.min(0), _ => 0 }) } else { c });
                    }
                }
                p
            }
        }
    }
}

fn cell_of(o: i64) -> Option<usize> {
    if o < 0 {
        None
    } else {
        Some((o / 8) as usize)
    }
}

pub(super) fn promote(proc: &mut Procedure, slot: StackSlotId, hints: &Hints) -> bool {
    let size = proc.stack_slot(slot).byte_size as usize;
    let n = size / 8;
    if n == 0 {
        return false;
    }
    let root = proc.root();
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    let mut work = vec![root];
    seen.insert(root);
    while let Some(b) = work.pop() {
        order.push(b);
        for s in proc.block(b).successor_blocks().collect::<Vec<_>>() {
            if seen.insert(s) {
                work.push(s);
            }
        }
    }
    let mut preds: HashMap<BlockId, Vec<BlockId>> = HashMap::new();
    for &b in &order {
        for s in proc.block(b).successor_blocks() {
            preds.entry(s).or_default().push(b);
        }
    }
    let mut hot = HashSet::new();
    let mut hw = vec![root];
    hot.insert(root);
    while let Some(b) = hw.pop() {
        let blk = proc.block(b);
        for i in 0..blk.num_successors() {
            let s = blk.successor(i);
            if !s.is_rare() && hot.insert(s.block) {
                hw.push(s.block);
            }
        }
    }

    let nv = proc.num_value_slots();
    let nvar = proc.num_variable_slots();
    let mut cx = Cx { proc, slot, lat: vec![P::No; nv], vlat: vec![P::No; nvar], taint: HashMap::new() };
    loop {
        let mut changed = false;
        for &b in &order {
            let vals = cx.proc.block(b).values.clone();
            for v in vals {
                let p = cx.eval(v);
                let old = cx.lat[v.index()];
                let np = join(old, p);
                if np != old {
                    cx.lat[v.index()] = np;
                    changed = true;
                }
                let val = cx.proc.value(v);
                match val.opcode() {
                    Set => {
                        let var = val.variable().index();
                        let x = cx.lat(val.child(0));
                        let o = cx.vlat[var];
                        let nx = join(o, x);
                        if nx != o {
                            cx.vlat[var] = nx;
                            changed = true;
                        }
                    }
                    Store | Store8 | Store16 => {
                        let x = cx.lat(val.child(0));
                        let m = match x {
                            P::Fk(m) | P::Fr(m) => Some(m),
                            P::Sl(s2) => cx.taint.get(&s2).copied(),
                            _ => None,
                        };
                        if let (Some(m), P::Sl(s)) = (m, cx.lat(val.child(1))) {
                            let e = cx.taint.entry(s).or_insert(i64::MAX);
                            if m < *e {
                                *e = m;
                                changed = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if !changed {
            break;
        }
    }

    let mut pinned = Bits::new(n);
    let mut accessed = Bits::new(n);
    for &b in &order {
        for &v in &cx.proc.block(b).values {
            let val = cx.proc.value(v);
            let op = val.opcode();
            for i in 0..val.num_children() {
                let c = cx.lat(val.child(i));
                if c == P::Top {
                    return false;
                }
            }
            if cx.lat(v) == P::Top {
                return false;
            }
            match op {
                Store | Store8 | Store16 => {
                    let x = cx.lat(val.child(0));
                    let p = cx.lat(val.child(1));
                    if is_frame(x) && !matches!(p, P::Sl(_)) {
                        return false;
                    }
                    if let P::Sl(s) = x {
                        if cx.taint.contains_key(&s) && !matches!(p, P::Sl(_)) {
                            return false;
                        }
                    }
                }
                Return => {
                    if (0..val.num_children()).any(|i| cx.lat(val.child(i)) != P::No) {
                        return false;
                    }
                }
                _ => {}
            }
            if is_load(op) || is_store(op) {
                let pi = if is_load(op) { 0 } else { 1 };
                if let P::Fk(o) = cx.lat(val.child(pi)) {
                    let m = val.memory().unwrap();
                    let eff = o + m.offset as i64;
                    let w = width_bytes(m.access_width);
                    let ty = if is_load(op) { val.ty() } else { cx.proc.ty(val.child(0)) };
                    match cell_of(eff) {
                        Some(c) if c < n => {
                            let sub = (eff % 8) as usize;
                            accessed.set(c);
                            if sub + w > 8 || matches!(ty, Type::Float | Type::V128) || m.has_fence() || (ty == Type::Double && sub != 0) || (ty == Type::Int64 && sub != 0) {
                                pinned.set(c);
                                if sub + w > 8 && c + 1 < n {
                                    pinned.set(c + 1);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            if is_atom(op) || matches!(op, MemoryMove) || is_memory_fill(op) {
                if (0..val.num_children()).any(|i| is_frame(cx.lat(val.child(i)))) {
                    return false;
                }
            }
        }
    }
    let mut prom = accessed.clone();
    prom.sub(&pinned);
    if !prom.any() {
        return false;
    }

    let range = |lo: usize| -> Bits {
        let mut b = Bits::new(n);
        for i in lo.min(n)..n {
            b.set(i);
        }
        b.and(&prom);
        b
    };
    let mut evs: HashMap<BlockId, Vec<Ev>> = HashMap::new();
    let mut term_esc: HashMap<BlockId, Bits> = HashMap::new();
    for &b in &order {
        let mut list = Vec::new();
        let vals = cx.proc.block(b).values.clone();
        let is_hot = hot.contains(&b);
        for (i, &v) in vals.iter().enumerate() {
            let val = cx.proc.value(v);
            let op = val.opcode();
            if is_load(op) || is_store(op) {
                let pi = if is_load(op) { 0 } else { 1 };
                match cx.lat(val.child(pi)) {
                    P::Fk(o) => {
                        let eff = o + val.memory().unwrap().offset as i64;
                        if let Some(c) = cell_of(eff).filter(|c| *c < n) {
                            if prom.has(c) {
                                let sub = (eff % 8) as usize;
                                if is_load(op) {
                                    list.push(Ev::Use(i, v, c, sub));
                                } else {
                                    let partial = width_bytes(val.memory().unwrap().access_width) < 8;
                                    list.push(Ev::Def(i, v, c, partial, sub));
                                }
                            }
                        } else {
                            let r = range(0);
                            let w = if is_store(op) { r.clone() } else { Bits::new(n) };
                            list.push(Ev::Esc(i, v, r, w, is_hot));
                        }
                    }
                    P::Fr(o) => {
                        let lo = cell_of(o).unwrap_or(0);
                        let r = range(lo);
                        let w = if is_store(op) { r.clone() } else { Bits::new(n) };
                        list.push(Ev::Esc(i, v, r, w, is_hot));
                    }
                    _ => {}
                }
                continue;
            }
            if !matches!(op, Check | CheckAdd | CheckSub | CheckMul | Patchpoint | CCall) {
                continue;
            }
            let mut lo: Option<usize> = None;
            let mut cells = Bits::new(n);
            let mut exact = true;
            let skip = match op {
                Check => 1,
                CheckAdd | CheckSub | CheckMul => 2,
                CCall => 1,
                _ => 0,
            };
            for k in skip.min(val.num_children())..val.num_children() {
                match cx.lat(val.child(k)) {
                    P::Fk(o) => {
                        let c = cell_of(o).unwrap_or(0);
                        lo = Some(lo.map_or(c, |x: usize| x.min(c)));
                        if c < n {
                            cells.set(c);
                        }
                    }
                    P::Fr(o) => {
                        let c = cell_of(o).unwrap_or(0);
                        lo = Some(lo.map_or(c, |x: usize| x.min(c)));
                        exact = false;
                    }
                    P::Sl(s) => {
                        if let Some(m) = cx.taint.get(&s) {
                            let c = cell_of(*m).unwrap_or(0);
                            lo = Some(lo.map_or(c, |x: usize| x.min(c)));
                            exact = false;
                        }
                    }
                    _ => {}
                }
            }
            let Some(lo) = lo else { continue };
            match op {
                Check | CheckAdd | CheckSub | CheckMul => {
                    let key = val.stackmap().and_then(|s| s.generator.as_ref()).map(gen_key);
                    if let Some(k) = key.filter(|k| hints.exits.contains_key(k)) {
                        list.push(Ev::Exit(i, v, k));
                    } else {
                        list.push(Ev::Esc(i, v, range(lo), Bits::new(n), is_hot));
                    }
                }
                Patchpoint => {
                    let key = val.stackmap().and_then(|s| s.generator.as_ref()).map(gen_key);
                    let precise = exact && key.is_some_and(|k| hints.precise_pp.contains(&k));
                    let mut r = if precise { cells.clone() } else { range(lo) };
                    r.and(&prom);
                    let terminal = i + 1 == vals.len();
                    if terminal {
                        term_esc.insert(b, r.clone());
                    }
                    list.push(Ev::Esc(i, v, r.clone(), r, is_hot));
                }
                CCall => {
                    let precise = exact && hints.precise_cc.contains(&v);
                    let mut r = if precise { cells.clone() } else { range(lo) };
                    r.and(&prom);
                    list.push(Ev::Esc(i, v, r.clone(), r, is_hot));
                }
                _ => {}
            }
        }
        evs.insert(b, list);
    }
    for (b, _) in term_esc.iter() {
        for s in cx.proc.block(*b).successor_blocks() {
            if preds.get(&s).map_or(0, |p| p.len()) != 1 {
                return false;
            }
        }
    }
    let term_in: HashMap<BlockId, Bits> = {
        let mut m = HashMap::new();
        for (b, w) in term_esc.iter() {
            for s in cx.proc.block(*b).successor_blocks() {
                m.insert(s, w.clone());
            }
        }
        m
    };

    let succs: HashMap<BlockId, Vec<BlockId>> = order.iter().map(|b| (*b, cx.proc.block(*b).successor_blocks().collect())).collect();
    let empty = Bits::new(n);

    let mut hn_in: HashMap<BlockId, Bits> = order.iter().map(|b| (*b, Bits::new(n))).collect();
    let hn_through = |list: &[Ev], mut s: Bits, rec: Option<&mut HashMap<ValueId, bool>>| -> Bits {
        let mut rec = rec;
        for e in list.iter().rev() {
            match e {
                Ev::Def(_, v, c, _, _) => {
                    if let Some(r) = rec.as_deref_mut() {
                        r.insert(*v, s.has(*c));
                    }
                    s.clear(*c);
                }
                Ev::Esc(_, _, r, w, h) => {
                    s.sub(w);
                    if *h {
                        s.or(r);
                    }
                }
                _ => {}
            }
        }
        s
    };
    loop {
        let mut changed = false;
        for &b in order.iter().rev() {
            let mut out = Bits::new(n);
            for s in &succs[&b] {
                let mut x = hn_in[s].clone();
                if let Some(w) = term_in.get(s) {
                    x.sub(w);
                }
                out.or(&x);
            }
            let inn = hn_through(&evs[&b], out, None);
            if inn != hn_in[&b] {
                hn_in.insert(b, inn);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut wt: HashMap<ValueId, bool> = HashMap::new();
    for &b in &order {
        let mut out = Bits::new(n);
        for s in &succs[&b] {
            let mut x = hn_in[s].clone();
            if let Some(w) = term_in.get(s) {
                x.sub(w);
            }
            out.or(&x);
        }
        hn_through(&evs[&b], out, Some(&mut wt));
    }

    let all = Bits::full(n);
    let mut cl_in: HashMap<BlockId, Bits> = order.iter().map(|b| (*b, all.clone())).collect();
    let cl_through = |list: &[Ev], mut s: Bits, syncs: Option<&mut HashMap<ValueId, Bits>>, extras: Option<&mut HashMap<ValueId, Bits>>| -> Bits {
        let (mut syncs, mut extras) = (syncs, extras);
        for e in list {
            match e {
                Ev::Def(_, v, c, _, _) => {
                    if wt.get(v).copied().unwrap_or(false) {
                        s.set(*c);
                    } else {
                        s.clear(*c);
                    }
                }
                Ev::Esc(_, v, r, w, _) => {
                    let mut need = r.clone();
                    need.sub(&s);
                    if let Some(m) = syncs.as_deref_mut() {
                        m.insert(*v, need);
                    }
                    s.or(r);
                    s.or(w);
                }
                Ev::Exit(_, v, _) => {
                    if let Some(m) = extras.as_deref_mut() {
                        let mut d = prom.clone();
                        d.sub(&s);
                        m.insert(*v, d);
                    }
                }
                _ => {}
            }
        }
        s
    };
    let mut rpo = order.clone();
    rpo_sort(&mut rpo, &succs, root);
    let mut cl_out: HashMap<BlockId, Bits> = order.iter().map(|b| (*b, all.clone())).collect();
    loop {
        let mut changed = false;
        for &b in &rpo {
            let mut inn = all.clone();
            if b != root {
                for p in preds.get(&b).map(|v| v.as_slice()).unwrap_or(&[]) {
                    inn.and(&cl_out[p]);
                }
            }
            let out = cl_through(&evs[&b], inn.clone(), None, None);
            cl_in.insert(b, inn);
            if out != cl_out[&b] {
                cl_out.insert(b, out);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut syncs: HashMap<ValueId, Bits> = HashMap::new();
    let mut extras: HashMap<ValueId, Bits> = HashMap::new();
    for &b in &order {
        cl_through(&evs[&b], cl_in[&b].clone(), Some(&mut syncs), Some(&mut extras));
    }

    let mut lv_in: HashMap<BlockId, Bits> = order.iter().map(|b| (*b, Bits::new(n))).collect();
    let lv_through = |list: &[Ev], mut s: Bits, reloads: Option<&mut HashMap<ValueId, Bits>>| -> Bits {
        let mut reloads = reloads;
        for e in list.iter().rev() {
            match e {
                Ev::Use(_, _, c, _) => s.set(*c),
                Ev::Def(_, _, c, partial, _) => {
                    s.clear(*c);
                    if *partial {
                        s.set(*c);
                    }
                }
                Ev::Esc(_, v, _, w, _) => {
                    let mut rl = w.clone();
                    rl.and(&s);
                    if let Some(m) = reloads.as_deref_mut() {
                        m.insert(*v, rl);
                    }
                    s.sub(w);
                    if let Some(sy) = syncs.get(v) {
                        s.or(sy);
                    }
                }
                Ev::Exit(_, v, _) => {
                    if let Some(x) = extras.get(v) {
                        s.or(x);
                    }
                }
            }
        }
        s
    };
    let lv_out = |b: BlockId, lv_in: &HashMap<BlockId, Bits>| -> Bits {
        let mut out = Bits::new(n);
        for s in &succs[&b] {
            out.or(&lv_in[s]);
        }
        out
    };
    loop {
        let mut changed = false;
        for &b in rpo.iter().rev() {
            let mut out = lv_out(b, &lv_in);
            if term_esc.contains_key(&b) {
                let last = evs[&b].last().cloned();
                if let Some(Ev::Esc(..)) = last {
                    let list = &evs[&b];
                    let (head, _) = list.split_at(list.len() - 1);
                    let mut s = out.clone();
                    if let Some(Ev::Esc(_, v, _, w, _)) = list.last() {
                        s.sub(w);
                        if let Some(sy) = syncs.get(v) {
                            s.or(sy);
                        }
                    }
                    out = s;
                    let inn = lv_through(head, out, None);
                    if inn != lv_in[&b] {
                        lv_in.insert(b, inn);
                        changed = true;
                    }
                    continue;
                }
            }
            let inn = lv_through(&evs[&b], out, None);
            if inn != lv_in[&b] {
                lv_in.insert(b, inn);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut reloads: HashMap<ValueId, Bits> = HashMap::new();
    for &b in &order {
        let out = lv_out(b, &lv_in);
        lv_through(&evs[&b], out, Some(&mut reloads));
    }

    let mut vars: Vec<Option<VariableId>> = vec![None; n];
    for c in prom.iter(n) {
        vars[c] = Some(cx.proc.add_variable(Type::Int64));
    }
    let proc = &mut *cx.proc;
    let mut edge_reloads: Vec<(BlockId, Bits)> = Vec::new();
    for &b in &order {
        let list = evs.remove(&b).unwrap_or_default();
        if list.is_empty() {
            continue;
        }
        let nvals = proc.block(b).values.len();
        let mut ins = InsertionSet::new();
        for e in &list {
            let at = e.at();
            match e {
                Ev::Use(_, v, c, sub) => {
                    let o = proc.value(*v).origin;
                    let var = vars[*c].unwrap();
                    let g = ins.insert_value(at, proc.add_get(o, var));
                    let r = extract(proc, &mut ins, at, o, *v, g, *sub);
                    proc.replace_with_identity(*v, r);
                }
                Ev::Def(_, v, c, partial, sub) => {
                    let o = proc.value(*v).origin;
                    let var = vars[*c].unwrap();
                    let nvw = merge(proc, &mut ins, at, o, *v, var, *sub);
                    let s = proc.add_set(o, var, nvw);
                    ins.insert_value(at + 1, s);
                    let keep = wt.get(v).copied().unwrap_or(false);
                    if keep && *partial {
                        let base = ins.insert_value(at + 1, proc.add_slot_base(o, slot));
                        let st = proc.add_store(Kind::new(Store), o, nvw, base, (*c * 8) as i32, HeapRange::top());
                        ins.insert_value(at + 1, st);
                    }
                    if !keep || *partial {
                        proc.replace_with_nop(*v);
                    }
                }
                Ev::Esc(_, v, _, _, _) => {
                    let o = proc.value(*v).origin;
                    if let Some(sy) = syncs.get(v) {
                        for c in sy.iter(n) {
                            let g = ins.insert_value(at, proc.add_get(o, vars[c].unwrap()));
                            let base = ins.insert_value(at, proc.add_slot_base(o, slot));
                            let st = proc.add_store(Kind::new(Store), o, g, base, (c * 8) as i32, HeapRange::top());
                            ins.insert_value(at, st);
                        }
                    }
                    let rl = reloads.get(v).cloned().unwrap_or_else(|| empty.clone());
                    if at + 1 == nvals {
                        edge_reloads.push((b, rl));
                    } else {
                        for c in rl.iter(n) {
                            let base = ins.insert_value(at + 1, proc.add_slot_base(o, slot));
                            let l = ins.insert_value(at + 1, proc.add_load(Kind::new(Load), Type::Int64, o, base, (c * 8) as i32, HeapRange::top()));
                            ins.insert_value(at + 1, proc.add_set(o, vars[c].unwrap(), l));
                        }
                    }
                }
                Ev::Exit(_, v, k) => {
                    let o = proc.value(*v).origin;
                    let Some(ex) = extras.get(v) else { continue };
                    let skip = if proc.value(*v).opcode() == Check { 1 } else { 2 };
                    let desc = &hints.exits[k];
                    let mut add = Vec::new();
                    for c in ex.iter(n) {
                        let g = ins.insert_value(at, proc.add_get(o, vars[c].unwrap()));
                        let idx = proc.value(*v).num_children() - skip;
                        proc.append_stackmap_child(*v, ConstrainedValue::new(g, ValueRep::new(ValueRepKind::ColdAny)));
                        add.push((c as u32, idx as u32));
                    }
                    desc.extra.lock().unwrap().extend(add);
                }
            }
        }
        ins.execute(proc, b);
    }
    for (b, rl) in edge_reloads {
        let ss: Vec<BlockId> = proc.block(b).successor_blocks().collect();
        for s in ss {
            let live = &lv_in[&s];
            let mut ins = InsertionSet::new();
            let o = Origin::default();
            for c in rl.iter(n) {
                let _ = live;
                let base = ins.insert_value(0, proc.add_slot_base(o, slot));
                let l = ins.insert_value(0, proc.add_load(Kind::new(Load), Type::Int64, o, base, (c * 8) as i32, HeapRange::top()));
                ins.insert_value(0, proc.add_set(o, vars[c].unwrap(), l));
            }
            ins.execute(proc, s);
        }
    }
    true
}

fn rpo_sort(order: &mut Vec<BlockId>, succs: &HashMap<BlockId, Vec<BlockId>>, root: BlockId) {
    let mut seen = HashSet::new();
    let mut post = Vec::new();
    let mut stack = vec![(root, 0usize)];
    seen.insert(root);
    while let Some((b, i)) = stack.pop() {
        let ss = &succs[&b];
        if i < ss.len() {
            stack.push((b, i + 1));
            let s = ss[i];
            if seen.insert(s) {
                stack.push((s, 0));
            }
        } else {
            post.push(b);
        }
    }
    post.reverse();
    *order = post;
}

fn width_bytes(w: Width) -> usize {
    match w {
        Width::W8 => 1,
        Width::W16 => 2,
        Width::W32 => 4,
        Width::W64 => 8,
        Width::W128 => 16,
    }
}

fn k32(proc: &mut Procedure, ins: &mut InsertionSet, at: usize, o: Origin, x: i32) -> ValueId {
    ins.insert_value(at, proc.add_const32(o, x))
}

fn k64(proc: &mut Procedure, ins: &mut InsertionSet, at: usize, o: Origin, x: i64) -> ValueId {
    ins.insert_value(at, proc.add_const64(o, x))
}

fn op(proc: &mut Procedure, ins: &mut InsertionSet, at: usize, o: Origin, k: Opcode, ty: Type, ch: &[ValueId]) -> ValueId {
    ins.insert_value(at, proc.new_typed_value(Kind::new(k), ty, o, ch))
}

fn extract(proc: &mut Procedure, ins: &mut InsertionSet, at: usize, o: Origin, v: ValueId, g: ValueId, sub: usize) -> ValueId {
    let val = proc.value(v);
    let opc = val.opcode();
    let ty = val.ty();
    let w = width_bytes(val.memory().unwrap().access_width);
    if w == 8 {
        return if ty == Type::Double { op(proc, ins, at, o, BitwiseCast, Type::Double, &[g]) } else { g };
    }
    let sh = if sub > 0 {
        let k = k32(proc, ins, at, o, (sub * 8) as i32);
        op(proc, ins, at, o, ZShr, Type::Int64, &[g, k])
    } else {
        g
    };
    let t = op(proc, ins, at, o, Trunc, Type::Int32, &[sh]);
    match (opc, w) {
        (Load, 4) => t,
        (Load8Z, _) => {
            let m = k32(proc, ins, at, o, 0xff);
            op(proc, ins, at, o, BitAnd, Type::Int32, &[t, m])
        }
        (Load8S, _) => op(proc, ins, at, o, SExt8, Type::Int32, &[t]),
        (Load16Z, _) => {
            let m = k32(proc, ins, at, o, 0xffff);
            op(proc, ins, at, o, BitAnd, Type::Int32, &[t, m])
        }
        (Load16S, _) => op(proc, ins, at, o, SExt16, Type::Int32, &[t]),
        _ => t,
    }
}

fn merge(proc: &mut Procedure, ins: &mut InsertionSet, at: usize, o: Origin, v: ValueId, var: VariableId, sub: usize) -> ValueId {
    let val = proc.value(v);
    let x = val.child(0);
    let w = width_bytes(val.memory().unwrap().access_width);
    let xty = proc.ty(x);
    if w == 8 {
        return if xty == Type::Double { op(proc, ins, at, o, BitwiseCast, Type::Int64, &[x]) } else { x };
    }
    let mask: u64 = if w == 4 { 0xffff_ffff } else if w == 2 { 0xffff } else { 0xff };
    let g = ins.insert_value(at, proc.add_get(o, var));
    let keep = k64(proc, ins, at, o, !(mask << (sub * 8)) as i64);
    let kept = op(proc, ins, at, o, BitAnd, Type::Int64, &[g, keep]);
    let x64 = if xty == Type::Int64 { x } else { op(proc, ins, at, o, ZExt32, Type::Int64, &[x]) };
    let km = k64(proc, ins, at, o, mask as i64);
    let xm = op(proc, ins, at, o, BitAnd, Type::Int64, &[x64, km]);
    let xs = if sub > 0 {
        let k = k32(proc, ins, at, o, (sub * 8) as i32);
        op(proc, ins, at, o, Shl, Type::Int64, &[xm, k])
    } else {
        xm
    };
    op(proc, ins, at, o, BitOr, Type::Int64, &[kept, xs])
}
