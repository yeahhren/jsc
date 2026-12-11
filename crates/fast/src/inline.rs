use super::plan::{self, local_of, resolve, Plan, FN_SID};
use overture_engine::bytecode::{FuncCode, InlRow, Op, ScopeLayout};
use overture_engine::object::ClosureKind;
use overture_engine::string::JsStr;
use std::cell::Cell;
use overture_air::fx::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lto {
    Off,
    Thin,
    Aggressive,
}

static LTO_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

pub fn set_lto(m: Lto) {
    let m = match overture_base::options().opt_lto.as_deref() {
        Some("off") => Lto::Off,
        Some("thin") => Lto::Thin,
        Some("aggressive") => Lto::Aggressive,
        _ => m,
    };
    LTO_MODE.store(m as u8, std::sync::atomic::Ordering::Relaxed);
}

pub fn lto() -> Lto {
    match LTO_MODE.load(std::sync::atomic::Ordering::Relaxed) {
        0 => Lto::Off,
        2 => Lto::Aggressive,
        _ => Lto::Thin,
    }
}

fn max_callee_ops() -> usize {
    match lto() {
        Lto::Off => 96,
        Lto::Thin => 160,
        Lto::Aggressive => 400,
    }
}

fn max_sites() -> usize {
    match lto() {
        Lto::Off => 8,
        Lto::Thin => 16,
        Lto::Aggressive => 48,
    }
}

fn max_total_ops() -> usize {
    match lto() {
        Lto::Off => 4000,
        Lto::Thin => 8000,
        Lto::Aggressive => 24000,
    }
}

fn lto_rounds() -> usize {
    match lto() {
        Lto::Off | Lto::Thin => 1,
        Lto::Aggressive => 3,
    }
}

const BANNED_GLOBALS: [&str; 8] = ["eval", "Function", "globalThis", "window", "self", "global", "Reflect", "Proxy"];

pub struct Expanded {
    pub code: FuncCode,
    pub targets: Vec<usize>,
}

pub struct Index {
    globals: HashMap<Vec<u16>, Vec<usize>>,
    methods: HashMap<Vec<u16>, Vec<usize>>,
    assigned: HashSet<Vec<u16>>,
    decl: HashMap<Vec<u16>, usize>,
    prop_written: HashSet<Vec<u16>>,
    pub closed: bool,
}

fn subtree_size(c: &FuncCode) -> usize {
    1 + c.funcs.iter().map(|f| subtree_size(f)).sum::<usize>()
}

fn name_is(s: &JsStr, n: &str) -> bool {
    s.units().iter().copied().eq(n.encode_utf16())
}

impl Index {
    pub fn build(all: &[Rc<FuncCode>]) -> Index {
        let mut ix = Index { globals: HashMap::default(), methods: HashMap::default(), assigned: HashSet::default(), decl: HashMap::default(), prop_written: HashSet::default(), closed: false };
        let mut open = false;
        for c in all.iter() {
            for op in &c.ops {
                match op {
                    Op::GetGlobal(s) | Op::SetGlobal(s) => {
                        if let Some(n) = c.strs.get(*s as usize) {
                            if BANNED_GLOBALS.iter().any(|b| name_is(n, b)) {
                                open = true;
                            }
                        }
                    }
                    Op::PushWith | Op::DeleteName(_) | Op::CheckEvalVar(_) | Op::CheckEvalFunc(_) | Op::DeclareEvalVar(_) | Op::DeclareEvalFunc(_) | Op::DeclareEvalHoist(_) | Op::SetEvalVar(_) => open = true,
                    Op::SetProp(s) | Op::InitProp(s) => {
                        if let Some(n) = c.strs.get(*s as usize) {
                            ix.prop_written.insert(n.units().to_vec());
                        }
                    }
                    _ => {}
                }
            }
        }
        ix.closed = !open && !all.is_empty();
        if ix.closed {
            let root = &all[0];
            let mut starts = Vec::with_capacity(root.funcs.len());
            let mut next = 1usize;
            for f in &root.funcs {
                starts.push(next);
                next += subtree_size(f);
            }
            let mut dup: HashSet<Vec<u16>> = HashSet::default();
            for pc in 0..root.ops.len().saturating_sub(1) {
                if let (Op::Closure(k), Op::DeclareGlobalFunc(s)) = (&root.ops[pc], &root.ops[pc + 1]) {
                    let (Some(n), Some(st)) = (root.strs.get(*s as usize), starts.get(*k as usize)) else { continue };
                    let key = n.units().to_vec();
                    if ix.decl.insert(key.clone(), *st).is_some() {
                        dup.insert(key);
                    }
                }
            }
            for d in dup {
                ix.decl.remove(&d);
            }
        }
        for (i, c) in all.iter().enumerate() {
            let name = c.name.units().to_vec();
            if !name.is_empty() {
                match c.kind {
                    ClosureKind::Normal | ClosureKind::Arrow => ix.globals.entry(name).or_default().push(i),
                    ClosureKind::Method => ix.methods.entry(name).or_default().push(i),
                    _ => {}
                }
            }
            for op in &c.ops {
                if let Op::SetGlobal(s) = op {
                    if let Some(n) = c.strs.get(*s as usize) {
                        ix.assigned.insert(n.units().to_vec());
                    }
                }
            }
        }
        ix
    }
}

pub(super) fn allowed(op: &Op) -> bool {
    use Op::*;
    matches!(
        op,
        Nop | Undefined
            | Null
            | True
            | False
            | Num(_)
            | Str(_)
            | Pop
            | Dup
            | Dup2
            | Swap
            | GetVar(..)
            | SetVar(..)
            | InitVar(..)
            | GetGlobal(_)
            | GetProp(_)
            | SetProp(_)
            | HasProp(_)
            | GetElem
            | SetElem
            | Add
            | Sub
            | Mul
            | Div
            | Mod
            | Exp
            | BitAnd
            | BitOr
            | BitXor
            | Shl
            | Shr
            | UShr
            | Eq
            | Ne
            | StrictEq
            | StrictNe
            | Lt
            | Le
            | Gt
            | Ge
            | Neg
            | Plus
            | Not
            | BitNot
            | Typeof
            | Inc
            | Dec
            | ToNumeric
            | Jump(_)
            | JumpIfFalse(_)
            | JumpIfTrue(_)
            | JumpIfFalseKeep(_)
            | JumpIfTrueKeep(_)
            | JumpIfNotNullishKeep(_)
            | JumpIfNotUndefinedKeep(_)
            | Call(_)
            | New(_)
            | NewObject
            | NewArray
            | ArrayPush
            | InitProp(_)
            | GetArg(_)
            | PushScope(_)
            | PopScope
            | Return
            | Throw
            | GuardCall(..)
            | Tni(..)
            | ArgCount
    )
}

fn blacklisted_in_literal(op: &Op) -> bool {
    use Op::*;
    matches!(
        op,
        InitGetter(_) | InitSetter(_) | InitProto | ObjectSpread | InitElem | InitGetterElem | InitSetterElem | SetFunctionNameElem | ToPropertyKeyOf | ToPropertyKey
    )
}

fn strict_sensitive(op: &Op, scopes: &[usize]) -> bool {
    match op {
        Op::SetProp(_) | Op::SetElem => true,
        Op::SetVar(h, _) => resolve(scopes, *h).is_err(),
        _ => false,
    }
}

pub(super) fn callee_plan(c: &FuncCode, caller_strict: bool, fb: bool) -> Option<Plan> {
    callee_plan_ex(c, caller_strict, fb, false)
}

pub(super) fn callee_plan_ex(c: &FuncCode, caller_strict: bool, fb: bool, outer: bool) -> Option<Plan> {
    if !matches!(c.kind, ClosureKind::Normal | ClosureKind::Arrow | ClosureKind::Method) {
        return None;
    }
    if c.ops.len() > max_callee_ops() {
        return None;
    }
    let mixed = c.strict != caller_strict && !c.selfhost;
    if c.home_slot.is_some() || c.args_slot.is_some() || c.new_target_slot.is_some() || c.func_slot.is_some() || c.self_slot.is_some() || c.has_fields {
        return None;
    }
    if c.this_slot.is_some() && !c.strict {
        return None;
    }
    let p = plan::build(c)?;
    if p.env_mode {
        return None;
    }
    for (pc, op) in c.ops.iter().enumerate() {
        if p.depth[pc] < 0 {
            continue;
        }
        if !allowed(op) || (fb && matches!(op, Op::GuardCall(..))) {
            return None;
        }
        if mixed && strict_sensitive(op, &p.scopes[pc]) {
            return None;
        }
        match op {
            Op::GetVar(h, _) | Op::SetVar(h, _) if fb => {}
            Op::GetVar(_, _) | Op::SetVar(_, _) if outer => {}
            Op::GetVar(h, _) | Op::SetVar(h, _) | Op::InitVar(h, _) => {
                if resolve(&p.scopes[pc], *h).is_err() {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some(p)
}

struct Literal {
    q: usize,
    fields: Vec<(usize, u32)>,
}

fn find_literal(code: &FuncCode, plan: &Plan, end: usize) -> Option<Literal> {
    if end == 0 || plan.depth[end] < 1 {
        return None;
    }
    let d = plan.depth[end] - 1;
    let mut q = end;
    loop {
        if q == 0 {
            return None;
        }
        q -= 1;
        if plan.depth[q] < 0 || plan.depth[q] < d {
            return None;
        }
        if plan.leaders[q + 1] {
            return None;
        }
        if matches!(code.ops[q], Op::NewObject) && plan.depth[q] == d {
            break;
        }
        if plan.depth[q] == d && q + 1 < end {
            return None;
        }
    }
    if plan.leaders[q + 1] {
        return None;
    }
    let mut fields = Vec::new();
    for k in q + 1..end {
        if plan.depth[k] < d + 1 || plan.leaders[k] || blacklisted_in_literal(&code.ops[k]) {
            return None;
        }
        if let Op::InitProp(f) = &code.ops[k] {
            if plan.depth[k] == d + 2 {
                fields.push((k, *f));
            }
        }
    }
    let mut seen = HashSet::default();
    for (_, f) in &fields {
        if !seen.insert(code.strs.get(*f as usize)?.units().to_vec()) {
            return None;
        }
    }
    if fields.is_empty() || fields.len() > 8 {
        return None;
    }
    Some(Literal { q, fields })
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Global,
    Method,
}

pub(super) struct Site {
    pub(super) pc: usize,
    pub(super) argc: u32,
    pub(super) callee: usize,
    pub(super) absorb: Option<usize>,
    pub(super) closed: bool,
    pub(super) outer: u32,
}

pub(super) struct Obj {
    local: usize,
    sid: usize,
    names: Vec<JsStr>,
    slot0: usize,
    init_pc: usize,
    h: u32,
    direct: Option<Literal>,
    uses: Vec<(usize, usize)>,
}

fn find_start(code: &FuncCode, plan: &Plan, pc: usize, n: u32) -> Option<(Kind, u32)> {
    let d = plan.depth[pc];
    if d < n as i32 + 2 {
        return None;
    }
    let base = d - (n as i32 + 2);
    let mut q = pc;
    let mut steps = 0;
    while q > 0 && steps < 64 {
        q -= 1;
        steps += 1;
        if plan.depth[q] < 0 || plan.leaders[q + 1] {
            return None;
        }
        if plan.depth[q] == base {
            if let (Op::GetGlobal(s), Some(Op::Undefined)) = (&code.ops[q], code.ops.get(q + 1)) {
                if plan.depth[q + 2] == base + 2 && q + 2 <= pc {
                    return Some((Kind::Global, *s));
                }
            }
        }
        if plan.depth[q] == base + 1 && q + 3 <= pc {
            if let (Op::Dup, Some(Op::GetProp(s)), Some(Op::Swap)) = (&code.ops[q], code.ops.get(q + 1), code.ops.get(q + 2)) {
                if plan.depth[q + 3] == base + 2 {
                    return Some((Kind::Method, *s));
                }
            }
        }
    }
    None
}

fn uses_of(code: &FuncCode, plan: &Plan, local: usize, init_pc: usize, names: &[JsStr]) -> Option<Vec<(usize, usize)>> {
    let mut uses = Vec::new();
    for pc in 0..code.ops.len() {
        if plan.depth[pc] < 0 {
            continue;
        }
        match &code.ops[pc] {
            Op::GetVar(h, s) if local_of(plan, pc, *h, *s) == Some(local) => {
                let Some(Op::GetProp(i)) = code.ops.get(pc + 1) else { return None };
                if plan.leaders[pc + 1] || plan.depth[pc + 1] < 0 {
                    return None;
                }
                let n = code.strs.get(*i as usize)?;
                let fi = names.iter().position(|x| x.units() == n.units())?;
                uses.push((pc, fi));
            }
            Op::SetVar(h, s) | Op::InitVar(h, s) if local_of(plan, pc, *h, *s) == Some(local) => {
                if pc != init_pc {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some(uses)
}

pub(super) fn extend_layout(base: &ScopeLayout, extra: usize) -> Rc<ScopeLayout> {
    let mut names = base.names.clone();
    let mut tdz = base.tdz.clone();
    for _ in 0..extra {
        names.push(JsStr::from("$sr"));
        tdz.push(false);
    }
    overture_engine::bytecode::perm_strs(&names);
    Rc::new(ScopeLayout { konst: base.konst.clone(), names, tdz, var_scope: base.var_scope })
}

pub(super) fn elide_jumps(ops: &mut [Op]) {
    let n = ops.len();
    let mut targeted = vec![false; n + 1];
    for op in ops.iter() {
        if let Some(t) = plan::target_of(op) {
            if (t as usize) <= n {
                targeted[t as usize] = true;
            }
        }
    }
    for pc in 0..n {
        let Op::Jump(t) = ops[pc] else { continue };
        let t = t as usize;
        if t <= pc || t >= n {
            continue;
        }
        if (pc + 1..t).all(|q| !targeted[q] && matches!(ops[q], Op::Nop)) {
            ops[pc] = Op::Nop;
        }
    }
}

pub(super) fn remap_positions(p: &[(u32, u32, u32)], newpc: &[usize]) -> Vec<(u32, u32, u32)> {
    if newpc.is_empty() {
        return p.to_vec();
    }
    let mut out: Vec<(u32, u32, u32)> = Vec::with_capacity(p.len());
    for &(pc, line, col) in p {
        let n = newpc.get(pc as usize).copied().unwrap_or(0) as u32;
        match out.last_mut() {
            Some(last) if last.0 == n => {
                last.1 = line;
                last.2 = col;
            }
            _ => out.push((n, line, col)),
        }
    }
    out
}

fn inl_rows(rows: &mut Vec<InlRow>, callee: &FuncCode, fi: usize, site: usize, cmap: &[usize]) {
    for k in 0..callee.ops.len() {
        let (lo, hi) = (cmap[k], cmap[k + 1]);
        if hi <= lo {
            continue;
        }
        let r = match callee.inl_at(k) {
            Some(r) => InlRow { pc: 0, fi: r.fi, line: r.line, col: r.col, site: cmap.get(r.site as usize).copied().unwrap_or(site) as u32 },
            None => {
                let (line, col) = callee.pos_at(k);
                InlRow { pc: 0, fi: fi as u32, line, col, site: site as u32 }
            }
        };
        for j in lo..hi {
            rows.push(InlRow { pc: j as u32, ..r });
        }
    }
}

pub(super) fn remap_inl(c: &FuncCode, newpc: &[usize], n_new: usize, extra: Vec<InlRow>) -> Vec<InlRow> {
    let mut map: std::collections::BTreeMap<u32, InlRow> = std::collections::BTreeMap::new();
    if newpc.is_empty() {
        for r in &c.inl {
            map.insert(r.pc, *r);
        }
    } else {
        for r in &c.inl {
            let Some(&lo) = newpc.get(r.pc as usize) else { continue };
            let hi = newpc.get(r.pc as usize + 1).copied().filter(|h| *h > lo).unwrap_or(lo);
            let site = newpc.get(r.site as usize).copied().unwrap_or(lo) as u32;
            for j in lo..hi.min(n_new) {
                map.insert(j as u32, InlRow { pc: j as u32, site, ..*r });
            }
        }
    }
    for r in extra {
        if (r.pc as usize) < n_new {
            map.insert(r.pc, r);
        }
    }
    map.into_values().collect()
}

pub(super) fn copy_code(c: &FuncCode, ops: Vec<Op>, strs: Vec<JsStr>, layouts: Vec<Rc<ScopeLayout>>, fn_layout: Rc<ScopeLayout>, newpc: &[usize]) -> FuncCode {
    copy_code_inl(c, ops, strs, layouts, fn_layout, newpc, Vec::new())
}

pub(super) fn copy_code_inl(c: &FuncCode, mut ops: Vec<Op>, strs: Vec<JsStr>, layouts: Vec<Rc<ScopeLayout>>, fn_layout: Rc<ScopeLayout>, newpc: &[usize], extra: Vec<InlRow>) -> FuncCode {
    elide_jumps(&mut ops);
    let inl = remap_inl(c, newpc, ops.len(), extra);
    let code = FuncCode {
        name: c.name.clone(),
        ops,
        strs,
        funcs: c.funcs.clone(),
        layouts,
        templates: c.templates.clone(),
        kind: c.kind,
        strict: c.strict,
        param_count: c.param_count,
        fn_layout,
        source: c.source.clone(),
        span: c.span,
        is_class_constructor: c.is_class_constructor,
        has_fields: c.has_fields,
        this_slot: c.this_slot,
        new_target_slot: c.new_target_slot,
        home_slot: c.home_slot,
        func_slot: c.func_slot,
        args_slot: c.args_slot,
        param_slots: c.param_slots.clone(),
        simple_params: c.simple_params,
        self_slot: c.self_slot,
        positions: remap_positions(&c.positions, newpc),
        inl,
        origin: c.origin.clone(),
        native: Cell::new(c.native.get()),
        fast: Cell::new(c.fast.get()),
        resume: Cell::new(c.resume.get()),
        num: Cell::new(c.num.get()),
        ctor_cap: Cell::new(0),
        hot: Cell::new(0),
        selfhost: c.selfhost,
    };
    code.perm_strs();
    code
}

enum Rw {
    Drop,
    Replace(Op),
}

pub fn expand(all: &[Rc<FuncCode>], ix: &Index, idx: usize, definable: &[bool]) -> Option<Expanded> {
    expand_round(all, ix, idx, definable, &[], 0)
}

fn loop_depth(caller: &FuncCode, plan: &Plan, pc: usize) -> usize {
    let mut d = 0;
    for q in pc..caller.ops.len() {
        if plan.depth[q] < 0 {
            continue;
        }
        if let Some(t) = plan::target_of(&caller.ops[q]) {
            if (t as usize) <= pc && !matches!(caller.ops[q], Op::GuardCall(..)) {
                d += 1;
            }
        }
    }
    d
}

pub fn expand_round(all: &[Rc<FuncCode>], ix: &Index, idx: usize, definable: &[bool], init_targets: &[usize], round: usize) -> Option<Expanded> {
    let caller = &*all[idx];
    let plan = plan::build(caller)?;
    if plan.env_mode {
        return None;
    }
    let n_ops = caller.ops.len();
    let mut sites: Vec<Site> = Vec::new();
    let mut callee_plans: HashMap<usize, Plan> = HashMap::default();
    let slow_arms: HashSet<usize> = caller
        .ops
        .iter()
        .filter_map(|o| match o {
            Op::GuardCall(_, _, t) => Some(*t as usize),
            _ => None,
        })
        .collect();
    let aggressive = lto() == Lto::Aggressive;
    let o = overture_base::options();
    let cold_root = idx == 0 && o.b3_cold_top && o.build_backend == "b3";
    for pc in 0..n_ops {
        if plan.depth[pc] < 0 || slow_arms.contains(&pc) {
            continue;
        }
        if cold_root && matches!(caller.ops[pc], Op::Call(_)) && loop_depth(caller, &plan, pc) == 0 {
            continue;
        }
        let Op::Call(n) = caller.ops[pc] else { continue };
        let Some((kind, s)) = find_start(caller, &plan, pc, n) else { continue };
        let Some(name) = caller.strs.get(s as usize) else { continue };
        let key = name.units().to_vec();
        let cands = match kind {
            Kind::Global => {
                if ix.assigned.contains(&key) {
                    continue;
                }
                ix.globals.get(&key)
            }
            Kind::Method => ix.methods.get(&key),
        };
        let Some(cands) = cands else { continue };
        if cands.len() != 1 {
            continue;
        }
        let ci = cands[0];
        if ci == idx || !definable[ci] {
            continue;
        }
        if all[ci].selfhost && overture_base::options().opt_hof && pc > 0 && matches!(caller.ops[pc - 1], Op::Closure(_)) && crate::hof::NAMES.iter().any(|h| name_is(name, h)) {
            continue;
        }
        if round > 0 && all[ci].ops.iter().any(|o| matches!(o, Op::GuardCall(..))) {
            continue;
        }
        if !callee_plans.contains_key(&ci) {
            match callee_plan(&all[ci], caller.strict, false) {
                Some(p) => {
                    callee_plans.insert(ci, p);
                }
                None => continue,
            }
        }
        let closed = aggressive && matches!(kind, Kind::Global) && ix.closed && ix.decl.get(&key) == Some(&ci) && !ix.prop_written.contains(&key);
        sites.push(Site { pc, argc: n, callee: ci, absorb: None, closed, outer: 0 });
    }
    if sites.len() > max_sites() {
        let mut ranked: Vec<(usize, usize, usize)> = sites.iter().enumerate().map(|(i, s)| (i, loop_depth(caller, &plan, s.pc), all[s.callee].ops.len())).collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
        let keep: HashSet<usize> = ranked.iter().take(max_sites()).map(|r| r.0).collect();
        let mut i = 0;
        sites.retain(|_| {
            i += 1;
            keep.contains(&(i - 1))
        });
    }

    let mut objs: Vec<Obj> = Vec::new();
    let mut extra: HashMap<usize, usize> = HashMap::default();
    let base_len = |sid: usize| -> usize {
        if sid == FN_SID {
            caller.fn_layout.names.len()
        } else {
            match &caller.ops[sid] {
                Op::PushScope(l) => caller.layouts[*l as usize].names.len(),
                _ => 0,
            }
        }
    };
    let mut claimed: HashSet<usize> = HashSet::default();
    let add_obj = |objs: &mut Vec<Obj>, extra: &mut HashMap<usize, usize>, claimed: &mut HashSet<usize>, local: usize, init_pc: usize, h: u32, names: Vec<JsStr>, direct: Option<Literal>| -> Option<usize> {
        if claimed.contains(&local) {
            return None;
        }
        let uses = uses_of(caller, &plan, local, init_pc, &names)?;
        let sid = plan.locals[local].sid;
        let cur = *extra.entry(sid).or_insert(0);
        let slot0 = base_len(sid) + cur;
        *extra.get_mut(&sid).unwrap() += names.len();
        claimed.insert(local);
        objs.push(Obj { local, sid, names, slot0, init_pc, h, direct, uses });
        Some(objs.len() - 1)
    };

    for si in 0..sites.len() {
        let pc = sites[si].pc;
        let Some(Op::InitVar(h, s)) = caller.ops.get(pc + 1) else { continue };
        if plan.leaders[pc + 1] || plan.depth[pc + 1] < 0 {
            continue;
        }
        let Some(local) = local_of(&plan, pc + 1, *h, *s) else { continue };
        let cp = &callee_plans[&sites[si].callee];
        let callee = &*all[sites[si].callee];
        let rets: Vec<usize> = (0..callee.ops.len()).filter(|k| cp.depth[*k] >= 0 && matches!(callee.ops[*k], Op::Return)).collect();
        if rets.len() != 1 {
            continue;
        }
        let Some(lit) = find_literal(callee, cp, rets[0]) else { continue };
        let names: Vec<JsStr> = lit.fields.iter().map(|(_, f)| callee.strs[*f as usize].clone()).collect();
        if let Some(oi) = add_obj(&mut objs, &mut extra, &mut claimed, local, pc + 1, *h, names, None) {
            sites[si].absorb = Some(oi);
        }
    }

    for pc in 0..n_ops {
        if plan.depth[pc] < 0 {
            continue;
        }
        let Op::InitVar(h, s) = &caller.ops[pc] else { continue };
        let Some(local) = local_of(&plan, pc, *h, *s) else { continue };
        if claimed.contains(&local) {
            continue;
        }
        let Some(lit) = find_literal(caller, &plan, pc) else { continue };
        let names: Vec<JsStr> = lit.fields.iter().map(|(_, f)| caller.strs[*f as usize].clone()).collect();
        add_obj(&mut objs, &mut extra, &mut claimed, local, pc, *h, names, Some(lit));
    }

    if sites.is_empty() && objs.is_empty() {
        return None;
    }

    let mut layouts: Vec<Rc<ScopeLayout>> = caller.layouts.clone();
    let mut fn_layout = caller.fn_layout.clone();
    let mut push_layout: HashMap<usize, u32> = HashMap::default();
    for (sid, n) in &extra {
        if *sid == FN_SID {
            fn_layout = extend_layout(&caller.fn_layout, *n);
        } else if let Op::PushScope(l) = &caller.ops[*sid] {
            layouts.push(extend_layout(&caller.layouts[*l as usize], *n));
            push_layout.insert(*sid, (layouts.len() - 1) as u32);
        }
    }

    let mut rw: HashMap<usize, Rw> = HashMap::default();
    for o in &objs {
        if let Some(lit) = &o.direct {
            rw.insert(lit.q, Rw::Drop);
            for (k, f) in lit.fields.iter().enumerate() {
                rw.insert(f.0, Rw::Replace(Op::InitVar(o.h, (o.slot0 + k) as u32)));
            }
            rw.insert(o.init_pc, Rw::Drop);
        }
        for (pc, fi) in &o.uses {
            if let Op::GetVar(h, _) = caller.ops[*pc] {
                rw.insert(*pc, Rw::Replace(Op::GetVar(h, (o.slot0 + fi) as u32)));
                rw.insert(*pc + 1, Rw::Drop);
            }
        }
    }

    let mut strs: Vec<JsStr> = caller.strs.clone();
    let mut out: Vec<Op> = Vec::new();
    let mut newpc: Vec<usize> = vec![0; n_ops + 1];
    let mut caller_jumps: Vec<usize> = Vec::new();
    let mut targets: Vec<usize> = init_targets.to_vec();
    let mut site_at: HashMap<usize, usize> = HashMap::default();
    for (i, s) in sites.iter().enumerate() {
        site_at.insert(s.pc, i);
    }
    let mut skip_to: usize = 0;
    let mut extra_rows: Vec<InlRow> = Vec::new();
    for pc in 0..n_ops {
        newpc[pc] = out.len();
        if pc < skip_to {
            continue;
        }
        if plan.depth[pc] < 0 {
            out.push(caller.ops[pc].clone());
            continue;
        }
        if let Some(si) = site_at.get(&pc) {
            let site = &sites[*si];
            let callee = &*all[site.callee];
            let cp = &callee_plans[&site.callee];
            let absorb = site.absorb.map(|oi| &objs[oi]);
            emit_site(&mut out, &mut layouts, &mut strs, &mut targets, site, callee, cp, absorb, caller.strs.len(), false, &mut Vec::new(), true, Some(&mut extra_rows), None);
            if site.absorb.is_some() {
                skip_to = pc + 2;
                newpc[pc + 1] = out.len();
            }
            continue;
        }
        match rw.get(&pc) {
            Some(Rw::Drop) => continue,
            Some(Rw::Replace(op)) => {
                out.push(op.clone());
                continue;
            }
            None => {}
        }
        let mut op = caller.ops[pc].clone();
        if let Op::PushScope(_) = op {
            if let Some(nl) = push_layout.get(&pc) {
                op = Op::PushScope(*nl);
            }
        }
        if plan::target_of(&op).is_some() {
            caller_jumps.push(out.len());
        }
        out.push(op);
    }
    newpc[n_ops] = out.len();
    for i in caller_jumps {
        if let Some(t) = plan::target_of(&out[i]) {
            set_target(&mut out[i], newpc[t as usize] as u32);
        }
    }
    if out.len() > max_total_ops() {
        return None;
    }
    let code = copy_code_inl(caller, out, strs, layouts, fn_layout, &newpc, extra_rows);
    if plan::build(&code).is_none() {
        return None;
    }
    Some(Expanded { code, targets })
}

fn direct_params(callee: &FuncCode, cp: &Plan, n: u32) -> Option<Vec<Option<u32>>> {
    if !callee.simple_params {
        return None;
    }
    let n = n as usize;
    let mut slots: Vec<Option<u32>> = vec![None; n];
    for (k, op) in callee.ops.iter().enumerate() {
        if cp.depth[k] < 0 {
            continue;
        }
        if let Op::GetArg(i) = op {
            let i = *i as usize;
            if i >= n {
                continue;
            }
            if slots[i].is_some() || cp.scopes[k].len() != 1 || cp.leaders[k + 1] {
                return None;
            }
            match callee.ops.get(k + 1) {
                Some(Op::InitVar(0, s)) => slots[i] = Some(*s),
                _ => return None,
            }
        }
    }
    let mut seen: Vec<u32> = Vec::new();
    for s in slots.iter().flatten() {
        if seen.contains(s) {
            return None;
        }
        seen.push(*s);
    }
    Some(slots)
}

pub(super) fn emit_site(
    out: &mut Vec<Op>,
    layouts: &mut Vec<Rc<ScopeLayout>>,
    strs: &mut Vec<JsStr>,
    targets: &mut Vec<usize>,
    site: &Site,
    callee: &FuncCode,
    cp: &Plan,
    absorb: Option<&Obj>,
    caller_strs: usize,
    fb: bool,
    trace: &mut Vec<(usize, usize)>,
    guard: bool,
    rows: Option<&mut Vec<InlRow>>,
    acc: Option<(bool, Op)>,
) {
    let _ = caller_strs;
    let n = site.argc;
    let closed = guard && site.closed;
    let tidx = targets.len() as u32;
    if guard && !closed {
        targets.push(site.callee);
    }
    let guard_at = out.len();
    if closed {
        out.push(Op::Nop);
    } else if guard {
        match &acc {
            Some((set, _)) => {
                out.push(Op::GuardAcc(tidx, 0));
                if *set {
                    out.push(Op::Dup);
                    out.push(Op::Rot3);
                }
            }
            None => out.push(Op::GuardCall(tidx, n, 0)),
        }
    }
    let direct = if !guard && !fb && absorb.is_none() { direct_params(callee, cp, n) } else { None };
    if let Some(used) = &direct {
        layouts.push(callee.fn_layout.clone());
        out.push(Op::PushScope((layouts.len() - 1) as u32));
        if let Some(ts) = callee.this_slot {
            out.push(Op::Undefined);
            out.push(Op::InitVar(0, ts));
        }
        for k in (0..n as usize).rev() {
            match used[k] {
                Some(sl) => out.push(Op::InitVar(0, sl)),
                None => out.push(Op::Pop),
            }
        }
    } else {
        let s_layout = ScopeLayout::new(vec![JsStr::from(""); n as usize + 1], vec![false; n as usize + 1], Vec::new());
        layouts.push(s_layout);
        out.push(Op::PushScope((layouts.len() - 1) as u32));
        for k in (0..n).rev() {
            out.push(Op::InitVar(0, k));
        }
        if !guard {
            out.push(Op::Undefined);
        }
        out.push(Op::InitVar(0, n));
        if guard && acc.is_none() {
            out.push(Op::Pop);
        }
        layouts.push(callee.fn_layout.clone());
        out.push(Op::PushScope((layouts.len() - 1) as u32));
        if let Some(ts) = callee.this_slot {
            out.push(Op::GetVar(1, n));
            out.push(Op::InitVar(0, ts));
        }
    }
    let cl_base = layouts.len() as u32;
    for l in &callee.layouts {
        layouts.push(l.clone());
    }
    let sb = strs.len() as u32;
    for s in &callee.strs {
        strs.push(s.clone());
    }

    let lit = absorb.map(|_| {
        let rets: Vec<usize> = (0..callee.ops.len()).filter(|k| cp.depth[*k] >= 0 && matches!(callee.ops[*k], Op::Return)).collect();
        find_literal(callee, cp, rets[0]).unwrap()
    });
    let mut field_of: HashMap<usize, usize> = HashMap::default();
    if let Some(l) = &lit {
        for (i, (k, _)) in l.fields.iter().enumerate() {
            field_of.insert(*k, i);
        }
    }

    let mut cmap: Vec<usize> = vec![0; callee.ops.len() + 1];
    let mut jumps: Vec<usize> = Vec::new();
    let mut ends: Vec<usize> = Vec::new();
    for (k, op) in callee.ops.iter().enumerate() {
        cmap[k] = out.len();
        if cp.depth[k] < 0 {
            continue;
        }
        let b = (cp.scopes[k].len() - 1) as u32;
        if let (Some(l), Some(o)) = (&lit, absorb) {
            if k == l.q {
                continue;
            }
            if let Some(fi) = field_of.get(&k) {
                out.push(Op::InitVar(b + 2 + o.h, (o.slot0 + fi) as u32));
                continue;
            }
        }
        if let Some(used) = &direct {
            if let Op::GetArg(i) = op {
                if (*i as usize) < used.len() && used[*i as usize].is_some() {
                    out.push(Op::Nop);
                    continue;
                }
            }
            if k > 0 && cp.depth[k - 1] >= 0 {
                if let (Op::GetArg(i), Op::InitVar(0, _)) = (&callee.ops[k - 1], op) {
                    if (*i as usize) < used.len() && used[*i as usize].is_some() {
                        out.push(Op::Nop);
                        continue;
                    }
                }
            }
        }
        match op {
            Op::GetArg(i) => {
                if *i < n {
                    out.push(Op::GetVar(b + 1, *i));
                } else {
                    out.push(Op::Undefined);
                }
            }
            Op::GetVar(h, sl) if site.outer > 0 && resolve(&cp.scopes[k], *h).is_err() => out.push(Op::GetVar(h + site.outer + direct.is_none() as u32, *sl)),
            Op::SetVar(h, sl) if site.outer > 0 && resolve(&cp.scopes[k], *h).is_err() => out.push(Op::SetVar(h + site.outer + direct.is_none() as u32, *sl)),
            Op::ArgCount => out.push(Op::Num(n as f64)),
            Op::GetVar(h, sl) if fb => match resolve(&cp.scopes[k], *h) {
                Ok(_) => out.push(op.clone()),
                Err(r) => out.push(Op::GetVarEnv(tidx, r, *sl)),
            },
            Op::SetVar(h, sl) if fb => match resolve(&cp.scopes[k], *h) {
                Ok(_) => out.push(op.clone()),
                Err(r) => out.push(Op::SetVarEnv(tidx, r, *sl)),
            },
            Op::Return => {
                for _ in 0..b + if direct.is_some() { 1 } else { 2 } {
                    out.push(Op::PopScope);
                }
                ends.push(out.len());
                out.push(Op::Jump(0));
            }
            Op::PushScope(l) => out.push(Op::PushScope(cl_base + *l)),
            Op::Str(i) => out.push(Op::Str(sb + *i)),
            Op::GetGlobal(i) => out.push(Op::GetGlobal(sb + *i)),
            Op::GetProp(i) => out.push(Op::GetProp(sb + *i)),
            Op::SetProp(i) => out.push(Op::SetProp(sb + *i)),
            Op::InitProp(i) => out.push(Op::InitProp(sb + *i)),
            Op::HasProp(i) => out.push(Op::HasProp(sb + *i)),
            other => {
                if plan::target_of(other).is_some() {
                    jumps.push(out.len());
                }
                out.push(other.clone());
            }
        }
    }
    cmap[callee.ops.len()] = out.len();
    for k in 0..callee.ops.len() {
        for j in cmap[k]..cmap[k + 1] {
            trace.push((j, k));
        }
    }
    if let Some(rows) = rows {
        inl_rows(rows, callee, site.callee, guard_at, &cmap);
    }
    for i in jumps {
        let t = match &out[i] {
            Op::Jump(t)
            | Op::JumpIfFalse(t)
            | Op::JumpIfTrue(t)
            | Op::JumpIfFalseKeep(t)
            | Op::JumpIfTrueKeep(t)
            | Op::JumpIfNotNullishKeep(t)
            | Op::JumpIfNotUndefinedKeep(t) => *t,
            _ => continue,
        };
        let nt = cmap[t as usize] as u32;
        match &mut out[i] {
            Op::Jump(x)
            | Op::JumpIfFalse(x)
            | Op::JumpIfTrue(x)
            | Op::JumpIfFalseKeep(x)
            | Op::JumpIfTrueKeep(x)
            | Op::JumpIfNotNullishKeep(x)
            | Op::JumpIfNotUndefinedKeep(x) => *x = nt,
            _ => {}
        }
    }
    let mut pop_at = None;
    let mut over = None;
    if let Some((true, _)) = &acc {
        pop_at = Some(out.len());
        out.push(Op::Pop);
        over = Some(out.len());
        out.push(Op::Jump(0));
    }
    let slow = out.len() as u32;
    if guard && !closed {
        out.push(match &acc {
            Some((_, op)) => op.clone(),
            None => Op::Call(n),
        });
    }
    if let (Some(o), Some(_)) = (absorb, &lit) {
        for (fi, name) in o.names.iter().enumerate() {
            let sidx = strs.iter().position(|s| s.units() == name.units()).unwrap_or_else(|| {
                strs.push(name.clone());
                strs.len() - 1
            });
            out.push(Op::Dup);
            out.push(Op::GetProp(sidx as u32));
            out.push(Op::InitVar(o.h, (o.slot0 + fi) as u32));
        }
        out.push(Op::Pop);
    }
    let end = out.len() as u32;
    for e in ends {
        out[e] = Op::Jump(pop_at.map_or(end, |p| p as u32));
    }
    if let Some(j) = over {
        out[j] = Op::Jump(end);
    }
    if guard && !closed {
        out[guard_at] = match &acc {
            Some(_) => Op::GuardAcc(tidx, slow),
            None => Op::GuardCall(tidx, n, slow),
        };
    }
}

pub struct FbExpanded {
    pub code: FuncCode,
    pub targets: Vec<usize>,
    pub newpc: Vec<usize>,
    pub origin: Vec<Option<(usize, usize)>>,
}

pub(super) fn set_target(op: &mut Op, t: u32) {
    match op {
        Op::Jump(x)
        | Op::GuardCall(_, _, x)
        | Op::GuardFn(_, x)
        | Op::GuardProp(_, x)
        | Op::GuardAcc(_, x)
        | Op::HofGuard(_, x)
        | Op::HofElem(x)
        | Op::ForOfNext(x)
        | Op::ForInNext(x)
        | Op::VecLoop(_, x)
        | Op::TryStart(x)
        | Op::Gosub(x)
        | Op::JumpIfFalse(x)
        | Op::JumpIfTrue(x)
        | Op::JumpIfFalseKeep(x)
        | Op::JumpIfTrueKeep(x)
        | Op::JumpIfNotNullishKeep(x)
        | Op::JumpIfNotUndefinedKeep(x) => *x = t,
        _ => {}
    }
}

pub fn expand_fb(all: &[Rc<FuncCode>], idx: usize, chosen: &[(usize, usize)], accs: &[(usize, usize)], base_targets: &[usize]) -> Option<FbExpanded> {
    let caller = &*all[idx];
    let plan = plan::build(caller)?;
    if plan.env_mode {
        return None;
    }
    let n_ops = caller.ops.len();
    let guarded: HashSet<usize> = caller
        .ops
        .iter()
        .filter_map(|o| match o {
            Op::GuardCall(_, _, t) => Some(*t as usize),
            _ => None,
        })
        .collect();
    let mut sites: Vec<Site> = Vec::new();
    let mut cps: HashMap<usize, Plan> = HashMap::default();
    for &(pc, ci) in chosen {
        if sites.len() >= max_sites() || ci == idx || pc >= n_ops || plan.depth[pc] < 0 || guarded.contains(&pc) {
            continue;
        }
        let Op::Call(n) = caller.ops[pc] else { continue };
        if !cps.contains_key(&ci) {
            match callee_plan(&all[ci], caller.strict, true) {
                Some(p) => {
                    cps.insert(ci, p);
                }
                None => continue,
            }
        }
        sites.push(Site { pc, argc: n, callee: ci, absorb: None, closed: false, outer: 0 });
    }
    let mut acc_list: Vec<(usize, bool)> = Vec::new();
    for &(pc, ci) in accs {
        if sites.len() >= max_sites() || ci == idx || pc >= n_ops || plan.depth[pc] < 0 || guarded.contains(&pc) || sites.iter().any(|s| s.pc == pc) {
            continue;
        }
        let set = match caller.ops[pc] {
            Op::GetProp(_) => false,
            Op::SetProp(_) => true,
            _ => continue,
        };
        if !cps.contains_key(&ci) {
            match callee_plan(&all[ci], caller.strict, true) {
                Some(p) => {
                    cps.insert(ci, p);
                }
                None => continue,
            }
        }
        sites.push(Site { pc, argc: set as u32, callee: ci, absorb: None, closed: false, outer: 0 });
        acc_list.push((pc, set));
    }
    if sites.is_empty() {
        return None;
    }
    let acc_at: HashMap<usize, bool> = acc_list.iter().copied().collect();
    let site_at: HashMap<usize, usize> = sites.iter().enumerate().map(|(i, s)| (s.pc, i)).collect();
    let mut layouts: Vec<Rc<ScopeLayout>> = caller.layouts.clone();
    let mut strs: Vec<JsStr> = caller.strs.clone();
    let mut out: Vec<Op> = Vec::new();
    let mut org: Vec<Option<(usize, usize)>> = Vec::new();
    let mut newpc: Vec<usize> = vec![0; n_ops + 1];
    let mut caller_jumps: Vec<usize> = Vec::new();
    let mut targets: Vec<usize> = base_targets.to_vec();
    let mut extra_rows: Vec<InlRow> = Vec::new();
    for pc in 0..n_ops {
        newpc[pc] = out.len();
        if let Some(si) = site_at.get(&pc) {
            let site = &sites[*si];
            let callee = &*all[site.callee];
            let start = out.len();
            let mut trace = Vec::new();
            let acc = acc_at.get(&pc).map(|set| (*set, caller.ops[pc].clone()));
            emit_site(&mut out, &mut layouts, &mut strs, &mut targets, site, callee, &cps[&site.callee], None, 0, true, &mut trace, true, Some(&mut extra_rows), acc);
            org.resize(out.len(), None);
            for (j, k) in trace {
                org[j] = Some((site.callee, k));
            }
            if let Op::GuardCall(_, _, slow) | Op::GuardAcc(_, slow) = out[start] {
                org[slow as usize] = Some((idx, pc));
            }
            continue;
        }
        let op = caller.ops[pc].clone();
        if plan::target_of(&op).is_some() {
            caller_jumps.push(out.len());
        }
        out.push(op);
        org.push(Some((idx, pc)));
    }
    newpc[n_ops] = out.len();
    for i in caller_jumps {
        if let Some(t) = plan::target_of(&out[i]) {
            set_target(&mut out[i], newpc[t as usize] as u32);
        }
    }
    if out.len() > max_total_ops() {
        return None;
    }
    let code = copy_code_inl(caller, out, strs, layouts, caller.fn_layout.clone(), &newpc, extra_rows);
    plan::build(&code)?;
    Some(FbExpanded { code, targets, newpc, origin: org })
}

pub struct Tree {
    pub root: Rc<FuncCode>,
    pub targets: Vec<Vec<usize>>,
}

pub fn expand_tree(root: &Rc<FuncCode>) -> Tree {
    expand_tree_cold(root, &[])
}

pub fn expand_tree_cold(root: &Rc<FuncCode>, cold: &[bool]) -> Tree {
    let all = overture_engine::aot::flatten(root);
    let is_cold = |i: usize| cold.get(i).copied().unwrap_or(false);
    if !overture_base::options().opt_inline {
        return Tree { root: root.clone(), targets: vec![Vec::new(); all.len()] };
    }
    let memo = plan::CaptureMemo::enter();
    let definable: Vec<bool> = all.iter().map(|c| super::definable(c)).collect();
    let index = Index::build(&all);
    let prog = super::ea::Prog::build(&all, &definable);
    drop(memo);
    let use_ea = overture_base::options().opt_escape;
    let mut exps: Vec<Option<Expanded>> = (0..all.len())
        .map(|i| {
            if !definable[i] || is_cold(i) {
                return None;
            }
            let base = if use_ea { super::ea::run(&prog, i) } else { None };
            let base = base.or_else(|| expand(&all, &index, i, &definable));
            let src: &FuncCode = base.as_ref().map(|e| &e.code).unwrap_or(&*all[i]);
            let hofd = super::hof::rewrite(src);
            let vecd = super::autovec::rewrite(hofd.as_ref().unwrap_or(src));
            let newcode = vecd.or(hofd);
            match (base, newcode) {
                (Some(e), Some(code)) => Some(Expanded { code, targets: e.targets }),
                (None, Some(code)) => Some(Expanded { code, targets: Vec::new() }),
                (e, None) => e,
            }
        })
        .collect();
    for round in 1..lto_rounds() {
        let cur: Vec<Rc<FuncCode>> = (0..all.len())
            .map(|i| match &exps[i] {
                Some(e) => Rc::new(copy_code(&e.code, e.code.ops.clone(), e.code.strs.clone(), e.code.layouts.clone(), e.code.fn_layout.clone(), &[])),
                None => all[i].clone(),
            })
            .collect();
        let mut changed = false;
        for i in 0..all.len() {
            if !definable[i] || is_cold(i) {
                continue;
            }
            let init: Vec<usize> = exps[i].as_ref().map(|e| e.targets.clone()).unwrap_or_default();
            if let Some(e) = expand_round(&cur, &index, i, &definable, &init, round) {
                exps[i] = Some(Expanded { code: e.code, targets: e.targets });
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let targets = exps.iter().map(|e| e.as_ref().map(|x| x.targets.clone()).unwrap_or_default()).collect();
    let mut counter = 0;
    let root = rebuild(root, &mut counter, &mut exps);
    Tree { root, targets }
}

fn rebuild(c: &Rc<FuncCode>, counter: &mut usize, exps: &mut [Option<Expanded>]) -> Rc<FuncCode> {
    let i = *counter;
    *counter += 1;
    let children: Vec<Rc<FuncCode>> = c.funcs.iter().map(|f| rebuild(f, counter, exps)).collect();
    let changed = children.iter().zip(&c.funcs).any(|(a, b)| !Rc::ptr_eq(a, b));
    match exps[i].take() {
        Some(ex) => {
            let mut code = ex.code;
            code.funcs = children;
            Rc::new(code)
        }
        None if changed => {
            let mut code = copy_code(c, c.ops.clone(), c.strs.clone(), c.layouts.clone(), c.fn_layout.clone(), &[]);
            code.funcs = children;
            Rc::new(code)
        }
        None => c.clone(),
    }
}

pub fn expand_chosen(root: &Rc<FuncCode>, targets: &[Vec<usize>], chosen: &[Vec<(usize, usize)>]) -> (Tree, usize, Vec<Option<Vec<Option<(usize, usize)>>>>) {
    let all = overture_engine::aot::flatten(root);
    let mut exps: Vec<Option<Expanded>> = (0..all.len()).map(|_| None).collect();
    let mut out_targets: Vec<Vec<usize>> = (0..all.len()).map(|i| targets.get(i).cloned().unwrap_or_default()).collect();
    let mut sites = 0;
    let mut origins: Vec<Option<Vec<Option<(usize, usize)>>>> = vec![None; all.len()];
    for i in 0..all.len() {
        let Some(ch) = chosen.get(i) else { continue };
        if ch.is_empty() {
            continue;
        }
        let before = all[i].ops.iter().filter(|o| matches!(o, Op::GuardCall(..))).count();
        if let Some(e) = expand_fb(&all, i, ch, &[], &out_targets[i]) {
            sites += e.code.ops.iter().filter(|o| matches!(o, Op::GuardCall(..))).count().saturating_sub(before);
            out_targets[i] = e.targets.clone();
            origins[i] = Some(e.origin.clone());
            exps[i] = Some(Expanded { code: e.code, targets: e.targets });
        }
    }
    if sites == 0 {
        return (Tree { root: root.clone(), targets: out_targets }, 0, origins);
    }
    let mut counter = 0;
    let root = rebuild(root, &mut counter, &mut exps);
    (Tree { root, targets: out_targets }, sites, origins)
}
