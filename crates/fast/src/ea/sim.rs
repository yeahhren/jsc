use super::facts::{Facts, GKey, Key, LKey, Site, E};
use super::prog::{name_of, Callee, Name, Prog, SiteInfo, SiteKind};
use crate::plan::{effect, local_of, target_of, Plan, FN_SID};
use overture_engine::bytecode::{FuncCode, Op, ScopeLayout};
use overture_engine::string::JsStr;
use overture_air::fx::{HashMap, HashSet};
use std::rc::Rc;

pub struct Fail;
pub type R<T> = Result<T, Fail>;

struct Inst {
    idx: usize,
    code: Rc<FuncCode>,
    plan: Rc<Plan>,
    key: Key,
    root: bool,
    str_off: u32,
    lay_off: u32,
    ctor: bool,
    argc: u32,
    sd_base: u32,
    defs: HashMap<usize, u32>,
    site: usize,
    rpc: usize,
}

#[derive(Clone, Copy)]
pub struct Prov {
    pub idx: u32,
    pub pc: u32,
    pub site: u32,
    pub rpc: u32,
}

enum RetKind {
    None,
    Real,
    Mk(GKey, bool),
}

struct Frame {
    labels: Vec<usize>,
    jumps: Vec<usize>,
    ends: Vec<usize>,
    ret: RetKind,
}

pub struct GuardFn {
    pub global: JsStr,
    pub method: Option<JsStr>,
    pub target: usize,
}

pub struct Sim<'a> {
    pub prog: &'a Prog,
    pub f: Facts,
    pub root: usize,
    pub start: usize,
    pub out: Vec<Op>,
    pub prov: Vec<Prov>,
    pub strs: Vec<JsStr>,
    pub layouts: Vec<Rc<ScopeLayout>>,
    pub targets: Vec<usize>,
    pub gfn: Vec<GuardFn>,
    pub labels: Vec<usize>,
    slots: HashMap<(GKey, Name), u32>,
    pub next_slot: u32,
    pub fn_slots0: u32,
    written: HashSet<(GKey, Name)>,
    fresh: Vec<GKey>,
    label_at: usize,
    pub allocs: u32,
    pub inlined: u32,
}

pub fn retarget(op: &mut Op, t: u32) {
    match op {
        Op::Jump(x)
        | Op::JumpIfFalse(x)
        | Op::JumpIfTrue(x)
        | Op::JumpIfFalseKeep(x)
        | Op::JumpIfTrueKeep(x)
        | Op::JumpIfNotNullishKeep(x)
        | Op::JumpIfNotUndefinedKeep(x) => *x = t,
        _ => {}
    }
}

fn defs_of(code: &FuncCode, plan: &Plan) -> HashMap<usize, u32> {
    let mut m = HashMap::default();
    for pc in 0..code.ops.len() {
        if plan.depth[pc] < 0 {
            continue;
        }
        if let Op::InitVar(h, s) | Op::SetVar(h, s) = &code.ops[pc] {
            if let Some(l) = local_of(plan, pc, *h, *s) {
                *m.entry(l).or_insert(0) += 1;
            }
        }
    }
    m
}

impl<'a> Sim<'a> {
    pub fn new(prog: &'a Prog, root: usize, start: usize) -> Sim<'a> {
        let code = &prog.all[root];
        Sim {
            prog,
            f: Facts::default(),
            root,
            start,
            out: Vec::new(),
            prov: Vec::new(),
            strs: code.strs.clone(),
            layouts: code.layouts.clone(),
            targets: Vec::new(),
            gfn: Vec::new(),
            labels: Vec::new(),
            slots: HashMap::default(),
            next_slot: 0,
            fn_slots0: code.fn_layout.names.len() as u32,
            written: HashSet::default(),
            fresh: Vec::new(),
            label_at: usize::MAX,
            allocs: 0,
            inlined: 0,
        }
    }

    fn reset(&mut self) {
        let code = &self.prog.all[self.root];
        self.out.clear();
        self.prov.clear();
        self.strs = code.strs.clone();
        self.layouts = code.layouts.clone();
        self.targets.clear();
        self.gfn.clear();
        self.slots.clear();
        self.next_slot = 0;
        self.written.clear();
        self.fresh.clear();
        self.allocs = 0;
        self.inlined = 0;
        self.f.changed = false;
        self.f.reads.clear();
    }

    pub fn solve(&mut self) -> bool {
        for _ in 0..48 {
            self.reset();
            let dbg = overture_base::log::enabled(overture_base::log::Level::Debug, "ea");
            if self.run().is_err() {
                if dbg {
                    overture_base::log::debug("ea", format_args!("ea iter fail changed={} out={} alias={:?}", self.f.changed, self.out.len(), self.f.alias));
                }
                if self.f.changed {
                    continue;
                }
                return false;
            }
            if dbg {
                overture_base::log::debug("ea", format_args!("ea iter ok changed={} out={}", self.f.changed, self.out.len()));
            }
            self.verify_reads();
            if !self.f.changed {
                return self.allocs > 0 || self.inlined > 0;
            }
        }
        false
    }

    fn verify_reads(&mut self) {
        let reads: Vec<(GKey, Name)> = self.f.reads.iter().cloned().collect();
        for (g, n) in reads {
            if !self.f.names.get(&g).is_some_and(|v| v.contains(&n)) {
                let o = self.f.origins_of(&g);
                for s in o {
                    self.f.ban(s);
                }
                self.f.changed = true;
            }
        }
    }

    fn run(&mut self) -> R<()> {
        let code = self.prog.all[self.root].clone();
        let plan = self.prog.plan(self.root).ok_or(Fail)?;
        let inst = Inst {
            idx: self.root,
            code: code.clone(),
            plan: plan.clone(),
            key: Vec::new(),
            root: true,
            str_off: 0,
            lay_off: 0,
            ctor: false,
            argc: 0,
            sd_base: 0,
            defs: defs_of(&code, &plan),
            site: usize::MAX,
            rpc: 0,
        };
        let mut st: Vec<E> = Vec::new();
        let mut fr = Frame { labels: Vec::new(), jumps: Vec::new(), ends: Vec::new(), ret: RetKind::None };
        self.sim(&inst, &mut st, self.start, &mut fr)?;
        self.labels = fr.labels;
        Ok(())
    }

    fn patch(&mut self, fr: &mut Frame) {
        for &i in &fr.jumps {
            let t = match target_of(&self.out[i]) {
                Some(t) => t,
                None => continue,
            };
            let nt = fr.labels.get(t as usize).copied().unwrap_or(usize::MAX);
            retarget(&mut self.out[i], nt as u32);
        }
    }

    fn cur_sd(&self, inst: &Inst, pc: usize) -> u32 {
        inst.sd_base + inst.plan.scopes[pc].len() as u32
    }

    fn slot(&mut self, g: &GKey, name: &Name) -> u32 {
        if let Some(s) = self.slots.get(&(g.clone(), name.clone())) {
            return *s;
        }
        let s = self.next_slot;
        self.next_slot += 1;
        self.slots.insert((g.clone(), name.clone()), s);
        s
    }

    fn field_get(&mut self, inst: &Inst, pc: usize, g: &GKey, name: &Name) {
        let s = self.slot(g, name);
        let hop = self.cur_sd(inst, pc) - 1;
        self.out.push(Op::GetVar(hop, self.fn_slots0 + s));
    }

    fn field_set(&mut self, inst: &Inst, pc: usize, g: &GKey, name: &Name) {
        let s = self.slot(g, name);
        let hop = self.cur_sd(inst, pc) - 1;
        self.out.push(Op::InitVar(hop, self.fn_slots0 + s));
    }

    fn grp(&self, l: &LKey) -> GKey {
        self.f.alias.get(l).cloned().unwrap_or_else(|| GKey::Local(l.clone()))
    }

    fn lkey(&self, inst: &Inst, pc: usize, h: u32, s: u32) -> Option<LKey> {
        local_of(&inst.plan, pc, h, s).map(|l| LKey::Plan(inst.key.clone(), l as u32))
    }

    fn tidx(&mut self, target: usize) -> usize {
        if let Some(i) = self.targets.iter().position(|t| *t == target) {
            return i;
        }
        self.targets.push(target);
        self.targets.len() - 1
    }

    fn guard(&mut self, global: &JsStr, method: Option<&JsStr>, target: usize) {
        let exists = self.gfn.iter().any(|g| g.global.units() == global.units() && g.target == target && g.method.as_ref().map(|m| m.units()) == method.map(|m| m.units()));
        if !exists {
            self.gfn.push(GuardFn { global: global.clone(), method: method.cloned(), target });
        }
        self.tidx(target);
    }

    fn fill(&mut self, inst: &Inst, pc: usize) {
        let p = Prov { idx: inst.idx as u32, pc: pc as u32, site: inst.site as u32, rpc: if inst.root { pc } else { inst.rpc } as u32 };
        self.prov.truncate(self.out.len());
        while self.prov.len() < self.out.len() {
            self.prov.push(p);
        }
    }

    fn sim(&mut self, inst: &Inst, st: &mut Vec<E>, from: usize, fr: &mut Frame) -> R<()> {
        let code = inst.code.clone();
        let plan = inst.plan.clone();
        let sites = self.prog.sites_of(inst.idx);
        let n = code.ops.len();
        fr.labels = vec![usize::MAX; n + 1];
        let mut pc = from;
        while pc < n {
            fr.labels[pc] = self.out.len();
            if plan.leaders[pc] {
                self.label_at = self.out.len();
            }
            if plan.depth[pc] < 0 {
                self.out.push(if inst.root { code.ops[pc].clone() } else { Op::Nop });
                self.fill(inst, pc);
                pc += 1;
                continue;
            }
            if pc != from && plan.leaders[pc] {
                if st.iter().any(|e| !e.is_real()) {
                    for e in st.iter() {
                        self.f.escape(e);
                    }
                    self.f.changed = true;
                    return Err(Fail);
                }
                *st = vec![E::Real; plan.depth[pc] as usize];
                self.close_block();
            }
            if let Some(si) = sites.get(&pc) {
                if let Some(adv) = self.try_site(inst, st, si)? {
                    self.fill(inst, pc);
                    for k in 1..adv {
                        fr.labels[pc + k] = self.out.len();
                    }
                    pc += adv;
                    continue;
                }
            }
            self.step(inst, st, pc, fr)?;
            self.fill(inst, pc);
            pc += 1;
        }
        fr.labels[n] = self.out.len();
        if !inst.root {
            let end = self.out.len();
            for &e in &fr.ends {
                self.out[e] = Op::Jump(end as u32);
            }
        }
        let mut fr2 = Frame { labels: std::mem::take(&mut fr.labels), jumps: std::mem::take(&mut fr.jumps), ends: Vec::new(), ret: RetKind::None };
        self.patch(&mut fr2);
        fr.labels = fr2.labels;
        Ok(())
    }

    fn try_site(&mut self, inst: &Inst, st: &mut Vec<E>, si: &SiteInfo) -> R<Option<usize>> {
        let site = Site(inst.key.clone(), si.call as u32);
        if self.f.bans.contains(&site) {
            return Ok(None);
        }
        match si.kind {
            SiteKind::Global | SiteKind::New => {
                let Some((callee, gname)) = self.prog.resolve_start(inst.idx, si) else { return Ok(None) };
                if !self.prog.inlinable(callee.idx(), si.kind == SiteKind::New) {
                    return Ok(None);
                }
                if inst.key.len() >= 3 || callee.idx() == inst.idx {
                    return Ok(None);
                }
                self.guard(&gname, None, callee.idx());
                st.push(E::Callee(callee));
                if si.kind == SiteKind::Global {
                    st.push(E::Undef);
                }
                Ok(Some(si.skip))
            }
            SiteKind::Method => {
                let Some(E::Mk(g, _)) = st.last().cloned() else { return Ok(None) };
                let mname = inst.code.strs[si.name as usize].clone();
                if self.f.has_name(&g, &mname) {
                    return Ok(None);
                }
                let Some(cls) = self.f.class.get(&g).copied() else { return Ok(None) };
                let Some(mi) = self.prog.method_named(&mname) else { return Ok(None) };
                if !self.prog.inlinable(mi, false) {
                    return Ok(None);
                }
                if inst.key.len() >= 3 || mi == inst.idx {
                    return Ok(None);
                }
                let cname = self.prog.all[cls].name.clone();
                self.guard(&cname, Some(&mname), mi);
                let recv = st.pop().unwrap();
                st.push(E::Callee(Callee::Method(mi)));
                st.push(recv);
                Ok(Some(si.skip))
            }
        }
    }

    fn escape_all(&mut self, es: &[E]) {
        for e in es {
            self.f.escape(e);
        }
    }

    fn step(&mut self, inst: &Inst, st: &mut Vec<E>, pc: usize, fr: &mut Frame) -> R<()> {
        let code = inst.code.clone();
        let op = &code.ops[pc];
        let off = inst.str_off;
        match op {
            Op::Nop | Op::CopyScope | Op::PopScope => self.out.push(op.clone()),
            Op::PushScope(l) => self.out.push(Op::PushScope(inst.lay_off + *l)),
            Op::Undefined | Op::Null | Op::True | Op::False | Op::Num(_) => {
                self.out.push(op.clone());
                st.push(E::Real);
            }
            Op::Str(i) => {
                self.out.push(Op::Str(*i + off));
                st.push(E::Real);
            }
            Op::GetGlobal(i) => {
                self.out.push(Op::GetGlobal(*i + off));
                st.push(E::Real);
            }
            Op::GetArg(i) => {
                let ak = LKey::Arg(inst.key.clone(), *i);
                if inst.root {
                    self.out.push(op.clone());
                    st.push(E::Real);
                } else if self.f.virt.contains(&ak) {
                    st.push(E::Mk(self.grp(&ak), false));
                } else if *i < inst.argc {
                    let b = inst.plan.scopes[pc].len() as u32 - 1;
                    self.out.push(Op::GetVar(b + 1, *i));
                    st.push(E::Real);
                } else {
                    self.out.push(Op::Undefined);
                    st.push(E::Real);
                }
            }
            Op::GetVar(h, s) => match self.lkey(inst, pc, *h, *s) {
                Some(lk) if self.f.virt.contains(&lk) => st.push(E::Mk(self.grp(&lk), false)),
                _ => {
                    self.out.push(op.clone());
                    st.push(E::Real);
                }
            },
            Op::SetVar(h, s) | Op::InitVar(h, s) => {
                let e = st.pop().ok_or(Fail)?;
                let lk = self.lkey(inst, pc, *h, *s);
                match (e, lk) {
                    (E::Real, Some(lk)) => {
                        if self.f.virt.remove(&lk) {
                            self.f.unvirt.insert(lk.clone());
                            self.f.changed = true;
                            let g = self.grp(&lk);
                            self.f.escape(&E::Mk(g, false));
                        }
                        self.f.real_def.insert(lk);
                        self.out.push(op.clone());
                    }
                    (E::Real, None) => self.out.push(op.clone()),
                    (e @ E::Mk(..), Some(lk)) => self.store_mk(inst, pc, lk, e, st)?,
                    (e, _) => {
                        self.f.escape(&e);
                        self.f.changed = true;
                        return Err(Fail);
                    }
                }
            }
            Op::Pop => {
                if let Some(E::Real) = st.pop() {
                    self.out.push(Op::Pop);
                }
            }
            Op::Dup => {
                let e = st.last().cloned().ok_or(Fail)?;
                if e.is_real() {
                    self.out.push(Op::Dup);
                }
                st.push(e);
            }
            Op::Swap => {
                let l = st.len();
                if l < 2 {
                    return Err(Fail);
                }
                if st[l - 1].is_real() && st[l - 2].is_real() {
                    self.push_swap();
                }
                st.swap(l - 1, l - 2);
            }
            Op::GetProp(i) => {
                let e = st.pop().ok_or(Fail)?;
                match e {
                    E::Real => {
                        self.out.push(Op::GetProp(*i + off));
                        st.push(E::Real);
                    }
                    E::Mk(g, _) => {
                        let name = code.strs[*i as usize].clone();
                        let key = name_of(&name);
                        self.f.strs.entry(key.clone()).or_insert_with(|| name.clone());
                        self.f.reads.insert((g.clone(), key.clone()));
                        if self.fresh.contains(&g) && !self.written.contains(&(g.clone(), key.clone())) && self.f.needs_init.insert((g.clone(), key.clone())) {
                            self.f.changed = true;
                        }
                        self.field_get(inst, pc, &g, &key);
                        st.push(E::Real);
                    }
                    e => {
                        self.f.escape(&e);
                        self.f.changed = true;
                        return Err(Fail);
                    }
                }
            }
            Op::HasProp(i) => {
                let e = st.pop().ok_or(Fail)?;
                if !e.is_real() {
                    self.f.escape(&e);
                    self.f.changed = true;
                    return Err(Fail);
                }
                self.out.push(Op::HasProp(*i + off));
                st.push(E::Real);
            }
            Op::SetProp(i) => {
                let val = st.pop().ok_or(Fail)?;
                let obj = st.pop().ok_or(Fail)?;
                match (&obj, &val) {
                    (E::Real, E::Real) => {
                        self.out.push(Op::SetProp(*i + off));
                        st.push(E::Real);
                    }
                    (E::Mk(g, _), E::Real) => {
                        let name = code.strs[*i as usize].clone();
                        let key = name_of(&name);
                        self.f.add_name(g, &name);
                        self.written.insert((g.clone(), key.clone()));
                        self.out.push(Op::Dup);
                        self.field_set(inst, pc, g, &key);
                        st.push(E::Real);
                    }
                    _ => {
                        self.f.escape(&obj);
                        self.f.escape(&val);
                        self.f.changed = true;
                        return Err(Fail);
                    }
                }
            }
            Op::InitProp(i) => {
                let val = st.pop().ok_or(Fail)?;
                let obj = st.pop().ok_or(Fail)?;
                match (&obj, &val) {
                    (E::Real, E::Real) => {
                        self.out.push(Op::InitProp(*i + off));
                        st.push(E::Real);
                    }
                    (E::Mk(g, true), E::Real) => {
                        let name = code.strs[*i as usize].clone();
                        let key = name_of(&name);
                        self.f.add_name(g, &name);
                        self.written.insert((g.clone(), key.clone()));
                        self.field_set(inst, pc, g, &key);
                        st.push(obj.clone());
                    }
                    _ => {
                        self.f.escape(&obj);
                        self.f.escape(&val);
                        self.f.changed = true;
                        return Err(Fail);
                    }
                }
            }
            Op::NewObject => {
                let site = Site(inst.key.clone(), pc as u32);
                if self.f.bans.contains(&site) {
                    self.out.push(Op::NewObject);
                    st.push(E::Real);
                } else {
                    let g = GKey::Temp(site);
                    self.alloc_init(inst, pc, &g, 0);
                    st.push(E::Mk(g, true));
                }
            }
            Op::Call(n) | Op::New(n) => {
                let is_new = matches!(op, Op::New(_));
                let n = *n as usize;
                let cpos = st.len().checked_sub(n + if is_new { 1 } else { 2 }).ok_or(Fail)?;
                match st[cpos].clone() {
                    E::Callee(c) => self.inline_call(inst, st, pc, n, c, is_new)?,
                    _ => {
                        let pops = n + if is_new { 1 } else { 2 };
                        let popped = st.split_off(st.len() - pops);
                        if popped.iter().any(|e| !e.is_real()) {
                            self.escape_all(&popped);
                            self.f.changed = true;
                            return Err(Fail);
                        }
                        self.out.push(op.clone());
                        st.push(E::Real);
                    }
                }
            }
            Op::Rot3 | Op::Rot4 | Op::Bury(_) => {
                let k = match op {
                    Op::Rot3 => 2,
                    Op::Rot4 => 3,
                    Op::Bury(n) => *n as usize,
                    _ => 0,
                };
                if st.len() < k + 1 {
                    return Err(Fail);
                }
                let v = st.pop().unwrap();
                let at = st.len() - k;
                let m = st[at..].iter().filter(|e| e.is_real()).count();
                if v.is_real() && m > 0 {
                    if m == 1 {
                        self.push_swap();
                    } else {
                    self.out.push(match m {
                        1 => Op::Swap,
                        2 => Op::Rot3,
                        3 => Op::Rot4,
                        _ => Op::Bury(m as u32),
                    });
                    }
                }
                st.insert(at, v);
            }
            Op::Pick(n) => {
                let n = *n as usize;
                if st.len() < n + 1 {
                    return Err(Fail);
                }
                let e = st[st.len() - 1 - n].clone();
                if e.is_real() {
                    let above = st[st.len() - n..].iter().filter(|x| x.is_real()).count();
                    self.out.push(Op::Pick(above as u32));
                }
                st.push(e);
            }
            Op::Dup2 => {
                let l = st.len();
                if l < 2 {
                    return Err(Fail);
                }
                let (a, b) = (st[l - 2].clone(), st[l - 1].clone());
                match (a.is_real(), b.is_real()) {
                    (true, true) => self.out.push(Op::Dup2),
                    (true, false) | (false, true) => self.out.push(Op::Dup),
                    _ => {}
                }
                st.push(a);
                st.push(b);
            }
            Op::Return => self.do_return(inst, st, pc, fr)?,
            _ => {
                let (pops, pushes) = effect(op).ok_or(Fail)?;
                if st.len() < pops {
                    return Err(Fail);
                }
                let popped = st.split_off(st.len() - pops);
                if popped.iter().any(|e| !e.is_real()) {
                    self.escape_all(&popped);
                    self.f.changed = true;
                    return Err(Fail);
                }
                if target_of(op).is_some() {
                    fr.jumps.push(self.out.len());
                }
                self.out.push(op.clone());
                for _ in 0..pushes {
                    st.push(E::Real);
                }
            }
        }
        Ok(())
    }

    fn push_swap(&mut self) {
        if matches!(self.out.last(), Some(Op::Dup)) && self.label_at != self.out.len() {
            return;
        }
        self.out.push(Op::Swap);
    }

    fn close_block(&mut self) {
        let fresh = std::mem::take(&mut self.fresh);
        for g in fresh {
            let names = self.f.names.get(&g).cloned().unwrap_or_default();
            for n in names {
                if !self.written.contains(&(g.clone(), n.clone())) && self.f.needs_init.insert((g.clone(), n)) {
                    self.f.changed = true;
                }
            }
        }
        self.written.clear();
    }

    fn alloc_init(&mut self, inst: &Inst, pc: usize, g: &GKey, extra: u32) {
        self.allocs += 1;
        self.fresh.push(g.clone());
        let need: Vec<Name> = self.f.needs_init.iter().filter(|(k, _)| k == g).map(|(_, n)| n.clone()).collect();
        for n in need {
            let s = self.slot(g, &n);
            let hop = self.cur_sd(inst, pc) + extra - 1;
            self.out.push(Op::Undefined);
            self.out.push(Op::InitVar(hop, self.fn_slots0 + s));
        }
    }

    fn store_mk(&mut self, inst: &Inst, pc: usize, lk: LKey, e: E, st: &mut Vec<E>) -> R<()> {
        let E::Mk(g, temp) = e else { return Err(Fail) };
        if self.f.real_def.contains(&lk) || self.f.unvirt.contains(&lk) {
            self.f.escape(&E::Mk(g, temp));
            self.f.changed = true;
            return Err(Fail);
        }
        if self.f.virt.insert(lk.clone()) {
            self.f.changed = true;
        }
        let LKey::Plan(_, l) = &lk else { return Err(Fail) };
        let defs = inst.defs.get(&(*l as usize)).copied().unwrap_or(0);
        if defs <= 1 {
            if self.f.multi.contains(&g) && inst.root {
                self.f.escape(&E::Mk(g, temp));
                self.f.changed = true;
                return Err(Fail);
            }
            match self.f.alias.get(&lk).cloned() {
                Some(x) if x == g => {}
                Some(_) => {
                    self.f.virt.remove(&lk);
                    self.f.unvirt.insert(lk.clone());
                    self.f.escape(&E::Mk(g, temp));
                    self.f.changed = true;
                    return Err(Fail);
                }
                None => {
                    self.f.alias.insert(lk, g);
                    self.f.changed = true;
                }
            }
            return Ok(());
        }
        if !temp {
            self.f.escape(&E::Mk(g, temp));
            self.f.changed = true;
            return Err(Fail);
        }
        let own = GKey::Local(lk.clone());
        if self.f.multi.insert(own.clone()) {
            self.f.changed = true;
        }
        if let Some(c) = self.f.class.get(&g).copied() {
            self.f.set_class(&own, c);
        }
        self.f.add_origins(&own, &g);
        let src_names: Vec<Name> = self.f.names.get(&g).cloned().unwrap_or_default();
        for n in &src_names {
            let js = self.f.strs[n].clone();
            self.f.add_name(&own, &js);
        }
        let dst_names: Vec<Name> = self.f.names.get(&own).cloned().unwrap_or_default();
        for n in &dst_names {
            if src_names.contains(n) {
                self.field_get(inst, pc, &g, n);
            } else {
                self.out.push(Op::Undefined);
            }
            self.field_set(inst, pc, &own, n);
        }
        for x in st.iter_mut() {
            if let E::Mk(h, _) = x {
                if *h == g {
                    *x = E::Dead(g.clone());
                }
            }
        }
        Ok(())
    }

    fn bind_arg(&mut self, lk: LKey, g: GKey) {
        if self.f.virt.insert(lk.clone()) {
            self.f.changed = true;
        }
        if self.f.alias.insert(lk, g.clone()) != Some(g) {
            self.f.changed = true;
        }
    }

    fn inline_call(&mut self, inst: &Inst, st: &mut Vec<E>, pc: usize, n: usize, callee: Callee, is_new: bool) -> R<()> {
        self.inlined += 1;
        let cidx = callee.idx();
        let ccode = self.prog.all[cidx].clone();
        let cplan = self.prog.plan(cidx).ok_or(Fail)?;
        let site = Site(inst.key.clone(), pc as u32);
        let args = st.split_off(st.len() - n);
        let this_e = if is_new { None } else { st.pop() };
        st.pop();
        let mut key = inst.key.clone();
        key.push(pc as u32);
        let site_out = self.out.len();
        for a in &args {
            if matches!(a, E::Dead(_) | E::Callee(_) | E::Undef) {
                self.f.escape(a);
                self.f.changed = true;
                return Err(Fail);
            }
        }
        self.layouts.push(ScopeLayout::new(vec![JsStr::from(""); n + 1], vec![false; n + 1], Vec::new()));
        self.out.push(Op::PushScope((self.layouts.len() - 1) as u32));
        for k in (0..n).rev() {
            match &args[k] {
                E::Real => self.out.push(Op::InitVar(0, k as u32)),
                E::Mk(g, _) => self.bind_arg(LKey::Arg(key.clone(), k as u32), g.clone()),
                _ => return Err(Fail),
            }
        }
        self.layouts.push(ccode.fn_layout.clone());
        self.out.push(Op::PushScope((self.layouts.len() - 1) as u32));
        let lay_off = self.layouts.len() as u32;
        for l in &ccode.layouts {
            self.layouts.push(l.clone());
        }
        let str_off = self.strs.len() as u32;
        for s in &ccode.strs {
            self.strs.push(s.clone());
        }
        let this_local = ccode.this_slot.map(|ts| LKey::Plan(key.clone(), ts));
        let mut temp = None;
        if is_new {
            let g = GKey::Temp(site.clone());
            self.f.set_class(&g, cidx);
            self.alloc_init(inst, pc, &g, 2);
            if let Some(tl) = &this_local {
                self.bind_arg(tl.clone(), g.clone());
            }
            temp = Some(g);
        } else if let (Some(tl), Some(te)) = (&this_local, &this_e) {
            match te {
                E::Mk(g, _) => self.bind_arg(tl.clone(), g.clone()),
                E::Undef | E::Real => {
                    self.out.push(Op::Undefined);
                    self.out.push(Op::InitVar(0, ccode.this_slot.unwrap()));
                }
                other => {
                    self.f.escape(other);
                    self.f.changed = true;
                    return Err(Fail);
                }
            }
        } else if let Some(E::Mk(..)) = &this_e {
            self.f.escape(this_e.as_ref().unwrap());
            self.f.changed = true;
            return Err(Fail);
        }
        let cinst = Inst {
            idx: cidx,
            code: ccode.clone(),
            plan: cplan.clone(),
            key,
            root: false,
            str_off,
            lay_off,
            ctor: is_new,
            argc: n as u32,
            sd_base: self.cur_sd(inst, pc) + 1,
            defs: defs_of(&ccode, &cplan),
            site: site_out,
            rpc: if inst.root { pc } else { inst.rpc },
        };
        self.fill(inst, pc);
        let mut cst: Vec<E> = Vec::new();
        let mut cfr = Frame { labels: Vec::new(), jumps: Vec::new(), ends: Vec::new(), ret: RetKind::None };
        let r = self.sim_callee(&cinst, &mut cst, &mut cfr);
        if r.is_err() {
            self.f.ban(site);
            self.f.changed = true;
            return Err(Fail);
        }
        match (is_new, cfr.ret) {
            (true, _) => st.push(E::Mk(temp.unwrap(), true)),
            (false, RetKind::Real) | (false, RetKind::None) => st.push(E::Real),
            (false, RetKind::Mk(g, t)) => st.push(E::Mk(g, t)),
        }
        Ok(())
    }

    fn sim_callee(&mut self, inst: &Inst, st: &mut Vec<E>, fr: &mut Frame) -> R<()> {
        self.sim(inst, st, 0, fr)
    }

    fn do_return(&mut self, inst: &Inst, st: &mut Vec<E>, pc: usize, fr: &mut Frame) -> R<()> {
        let e = st.pop().ok_or(Fail)?;
        if inst.root {
            if !e.is_real() {
                self.f.escape(&e);
                self.f.changed = true;
                return Err(Fail);
            }
            self.out.push(Op::Return);
            return Ok(());
        }
        let b = inst.plan.scopes[pc].len() as u32 - 1;
        match (&e, inst.ctor) {
            (E::Real, true) => self.out.push(Op::Pop),
            (_, true) => return Err(Fail),
            (E::Real, false) => match fr.ret {
                RetKind::None | RetKind::Real => fr.ret = RetKind::Real,
                _ => return Err(Fail),
            },
            (E::Mk(g, t), false) => match &fr.ret {
                RetKind::None => fr.ret = RetKind::Mk(g.clone(), *t),
                RetKind::Mk(h, _) if h == g => {}
                _ => return Err(Fail),
            },
            _ => {
                self.f.escape(&e);
                self.f.changed = true;
                return Err(Fail);
            }
        }
        for _ in 0..b + 2 {
            self.out.push(Op::PopScope);
        }
        fr.ends.push(self.out.len());
        self.out.push(Op::Jump(0));
        Ok(())
    }
}
