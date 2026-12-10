use crate::plan::{self, effect, is_leader_boundary, local_of, target_of, Plan};
use overture_engine::bytecode::{FuncCode, Op};
use overture_engine::object::ClosureKind;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub type Ty = u16;
pub const BOT: Ty = 0;
pub const UNDEF: Ty = 1;
pub const NULL: Ty = 1 << 1;
pub const BOOL: Ty = 1 << 2;
pub const NUM: Ty = 1 << 3;
pub const STR: Ty = 1 << 4;
pub const OBJ: Ty = 1 << 5;
pub const FUNC: Ty = 1 << 6;
pub const BIG: Ty = 1 << 7;
pub const SYM: Ty = 1 << 8;
pub const ANY: Ty = (1 << 9) - 1;
const NONPRIM: Ty = OBJ | FUNC | BIG;

pub fn only(t: Ty, want: Ty) -> bool {
    t != BOT && t & !want == 0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Av {
    pub t: Ty,
    pub f: u32,
}

const AV_ANY: Av = Av { t: ANY, f: 0 };

fn av(t: Ty) -> Av {
    Av { t, f: 0 }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Callee {
    Unknown,
    Fixed(u32),
}

#[derive(Clone, Debug, Default)]
pub struct FnFacts {
    pub escapes: bool,
    pub analyzed: bool,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub ty: HashMap<u32, Ty>,
    pub callee: HashMap<u32, u32>,
    pub fixed: HashMap<u32, u32>,
    pub callers: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub funcs: usize,
    pub analyzed: usize,
    pub private: usize,
    pub typed_params: usize,
    pub num_params: usize,
    pub num_rets: usize,
    pub typed_rets: usize,
    pub calls: usize,
    pub resolved_calls: usize,
    pub const_globals: usize,
    pub fixed_loads: usize,
    pub typed_pcs: usize,
    pub num_pcs: usize,
    pub rounds: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub sealed: bool,
    pub static_code: bool,
    pub closed: bool,
    pub funcs: Vec<FnFacts>,
    pub globals: HashMap<String, Ty>,
    pub const_funcs: HashMap<String, u32>,
    pub stats: Stats,
}

const UNSEALING_NAMES: &[&str] = &["globalThis", "window", "self", "global", "Reflect", "Proxy", "eval", "Function"];
const DYNAMIC_NAMES: &[&str] = &["eval", "Function", "require"];

fn name_is(s: &overture_engine::string::JsStr, n: &str) -> bool {
    s.units().iter().copied().eq(n.encode_utf16())
}

struct World {
    sealed: bool,
    static_code: bool,
}

fn unseal(sealed: &mut bool, why: &mut String, c: &FuncCode, what: &str) {
    *sealed = false;
    if why.is_empty() {
        *why = format!("{} {what}", c.name.to_string());
    }
}

fn scan_world(all: &[Rc<FuncCode>], aot: bool) -> World {
    let mut sealed = true;
    let mut why = String::new();
    let mut dynamic = false;
    for c in all {
        for op in &c.ops {
            match op {
                Op::GetGlobal(s) | Op::SetGlobal(s) | Op::TypeofGlobal(s) | Op::GetName(s) | Op::SetName(s) | Op::TypeofName(s) | Op::ResolveName(s) | Op::GetNameRef(s) => {
                    if let Some(n) = c.strs.get(*s as usize) {
                        if UNSEALING_NAMES.iter().any(|b| name_is(n, b)) {
                            unseal(&mut sealed, &mut why, c, &format!("{op:?}"));
                        }
                        if DYNAMIC_NAMES.iter().any(|b| name_is(n, b)) {
                            dynamic = true;
                        }
                    }
                    if matches!(op, Op::GetName(_) | Op::SetName(_) | Op::TypeofName(_) | Op::ResolveName(_) | Op::GetNameRef(_)) {
                        unseal(&mut sealed, &mut why, c, &format!("{op:?}"));
                    }
                }
                Op::LoadThis | Op::PushWith | Op::DeleteName(_) | Op::HolderThis | Op::SetNameRef(..) => unseal(&mut sealed, &mut why, c, &format!("{op:?}")),
                Op::DirectEval(..) | Op::TailDirectEval(..) | Op::DirectEvalSpread(_) | Op::CheckEvalVar(_) | Op::CheckEvalFunc(_) | Op::DeclareEvalVar(_) | Op::DeclareEvalFunc(_) | Op::DeclareEvalHoist(_) | Op::SetEvalVar(_) => {
                    unseal(&mut sealed, &mut why, c, &format!("{op:?}"));
                    dynamic = true;
                }
                Op::DynamicImport | Op::DynamicImportDefer | Op::DynamicImportSource => dynamic = true,
                _ => {}
            }
        }
        if !c.strict && c.this_slot.is_some() && !matches!(c.kind, ClosureKind::ClassConstructor | ClosureKind::DerivedConstructor) {
            unseal(&mut sealed, &mut why, c, "sloppy this");
        }
    }
    overture_base::log::debug("facts", format_args!("facts: world sealed={sealed} dynamic={dynamic} {why}"));
    World { sealed, static_code: aot }
}

struct Decls {
    funcs: HashMap<String, u32>,
    lex: HashMap<String, bool>,
    assigned: HashSet<String>,
}

fn child_index(all: &[Rc<FuncCode>]) -> Vec<Vec<u32>> {
    let mut out: Vec<Vec<u32>> = vec![Vec::new(); all.len()];
    fn walk(c: &Rc<FuncCode>, next: &mut u32, out: &mut Vec<Vec<u32>>) -> u32 {
        let me = *next;
        *next += 1;
        let mut kids = Vec::with_capacity(c.funcs.len());
        for f in &c.funcs {
            kids.push(walk(f, next, out));
        }
        out[me as usize] = kids;
        me
    }
    if let Some(r) = all.first() {
        let mut next = 0;
        walk(r, &mut next, &mut out);
    }
    out
}

fn scan_decls(all: &[Rc<FuncCode>], kids: &[Vec<u32>]) -> Decls {
    let mut d = Decls { funcs: HashMap::new(), lex: HashMap::new(), assigned: HashSet::new() };
    for c in all {
        for op in &c.ops {
            if let Op::SetGlobal(s) = op {
                if let Some(n) = c.strs.get(*s as usize) {
                    d.assigned.insert(n.to_string());
                }
            }
        }
    }
    let Some(root) = all.first() else { return d };
    let mut dup: HashSet<String> = HashSet::new();
    let mut seen_user = false;
    for pc in 0..root.ops.len() {
        match &root.ops[pc] {
            Op::CheckGlobalLex(_) | Op::CheckGlobalVar(_) | Op::CheckGlobalFunc(_) | Op::DeclareGlobalVar(_) | Op::Nop => {}
            Op::DeclareGlobalLex(s, mutable) => {
                if let Some(n) = root.strs.get(*s as usize) {
                    if d.lex.insert(n.to_string(), *mutable).is_some() {
                        dup.insert(n.to_string());
                    }
                }
            }
            Op::Closure(k) if !seen_user && matches!(root.ops.get(pc + 1), Some(Op::DeclareGlobalFunc(_))) => {
                let Some(Op::DeclareGlobalFunc(s)) = root.ops.get(pc + 1) else { continue };
                let (Some(n), Some(ch)) = (root.strs.get(*s as usize), kids[0].get(*k as usize)) else { continue };
                if d.funcs.insert(n.to_string(), *ch).is_some() {
                    dup.insert(n.to_string());
                }
            }
            Op::DeclareGlobalFunc(_) if pc > 0 && matches!(root.ops[pc - 1], Op::Closure(_)) && !seen_user => {}
            Op::DeclareGlobalFunc(s) => {
                if let Some(n) = root.strs.get(*s as usize) {
                    dup.insert(n.to_string());
                }
            }
            _ => seen_user = true,
        }
    }
    for n in dup {
        d.funcs.remove(&n);
        d.lex.remove(&n);
    }
    let lex: Vec<String> = d.lex.keys().cloned().collect();
    for n in lex {
        d.funcs.remove(&n);
    }
    d
}

#[derive(Clone, PartialEq)]
struct St {
    loc: Vec<Av>,
    stk: Vec<Av>,
}

struct An<'a> {
    all: &'a [Rc<FuncCode>],
    plans: Vec<Option<Rc<Plan>>>,
    kids: Vec<Vec<u32>>,
    closed: bool,
    const_funcs: HashMap<String, u32>,
    globals: HashMap<String, Ty>,
    lex_mut: HashMap<String, bool>,
    gid: HashMap<String, Av>,
    esc: Vec<bool>,
    arg_in: Vec<Vec<Ty>>,
    ret: Vec<Av>,
    bail: Vec<bool>,
    out: Vec<FnFacts>,
    changed: bool,
    callee_seen: Vec<HashMap<u32, Callee>>,
}

fn is_plain_fn(c: &FuncCode) -> bool {
    matches!(c.kind, ClosureKind::Normal | ClosureKind::Arrow) && !overture_engine::coro::resumable(c) && !c.is_class_constructor && c.simple_params
}

impl<'a> An<'a> {
    fn escape(&mut self, f: u32) {
        if f != 0 {
            let i = (f - 1) as usize;
            if !self.esc[i] {
                self.esc[i] = true;
                self.changed = true;
            }
        }
    }

    fn join(&mut self, a: Av, b: Av) -> Av {
        if a.t == BOT {
            return b;
        }
        if b.t == BOT {
            return a;
        }
        let f = if a.f == b.f {
            a.f
        } else {
            self.escape(a.f);
            self.escape(b.f);
            0
        };
        Av { t: a.t | b.t, f }
    }

    fn consume(&mut self, v: Av) {
        self.escape(v.f);
    }

    fn param(&self, f: usize, i: usize) -> Ty {
        if self.esc[f] || !self.closed {
            return ANY;
        }
        self.arg_in[f].get(i).copied().unwrap_or(ANY)
    }

    fn feed(&mut self, target: usize, args: &[Av]) {
        let k = self.arg_in[target].len();
        for i in 0..k {
            let t = args.get(i).map(|a| a.t).unwrap_or(UNDEF);
            let t = if t == BOT { BOT } else { t };
            let old = self.arg_in[target][i];
            let n = old | t;
            if n != old {
                self.arg_in[target][i] = n;
                self.changed = true;
            }
        }
    }

    fn raise_ret(&mut self, f: usize, v: Av) {
        let n = self.join(self.ret[f], v);
        if n != self.ret[f] {
            self.ret[f] = n;
            self.changed = true;
        }
    }

    fn global_av(&self, name: &str) -> Av {
        if self.closed {
            if let Some(f) = self.const_funcs.get(name) {
                return Av { t: FUNC, f: f + 1 };
            }
        }
        match name {
            "undefined" => return av(UNDEF),
            "NaN" | "Infinity" => return av(NUM),
            _ => {}
        }
        if let Some(g) = self.gid.get(name) {
            if g.f != 0 {
                return *g;
            }
        }
        if let Some(t) = self.globals.get(name) {
            let konst = self.lex_mut.get(name) == Some(&false);
            if *t != BOT && (konst || self.closed) {
                return av(*t);
            }
        }
        AV_ANY
    }

    fn bail_fn(&mut self, f: usize) {
        let code = self.all[f].clone();
        for op in code.ops.iter() {
            match op {
                Op::Closure(k) => {
                    if let Some(ch) = self.kids[f].get(*k as usize) {
                        self.escape(*ch + 1);
                    }
                }
                Op::GetGlobal(s) => {
                    let g = self.global_av(&code.strs[*s as usize].to_string());
                    self.escape(g.f);
                }
                _ => {}
            }
        }
        self.raise_ret(f, AV_ANY);
    }

    fn merge(&mut self, entry: &mut [Option<St>], work: &mut Vec<usize>, t: usize, mut st: St, plan: &Plan) {
        if t >= entry.len() || plan.depth[t] < 0 {
            for v in st.stk.drain(..) {
                self.consume(v);
            }
            return;
        }
        let d = plan.depth[t] as usize;
        while st.stk.len() > d {
            let v = st.stk.pop().unwrap();
            self.consume(v);
        }
        while st.stk.len() < d {
            st.stk.insert(0, AV_ANY);
        }
        match entry[t].take() {
            None => {
                entry[t] = Some(st);
                work.push(t);
            }
            Some(old) => {
                let mut n = old.clone();
                for i in 0..n.loc.len() {
                    n.loc[i] = self.join(old.loc[i], st.loc[i]);
                }
                for i in 0..n.stk.len() {
                    n.stk[i] = self.join(old.stk[i], st.stk[i]);
                }
                if n != old {
                    work.push(t);
                }
                entry[t] = Some(n);
            }
        }
    }

    fn record(&mut self, f: usize, pc: usize, v: Av) {
        let e = self.out[f].ty.entry(pc as u32).or_insert(BOT);
        *e |= v.t;
    }

    fn note_call(&mut self, f: usize, pc: usize, callee: Av) {
        let c = if callee.f != 0 { Callee::Fixed(callee.f - 1) } else { Callee::Unknown };
        let m = &mut self.callee_seen[f];
        match m.get(&(pc as u32)) {
            None => {
                m.insert(pc as u32, c);
            }
            Some(old) if *old != c => {
                m.insert(pc as u32, Callee::Unknown);
            }
            _ => {}
        }
    }

    fn run_fn(&mut self, f: usize) {
        let code = self.all[f].clone();
        let plan = match &self.plans[f] {
            Some(p) if !self.bail[f] => p.clone(),
            _ => {
                self.bail_fn(f);
                return;
            }
        };
        let n = code.ops.len();
        let nl = plan.locals.len();
        let has_try = code.ops.iter().any(|o| matches!(o, Op::TryStart(_)));
        let opaque = plan.env_mode;
        let init: Vec<Av> = (0..nl).map(|l| if plan.locals[l].special || opaque { AV_ANY } else { av(UNDEF) }).collect();
        let mut scope_locals: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, l) in plan.locals.iter().enumerate() {
            if l.sid != crate::plan::FN_SID {
                scope_locals.entry(l.sid).or_default().push(i);
            }
        }
        let mut entry: Vec<Option<St>> = vec![None; n];
        let mut work: Vec<usize> = Vec::new();
        if n == 0 {
            return;
        }
        entry[0] = Some(St { loc: init, stk: Vec::new() });
        work.push(0);
        let mut guard = 0usize;
        while let Some(s) = work.pop() {
            guard += 1;
            if guard > 200_000 {
                self.bail[f] = true;
                self.changed = true;
                return;
            }
            let Some(mut st) = entry[s].clone() else { continue };
            let mut pc = s;
            loop {
                let op = &code.ops[pc];
                if !self.step(f, &code, &plan, pc, &mut st, has_try, opaque, &scope_locals, &mut entry, &mut work) {
                    self.bail[f] = true;
                    self.changed = true;
                    return;
                }
                let fall = !matches!(op, Op::Return | Op::Throw | Op::Jump(_) | Op::Ret);
                if !fall {
                    break;
                }
                if pc + 1 >= n {
                    break;
                }
                if is_leader_boundary(op) || plan.leaders[pc + 1] {
                    let next = st.clone();
                    self.merge(&mut entry, &mut work, pc + 1, next, &plan);
                    break;
                }
                pc += 1;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, f: usize, code: &FuncCode, plan: &Plan, pc: usize, st: &mut St, has_try: bool, opaque: bool, scope_locals: &HashMap<usize, Vec<usize>>, entry: &mut [Option<St>], work: &mut Vec<usize>) -> bool {
        let op = &code.ops[pc];
        let pop = |st: &mut St| st.stk.pop().unwrap_or(AV_ANY);
        match op {
            Op::Undefined => st.stk.push(av(UNDEF)),
            Op::Null => st.stk.push(av(NULL)),
            Op::True | Op::False => st.stk.push(av(BOOL)),
            Op::Num(_) => st.stk.push(av(NUM)),
            Op::Str(_) => st.stk.push(av(STR)),
            Op::Pop => {
                pop(st);
            }
            Op::Dup => {
                let a = st.stk.last().copied().unwrap_or(AV_ANY);
                st.stk.push(a);
            }
            Op::Dup2 => {
                let k = st.stk.len();
                if k < 2 {
                    return false;
                }
                let (a, b) = (st.stk[k - 2], st.stk[k - 1]);
                st.stk.push(a);
                st.stk.push(b);
            }
            Op::Swap => {
                let k = st.stk.len();
                if k < 2 {
                    return false;
                }
                st.stk.swap(k - 1, k - 2);
            }
            Op::GetVar(h, s) => {
                let v = match local_of(plan, pc, *h, *s) {
                    Some(l) if !opaque => st.loc.get(l).copied().unwrap_or(AV_ANY),
                    _ => AV_ANY,
                };
                st.stk.push(v);
            }
            Op::SetVar(h, s) | Op::InitVar(h, s) => {
                let v = pop(st);
                match local_of(plan, pc, *h, *s) {
                    Some(l) if !opaque && !plan.locals[l].special => {
                        if has_try {
                            self.consume(v);
                            st.loc[l] = Av { t: v.t, f: 0 };
                        } else {
                            st.loc[l] = v;
                        }
                    }
                    _ => self.consume(v),
                }
            }
            Op::PushScope(_) => {
                if !opaque {
                    if let Some(ls) = scope_locals.get(&pc) {
                        for &l in ls {
                            let old = st.loc[l];
                            self.consume(old);
                            st.loc[l] = av(UNDEF);
                        }
                    }
                }
            }
            Op::GetArg(i) => st.stk.push(av(self.param(f, *i as usize))),
            Op::GetGlobal(s) => {
                let name = code.strs[*s as usize].to_string();
                let g = self.global_av(&name);
                if g.f != 0 {
                    self.out[f].fixed.insert(pc as u32, g.f - 1);
                }
                st.stk.push(g);
            }
            Op::Closure(k) => {
                let ch = self.kids[f].get(*k as usize).copied();
                match ch {
                    Some(c) if is_plain_fn(&self.all[c as usize]) && self.all[c as usize].func_slot.is_none() && self.all[c as usize].self_slot.is_none() && !(self.all[c as usize].args_slot.is_some() && !self.all[c as usize].strict) => {
                        st.stk.push(Av { t: FUNC, f: c + 1 })
                    }
                    Some(c) => {
                        self.escape(c + 1);
                        st.stk.push(av(FUNC));
                    }
                    None => st.stk.push(av(FUNC)),
                }
            }
            Op::DeclareGlobalFunc(s) => {
                let v = pop(st);
                let name = code.strs[*s as usize].to_string();
                let keep = f == 0 && self.closed && self.const_funcs.get(&name).is_some_and(|x| x + 1 == v.f);
                if !keep {
                    self.consume(v);
                }
            }
            Op::InitGlobalLex(s) => {
                let v = pop(st);
                let name = code.strs[*s as usize].to_string();
                if f == 0 && self.lex_mut.get(&name) == Some(&false) {
                    if !self.closed {
                        self.consume(v);
                    }
                    let old = self.gid.get(&name).copied().unwrap_or_default();
                    let n = self.join(old, v);
                    if n != old {
                        self.gid.insert(name.clone(), n);
                        self.changed = true;
                    }
                } else {
                    self.consume(v);
                }
                let e = self.globals.entry(name).or_insert(BOT);
                if *e | v.t != *e {
                    *e |= v.t;
                    self.changed = true;
                }
            }
            Op::SetGlobal(s) => {
                let v = pop(st);
                self.consume(v);
                let name = code.strs[*s as usize].to_string();
                if let Some(e) = self.globals.get_mut(&name) {
                    if *e | v.t != *e {
                        *e |= v.t;
                        self.changed = true;
                    }
                }
            }
            Op::GetProp(k) => {
                let r = pop(st);
                self.consume(r);
                let len = name_is(&code.strs[*k as usize], "length");
                st.stk.push(av(if len && only(r.t, STR) { NUM } else { ANY }));
            }
            Op::Call(argc) => {
                let n = *argc as usize;
                if st.stk.len() < n + 2 {
                    return false;
                }
                let args: Vec<Av> = st.stk.split_off(st.stk.len() - n);
                let this = pop(st);
                let callee = pop(st);
                for a in &args {
                    self.consume(*a);
                }
                self.consume(this);
                self.note_call(f, pc, callee);
                let mut r = AV_ANY;
                if callee.f != 0 {
                    let t = (callee.f - 1) as usize;
                    self.feed(t, &args);
                    if is_plain_fn(&self.all[t]) {
                        r = self.ret[t];
                    }
                }
                st.stk.push(r);
            }
            Op::New(argc) => {
                let n = *argc as usize;
                if st.stk.len() < n + 1 {
                    return false;
                }
                let args: Vec<Av> = st.stk.split_off(st.stk.len() - n);
                let callee = pop(st);
                for a in &args {
                    self.consume(*a);
                }
                self.consume(callee);
                st.stk.push(av(OBJ));
            }
            Op::GuardCall(..) => {}
            Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::Exp | Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl | Op::Shr => {
                let b = pop(st);
                let a = pop(st);
                self.consume(a);
                self.consume(b);
                let t = if a.t == BOT || b.t == BOT { BOT } else if (a.t | b.t) & NONPRIM == 0 { NUM } else { NUM | BIG };
                st.stk.push(av(t));
            }
            Op::UShr => {
                let b = pop(st);
                let a = pop(st);
                self.consume(a);
                self.consume(b);
                st.stk.push(av(if a.t == BOT || b.t == BOT { BOT } else { NUM }));
            }
            Op::Add => {
                let b = pop(st);
                let a = pop(st);
                self.consume(a);
                self.consume(b);
                let t = if a.t == BOT || b.t == BOT {
                    BOT
                } else if only(a.t, STR) || only(b.t, STR) {
                    STR
                } else if (a.t | b.t) & (NONPRIM | STR) == 0 {
                    NUM
                } else {
                    NUM | STR | BIG
                };
                st.stk.push(av(t));
            }
            Op::Neg | Op::Inc | Op::Dec | Op::ToNumeric | Op::BitNot => {
                let a = pop(st);
                self.consume(a);
                let t = if a.t == BOT { BOT } else if a.t & NONPRIM == 0 { NUM } else { NUM | BIG };
                st.stk.push(av(t));
            }
            Op::Plus => {
                let a = pop(st);
                self.consume(a);
                st.stk.push(av(if a.t == BOT { BOT } else { NUM }));
            }
            Op::StrictEq | Op::StrictNe | Op::Eq | Op::Ne => {
                pop(st);
                pop(st);
                st.stk.push(av(BOOL));
            }
            Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::In | Op::InstanceOf => {
                let b = pop(st);
                let a = pop(st);
                self.consume(a);
                self.consume(b);
                st.stk.push(av(BOOL));
            }
            Op::Not => {
                pop(st);
                st.stk.push(av(BOOL));
            }
            Op::Typeof => {
                pop(st);
                st.stk.push(av(STR));
            }
            Op::NewObject | Op::NewArray | Op::NewArrayCap => {
                if matches!(op, Op::NewArrayCap) {
                    let c = pop(st);
                    self.consume(c);
                }
                st.stk.push(av(OBJ));
            }
            Op::InitProp(_) | Op::ArrayPush | Op::ArrayPushPriv => {
                let v = pop(st);
                self.consume(v);
                let o = pop(st);
                self.consume(o);
                st.stk.push(av(OBJ));
            }
            Op::JumpIfFalse(t) | Op::JumpIfTrue(t) => {
                pop(st);
                let s2 = st.clone();
                self.merge(entry, work, *t as usize, s2, plan);
            }
            Op::JumpIfFalseKeep(t) | Op::JumpIfTrueKeep(t) | Op::JumpIfNotNullishKeep(t) | Op::JumpIfNotUndefinedKeep(t) => {
                let s2 = st.clone();
                self.merge(entry, work, *t as usize, s2, plan);
            }
            Op::Jump(t) => {
                let s2 = st.clone();
                self.merge(entry, work, *t as usize, s2, plan);
            }
            Op::Return => {
                let v = pop(st);
                if self.esc[f] {
                    self.consume(v);
                    self.raise_ret(f, Av { t: v.t, f: 0 });
                } else {
                    self.raise_ret(f, v);
                }
            }
            Op::Throw => {
                let v = pop(st);
                self.consume(v);
            }
            Op::TryStart(t) => {
                for l in 0..st.loc.len() {
                    let v = st.loc[l];
                    self.consume(v);
                }
                let s2 = St { loc: vec![AV_ANY; st.loc.len()], stk: st.stk.iter().map(|_| AV_ANY).collect() };
                self.merge(entry, work, *t as usize, s2, plan);
            }
            Op::CopyScope => {}
            Op::Gosub(_) | Op::Ret | Op::StashRet | Op::UnstashRet | Op::Yield | Op::Await | Op::GeneratorStart | Op::YieldDelegate | Op::BindThis(..) => return false,
            _ => {
                let Some((pops, pushes)) = effect(op) else { return false };
                if st.stk.len() < pops {
                    return false;
                }
                for _ in 0..pops {
                    let v = pop(st);
                    self.consume(v);
                }
                if let Some(t) = target_of(op) {
                    let mut s2 = st.clone();
                    for _ in 0..pushes {
                        s2.stk.push(AV_ANY);
                    }
                    self.merge(entry, work, t as usize, s2, plan);
                }
                for _ in 0..pushes {
                    st.stk.push(AV_ANY);
                }
            }
        }
        if let Some(t) = target_of(op) {
            if matches!(op, Op::GuardCall(..)) {
                let s2 = st.clone();
                self.merge(entry, work, t as usize, s2, plan);
            }
        }
        if let Some(top) = st.stk.last().copied() {
            let (_, pushes) = effect(op).unwrap_or((0, 0));
            if pushes >= 1 && !matches!(op, Op::Dup | Op::Dup2 | Op::Swap | Op::JumpIfFalseKeep(_) | Op::JumpIfTrueKeep(_) | Op::JumpIfNotNullishKeep(_) | Op::JumpIfNotUndefinedKeep(_)) {
                self.record(f, pc, top);
            }
        }
        true
    }
}

pub fn speculate(all: &[Rc<FuncCode>]) -> Facts {
    analyze_with(all, true, overture_base::options().opt_facts)
}

pub fn analyze(all: &[Rc<FuncCode>]) -> Facts {
    let o = overture_base::options();
    analyze_with(all, o.build_aot, o.opt_facts)
}

pub fn analyze_with(all: &[Rc<FuncCode>], aot: bool, enabled: bool) -> Facts {
    let n = all.len();
    if !enabled || n == 0 {
        return Facts { funcs: vec![FnFacts::default(); n], ..Default::default() };
    }
    let world = scan_world(all, aot);
    let closed = world.sealed && world.static_code;
    let kids = child_index(all);
    let decls = scan_decls(all, &kids);
    let mut const_funcs: HashMap<String, u32> = HashMap::new();
    if closed {
        for (name, f) in &decls.funcs {
            if !decls.assigned.contains(name) && is_plain_fn(&all[*f as usize]) {
                const_funcs.insert(name.clone(), *f);
            }
        }
    }
    let plans: Vec<Option<Rc<Plan>>> = all.iter().map(|c| plan::build(c).map(Rc::new)).collect();
    let mut an = An {
        all,
        plans,
        kids,
        closed,
        const_funcs,
        globals: decls.lex.keys().map(|k| (k.clone(), BOT)).collect(),
        lex_mut: decls.lex.clone(),
        gid: HashMap::new(),
        esc: vec![false; n],
        arg_in: all.iter().map(|c| vec![BOT; c.param_count as usize]).collect(),
        ret: vec![Av::default(); n],
        bail: vec![false; n],
        out: vec![FnFacts::default(); n],
        changed: false,
        callee_seen: vec![HashMap::new(); n],
    };
    an.esc[0] = true;
    for (i, c) in all.iter().enumerate() {
        if !is_plain_fn(c) {
            an.esc[i] = true;
        }
        if overture_engine::coro::resumable(c) || c.ops.iter().any(|o| matches!(o, Op::Gosub(_) | Op::Ret)) {
            an.bail[i] = true;
        }
    }
    let mut rounds = 0;
    loop {
        rounds += 1;
        an.changed = false;
        for f in 0..n {
            an.out[f] = FnFacts::default();
            an.callee_seen[f].clear();
        }
        for f in 0..n {
            an.run_fn(f);
        }
        if !an.changed {
            break;
        }
        if rounds > 30 {
            return Facts { funcs: vec![FnFacts::default(); n], ..Default::default() };
        }
    }
    let mut stats = Stats { funcs: n, rounds, ..Default::default() };
    let mut funcs = std::mem::take(&mut an.out);
    for f in 0..n {
        let ff = &mut funcs[f];
        ff.escapes = an.esc[f];
        ff.analyzed = !an.bail[f] && an.plans[f].is_some();
        ff.params = (0..all[f].param_count as usize).map(|i| an.param(f, i)).collect();
        ff.ret = if ff.analyzed { an.ret[f].t } else { ANY };
        ff.ty.retain(|_, t| *t != BOT && *t != ANY);
        if !ff.analyzed {
            ff.ty.clear();
            ff.fixed.clear();
        }
        for (pc, c) in &an.callee_seen[f] {
            stats.calls += 1;
            if let Callee::Fixed(t) = c {
                if ff.analyzed {
                    ff.callee.insert(*pc, *t);
                    stats.resolved_calls += 1;
                }
            }
        }
    }
    let edges: Vec<(usize, u32, u32)> = funcs.iter().enumerate().flat_map(|(f, ff)| ff.callee.iter().map(move |(pc, t)| (f, *pc, *t)).collect::<Vec<_>>()).collect();
    for (f, pc, t) in edges {
        funcs[t as usize].callers.push((f as u32, pc));
    }
    for ff in funcs.iter() {
        if ff.analyzed {
            stats.analyzed += 1;
        }
        if !ff.escapes {
            stats.private += 1;
        }
        stats.typed_params += ff.params.iter().filter(|t| **t != ANY && **t != BOT).count();
        stats.num_params += ff.params.iter().filter(|t| **t == NUM).count();
        if ff.ret == NUM {
            stats.num_rets += 1;
        }
        if ff.ret != ANY && ff.ret != BOT {
            stats.typed_rets += 1;
        }
        stats.fixed_loads += ff.fixed.len();
        stats.typed_pcs += ff.ty.len();
        stats.num_pcs += ff.ty.values().filter(|t| **t == NUM).count();
    }
    stats.const_globals = an.const_funcs.len();
    let globals = an.globals.iter().filter(|(k, _)| an.lex_mut.get(*k) == Some(&false) || closed).map(|(k, v)| (k.clone(), *v)).collect();
    Facts { sealed: world.sealed, static_code: world.static_code, closed, funcs, globals, const_funcs: an.const_funcs.clone(), stats }
}

impl Facts {
    pub fn func(&self, f: usize) -> Option<&FnFacts> {
        self.funcs.get(f)
    }

    pub fn ty_at(&self, f: usize, pc: usize) -> Ty {
        self.funcs.get(f).and_then(|x| x.ty.get(&(pc as u32)).copied()).unwrap_or(ANY)
    }

    pub fn callee_at(&self, f: usize, pc: usize) -> Option<usize> {
        self.funcs.get(f).and_then(|x| x.callee.get(&(pc as u32))).map(|t| *t as usize)
    }

    pub fn fixed_global(&self, f: usize, pc: usize) -> Option<usize> {
        self.funcs.get(f).and_then(|x| x.fixed.get(&(pc as u32))).map(|t| *t as usize)
    }

    pub fn arrivals(&self, f: usize) -> Option<&[Ty]> {
        let x = self.funcs.get(f)?;
        if x.escapes {
            None
        } else {
            Some(&x.params)
        }
    }

    pub fn ret_of(&self, f: usize) -> Ty {
        self.funcs.get(f).map(|x| x.ret).unwrap_or(ANY)
    }

    pub fn merge_hints(&self, p: &mut crate::predict::Prediction, all: &[Rc<FuncCode>]) -> usize {
        let mut n = 0;
        while p.funcs.len() < all.len() {
            p.funcs.push(Rc::new(crate::predict::FnPred::default()));
        }
        for (f, ff) in self.funcs.iter().enumerate() {
            if !ff.analyzed || f >= all.len() {
                continue;
            }
            let ops = &all[f].ops;
            let mut pcs: Vec<usize> = ff.ty.iter().filter(|(_, t)| **t == NUM).map(|(pc, _)| *pc as usize).filter(|pc| *pc < ops.len()).collect();
            if pcs.is_empty() {
                continue;
            }
            pcs.sort();
            let old = &p.funcs[f];
            let mut hints = if old.hints.len() == ops.len() { old.hints.clone() } else { vec![0u8; ops.len()] };
            let mut changed = false;
            for pc in pcs {
                if hints[pc] != 0 {
                    continue;
                }
                hints[pc] = match ops[pc] {
                    Op::Add => plan::HINT_NUM,
                    Op::GetArg(_) | Op::Call(_) | Op::GetGlobal(_) | Op::GetProp(_) | Op::GetElem | Op::GetVar(..) | Op::GetVarEnv(..) => plan::HINT_RNUM,
                    _ => continue,
                };
                changed = true;
                n += 1;
            }
            if changed {
                p.funcs[f] = Rc::new(crate::predict::FnPred { hints, props: old.props.clone() });
            }
        }
        n
    }

    pub fn summary(&self) -> String {
        let s = &self.stats;
        format!(
            "facts: closed={} sealed={} static={} funcs={} analyzed={} private={} params(typed={} num={}) rets(typed={} num={}) calls={} resolved={} const_globals={} fixed_loads={} typed_pcs={} num_pcs={} rounds={}",
            self.closed, self.sealed, self.static_code, s.funcs, s.analyzed, s.private, s.typed_params, s.num_params, s.typed_rets, s.num_rets, s.calls, s.resolved_calls, s.const_globals, s.fixed_loads, s.typed_pcs, s.num_pcs, s.rounds
        )
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::new();
        let put = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
        put(&mut v, 0x4F56_4654);
        put(&mut v, self.closed as u32 | (self.sealed as u32) << 1 | (self.static_code as u32) << 2);
        put(&mut v, self.funcs.len() as u32);
        for ff in &self.funcs {
            put(&mut v, ff.escapes as u32 | (ff.analyzed as u32) << 1 | (ff.ret as u32) << 16);
            put(&mut v, ff.params.len() as u32);
            for p in &ff.params {
                put(&mut v, *p as u32);
            }
            let mut ty: Vec<(&u32, &Ty)> = ff.ty.iter().collect();
            ty.sort();
            put(&mut v, ty.len() as u32);
            for (pc, t) in ty {
                put(&mut v, *pc);
                put(&mut v, *t as u32);
            }
            for m in [&ff.callee, &ff.fixed] {
                let mut e: Vec<(&u32, &u32)> = m.iter().collect();
                e.sort();
                put(&mut v, e.len() as u32);
                for (pc, t) in e {
                    put(&mut v, *pc);
                    put(&mut v, *t);
                }
            }
        }
        v
    }

    pub fn decode(b: &[u8]) -> Option<Facts> {
        let mut p = 0usize;
        let mut get = || -> Option<u32> {
            let x = u32::from_le_bytes(b.get(p..p + 4)?.try_into().ok()?);
            p += 4;
            Some(x)
        };
        if get()? != 0x4F56_4654 {
            return None;
        }
        let w = get()?;
        let n = get()? as usize;
        let mut funcs = Vec::with_capacity(n);
        for _ in 0..n {
            let h = get()?;
            let mut ff = FnFacts { escapes: h & 1 != 0, analyzed: h & 2 != 0, ret: (h >> 16) as Ty, ..Default::default() };
            let k = get()?;
            for _ in 0..k {
                ff.params.push(get()? as Ty);
            }
            let k = get()?;
            for _ in 0..k {
                let pc = get()?;
                ff.ty.insert(pc, get()? as Ty);
            }
            for which in 0..2 {
                let k = get()?;
                for _ in 0..k {
                    let pc = get()?;
                    let t = get()?;
                    if which == 0 {
                        ff.callee.insert(pc, t);
                    } else {
                        ff.fixed.insert(pc, t);
                    }
                }
            }
            funcs.push(ff);
        }
        let edges: Vec<(usize, u32, u32)> = funcs.iter().enumerate().flat_map(|(f, ff): (usize, &FnFacts)| ff.callee.iter().map(move |(pc, t)| (f, *pc, *t)).collect::<Vec<_>>()).collect();
        for (f, pc, t) in edges {
            if let Some(x) = funcs.get_mut(t as usize) {
                x.callers.push((f as u32, pc));
            }
        }
        Some(Facts { closed: w & 1 != 0, sealed: w & 2 != 0, static_code: w & 4 != 0, funcs, ..Default::default() })
    }
}

static RUNTIME: std::sync::OnceLock<Facts> = std::sync::OnceLock::new();

pub fn install(f: Facts) {
    let _ = RUNTIME.set(f);
}

pub fn runtime() -> Option<&'static Facts> {
    RUNTIME.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts_of(src: &str, aot: bool) -> (Facts, Vec<Rc<FuncCode>>) {
        let mut code = overture_engine::compiler::compile_script_in(src, Rc::from("t.js")).map_err(|e| e.0).unwrap();
        if let Some(c) = Rc::get_mut(&mut code) {
            for op in c.ops.iter_mut() {
                match op {
                    Op::StashRet => *op = Op::Pop,
                    Op::UnstashRet => *op = Op::Undefined,
                    _ => {}
                }
            }
        }
        let all = overture_engine::aot::flatten(&code);
        (analyze_with(&all, aot, true), all)
    }

    fn idx(all: &[Rc<FuncCode>], name: &str) -> usize {
        all.iter().position(|c| c.name.to_string() == name).unwrap()
    }

    #[test]
    fn numeric_params_and_returns_flow_in_closed_world() {
        let (f, all) = facts_of("function sq(x) { return x * x; }\nfunction run(n) { let s = 0; for (let i = 0; i < n; i++) s += sq(i); return s; }\nconsole.log(run(10));", true);
        assert!(f.closed);
        let sq = idx(&all, "sq");
        let run = idx(&all, "run");
        assert_eq!(f.funcs[sq].params, vec![NUM]);
        assert_eq!(f.funcs[sq].ret, NUM);
        assert!(!f.funcs[sq].escapes);
        assert!(f.funcs[run].callee.values().any(|t| *t as usize == sq));
        assert_eq!(f.funcs[run].params, vec![NUM]);
    }

    #[test]
    fn escaping_functions_get_any_params() {
        let (f, all) = facts_of("function cb(x) { return x + 1; }\nfunction run() { return [1, 2].map(cb); }\nrun(); cb(1);", true);
        let cb = idx(&all, "cb");
        assert!(f.funcs[cb].escapes);
        assert_eq!(f.funcs[cb].params, vec![ANY]);
    }

    #[test]
    fn reassigned_globals_are_not_constant() {
        let (f, all) = facts_of("function g(x) { return x; }\nfunction h() { return g(1); }\ng = function (y) { return 'a' + y; };\nh();", true);
        let g = idx(&all, "g");
        assert!(!f.const_funcs.contains_key("g"));
        assert_eq!(f.funcs[g].params, vec![ANY]);
    }

    #[test]
    fn open_world_without_aot_when_eval_is_named() {
        let (f, all) = facts_of("function g(x) { return x * 2; }\nfunction h() { return g(1) + eval('1'); }\nh();", false);
        assert!(!f.closed);
        let g = idx(&all, "g");
        assert_eq!(f.funcs[g].params, vec![ANY]);
    }

    #[test]
    fn runtime_code_generation_keeps_world_open_without_aot() {
        let (f, all) = facts_of("function g(x) { return x * 2; }\nfunction h() { return g(1); }\nh();", false);
        assert!(!f.closed);
        let g = idx(&all, "g");
        assert_eq!(f.funcs[g].params, vec![ANY]);
    }

    #[test]
    fn returned_closures_resolve_call_sites() {
        let (f, all) = facts_of("function counter() { let c = 0; return () => ++c; }\nfunction run(n) { const f = counter(); let s = 0; for (let i = 0; i < n; i++) s += f(); return s; }\nconsole.log(run(5));", true);
        let run = idx(&all, "run");
        let counter = idx(&all, "counter");
        let arrow = counter + 1;
        assert!(f.funcs[run].callee.values().any(|t| *t as usize == arrow));
        assert!(f.funcs[run].callee.values().any(|t| *t as usize == counter));
    }

    #[test]
    fn const_global_closure_identity() {
        let (f, all) = facts_of("function mk() { return (x) => x + 1; }\nconst inc = mk();\nfunction run() { return inc(1); }\nrun();", true);
        let run = idx(&all, "run");
        let mk = idx(&all, "mk");
        assert_eq!(f.callee_at(run, *f.funcs[run].callee.keys().next().unwrap() as usize), Some(mk + 1));
    }

    #[test]
    fn global_this_unseals() {
        let (f, _) = facts_of("function g(x) { return x; }\nglobalThis.g = 1;\ng(2);", true);
        assert!(!f.sealed);
        assert!(!f.closed);
    }

    #[test]
    fn const_lexical_global_types_are_sound_in_open_world() {
        let (f, all) = facts_of("const K = 4 * 2;\nfunction g() { return K + 1; }\ng(); Function('return 1')();", false);
        assert!(!f.closed);
        let g = idx(&all, "g");
        assert_eq!(f.funcs[g].ret, NUM);
    }

    #[test]
    fn mixed_call_sites_join() {
        let (f, all) = facts_of("function id(x) { return x; }\nfunction a() { return id(1); }\nfunction b() { return id('s'); }\na(); b();", true);
        let id = idx(&all, "id");
        assert_eq!(f.funcs[id].params, vec![NUM | STR]);
        assert_eq!(f.funcs[id].ret, NUM | STR);
    }

    #[test]
    fn encode_roundtrip() {
        let (f, _) = facts_of("function sq(x) { return x * x; }\nfunction run(n) { return sq(n) + sq(2); }\nrun(3);", true);
        let g = Facts::decode(&f.encode()).unwrap();
        assert_eq!(g.funcs.len(), f.funcs.len());
        for (a, b) in f.funcs.iter().zip(&g.funcs) {
            assert_eq!(a.params, b.params);
            assert_eq!(a.ret, b.ret);
            assert_eq!(a.ty, b.ty);
            assert_eq!(a.callee, b.callee);
        }
    }
}
