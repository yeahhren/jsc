use crate::ssa::exit_profile::ExitKind;
use super::ir::*;
use crate::plan::{local_of, Plan, FN_SID, HINT_NUM};
use crate::SiteAddrs;
use overture_engine::bytecode::{FuncCode, Op};
use overture_engine::object::ClosureKind;
use overture_engine::value::{EMPTY_BITS, NULL_BITS, TAG_SHIFT, T_BOOL, UNDEFINED_BITS};
use overture_air::fx::{HashMap, HashSet};

pub struct Builder<'a> {
    code: &'a FuncCode,
    plan: &'a Plan,
    sites: &'a SiteAddrs,
    g: Graph,
    blocks: HashMap<usize, BlockId>,
    cur: BlockId,
    locals: Vec<Edge>,
    stack: Vec<Edge>,
    nl: usize,
    force: bool,
    consts: HashMap<u64, NodeId>,
    args: HashMap<u32, NodeId>,
    rank: Vec<(usize, usize, usize)>,
    pending: Vec<usize>,
    shapes: HashMap<NodeId, (u64, bool, NodeId)>,
    env_cells: HashMap<u32, (Edge, usize, usize)>,
    env_num: overture_air::fx::HashSet<(NodeId, u32, u32)>,
    fields: HashMap<(NodeId, u32), NodeId>,
    inline_props: bool,
    props_base: bool,
    spec: bool,
    exits: crate::ssa::exit_profile::QueryableExitProfile,
    nospec_locals: HashSet<usize>,
    live: Vec<Vec<u64>>,
}

pub struct Snap {
    pub shape: u64,
    pub kind: u32,
    pub idx: u32,
    pub holder: u64,
    pub hshape: u64,
}

pub fn snap(fb: &crate::Feedback, site: u64) -> Option<Snap> {
    if site == 0 {
        return None;
    }
    let a = fb.prop(site as usize);
    if a.shape == 0 {
        return None;
    }
    Some(Snap { shape: a.shape as u64, kind: a.kind, idx: a.idx, holder: a.holder as u64, hshape: a.hshape as u64 })
}

type R<T> = Result<T, String>;

fn unsupported<T>(what: impl std::fmt::Display) -> R<T> {
    Err(format!("unsupported: {what}"))
}

pub fn literal_width(code: &FuncCode, plan: &Plan, pc: usize) -> usize {
    let d = plan.depth[pc];
    let mut n = 0;
    for k in pc + 1..code.ops.len() {
        if plan.depth[k] >= 0 && plan.depth[k] <= d {
            break;
        }
        if matches!(code.ops[k], Op::InitProp(_)) && plan.depth[k] == d + 2 {
            n += 1;
        }
    }
    n.min(64)
}


fn live_in(code: &FuncCode, plan: &Plan) -> Vec<Vec<u64>> {
    let n = code.ops.len();
    let nl = plan.locals.len();
    let words = nl.div_ceil(64).max(1);
    let mut uses = vec![Vec::new(); n];
    let mut defs = vec![Vec::new(); n];
    let mut succ = vec![Vec::new(); n];
    for pc in 0..n {
        let op = &code.ops[pc];
        match op {
            Op::GetVar(h, s) => {
                if let Some(l) = local_of(plan, pc, *h, *s) {
                    uses[pc].push(l);
                }
            }
            Op::SetVar(h, s) | Op::InitVar(h, s) | Op::BindThis(h, s) => {
                if let Some(l) = local_of(plan, pc, *h, *s) {
                    defs[pc].push(l);
                }
            }
            Op::PushScope(_) => {
                for l in 0..nl {
                    if plan.locals[l].sid == pc {
                        defs[pc].push(l);
                    }
                }
            }
            _ => {}
        }
        if let Some(t) = crate::plan::target_of(op) {
            succ[pc].push(t as usize);
        }
        if !matches!(op, Op::Return | Op::Throw | Op::Jump(_)) && pc + 1 < n {
            succ[pc].push(pc + 1);
        }
        if let Some(ts) = plan.try_at.get(pc).copied().flatten() {
            if let Op::TryStart(t) = code.ops[ts] {
                succ[pc].push(t as usize);
            }
        }
    }
    let mut live = vec![vec![0u64; words]; n];
    let mut changed = true;
    while changed {
        changed = false;
        for pc in (0..n).rev() {
            let mut out = vec![0u64; words];
            for &s in &succ[pc] {
                if s < n {
                    for w in 0..words {
                        out[w] |= live[s][w];
                    }
                }
            }
            for &l in &defs[pc] {
                out[l / 64] &= !(1u64 << (l % 64));
            }
            for &l in &uses[pc] {
                out[l / 64] |= 1u64 << (l % 64);
            }
            if out != live[pc] {
                live[pc] = out;
                changed = true;
            }
        }
    }
    live
}

pub fn build(code: &FuncCode, plan: &Plan, sites: &SiteAddrs, osr: Option<usize>, exits: crate::ssa::exit_profile::QueryableExitProfile) -> R<Graph> {
    if plan.env_mode {
        return unsupported("env mode");
    }
    if matches!(code.kind, ClosureKind::DerivedConstructor) || code.args_slot.is_some() || code.has_fields {
        return unsupported("function kind");
    }
    if code.ops.len() > 20000 {
        return unsupported("too large");
    }
    let mut rank = Vec::with_capacity(code.ops.len());
    let (mut c, mut gl, mut p) = (0, 0, 0);
    for op in &code.ops {
        rank.push((c, gl, p));
        match op {
            Op::Call(_) => c += 1,
            Op::GetGlobal(_) => gl += 1,
            op if op.prop_site() => p += 1,
            _ => {}
        }
    }
    let mut g = Graph::new();
    g.osr = osr.map(|p| p as u32);
    g.length_idx =
        code.strs.iter().position(|s| s.units().iter().copied().eq("length".encode_utf16())).map(|i| i as u32);
    let entry = g.entry;
    let mut b = Builder {
        code,
        plan,
        sites,
        g,
        blocks: HashMap::default(),
        cur: entry,
        locals: Vec::new(),
        stack: Vec::new(),
        nl: plan.locals.len(),
        force: overture_base::options().ssa_force_exit > 0,
        consts: HashMap::default(),
        args: HashMap::default(),
        rank,
        pending: Vec::new(),
        shapes: HashMap::default(),
        env_cells: HashMap::default(),
        env_num: overture_air::fx::HashSet::default(),
        fields: HashMap::default(),
        inline_props: overture_base::options().ssa_spec && crate::layout().is_some(),
        props_base: overture_base::options().ssa_spec && crate::layout().is_some(),
        spec: overture_base::options().ssa_spec,
        nospec_locals: HashSet::default(),
        live: if overture_base::options().ssa_live { live_in(code, plan) } else { Vec::new() },
        exits,
    };
    for dp in b.exits.pcs(&[ExitKind::Overflow, ExitKind::InadequateCoverage]) {
        let dp = dp as usize;
        if let Some(Op::GetVar(h, s) | Op::SetVar(h, s) | Op::InitVar(h, s)) = code.ops.get(dp) {
            if let Some(l) = local_of(plan, dp, *h, *s) {
                b.nospec_locals.insert(l);
            }
        }
    }
    b.consts.insert(UNDEFINED_BITS, b.g.undef);
    b.run()?;
    Ok(b.g)
}

impl<'a> Builder<'a> {
    fn konst(&mut self, bits: u64) -> Edge {
        if let Some(n) = self.consts.get(&bits) {
            return Edge::of(*n);
        }
        let n = self.g.add_node(self.g.entry, Kind::Const(bits), vec![], 0);
        self.consts.insert(bits, n);
        Edge::of(n)
    }

    fn arg(&mut self, i: u32) -> Edge {
        if let Some(n) = self.args.get(&i) {
            return Edge::of(*n);
        }
        let n = self.g.add_node(self.g.entry, Kind::Arg(i), vec![], 0);
        self.args.insert(i, n);
        Edge::of(n)
    }

    fn live_at(&self, pc: usize, l: usize) -> bool {
        match self.live.get(pc) {
            Some(w) => w[l / 64] >> (l % 64) & 1 == 1,
            None => true,
        }
    }

    fn live_locals(&self, pc: usize) -> Vec<Edge> {
        let undef = Edge::of(self.g.undef);
        (0..self.nl).map(|l| if self.live_at(pc, l) { self.locals[l] } else { undef }).collect()
    }

    fn state(&mut self, pc: usize) -> FsId {
        let mut slots = self.live_locals(pc);
        slots.extend(self.stack.iter().copied());
        self.g.add_state(pc as u32, self.nl, slots)
    }

    fn catch_state(&mut self, pc: usize) -> Option<FsId> {
        let ts = self.plan.try_at.get(pc).copied().flatten()?;
        let Op::TryStart(t) = self.code.ops[ts] else { return None };
        let t = t as usize;
        let d = self.plan.depth[ts].max(0) as usize;
        let scopes = &self.plan.scopes[t];
        let undef = Edge::of(self.g.undef);
        let mut slots: Vec<Edge> = (0..self.nl)
            .map(|l| if scopes.contains(&self.plan.locals[l].sid) && self.live_at(t, l) { self.locals[l] } else { undef })
            .collect();
        slots.extend(self.stack[..d.min(self.stack.len())].iter().copied());
        slots.push(Edge::of(self.g.exc));
        Some(self.g.add_state(t as u32, self.nl, slots))
    }

    fn emit(&mut self, pc: usize, kind: Kind, kids: Vec<Edge>) -> NodeId {
        if (kind.writes_heap() || kind.may_throw()) && !matches!(kind, Kind::SetEnvVar(..)) {
            self.env_num.clear();
            self.shapes.clear();
            self.fields.clear();
        }
        let throws = kind.may_throw() && kind != Kind::Tick;
        let int_spec = self.spec
            && overture_base::options().ssa_int
            && !self.exits.has_exit_site_at(pc as u32, ExitKind::Overflow)
            && matches!(kind, Kind::Binop(0..=2) | Kind::NumBinop(0..=2) | Kind::Unop(5) | Kind::Unop(6));
        let exits = kind.exits() || int_spec;
        let operands = if int_spec && !kind.exits() { kids.clone() } else { Vec::new() };
        let n = self.g.add_node(self.cur, kind, kids, pc as u32);
        if throws {
            self.g.nodes[n.idx()].cfs = self.catch_state(pc);
        }
        if exits {
            let base = self.stack.len();
            self.stack.extend(operands);
            let f = self.state(pc);
            self.stack.truncate(base);
            self.g.nodes[n.idx()].fs = Some(f);
        }
        n
    }

    fn push(&mut self, n: NodeId) {
        self.stack.push(Edge::of(n));
    }

    fn pop(&mut self) -> R<Edge> {
        self.stack.pop().ok_or_else(|| "stack underflow".to_string())
    }

    fn popn(&mut self, k: usize) -> R<Vec<Edge>> {
        if self.stack.len() < k {
            return Err("stack underflow".into());
        }
        Ok(self.stack.split_off(self.stack.len() - k))
    }

    fn peek(&self, k: usize) -> Edge {
        self.stack[self.stack.len() - 1 - k]
    }

    fn target_args(&self, t: usize) -> R<Vec<Edge>> {
        let d = self.plan.depth.get(t).copied().unwrap_or(-1);
        if d < 0 || d as usize != self.stack.len() {
            return Err(format!("depth mismatch at jump to {t}: {} vs {d}", self.stack.len()));
        }
        let mut v = self.live_locals(t);
        v.extend(self.stack.iter().copied());
        Ok(v)
    }

    fn target(&mut self, t: usize) -> R<Target> {
        let block = *self.blocks.get(&t).ok_or_else(|| format!("no block at {t}"))?;
        let args = self.target_args(t)?;
        self.pending.push(t);
        Ok(Target { block, args })
    }

    fn finish(&mut self, term: Term) {
        self.g.blocks[self.cur.idx()].term = term;
    }

    fn known_nonempty(&self, e: Edge) -> bool {
        match self.g.kind(e.node()) {
            Kind::Param => false,
            Kind::Const(b) => *b != EMPTY_BITS,
            _ => true,
        }
    }

    fn known_number(&self, e: Edge) -> bool {
        self.g.ty(e.node()).within(SpecType::NUMBER)
    }

    fn run(&mut self) -> R<()> {
        let code = self.code;
        let plan = self.plan;
        let n = code.ops.len();
        for pc in 0..n {
            if plan.leaders[pc] && plan.depth[pc] >= 0 {
                let blk = self.g.add_block(Some(pc as u32));
                let mut slots = Vec::new();
                for _ in 0..self.nl + plan.depth[pc] as usize {
                    slots.push(Edge::of(self.g.add_param(blk)));
                }
                let f = self.g.add_state(pc as u32, self.nl, slots);
                self.g.entry_states.insert(blk, f);
                self.blocks.insert(pc, blk);
            }
        }
        let entry = self.g.entry;
        self.cur = entry;
        let undef = Edge::of(self.g.undef);
        self.locals = vec![undef; self.nl];
        self.stack.clear();
        if let Some(opc) = self.g.osr {
            let opc = opc as usize;
            self.spec = overture_base::options().ssa_spec && !self.denied(opc as u32);
            if opc >= n || !plan.leaders[opc] || plan.depth[opc] < 0 || plan.try_at.get(opc).copied().flatten().is_some() {
                return unsupported("osr pc");
            }
            for l in 0..self.nl {
                let v = self.emit(opc, Kind::OsrLoad(l as u32), vec![]);
                self.locals[l] = if self.live_at(opc, l) { Edge::of(v) } else { Edge::of(self.g.undef) };
            }
            for s in 0..plan.depth[opc] as usize {
                let v = self.emit(opc, Kind::OsrLoad((self.nl + s) as u32), vec![]);
                self.push(v);
            }
            if let Some(da) = plan.entry_da.get(&opc).cloned() {
                let ints = overture_base::options().ssa_int && !self.exits.has_exit_site_at(opc as u32, ExitKind::Overflow);
                for l in 0..self.nl {
                    if self.spec_local(l) && self.live_at(opc, l) && da.get(l / 64).is_some_and(|w| w >> (l % 64) & 1 == 1) {
                        let v = self.locals[l];
                        if ints && plan.int_class.get(l).copied().unwrap_or(false) {
                            let r = Edge::of(self.emit(opc, Kind::CheckInt, vec![v]));
                            self.locals[l] = r;
                        } else {
                            self.check_num(opc, v);
                        }
                    }
                }
            }
            let t = self.target(opc)?;
            self.finish(Term::Jump(t));
            return self.drain();
        }
        for l in 0..self.nl {
            if plan.locals[l].sid == FN_SID && plan.locals[l].tdz {
                self.locals[l] = self.konst(EMPTY_BITS);
            }
        }
        let specials: [(Option<u32>, u8); 5] = [
            (code.this_slot, 0),
            (code.new_target_slot, 1),
            (code.func_slot, 2),
            (code.self_slot, 2),
            (code.home_slot, 3),
        ];
        for (slot, kind) in specials {
            if let Some(s) = slot {
                let l = plan.base[&FN_SID] + s as usize;
                let v = self.emit(0, Kind::Special(kind), vec![]);
                self.locals[l] = Edge::of(v);
            }
        }
        let t = self.target(0)?;
        self.finish(Term::Jump(t));
        self.drain()
    }

    fn drain(&mut self) -> R<()> {
        let plan = self.plan;
        let n = self.code.ops.len();
        let mut done = overture_air::fx::HashSet::default();
        while let Some(s) = self.pending.pop() {
            if !done.insert(s) {
                continue;
            }
            let blk = self.blocks[&s];
            self.cur = blk;
            self.shapes.clear();
            self.fields.clear();
            self.env_num.clear();
            let params = self.g.blocks[blk.idx()].params.clone();
            self.locals = params[..self.nl].iter().map(|p| Edge::of(*p)).collect();
            self.stack = params[self.nl..].iter().map(|p| Edge::of(*p)).collect();
            let mut pc = s;
            loop {
                if pc >= n {
                    return Err("fell off the end".into());
                }
                if pc != s && plan.leaders[pc] {
                    let t = self.target(pc)?;
                    self.finish(Term::Jump(t));
                    break;
                }
                if self.op(pc)? {
                    break;
                }
                pc += 1;
            }
        }
        self.g.remove_unreachable();
        for b in self.g.live_blocks() {
            if let Term::Jump(t) = &self.g.blocks[b.idx()].term {
                let tb = t.block;
                if let (Some(a), Some(c)) = (self.g.blocks[b.idx()].pc, self.g.blocks[tb.idx()].pc) {
                    if c <= a {
                        self.g.blocks[tb.idx()].loop_head = true;
                    }
                }
            }
        }
        Ok(())
    }

    fn fall(&mut self, pc: usize, cond: NodeId, slow: Target) -> R<bool> {
        if self.plan.leaders.get(pc + 1).copied().unwrap_or(false) {
            let ft = self.target(pc + 1)?;
            self.finish(Term::Branch { cond: Edge::of(cond), t: ft, f: slow });
            return Ok(true);
        }
        let cont = self.g.add_block(Some(pc as u32 + 1));
        self.finish(Term::Branch { cond: Edge::of(cond), t: Target { block: cont, args: Vec::new() }, f: slow });
        self.cur = cont;
        self.shapes.clear();
        self.fields.clear();
        self.env_num.clear();
        Ok(false)
    }

    fn exit_here(&mut self, pc: usize) {
        let f = self.state(pc);
        self.finish(Term::Exit(f));
    }

    fn check_empty(&mut self, pc: usize, v: Edge) -> bool {
        if self.known_nonempty(v) {
            return false;
        }
        if self.g.konst(v.node()) == Some(EMPTY_BITS) {
            self.exit_here(pc);
            return true;
        }
        self.emit(pc, Kind::CheckNotEmpty, vec![v]);
        false
    }

    fn refine(&mut self, v: Edge, r: Edge) {
        for e in self.locals.iter_mut().chain(self.stack.iter_mut()) {
            if e.node() == v.node() {
                *e = r;
            }
        }
    }

    fn check_shape(&mut self, pc: usize, v: Edge, shape: u64, named: bool) -> Edge {
        if let Some(&(s, nm, r)) = self.shapes.get(&v.node()) {
            if s == shape && (nm == named || !nm) {
                let r = Edge::of(r);
                self.refine(v, r);
                return r;
            }
        }
        let r = self.emit(pc, Kind::CheckShape { shape, named }, vec![v]);
        self.shapes.insert(v.node(), (shape, named, r));
        self.shapes.insert(r, (shape, named, r));
        let r = Edge::of(r);
        self.refine(v, r);
        r
    }

    fn prop_read(&mut self, pc: usize, idx: u32, site: u64) -> bool {
        if !self.inline_props {
            return false;
        }
        if self.g.length_idx == Some(idx) {
            let o = self.peek(0);
            let key = (o.node(), u32::MAX);
            let v = match self.fields.get(&key).copied() {
                Some(v) => v,
                None => {
                    let v = self.emit(pc, Kind::GetLength, vec![o]);
                    self.fields.insert(key, v);
                    v
                }
            };
            self.stack.pop();
            self.push(v);
            return true;
        }
        if overture_base::options().ssa_dump.iter().any(|d| d == "snap") {
            if site != 0 {
                let c = self.sites.fb.prop(site as usize);
                eprintln!(
                    "snap pc={pc} site={site:#x} shape={:#x} kind={} idx={} inline={} poly={:#x} ents={:?}",
                    c.shape, c.kind, c.idx, self.inline_props, c.poly, self.sites.fb.poly(site as usize)
                );
            }
        }
        if self.polymorphic(site) {
            return false;
        }
        let Some(s) = snap(&self.sites.fb, site) else { return false };
        if s.kind != overture_engine::fast_ic::KIND_OWN_READ && s.kind != overture_engine::fast_ic::KIND_PROTO_READ {
            return false;
        }
        let o = self.peek(0);
        let o2 = self.check_shape(pc, o, s.shape, true);
        let own = s.kind == overture_engine::fast_ic::KIND_OWN_READ;
        let key = (o2.node(), s.idx);
        let v = match self.fields.get(&key).copied().filter(|_| own) {
            Some(v) => v,
            None => {
                let (holder, hshape) = if own { (0, 0) } else { (s.holder, s.hshape) };
                let v = self.emit(pc, Kind::GetByOffset { idx: s.idx, holder, hshape, num: false }, vec![o2]);
                if own {
                    self.fields.insert(key, v);
                }
                v
            }
        };
        self.stack.pop();
        self.push(v);
        true
    }

    fn prop_write(&mut self, pc: usize, idx: u32, site: u64) -> bool {
        if !self.inline_props || self.g.length_idx == Some(idx) {
            return false;
        }
        if self.polymorphic(site) {
            return false;
        }
        let Some(s) = snap(&self.sites.fb, site) else { return false };
        if s.kind != overture_engine::fast_ic::KIND_OWN_WRITE {
            return false;
        }
        let o = self.peek(1);
        let o2 = self.check_shape(pc, o, s.shape, false);
        let v = self.peek(0);
        let boxed = !self
            .g
            .ty(v.node())
            .within(SpecType(SpecType::NUMBER.0 | SpecType::BOOL.0 | SpecType::UNDEFINED.0 | SpecType::NULL.0));
        let r2 = self.obj_root(o2.node());
        let old_num = self
            .fields
            .iter()
            .any(|(k, f)| k.1 == s.idx && self.obj_root(k.0) == r2 && self.g.ty(*f).within(SpecType::NUMBER));
        self.emit(pc, Kind::PutByOffset { idx: s.idx, boxed, old_num }, vec![o2, v]);
        self.fields.retain(|k, _| k.1 != s.idx);
        self.fields.insert((o2.node(), s.idx), v.node());
        self.stack.pop();
        self.stack.pop();
        self.stack.push(v);
        true
    }

    fn math_intrinsic(&self, argc: u32) -> Option<(i64, u64)> {
        if !overture_base::options().opt_tni || !(argc == 1 || argc == 2) {
            return None;
        }
        let f = self.peek(argc as usize + 1).node();
        let fpc = self.g.nodes[f.idx()].pc as usize;
        let ops = &self.code.ops;
        let (Some(Op::GetProp(s)), Some(Op::Dup)) = (ops.get(fpc), fpc.checked_sub(1).and_then(|q| ops.get(q))) else { return None };
        let Some(Op::GetGlobal(g)) = fpc.checked_sub(2).and_then(|q| ops.get(q)) else { return None };
        if self.code.strs.get(*g as usize)?.units().as_ref() != "Math".encode_utf16().collect::<Vec<u16>>().as_slice() {
            return None;
        }
        let name = self.code.strs.get(*s as usize)?.units().to_vec();
        let mut found = None;
        for id in overture_engine::tni::candidates(&name, argc) {
            if overture_engine::tni::decl(id).holder != overture_engine::tni::Holder::Math {
                continue;
            }
            if let Some((k, w)) = overture_engine::tni::intrinsic(id) {
                found = Some((k as i64, w));
            }
        }
        let (id, w) = found?;
        let ok = if argc == 1 { matches!(id, 1..=5 | 8..=12 | 16 | 17 | 40..=55) } else { matches!(id, 6 | 7 | 13..=15 | 60) };
        (ok && w != 0).then_some((id, w))
    }

    fn polymorphic(&self, site: u64) -> bool {
        site != 0 && crate::ssa::lower::shape_count(self.sites.fb.peek_prop(site as usize), self.sites.fb.poly(site as usize)) > 1
    }

    fn denied(&self, pc: u32) -> bool {
        self.exits.has_any_exit_site_at(pc, &[ExitKind::Overflow, ExitKind::InadequateCoverage])
    }

    fn unreached(&self, pc: usize, site: u64) -> bool {
        let o = overture_base::options();
        if self.g.osr.is_none() || !o.ssa_unreached || site == 0 || self.exits.has_exit_site_at(pc as u32, ExitKind::InadequateCoverage) {
            return false;
        }
        let c = self.sites.fb.call(site as usize);
        c.obj == 0 && c.nobj == 0 && c.ff == 0
    }

    fn spec_local(&self, l: usize) -> bool {
        self.plan.spec && self.spec && !self.nospec_locals.contains(&l) && self.plan.spec_class.get(l).copied().unwrap_or(false)
    }

    fn obj_root(&self, mut n: NodeId) -> NodeId {
        while matches!(self.g.kind(n), Kind::CheckShape { .. }) {
            n = self.g.nodes[n.idx()].kids[0].node();
        }
        n
    }

    fn check_num(&mut self, pc: usize, v: Edge) {
        if self.known_number(v) {
            return;
        }
        let vn = v.node();
        if self.g.nodes[vn.idx()].block == self.cur {
            if let Kind::GetByOffset { num, .. } = &mut self.g.nodes[vn.idx()].kind {
                *num = true;
                self.g.nodes[vn.idx()].ty = SpecType::NUMBER;
                return;
            }
            let vpc = self.g.nodes[vn.idx()].pc;
            if let Kind::GetEnvVar(h, s, false) = self.g.nodes[vn.idx()].kind {
                if !self.denied(vpc) {
                    self.g.nodes[vn.idx()].kind = Kind::GetEnvVar(h, s, true);
                    self.g.nodes[vn.idx()].ty = SpecType::NUMBER;
                    let addr = self.g.nodes[vn.idx()].kids[0].node();
                    let cell = self.g.nodes[addr.idx()].kids[0].node();
                    self.env_num.insert((cell, h, s));
                    return;
                }
            }
        }
        let int = overture_base::options().ssa_int
            && self.spec
            && !self.exits.has_exit_site_at(pc as u32, ExitKind::Overflow)
            && matches!(self.g.kind(vn), Kind::Arg(_) | Kind::OsrLoad(_));
        let r = Edge::of(self.emit(pc, if int { Kind::CheckInt } else { Kind::CheckNum }, vec![v]));
        for e in self.locals.iter_mut().chain(self.stack.iter_mut()) {
            if e.node() == v.node() {
                *e = r;
            }
        }
        for f in self.fields.values_mut() {
            if *f == v.node() {
                *f = r.node();
            }
        }
    }

    fn hint_num(&self, pc: usize) -> bool {
        self.spec
            && self.sites.hints.get(pc).is_some_and(|h| *h & HINT_NUM != 0 && *h & crate::plan::HINT_OTHER == 0)
    }

    fn site(&self, v: &[usize], k: usize, what: &str) -> R<u64> {
        v.get(k).map(|a| *a as u64).ok_or_else(|| format!("{what} site missing"))
    }

    fn force_point(&mut self, pc: usize, op: &Op) {
        if !self.force {
            return;
        }
        let interesting = matches!(
            op,
            Op::Call(_)
                | Op::New(_)
                | Op::GetProp(_)
                | Op::SetProp(_)
                | Op::GetElem
                | Op::SetElem
                | Op::GetGlobal(_)
                | Op::Return
                | Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Lt
                | Op::Le
                | Op::Gt
                | Op::Ge
                | Op::StrictEq
                | Op::SetVar(..)
                | Op::InitVar(..)
                | Op::JumpIfFalse(_)
                | Op::JumpIfTrue(_)
        ) || matches!(op, Op::Jump(t) if (*t as usize) <= pc);
        if interesting {
            self.emit(pc, Kind::ForcePoint, vec![]);
        }
    }

    fn binop_code(op: &Op) -> Option<u8> {
        Some(match op {
            Op::Add => 0,
            Op::Sub => 1,
            Op::Mul => 2,
            Op::Div => 3,
            Op::Mod => 4,
            Op::Exp => 5,
            Op::BitAnd => 6,
            Op::BitOr => 7,
            Op::BitXor => 8,
            Op::Shl => 9,
            Op::Shr => 10,
            Op::UShr => 11,
            _ => return None,
        })
    }

    fn typeof_is(&mut self, pc: usize, ne: bool) -> bool {
        if self.stack.len() < 2 {
            return false;
        }
        let (a, b) = (self.peek(1).node(), self.peek(0).node());
        let pick = |t: NodeId, s: NodeId, g: &Graph| match (g.kind(t), g.kind(s)) {
            (Kind::Unop(4), Kind::Str(i)) => Some((g.node(t).kids[0], *i)),
            _ => None,
        };
        let Some((x, idx)) = pick(a, b, &self.g).or_else(|| pick(b, a, &self.g)) else { return false };
        let lit = self.code.strs[idx as usize].units();
        let names = ["undefined", "number", "string", "boolean", "symbol", "bigint", "object", "function"];
        let class = names.iter().position(|s| lit.len() == s.len() && lit.iter().zip(s.bytes()).all(|(u, b)| *u == b as u16)).unwrap_or(8) as u8;
        self.stack.truncate(self.stack.len() - 2);
        let r = self.emit(pc, Kind::TypeofIs(idx, class, ne), vec![x]);
        self.push(r);
        true
    }

    fn cmp_code(op: &Op) -> Option<u8> {
        Some(match op {
            Op::Eq => 0,
            Op::Ne => 1,
            Op::StrictEq => 2,
            Op::StrictNe => 3,
            Op::Lt => 4,
            Op::Le => 5,
            Op::Gt => 6,
            Op::Ge => 7,
            _ => return None,
        })
    }

    fn op(&mut self, pc: usize) -> R<bool> {
        let code = self.code;
        let plan = self.plan;
        let op = &code.ops[pc];
        let denied = self.denied(pc as u32);
        self.inline_props = self.props_base && !denied;
        self.spec = overture_base::options().ssa_spec && !denied;
        self.force_point(pc, op);
        match op {
            Op::Nop | Op::CopyScope | Op::TryEnd => {}
            Op::TryStart(_) => {
                let t = self.target(pc + 1)?;
                self.finish(Term::Jump(t));
                return Ok(true);
            }
            Op::Undefined => {
                let c = self.konst(UNDEFINED_BITS);
                self.stack.push(c);
            }
            Op::Null => {
                let c = self.konst(NULL_BITS);
                self.stack.push(c);
            }
            Op::True | Op::False => {
                let c = self.konst((T_BOOL << TAG_SHIFT) | matches!(op, Op::True) as u64);
                self.stack.push(c);
            }
            Op::Num(x) => {
                let c = self.konst(overture_engine::value::Value::Num(*x).to_bits());
                self.stack.push(c);
            }
            Op::Str(i) => {
                let v = self.emit(pc, Kind::Str(*i), vec![]);
                self.push(v);
            }
            Op::Pop => {
                self.pop()?;
            }
            Op::Dup => {
                let v = self.peek(0);
                self.stack.push(v);
            }
            Op::Dup2 => {
                let (a, b) = (self.peek(1), self.peek(0));
                self.stack.push(a);
                self.stack.push(b);
            }
            Op::Swap => {
                let n = self.stack.len();
                self.stack.swap(n - 1, n - 2);
            }
            Op::Rot3 | Op::Rot4 | Op::Bury(_) => {
                let k = match op {
                    Op::Rot3 => 2,
                    Op::Rot4 => 3,
                    Op::Bury(n) => *n as usize,
                    _ => 0,
                };
                let v = self.pop()?;
                let at = self.stack.len().checked_sub(k).ok_or("stack underflow")?;
                self.stack.insert(at, v);
            }
            Op::Pick(k) => {
                let v = self.peek(*k as usize);
                self.stack.push(v);
            }
            Op::GetArg(i) => {
                let v = self.arg(*i);
                self.stack.push(v);
            }
            Op::LoadThis => {
                let v = self.emit(pc, Kind::LoadThis, vec![]);
                self.push(v);
            }
            Op::GetVar(h, s) => match local_of(plan, pc, *h, *s) {
                Some(l) => {
                    let v = self.locals[l];
                    if plan.locals[l].tdz && self.check_empty(pc, v) {
                        return Ok(true);
                    }
                    if self.spec_local(l) {
                        let v = self.locals[l];
                        self.check_num(pc, v);
                    }
                    let v = self.locals[l];
                    self.stack.push(v);
                }
                None => {
                    let hops = match crate::plan::resolve(&plan.scopes[pc], *h) {
                        Err(x) => x,
                        Ok(_) => return Err("bad outer".into()),
                    };
                    let v = self.emit(pc, Kind::GetOuter(hops, *s), vec![]);
                    self.push(v);
                }
            },
            Op::SetVar(h, s) | Op::InitVar(h, s) => {
                let init = matches!(op, Op::InitVar(..));
                match local_of(plan, pc, *h, *s) {
                    Some(l) => {
                        if !init && plan.locals[l].tdz {
                            let old = self.locals[l];
                            if self.check_empty(pc, old) {
                                return Ok(true);
                            }
                        }
                        if self.spec_local(l) {
                            let v = self.peek(0);
                            self.check_num(pc, v);
                        }
                        let v = self.pop()?;
                        self.locals[l] = v;
                    }
                    None => {
                        if init {
                            return unsupported("outer init");
                        }
                        let hops = match crate::plan::resolve(&plan.scopes[pc], *h) {
                            Err(x) => x,
                            Ok(_) => return Err("bad outer".into()),
                        };
                        let v = self.pop()?;
                        self.emit(pc, Kind::SetOuter(hops, *s), vec![v]);
                    }
                }
            }
            Op::BindThis(h, s) => {
                let v = self.peek(0);
                match local_of(plan, pc, *h, *s) {
                    Some(l) => self.locals[l] = v,
                    None => return unsupported("outer bind"),
                }
            }
            Op::PushScope(_) => {
                for l in 0..self.nl {
                    if plan.locals[l].sid == pc {
                        self.locals[l] =
                            if plan.locals[l].tdz { self.konst(EMPTY_BITS) } else { Edge::of(self.g.undef) };
                    }
                }
            }
            Op::PopScope => {
                let sid = *plan.scopes[pc].last().ok_or("scope underflow")?;
                for l in 0..self.nl {
                    if plan.locals[l].sid == sid {
                        self.locals[l] = Edge::of(self.g.undef);
                    }
                }
            }
            Op::Closure(i) => {
                let v = self.emit(pc, Kind::Closure(*i), vec![]);
                self.push(v);
            }
            Op::NewObject => {
                let w = literal_width(code, plan, pc) as u32;
                let v = self.emit(pc, Kind::NewObject(w), vec![]);
                self.push(v);
            }
            Op::NewArray => {
                let v = self.emit(pc, Kind::NewArray, vec![]);
                self.push(v);
            }
            Op::ArrayPush | Op::ArrayPushPriv => {
                let v = self.pop()?;
                let a = self.peek(0);
                self.emit(pc, Kind::ArrayPush, vec![a, v]);
            }
            Op::InitProp(idx) => {
                let site = self.site(&self.sites.props, self.rank[pc].2, "prop")?;
                let v = self.pop()?;
                let o = self.peek(0);
                self.emit(pc, Kind::InitProp { idx: *idx, site }, vec![o, v]);
            }
            Op::GetGlobal(idx) if self.inline_props => {
                let site = self.site(&self.sites.globals, self.rank[pc].1, "global")?;
                let v = self.emit(pc, Kind::LoadGlobal { idx: *idx, site }, vec![]);
                self.push(v);
            }
            Op::GetGlobal(idx) => {
                let site = self.site(&self.sites.globals, self.rank[pc].1, "global")?;
                let v = self.emit(pc, Kind::GetGlobal { idx: *idx, site }, vec![]);
                self.push(v);
            }
            Op::SetGlobal(idx) => {
                let v = self.pop()?;
                self.emit(pc, Kind::SetGlobal(*idx), vec![v]);
            }
            Op::GetProp(idx) => {
                let site = self.site(&self.sites.props, self.rank[pc].2, "prop")?;
                if self.prop_read(pc, *idx, site) {
                    return Ok(false);
                }
                let o = self.pop()?;
                let v = self.emit(pc, Kind::GetProp { idx: *idx, site }, vec![o]);
                self.push(v);
            }
            Op::HasProp(idx) => {
                let site = self.site(&self.sites.props, self.rank[pc].2, "prop")?;
                let o = self.pop()?;
                let v = self.emit(pc, Kind::HasProp { idx: *idx, site }, vec![o]);
                self.push(v);
            }
            Op::In => {
                let site = self.site(&self.sites.props, self.rank[pc].2, "prop")?;
                let kids = self.popn(2)?;
                let v = self.emit(pc, Kind::InOp { site }, kids);
                self.push(v);
            }
            Op::InstanceOf => {
                let kids = self.popn(2)?;
                let v = self.emit(pc, Kind::InstOf, kids);
                self.push(v);
            }
            Op::SetProp(idx) => {
                let site = self.site(&self.sites.props, self.rank[pc].2, "prop")?;
                if self.prop_write(pc, *idx, site) {
                    return Ok(false);
                }
                let kids = self.popn(2)?;
                let r = self.emit(pc, Kind::SetProp { idx: *idx, site }, kids);
                self.push(r);
            }
            Op::GetElem if self.inline_props => {
                let st = self.state(pc);
                let kids = self.popn(2)?;
                let r = self.emit(pc, Kind::GetElem, kids);
                self.g.nodes[r.idx()].fs = Some(st);
                self.push(r);
            }
            Op::GetElem => {
                let kids = self.popn(2)?;
                let r = self.emit(pc, Kind::GetElem, kids);
                self.push(r);
            }
            Op::SetElem => {
                let kids = self.popn(3)?;
                let r = self.emit(pc, Kind::SetElem, kids);
                self.push(r);
            }
            Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Div
            | Op::Mod
            | Op::Exp
            | Op::BitAnd
            | Op::BitOr
            | Op::BitXor
            | Op::Shl
            | Op::Shr
            | Op::UShr => {
                let c = Self::binop_code(op).unwrap();
                let (a, b) = (self.peek(1), self.peek(0));
                let both = self.known_number(a) && self.known_number(b);
                let one = self.known_number(a) || self.known_number(b);
                let arith = self.spec && ((1..=3).contains(&c) || (c == 0 && one));
                let intop = c == 4 || (6..=11).contains(&c);
                if (c <= 3 && (both || arith || self.hint_num(pc))) || (intop && self.spec && (both || self.hint_num(pc))) {
                    self.check_num(pc, a);
                    self.check_num(pc, b);
                    let kids = self.popn(2)?;
                    let r = self.emit(pc, Kind::NumBinop(c), kids);
                    self.push(r);
                } else {
                    let kids = self.popn(2)?;
                    let r = self.emit(pc, Kind::Binop(c), kids);
                    self.push(r);
                }
            }
            Op::StrictEq | Op::StrictNe if self.typeof_is(pc, matches!(op, Op::StrictNe)) => {}
            Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne | Op::StrictEq | Op::StrictNe => {
                let c = Self::cmp_code(op).unwrap();
                let (a, b) = (self.peek(1), self.peek(0));
                let both = self.known_number(a) && self.known_number(b);
                let one = self.spec && (self.known_number(a) || self.known_number(b));
                if both || ((one || self.hint_num(pc)) && c >= 4) {
                    self.check_num(pc, a);
                    self.check_num(pc, b);
                    let kids = self.popn(2)?;
                    let r = self.emit(pc, Kind::NumCmp(c), kids);
                    self.push(r);
                } else {
                    let kids = self.popn(2)?;
                    let r = self.emit(pc, Kind::Cmp(c), kids);
                    self.push(r);
                }
            }
            Op::Neg | Op::Plus | Op::BitNot | Op::Typeof | Op::Inc | Op::Dec | Op::ToNumeric => {
                let c = match op {
                    Op::Neg => 0,
                    Op::Plus => 1,
                    Op::BitNot => 3,
                    Op::Typeof => 4,
                    Op::Inc => 5,
                    Op::Dec => 6,
                    _ => 7,
                };
                let a = self.peek(0);
                if self.spec && matches!(c, 0 | 1 | 5 | 6 | 7) {
                    self.check_num(pc, a);
                    let a = self.pop()?;
                    match c {
                        1 | 7 => self.stack.push(a),
                        _ => {
                            let (k, bits) = match c {
                                0 => (2, (-1.0f64).to_bits()),
                                5 => (0, 1.0f64.to_bits()),
                                _ => (1, 1.0f64.to_bits()),
                            };
                            let one = self.konst(bits);
                            let r = self.emit(pc, Kind::NumBinop(k), vec![a, one]);
                            self.push(r);
                        }
                    }
                    return Ok(false);
                }
                let a = self.pop()?;
                let r = self.emit(pc, Kind::Unop(c), vec![a]);
                self.push(r);
            }
            Op::Not => {
                let a = self.pop()?;
                let r = self.emit(pc, Kind::Not, vec![a]);
                self.push(r);
            }
            Op::Jump(t) => {
                let t = *t as usize;
                if t <= pc {
                    self.emit(pc, Kind::Tick, vec![]);
                }
                let tg = self.target(t)?;
                self.finish(Term::Jump(tg));
                return Ok(true);
            }
            Op::JumpIfFalse(t) | Op::JumpIfTrue(t) => {
                let c = self.pop()?;
                let cond = self.emit(pc, Kind::Truthy, vec![c]);
                let jt = self.target(*t as usize)?;
                let ft = self.target(pc + 1)?;
                let (t1, f1) = if matches!(op, Op::JumpIfTrue(_)) { (jt, ft) } else { (ft, jt) };
                self.finish(Term::Branch { cond: Edge::of(cond), t: t1, f: f1 });
                return Ok(true);
            }
            Op::JumpIfFalseKeep(t)
            | Op::JumpIfTrueKeep(t)
            | Op::JumpIfNotNullishKeep(t)
            | Op::JumpIfNotUndefinedKeep(t) => {
                let v = self.peek(0);
                let kind = match op {
                    Op::JumpIfFalseKeep(_) | Op::JumpIfTrueKeep(_) => Kind::Truthy,
                    Op::JumpIfNotNullishKeep(_) => Kind::IsNullish,
                    _ => Kind::IsUndef,
                };
                let cond = self.emit(pc, kind, vec![v]);
                let keep = self.target(*t as usize)?;
                self.pop()?;
                let fall = self.target(pc + 1)?;
                let (t1, f1) = if matches!(op, Op::JumpIfTrueKeep(_)) { (keep, fall) } else { (fall, keep) };
                self.finish(Term::Branch { cond: Edge::of(cond), t: t1, f: f1 });
                return Ok(true);
            }
            Op::Call(argc) => {
                let site = self.site(&self.sites.calls, self.rank[pc].0, "call")?;
                if self.unreached(pc, site) {
                    self.emit(pc, Kind::Reprofile, vec![]);
                    self.exit_here(pc);
                    return Ok(true);
                }
                if self.inline_props && *argc == 1 {
                    let cs = self.sites.fb.call(site as usize);
                    let (id, nobj) = (cs.intr, cs.nobj as u64);
                    let x = self.peek(0);
                    if site != 0 && (id == 30 || id == 31) && nobj != 0 {
                        self.check_num(pc, x);
                        let f = self.peek(2);
                        self.emit(pc, Kind::CheckCallee(nobj), vec![f]);
                        let this = self.peek(1);
                        let x = self.peek(0);
                        let r = if id == 30 {
                            self.emit(pc, Kind::CharCodeAt, vec![this, x])
                        } else {
                            self.emit(pc, Kind::FromCharCode, vec![x])
                        };
                        self.popn(3)?;
                        self.push(r);
                        return Ok(false);
                    }
                    if site != 0 && id == 32 && nobj != 0 && self.known_number(x) {
                        let f = self.peek(2);
                        self.emit(pc, Kind::CheckCallee(nobj), vec![f]);
                        let this = self.peek(1);
                        let x = self.peek(0);
                        let r = self.emit(pc, Kind::PushNum, vec![this, x]);
                        self.popn(3)?;
                        self.push(r);
                        return Ok(false);
                    }
                }
                if self.inline_props {
                    let known = crate::ssa::lower::intr_known(&self.sites.fb, *argc, site)
                        .map(|id| (id, self.sites.fb.call(site as usize).nobj as u64))
                        .filter(|(_, n)| *n != 0)
                        .or_else(|| self.math_intrinsic(*argc));
                    if let Some((id, nobj)) = known {
                        {
                            let f = self.peek(*argc as usize + 1);
                            self.emit(pc, Kind::CheckCallee(nobj), vec![f]);
                            let mut xs = Vec::new();
                            for k in (0..*argc as usize).rev() {
                                let a = self.peek(k);
                                self.check_num(pc, a);
                                xs.push(self.peek(k));
                            }
                            let r = self.emit(pc, Kind::Intrinsic(id as u8), xs);
                            self.popn(*argc as usize + 2)?;
                            self.push(r);
                            return Ok(false);
                        }
                    }
                }
                let kids = self.popn(*argc as usize + 2)?;
                let r = self.emit(pc, Kind::Call { argc: *argc, site }, kids);
                self.push(r);
            }
            Op::Tni(id, argc) => {
                let kids = self.popn(*argc as usize)?;
                let r = self.emit(pc, Kind::Tni(*id), kids);
                self.push(r);
            }
            Op::New(argc) => {
                let kids = self.popn(*argc as usize + 1)?;
                let r = self.emit(pc, Kind::New(*argc), kids);
                self.push(r);
            }
            Op::Return => {
                let v = self.pop()?;
                self.finish(Term::Return(v));
                return Ok(true);
            }
            Op::Throw => {
                let cfs = self.catch_state(pc);
                let v = self.pop()?;
                self.finish(Term::Throw { v, cfs });
                return Ok(true);
            }
            Op::GuardCall(tidx, argc, slow) => {
                let want = *self.sites.codes.get(*tidx as usize).ok_or("guard target missing")? as u64;
                let callee = self.peek(*argc as usize + 1);
                let s = *slow as usize;
                let site = if matches!(self.code.ops.get(s), Some(Op::Call(_))) {
                    self.sites.calls.get(self.rank[s].0).copied().unwrap_or(0) as u64
                } else {
                    0
                };
                if site != 0 {
                    self.env_cells.insert(*tidx, (callee, pc, s));
                    if self.spec {
                        self.emit(pc, Kind::CheckGuard(want, site), vec![callee]);
                        return Ok(false);
                    }
                } else {
                    self.env_cells.remove(tidx);
                }
                let cond = self.emit(pc, Kind::GuardCode(want, site), vec![callee]);
                let st = self.target(*slow as usize)?;
                return self.fall(pc, cond, st);
            }
            Op::GetVarEnv(t, h, sl) | Op::SetVarEnv(t, h, sl) => {
                let cell = match self.env_cells.get(t) {
                    Some(&(c, g, s)) if g < pc && pc < s => Edge::of(self.emit(pc, Kind::EnvCell(self.sites.calls.get(self.rank[s].0).copied().unwrap_or(0) as u64), vec![c])),
                    _ => return unsupported("env var outside guard"),
                };
                let callee = self.env_cells[t].0;
                let addr = Edge::of(self.emit(pc, Kind::EnvSlot(*h, *sl), vec![cell, callee]));
                if matches!(op, Op::GetVarEnv(..)) {
                    let v = self.emit(pc, Kind::GetEnvVar(*h, *sl, false), vec![addr]);
                    self.push(v);
                } else {
                    let v = self.peek(0);
                    let key = (cell.node(), *h, *sl);
                    let old_num = self.env_num.contains(&key);
                    self.emit(pc, Kind::SetEnvVar(*h, *sl, old_num), vec![cell, addr, v]);
                    let isnum = self.known_number(v);
                    self.env_num.retain(|k| k.2 != *sl);
                    if isnum {
                        self.env_num.insert(key);
                    }
                    self.pop()?;
                }
            }
            Op::GuardAcc(..) => return unsupported("accessor guard"),
            Op::GuardFn(tidx, slow) | Op::GuardProp(tidx, slow) => {
                let v = self.peek(0);
                let kind = if matches!(op, Op::GuardFn(..)) {
                    Kind::GuardCode(*self.sites.codes.get(*tidx as usize).ok_or("guard target missing")? as u64, 0)
                } else {
                    Kind::GuardProp(*tidx)
                };
                let cond = self.emit(pc, kind, vec![v]);
                self.pop()?;
                let st = self.target(*slow as usize)?;
                return self.fall(pc, cond, st);
            }
            Op::HofGuard(id, t) => {
                let v = self.peek(0);
                let c = self.emit(pc, Kind::HofGuard(*id), vec![v]);
                let ft = self.target(*t as usize)?;
                let tt = self.target(pc + 1)?;
                self.finish(Term::Branch { cond: Edge::of(c), t: tt, f: ft });
                return Ok(true);
            }
            Op::ForInStart => {
                let kids = self.popn(1)?;
                let it = self.emit(pc, Kind::ForInStart, kids);
                self.push(it);
            }
            Op::ForInNext(t) => {
                let kids = self.popn(1)?;
                let it = kids[0];
                let st = self.emit(pc, Kind::ForInNext, kids);
                let ft = self.target(*t as usize)?;
                self.push(it.node());
                let key = self.g.add_node(self.cur, Kind::Proj(0), vec![Edge::of(st)], pc as u32);
                self.push(key);
                let tt = self.target(pc + 1)?;
                self.finish(Term::Branch { cond: Edge::of(st), t: tt, f: ft });
                return Ok(true);
            }
            Op::HofElem(t) => {
                let kids = self.popn(2)?;
                let st = self.emit(pc, Kind::HofElem, kids);
                let p = self.g.add_node(self.cur, Kind::Proj(0), vec![Edge::of(st)], pc as u32);
                let ft = self.target(*t as usize)?;
                self.push(p);
                let tt = self.target(pc + 1)?;
                self.finish(Term::Branch { cond: Edge::of(st), t: tt, f: ft });
                return Ok(true);
            }
            Op::VecLoop(k, t) => {
                let m = (*k & 0xff) as usize;
                let r = ((*k >> 8) & 0xff) as usize;
                let kids = self.popn(m)?;
                let st = self.emit(pc, Kind::VecLoop(*k), kids);
                let mut outs = Vec::new();
                for i in 0..r {
                    outs.push(self.g.add_node(self.cur, Kind::Proj(i as u8), vec![Edge::of(st)], pc as u32));
                }
                let ft = self.target(*t as usize)?;
                for o in outs {
                    self.push(o);
                }
                let tt = self.target(pc + 1)?;
                self.finish(Term::Branch { cond: Edge::of(st), t: tt, f: ft });
                return Ok(true);
            }
            _ => match match op {
                Op::IterNextValue | Op::IterRest => Some((2, 3)),
                Op::IterNextValueAt(k) | Op::IterRestAt(k) => Some((*k as usize + 2, *k as usize + 3)),
                Op::InitFields => Some((2, 1)),
                _ => crate::plan::generic_effect(op),
            } {
                Some((pops, pushes)) => {
                    if pops > 255 || pushes > 255 {
                        return unsupported("wide generic op");
                    }
                    let kids = self.popn(pops)?;
                    let gnode =
                        self.emit(pc, Kind::Generic { pc: pc as u32, pops: pops as u8, pushes: pushes as u8 }, kids);
                    if pushes == 1 {
                        self.push(gnode);
                    } else {
                        for i in 0..pushes {
                            let p = self.g.add_node(self.cur, Kind::Proj(i as u8), vec![Edge::of(gnode)], pc as u32);
                            self.push(p);
                        }
                    }
                }
                None => return unsupported(format!("{op:?}")),
            },
        }
        Ok(false)
    }
}
