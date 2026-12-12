use super::inline::{callee_plan_ex, copy_code, emit_site, set_target, Site};
use super::plan;
use overture_engine::bytecode::{FuncCode, Op, ScopeLayout};
use overture_engine::string::JsStr;
use overture_engine::vecloop::{encode, Kernel, Stmt, Tok};
use std::rc::Rc;

pub const NAMES: [&str; 8] = ["map", "filter", "forEach", "reduce", "some", "every", "find", "findIndex"];
const MAX_SITES: usize = 12;
const MAX_TOTAL_OPS: usize = 6000;

const ARR: u32 = 0;
const ACC: u32 = 1;
const IDX: u32 = 2;
const LEN: u32 = 3;
const CUR: u32 = 4;

#[derive(Clone, Copy, PartialEq)]
enum Hof {
    Map,
    Filter,
    ForEach,
    Reduce,
    Some,
    Every,
    Find,
    FindIndex,
}

impl Hof {
    fn of(id: usize) -> Hof {
        match id {
            0 => Hof::Map,
            1 => Hof::Filter,
            2 => Hof::ForEach,
            3 => Hof::Reduce,
            4 => Hof::Some,
            5 => Hof::Every,
            6 => Hof::Find,
            _ => Hof::FindIndex,
        }
    }

    fn argc(self) -> u32 {
        if self == Hof::Reduce {
            2
        } else {
            1
        }
    }

    fn cb_args(self) -> u32 {
        if self == Hof::Reduce {
            4
        } else {
            3
        }
    }
}

struct HofSite {
    pc: usize,
    end: usize,
    id: usize,
    func: usize,
    name: u32,
    init: Option<Op>,
}

fn simple_init(op: &Op) -> bool {
    matches!(op, Op::Num(_) | Op::Undefined | Op::Null | Op::True | Op::False | Op::Str(_) | Op::GetVar(..))
}

fn find_sites(code: &FuncCode, p: &plan::Plan) -> Vec<HofSite> {
    let n = code.ops.len();
    let mut sites: Vec<HofSite> = Vec::new();
    let mut pc = 0;
    while pc + 5 < n && sites.len() < MAX_SITES {
        let next = pc + 1;
        if p.depth[pc] < 0 || !matches!(code.ops[pc], Op::Dup) {
            pc = next;
            continue;
        }
        let (Op::GetProp(s), Op::Swap, Op::Closure(k)) = (&code.ops[pc + 1], &code.ops[pc + 2], &code.ops[pc + 3]) else {
            pc = next;
            continue;
        };
        let Some(name) = code.strs.get(*s as usize) else {
            pc = next;
            continue;
        };
        let Some(id) = NAMES.iter().position(|x| name.units().iter().copied().eq(x.encode_utf16())) else {
            pc = next;
            continue;
        };
        let kind = Hof::of(id);
        let (init, call_pc) = if kind == Hof::Reduce {
            if !simple_init(&code.ops[pc + 4]) {
                pc = next;
                continue;
            }
            (Some(code.ops[pc + 4].clone()), pc + 5)
        } else {
            (None, pc + 4)
        };
        if call_pc >= n || !matches!(code.ops[call_pc], Op::Call(c) if c == kind.argc()) {
            pc = next;
            continue;
        }
        if (pc + 1..=call_pc).any(|q| p.leaders[q] || p.depth[q] < 0) {
            pc = next;
            continue;
        }
        sites.push(HofSite { pc, end: call_pc, id, func: *k as usize, name: *s, init });
        pc = call_pc + 1;
    }
    sites
}

fn dbg_on() -> bool {
    overture_base::log::enabled(overture_base::log::Level::Debug, "hof")
}

fn intern(strs: &mut Vec<JsStr>, s: &str) -> u32 {
    let js = JsStr::from(s);
    if let Some(i) = strs.iter().position(|x| x.units() == js.units()) {
        return i as u32;
    }
    strs.push(js);
    (strs.len() - 1) as u32
}

struct Labels {
    refs: Vec<(usize, usize)>,
    pos: Vec<usize>,
}

const L_EXIT: usize = 0;
const L_SKIP: usize = 1;
const L_INC: usize = 2;
const L_FB: usize = 3;
const L_END: usize = 4;

impl Labels {
    fn new() -> Labels {
        Labels { refs: Vec::new(), pos: vec![usize::MAX; 5] }
    }

    fn at(&mut self, out: &mut Vec<Op>, l: usize, op: Op) {
        self.refs.push((out.len(), l));
        out.push(op);
    }

    fn place(&mut self, out: &Vec<Op>, l: usize) {
        self.pos[l] = out.len();
    }

    fn resolve(&self, out: &mut [Op]) {
        for (i, l) in &self.refs {
            set_target(&mut out[*i], self.pos[*l] as u32);
        }
    }
}

pub fn rewrite(code: &FuncCode) -> Option<FuncCode> {
    if !overture_base::options().opt_hof {
        return None;
    }
    let p = lazy_plan(code)?;
    if p.env_mode && !overture_base::options().opt_reg_scopes {
        if dbg_on() {
            overture_base::log::debug("hof", format_args!("hof {}: env mode", code.name.to_string()));
        }
        return None;
    }
    let found = find_sites(code, &p);
    let dbg = overture_base::log::enabled(overture_base::log::Level::Debug, "hof");
    if dbg {
        overture_base::log::debug("hof", format_args!("hof {}: {} sites", code.name.to_string(), found.len()));
    }
    let mut chosen: Vec<(HofSite, plan::Plan)> = Vec::new();
    for s in found {
        let Some(cf) = code.funcs.get(s.func) else { continue };
        if !cf.simple_params || cf.param_count > Hof::of(s.id).cb_args() {
            if dbg {
                overture_base::log::debug("hof", format_args!("hof reject params simple={} n={}", cf.simple_params, cf.param_count));
            }
            continue;
        }
        let Some(cp) = callee_plan_ex(cf, code.strict, false, true) else {
            if dbg {
                overture_base::log::debug("hof", format_args!("hof reject callee_plan strict={}/{} ops={} kind={:?}", cf.strict, code.strict, cf.ops.len(), cf.kind));
            }
            continue;
        };
        chosen.push((s, cp));
    }
    if chosen.is_empty() {
        return None;
    }

    let mut layouts: Vec<Rc<ScopeLayout>> = code.layouts.clone();
    let mut strs: Vec<JsStr> = code.strs.clone();
    let len_s = intern(&mut strs, "length");
    layouts.push(ScopeLayout::new(vec![JsStr::from(""); 6], vec![false; 6], Vec::new()));
    let loop_layout = (layouts.len() - 1) as u32;

    let n_ops = code.ops.len();
    let mut out: Vec<Op> = Vec::new();
    let mut newpc: Vec<usize> = vec![0; n_ops + 1];
    let mut caller_jumps: Vec<usize> = Vec::new();
    let mut si = 0;
    let mut pc = 0;
    while pc < n_ops {
        newpc[pc] = out.len();
        if si < chosen.len() && chosen[si].0.pc == pc {
            let (site, cp) = (&chosen[si].0, &chosen[si].1);
            let callee = &*code.funcs[site.func];
            emit_hof(&mut out, &mut layouts, &mut strs, site, callee, cp, loop_layout, len_s);
            for q in pc + 1..=site.end {
                newpc[q] = out.len();
            }
            pc = site.end + 1;
            si += 1;
            continue;
        }
        let op = code.ops[pc].clone();
        if plan::target_of(&op).is_some() {
            caller_jumps.push(out.len());
        }
        out.push(op);
        pc += 1;
    }
    newpc[n_ops] = out.len();
    for i in caller_jumps {
        if let Some(t) = plan::target_of(&out[i]) {
            set_target(&mut out[i], newpc[t as usize] as u32);
        }
    }
    if out.len() > MAX_TOTAL_OPS {
        return None;
    }
    let rewritten = copy_code(code, out, strs, layouts, code.fn_layout.clone(), &newpc);
    if plan::build(&rewritten).is_none() {
        if dbg {
            overture_base::log::debug("hof", format_args!("hof {}: rewritten plan failed ({} ops)", code.name.to_string(), rewritten.ops.len()));
            for (i, o) in rewritten.ops.iter().enumerate() {
                overture_base::log::debug("hof", format_args!("  {i}: {o:?}"));
            }
        }
        return None;
    }
    if p.env_mode {
        let rp = lazy_plan(&rewritten)?;
        let ok = !rp.env_mode || rewritten.ops.iter().enumerate().all(|(pc, o)| !matches!(o, Op::PushScope(l) if *l == loop_layout) || rp.depth[pc] < 0 || rp.reg_scope(pc));
        if !ok {
            if dbg {
                overture_base::log::debug("hof", format_args!("hof {}: loop scope not in registers", code.name.to_string()));
            }
            return None;
        }
    }
    Some(rewritten)
}

fn lazy_plan(code: &FuncCode) -> Option<plan::Plan> {
    if overture_base::options().opt_lazy_env {
        plan::build_lazy(code, &[])
    } else {
        plan::build(code)
    }
}

fn kernel_of(callee: &FuncCode, cp: &plan::Plan, kind: Hof) -> Option<Kernel> {
    if !overture_base::options().opt_hof_kernels || !matches!(kind, Hof::Map | Hof::Filter) {
        return None;
    }
    let mut st: Vec<(Vec<Tok>, bool)> = Vec::new();
    let mut done: Option<(Vec<Tok>, bool)> = None;
    let mut slots: overture_air::fx::HashMap<u32, Vec<Tok>> = overture_air::fx::HashMap::default();
    for (pc, op) in callee.ops.iter().enumerate() {
        if cp.depth[pc] < 0 {
            continue;
        }
        if done.is_some() {
            return None;
        }
        if plan::target_of(op).is_some() {
            return None;
        }
        match op {
            Op::Nop | Op::Plus | Op::ToNumeric => {}
            Op::GetArg(0) => st.push((vec![Tok::Load(0, 0)], false)),
            Op::GetArg(1) => st.push((vec![Tok::Idx], false)),
            Op::Num(c) => st.push((vec![Tok::Const(*c)], false)),
            Op::InitVar(0, s) => {
                let (a, _) = st.pop()?;
                if a.len() != 1 || !matches!(a[0], Tok::Load(..) | Tok::Idx) || slots.contains_key(s) {
                    return None;
                }
                slots.insert(*s, a);
            }
            Op::GetVar(0, s) => st.push((slots.get(s)?.clone(), false)),
            Op::Neg => {
                let (mut a, _) = st.pop()?;
                a.push(Tok::Neg);
                st.push((a, false));
            }
            Op::Not => {
                let (mut a, _) = st.pop()?;
                a.push(Tok::Not);
                st.push((a, true));
            }
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne | Op::StrictEq | Op::StrictNe => {
                let (b, bb) = st.pop()?;
                let (mut a, ab) = st.pop()?;
                let (t, isb) = match op {
                    Op::Add => (Tok::Add, false),
                    Op::Sub => (Tok::Sub, false),
                    Op::Mul => (Tok::Mul, false),
                    Op::Div => (Tok::Div, false),
                    Op::Mod => (Tok::Mod, false),
                    Op::Lt => (Tok::Lt, true),
                    Op::Le => (Tok::Le, true),
                    Op::Gt => (Tok::Gt, true),
                    Op::Ge => (Tok::Ge, true),
                    Op::Eq | Op::StrictEq => (Tok::Eq, true),
                    _ => (Tok::Ne, true),
                };
                if matches!(op, Op::Eq | Op::StrictEq | Op::Ne | Op::StrictNe) && (ab || bb) {
                    return None;
                }
                a.extend(b);
                a.push(t);
                st.push((a, isb));
            }
            Op::Return => {
                done = Some(st.pop()?);
                if !st.is_empty() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    let (toks, isb) = done?;
    if kind == Hof::Map && isb {
        return None;
    }
    let mode = if kind == Hof::Map { 1 } else { 2 };
    Some(Kernel { n_arr: 2, n_sc: 0, n_acc: 0, le: false, mode, stmts: vec![Stmt { store: true, target: 0, toks }] })
}

fn emit_hof(
    out: &mut Vec<Op>,
    layouts: &mut Vec<Rc<ScopeLayout>>,
    strs: &mut Vec<JsStr>,
    site: &HofSite,
    callee: &FuncCode,
    cp: &plan::Plan,
    loop_layout: u32,
    len_s: u32,
) {
    let kind = Hof::of(site.id);
    let mut lb = Labels::new();
    lb.at(out, L_FB, Op::HofGuard(site.id as u32, 0));
    out.push(Op::PushScope(loop_layout));
    out.push(Op::InitVar(0, ARR));
    out.push(Op::GetVar(0, ARR));
    out.push(Op::GetProp(len_s));
    out.push(Op::Plus);
    out.push(Op::InitVar(0, LEN));
    match kind {
        Hof::Map => {
            out.push(Op::GetVar(0, LEN));
            out.push(Op::NewArrayCap);
            out.push(Op::InitVar(0, ACC));
        }
        Hof::Filter => {
            out.push(Op::NewArray);
            out.push(Op::InitVar(0, ACC));
        }
        Hof::Some => {
            out.push(Op::False);
            out.push(Op::InitVar(0, ACC));
        }
        Hof::Every => {
            out.push(Op::True);
            out.push(Op::InitVar(0, ACC));
        }
        Hof::Find => {
            out.push(Op::Undefined);
            out.push(Op::InitVar(0, ACC));
        }
        Hof::FindIndex => {
            out.push(Op::Num(-1.0));
            out.push(Op::InitVar(0, ACC));
        }
        Hof::Reduce => {
            match &site.init {
                Some(Op::GetVar(d, s)) => out.push(Op::GetVar(d + 1, *s)),
                Some(init) => out.push(init.clone()),
                None => {}
            }
            out.push(Op::InitVar(0, ACC));
        }
        Hof::ForEach => {}
    }
    out.push(Op::Num(0.0));
    out.push(Op::InitVar(0, IDX));
    let kopt = kernel_of(callee, cp, kind);
    if overture_base::log::enabled(overture_base::log::Level::Debug, "hof") {
        overture_base::log::debug("hof", format_args!("hof kernel {:?}: {}", site.id, kopt.is_some()));
        if kopt.is_none() {
            for (i, o) in callee.ops.iter().enumerate() {
                overture_base::log::debug("hof", format_args!("  {i}: {o:?} depth={}", cp.depth[i]));
            }
        }
    }
    if let Some(kern) = kopt {
        strs.push(JsStr::new(encode(&kern)));
        let sidx = strs.len() - 1;
        if sidx < 1 << 16 {
            out.push(Op::Num(0.0));
            out.push(Op::GetVar(0, LEN));
            out.push(Op::GetVar(0, ARR));
            out.push(Op::GetVar(0, ACC));
            let kv = ((sidx as u32) << 16) | 4;
            let at = out.len();
            out.push(Op::VecLoop(kv, (at + 2) as u32));
            lb.at(out, L_EXIT, Op::Jump(0));
        }
    }
    let lp = out.len() as u32;
    out.push(Op::GetVar(0, IDX));
    out.push(Op::GetVar(0, LEN));
    out.push(Op::Lt);
    lb.at(out, L_EXIT, Op::JumpIfFalse(0));
    if kind == Hof::Map {
        out.push(Op::GetVar(0, ACC));
    }
    out.push(Op::GetVar(0, ARR));
    out.push(Op::GetVar(0, IDX));
    match kind {
        Hof::Find | Hof::FindIndex => out.push(Op::GetElem),
        _ => lb.at(out, if kind == Hof::Map { L_SKIP } else { L_INC }, Op::HofElem(0)),
    }
    match kind {
        Hof::Map | Hof::ForEach => {}
        Hof::Reduce => {
            out.push(Op::SetVar(0, CUR));
            out.push(Op::GetVar(0, ACC));
            out.push(Op::GetVar(0, CUR));
        }
        _ => {
            out.push(Op::SetVar(0, CUR));
            out.push(Op::GetVar(0, CUR));
        }
    }
    let used = callee.ops.iter().enumerate().filter(|(k, _)| cp.depth[*k] >= 0).filter_map(|(_, o)| if let Op::GetArg(i) = o { Some(*i + 1) } else { None }).max().unwrap_or(0);
    let base = if kind == Hof::Reduce { 2 } else { 1 };
    let argc = used.max(base).min(kind.cb_args());
    if argc > base {
        out.push(Op::GetVar(0, IDX));
    }
    if argc > base + 1 {
        out.push(Op::GetVar(0, ARR));
    }
    let cs = Site { pc: 0, argc, callee: 0, absorb: None, closed: false, outer: 1 };
    emit_site(out, layouts, strs, &mut Vec::new(), &cs, callee, cp, None, 0, false, &mut Vec::new(), false, None, None);
    match kind {
        Hof::Map => {
            out.push(Op::ArrayPushPriv);
            out.push(Op::Pop);
            lb.at(out, L_INC, Op::Jump(0));
            lb.place(out, L_SKIP);
            out.push(Op::ArrayHole);
            out.push(Op::Pop);
        }
        Hof::ForEach => out.push(Op::Pop),
        Hof::Reduce => out.push(Op::SetVar(0, ACC)),
        Hof::Filter => {
            lb.at(out, L_INC, Op::JumpIfFalse(0));
            out.push(Op::GetVar(0, ACC));
            out.push(Op::GetVar(0, CUR));
            out.push(Op::ArrayPushPriv);
            out.push(Op::Pop);
        }
        Hof::Some => {
            lb.at(out, L_INC, Op::JumpIfFalse(0));
            out.push(Op::True);
            out.push(Op::SetVar(0, ACC));
            lb.at(out, L_EXIT, Op::Jump(0));
        }
        Hof::Every => {
            lb.at(out, L_INC, Op::JumpIfTrue(0));
            out.push(Op::False);
            out.push(Op::SetVar(0, ACC));
            lb.at(out, L_EXIT, Op::Jump(0));
        }
        Hof::Find => {
            lb.at(out, L_INC, Op::JumpIfFalse(0));
            out.push(Op::GetVar(0, CUR));
            out.push(Op::SetVar(0, ACC));
            lb.at(out, L_EXIT, Op::Jump(0));
        }
        Hof::FindIndex => {
            lb.at(out, L_INC, Op::JumpIfFalse(0));
            out.push(Op::GetVar(0, IDX));
            out.push(Op::SetVar(0, ACC));
            lb.at(out, L_EXIT, Op::Jump(0));
        }
    }
    lb.place(out, L_INC);
    out.push(Op::GetVar(0, IDX));
    out.push(Op::Inc);
    out.push(Op::SetVar(0, IDX));
    out.push(Op::Jump(lp));
    lb.place(out, L_EXIT);
    if kind == Hof::ForEach {
        out.push(Op::Undefined);
    } else {
        out.push(Op::GetVar(0, ACC));
    }
    out.push(Op::PopScope);
    lb.at(out, L_END, Op::Jump(0));
    lb.place(out, L_FB);
    out.push(Op::Dup);
    out.push(Op::GetProp(site.name));
    out.push(Op::Swap);
    out.push(Op::Closure(site.func as u32));
    if let Some(init) = &site.init {
        out.push(init.clone());
    }
    out.push(Op::Call(kind.argc()));
    lb.place(out, L_END);
    lb.resolve(out);
}
