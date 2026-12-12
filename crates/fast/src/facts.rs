use crate::plan::{self, effect, is_leader_boundary, local_of, target_of, Plan};
use overture_engine::bytecode::{FuncCode, Op};
use overture_engine::object::ClosureKind;
use overture_air::fx::{HashMap, HashSet};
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
    pub classes: usize,
    pub open_classes: usize,
    pub leaked_classes: usize,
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
    let mut d = Decls { funcs: HashMap::default(), lex: HashMap::default(), assigned: HashSet::default() };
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
    let mut dup: HashSet<String> = HashSet::default();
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
    classes: HashMap<u32, HashMap<String, u32>>,
    methods: HashMap<u32, String>,
    by_name: HashMap<String, Vec<u32>>,
    cls_off: bool,
    this_in: Vec<Av>,
    accessors: HashSet<u32>,
    inst_leak: HashSet<u32>,
    cls_leak: HashSet<u32>,
    dyn_cls: HashSet<u32>,
}

const INST: u32 = 1 << 31;

fn fid(v: Av) -> Option<usize> {
    (v.f != 0 && v.f & (INST | TAG) == 0).then(|| (v.f - 1) as usize)
}

fn inst_of(v: Av) -> Option<u32> {
    (v.f & INST != 0).then(|| (v.f & !INST) - 1)
}

fn is_plain_fn(c: &FuncCode) -> bool {
    matches!(c.kind, ClosureKind::Normal | ClosureKind::Arrow | ClosureKind::Method) && !overture_engine::coro::resumable(c) && !c.is_class_constructor && c.simple_params
}

const TAG: u32 = 1 << 30;
const FRESH: u32 = TAG | 1;
const OBJECT: u32 = TAG | 2;
const REFLECT: u32 = TAG | 3;
const WRITER: u32 = TAG | 4;
const WRITER_NAMES: &[&str] = &["assign", "defineProperty", "defineProperties", "setPrototypeOf", "getPrototypeOf"];

struct Classes {
    classes: HashMap<u32, HashMap<String, u32>>,
    methods: HashMap<u32, String>,
    by_name: HashMap<String, Vec<u32>>,
    super_names: HashSet<String>,
    accessors: HashSet<u32>,
    self_leak: HashSet<u32>,
}

fn no_classes() -> Classes {
    Classes { classes: HashMap::default(), methods: HashMap::default(), by_name: HashMap::default(), super_names: HashSet::default(), accessors: HashSet::default(), self_leak: HashSet::default() }
}

fn scan_classes(all: &[Rc<FuncCode>], kids: &[Vec<u32>]) -> Classes {
    let mut out = no_classes();
    let mut written: HashSet<String> = HashSet::default();
    for c in all {
        for op in &c.ops {
            match op {
                Op::SetProp(s) | Op::DeleteProp(s) | Op::SetSuperProp(s) => {
                    written.insert(c.strs[*s as usize].to_string());
                }
                Op::GetProp(s) | Op::GetGlobal(s) => {
                    let n = c.strs[*s as usize].to_string();
                    if matches!(n.as_str(), "__lookupGetter__" | "__lookupSetter__" | "__defineGetter__" | "__defineSetter__") {
                        return out;
                    }
                }
                Op::SetSuperElem => return out,
                Op::SetGlobal(s) | Op::DeclareGlobalFunc(s) | Op::InitGlobalLex(s) if matches!(c.strs[*s as usize].to_string().as_str(), "Object" | "Reflect") => return out,
                Op::GetSuperProp(s) => {
                    out.super_names.insert(c.strs[*s as usize].to_string());
                }
                _ => {}
            }
        }
    }
    for (f, c) in all.iter().enumerate() {
        if !c.ops.iter().any(|o| matches!(o, Op::ClassCreate(_))) {
            continue;
        }
        let Some(plan) = plan::build_for_analysis(c) else { continue };
        for (pc, op) in c.ops.iter().enumerate() {
            let Op::ClassCreate(x) = op else { continue };
            if *x % 2 == 1 || plan.depth[pc] < 0 {
                continue;
            }
            let Some(&ctor) = kids[f].get((*x / 2) as usize) else { continue };
            let cc = &all[ctor as usize];
            let mut ok = cc.ops.iter().enumerate().all(|(q, o)| !matches!(o, Op::Return) || (q > 0 && matches!(cc.ops[q - 1], Op::Undefined)));
            let body = plan.depth[pc] + 2;
            let mut ms: HashMap<String, u32> = HashMap::default();
            let mut drop: HashSet<String> = HashSet::default();
            let mut acc = false;
            let mut end = None;
            for j in pc + 1..c.ops.len() {
                if plan.depth[j] < 0 {
                    ok = false;
                    break;
                }
                if matches!(c.ops[j], Op::Pop) && plan.depth[j] == body {
                    end = Some(j);
                    break;
                }
                match &c.ops[j] {
                    Op::DefineMethod(i, flags) => {
                        let name = c.strs[*i as usize].to_string();
                        match (&c.ops[j - 1], plan.depth[j] == body + 1) {
                            (Op::Closure(k), true) => match kids[f].get(*k as usize) {
                                Some(&m) if *flags == 0 => {
                                    if ms.insert(name.clone(), m).is_some() {
                                        drop.insert(name);
                                    }
                                }
                                _ => {
                                    acc |= flags & (overture_engine::bytecode::MF_GETTER | overture_engine::bytecode::MF_SETTER) != 0;
                                    drop.insert(name);
                                }
                            },
                            _ => ok = false,
                        }
                    }
                    Op::DefineMethodElem(flags) if flags & overture_engine::bytecode::MF_STATIC == 0 => ok = false,
                    Op::ToPropertyKey | Op::ClassCreate(_) => ok = false,
                    Op::Str(i) => {
                        drop.insert(c.strs[*i as usize].to_string());
                    }
                    Op::DefinePrivateMethod(flags) => {
                        acc |= flags & (overture_engine::bytecode::MF_GETTER | overture_engine::bytecode::MF_SETTER) != 0;
                    }
                    Op::DefineStaticField(_) | Op::RunStaticBlock => {
                        out.self_leak.insert(ctor);
                    }
                    _ => {}
                }
                if !ok {
                    break;
                }
            }
            if !ok || end.is_none() {
                continue;
            }
            if acc {
                out.accessors.insert(ctor);
            }
            ms.retain(|n, _| !drop.contains(n) && !written.contains(n) && !n.starts_with(|c: char| c.is_ascii_digit()) && !out.super_names.contains(n));
            if out.classes.insert(ctor, ms).is_some() {
                out.classes.remove(&ctor);
            }
        }
    }
    for ms in out.classes.values() {
        for (n, m) in ms {
            out.methods.insert(*m, n.clone());
            out.by_name.entry(n.clone()).or_default().push(*m);
        }
    }
    out
}

impl<'a> An<'a> {
    fn method_of(&self, recv: Av, name: &str) -> Option<u32> {
        if self.cls_off || !self.closed {
            return None;
        }
        let c = inst_of(recv)?;
        if self.dyn_cls.contains(&c) {
            return None;
        }
        self.classes.get(&c)?.get(name).copied()
    }

    fn reachable_classes(&self, recv: Av) -> Vec<u32> {
        if recv.f == FRESH || self.classes.is_empty() {
            return Vec::new();
        }
        if let Some(c) = inst_of(recv) {
            return vec![c];
        }
        if let Some(c) = fid(recv) {
            return if self.classes.contains_key(&(c as u32)) { vec![c as u32] } else { Vec::new() };
        }
        if recv.f != 0 {
            return Vec::new();
        }
        self.inst_leak.union(&self.cls_leak).copied().chain(self.dyn_cls.iter().copied()).collect()
    }

    fn touch(&mut self, recv: Av) {
        match inst_of(recv) {
            Some(c) if self.accessors.contains(&c) => self.escape(recv.f),
            Some(_) => {}
            None if recv.f == FRESH => {}
            None => self.consume(recv),
        }
    }

    fn leak_classes(&mut self, recv: Av) {
        let cs: Vec<u32> = match inst_of(recv) {
            Some(c) => vec![c],
            None if recv.f == 0 => self.inst_leak.iter().copied().collect(),
            None => Vec::new(),
        };
        for c in cs {
            if self.cls_leak.insert(c) {
                self.changed = true;
            }
        }
    }

    fn make_dyn(&mut self, recv: Av) {
        for c in self.reachable_classes(recv) {
            if self.dyn_cls.insert(c) {
                self.changed = true;
            }
        }
    }

    fn loosen_on(&mut self, recv: Av, name: Option<&str>) {
        let cs: Vec<u32> = match inst_of(recv) {
            Some(c) if name.is_none() || self.dyn_cls.contains(&c) => vec![c],
            Some(_) => Vec::new(),
            None if recv.f == 0 => self.reachable_classes(recv),
            None => Vec::new(),
        };
        let mut ms: Vec<u32> = Vec::new();
        for c in cs {
            if let Some(m) = self.classes.get(&c) {
                match name {
                    Some(n) => ms.extend(m.get(n).copied()),
                    None => ms.extend(m.values().copied()),
                }
            }
        }
        for m in ms {
            self.escape(m + 1);
        }
    }

    fn loosen(&mut self, name: Option<&str>) {
        let ms: Vec<u32> = match name {
            Some(n) => self.by_name.get(n).cloned().unwrap_or_default(),
            None => self.methods.keys().copied().collect(),
        };
        for m in ms {
            self.escape(m + 1);
        }
    }

    fn off(&mut self) {
        if !self.cls_off {
            self.cls_off = true;
            self.changed = true;
        }
    }

    fn escape(&mut self, f: u32) {
        if f & INST != 0 {
            let c = (f & !INST) - 1;
            if self.inst_leak.insert(c) {
                self.changed = true;
                let ms: Vec<u32> = self.classes.get(&c).map(|m| m.values().copied().collect()).unwrap_or_default();
                for m in ms {
                    self.escape(m + 1);
                }
            }
            return;
        }
        if f & TAG != 0 {
            if f != FRESH {
                self.off();
            }
            return;
        }
        if f != 0 && self.classes.contains_key(&(f - 1)) && self.cls_leak.insert(f - 1) {
            self.changed = true;
        }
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
                    let name = code.strs[*s as usize].to_string();
                    let g = self.global_av(&name);
                    self.escape(g.f);
                    if name == "Reflect" {
                        self.make_dyn(AV_ANY);
                    }
                }
                Op::GetProp(s) | Op::GetSuperProp(s) | Op::SetProp(s) => {
                    let name = code.strs[*s as usize].to_string();
                    self.loosen(Some(&name));
                    if matches!(name.as_str(), "prototype" | "__proto__" | "constructor") || WRITER_NAMES.contains(&name.as_str()) {
                        self.make_dyn(AV_ANY);
                    }
                }
                Op::GetElem | Op::SetElem | Op::DeleteElem | Op::SetSuperElem => {
                    self.loosen(None);
                    self.make_dyn(AV_ANY);
                }
                _ => {}
            }
        }
        self.unbind_this(f);
        self.raise_ret(f, AV_ANY);
    }

    fn unbind_this(&mut self, f: usize) {
        let t = self.this_in[f];
        self.escape(t.f);
        if self.classes.contains_key(&(f as u32)) {
            self.escape(INST | (f as u32 + 1));
        }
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
        let c = match fid(callee) {
            Some(t) => Callee::Fixed(t as u32),
            None => Callee::Unknown,
        };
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
        let mut init: Vec<Av> = (0..nl).map(|l| if plan.locals[l].special || opaque { AV_ANY } else { av(UNDEF) }).collect();
        let is_ctor = self.classes.contains_key(&(f as u32));
        let is_method = self.methods.contains_key(&(f as u32));
        if is_ctor || is_method {
            let slot = code.this_slot.filter(|_| !opaque).and_then(|s| plan.base.get(&crate::plan::FN_SID).map(|b| b + s as usize)).filter(|l| *l < nl && plan.locals[*l].special);
            match slot {
                Some(l) if is_ctor => init[l] = Av { t: OBJ, f: INST | (f as u32 + 1) },
                Some(l) if !self.esc[f] && self.closed => {
                    let t = self.this_in[f];
                    init[l] = if t.t == BOT { AV_ANY } else { t };
                }
                _ => self.unbind_this(f),
            }
        }
        let mut scope_locals: HashMap<usize, Vec<usize>> = HashMap::default();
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
            Op::Pick(n) => {
                let k = st.stk.len();
                let n = *n as usize;
                if k < n + 1 {
                    return false;
                }
                let v = st.stk[k - 1 - n];
                st.stk.push(v);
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
                let mut g = self.global_av(&name);
                if let Some(t) = fid(g) {
                    self.out[f].fixed.insert(pc as u32, t as u32);
                }
                if g.f == 0 && !self.classes.is_empty() && !self.globals.contains_key(&name) {
                    match name.as_str() {
                        "Object" => g.f = OBJECT,
                        "Reflect" => g.f = REFLECT,
                        _ => {}
                    }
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
                let name = code.strs[*k as usize].to_string();
                if r.f == OBJECT || r.f == REFLECT {
                    let w = r.f == REFLECT || WRITER_NAMES.contains(&name.as_str());
                    st.stk.push(if w { Av { t: ANY, f: WRITER } } else { AV_ANY });
                } else if let Some(m) = self.method_of(r, &name) {
                    self.touch(r);
                    st.stk.push(Av { t: FUNC, f: m + 1 });
                } else {
                    self.touch(r);
                    self.loosen_on(r, Some(&name));
                    match name.as_str() {
                        "prototype" | "__proto__" => self.make_dyn(r),
                        "constructor" => self.leak_classes(r),
                        _ => {}
                    }
                    if WRITER_NAMES.contains(&name.as_str()) && r.f == 0 {
                        st.stk.push(Av { t: ANY, f: WRITER });
                    } else {
                        let len = name == "length";
                        st.stk.push(av(if len && only(r.t, STR) { NUM } else { ANY }));
                    }
                }
            }
            Op::SetProp(k) => {
                let v = pop(st);
                let r = pop(st);
                self.consume(v);
                self.touch(r);
                if name_is(&code.strs[*k as usize], "__proto__") {
                    self.make_dyn(r);
                }
                st.stk.push(av(v.t));
            }
            Op::GetSuperProp(k) => {
                let a = pop(st);
                let b = pop(st);
                self.consume(a);
                self.consume(b);
                let name = code.strs[*k as usize].to_string();
                self.loosen(Some(&name));
                st.stk.push(AV_ANY);
            }
            Op::ClassCreate(x) => {
                if x % 2 == 1 {
                    let h = pop(st);
                    self.make_dyn(h);
                    self.consume(h);
                }
                match self.kids[f].get((*x / 2) as usize).copied() {
                    Some(c) => st.stk.push(Av { t: FUNC, f: c + 1 }),
                    None => st.stk.push(av(FUNC)),
                }
                st.stk.push(av(OBJ));
            }
            Op::DefineMethod(..) => {
                let v = pop(st);
                if !fid(v).is_some_and(|m| self.methods.contains_key(&(m as u32))) {
                    self.consume(v);
                }
            }
            Op::GetPrivate | Op::SetPrivate | Op::HasPrivate => {
                let (pops, pushes) = effect(op).unwrap_or((2, 1));
                if st.stk.len() < pops {
                    return false;
                }
                for i in (0..pops).rev() {
                    let v = pop(st);
                    if i == 0 || matches!(op, Op::HasPrivate) {
                        self.touch(v);
                    } else {
                        self.consume(v);
                    }
                }
                for _ in 0..pushes {
                    st.stk.push(AV_ANY);
                }
            }
            Op::GetElem | Op::SetElem | Op::DeleteElem => {
                let (pops, pushes) = effect(op).unwrap_or((2, 1));
                if st.stk.len() < pops {
                    return false;
                }
                let base = st.stk.len() - pops;
                let recv = st.stk[base];
                let key = st.stk[base + 1];
                if !only(key.t, NUM) {
                    self.loosen_on(recv, None);
                    if !matches!(op, Op::GetElem) || fid(recv).is_some() {
                        self.make_dyn(recv);
                    }
                }
                for i in (0..pops).rev() {
                    let v = pop(st);
                    if i == 0 {
                        self.touch(v);
                    } else {
                        self.consume(v);
                    }
                }
                for _ in 0..pushes {
                    st.stk.push(AV_ANY);
                }
            }
            Op::Call(argc) => {
                let n = *argc as usize;
                if st.stk.len() < n + 2 {
                    return false;
                }
                let args: Vec<Av> = st.stk.split_off(st.stk.len() - n);
                let this = pop(st);
                let callee = pop(st);
                if callee.f == WRITER {
                    match args.first() {
                        Some(a) => self.make_dyn(*a),
                        None => self.make_dyn(AV_ANY),
                    }
                } else if callee.f & TAG != 0 {
                    self.consume(callee);
                }
                for a in &args {
                    self.consume(*a);
                }
                self.note_call(f, pc, callee);
                let mut r = AV_ANY;
                match fid(callee) {
                    Some(t) if self.methods.contains_key(&(t as u32)) => {
                        let n = self.join(self.this_in[t], this);
                        if n != self.this_in[t] {
                            self.this_in[t] = n;
                            self.changed = true;
                        }
                    }
                    _ if this.f == OBJECT || this.f == REFLECT => {}
                    _ => self.consume(this),
                }
                if let Some(t) = fid(callee) {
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
                match fid(callee) {
                    Some(c) if self.classes.contains_key(&(c as u32)) => st.stk.push(Av { t: OBJ, f: INST | (c as u32 + 1) }),
                    _ => {
                        self.consume(callee);
                        st.stk.push(av(OBJ));
                    }
                }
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
            Op::InstanceOf => {
                let b = pop(st);
                let a = pop(st);
                if !fid(b).is_some_and(|c| self.classes.contains_key(&(c as u32))) {
                    self.consume(a);
                    self.consume(b);
                }
                st.stk.push(av(BOOL));
            }
            Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::In => {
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
                st.stk.push(Av { t: OBJ, f: FRESH });
            }
            Op::InitProp(_) | Op::ArrayPush | Op::ArrayPushPriv => {
                let v = pop(st);
                self.consume(v);
                let o = pop(st);
                self.consume(o);
                st.stk.push(Av { t: OBJ, f: if o.f == FRESH { FRESH } else { 0 } });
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
            Op::DefineMethodElem(_) | Op::AddField(_) | Op::DefinePrivateMethod(_) | Op::DefineStaticField(_) => {
                if st.stk.len() < 4 {
                    return false;
                }
                for _ in 0..2 {
                    let v = pop(st);
                    self.consume(v);
                }
            }
            Op::SetHome(d) => {
                if st.stk.len() < *d as usize + 1 {
                    return false;
                }
            }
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
    run_analysis(all, true, overture_base::options().opt_facts, true)
}

pub fn analyze(all: &[Rc<FuncCode>]) -> Facts {
    let o = overture_base::options();
    analyze_with(all, o.build_aot, o.opt_facts)
}

pub fn analyze_with(all: &[Rc<FuncCode>], aot: bool, enabled: bool) -> Facts {
    run_analysis(all, aot, enabled, false)
}

fn run_analysis(all: &[Rc<FuncCode>], aot: bool, enabled: bool, spec: bool) -> Facts {
    let _mode = plan::AnalysisMode::enter();
    let n = all.len();
    if !enabled || n == 0 {
        return Facts { funcs: vec![FnFacts::default(); n], ..Default::default() };
    }
    let world = scan_world(all, aot);
    let closed = world.sealed && world.static_code;
    let kids = child_index(all);
    let decls = scan_decls(all, &kids);
    let mut const_funcs: HashMap<String, u32> = HashMap::default();
    if closed {
        for (name, f) in &decls.funcs {
            if !decls.assigned.contains(name) && is_plain_fn(&all[*f as usize]) {
                const_funcs.insert(name.clone(), *f);
            }
        }
    }
    let plans: Vec<Option<Rc<Plan>>> = all.iter().map(|c| plan::build_for_analysis(c).map(Rc::new)).collect();
    let cls = if spec && closed { scan_classes(all, &kids) } else { no_classes() };
    let self_leak: HashSet<u32> = cls.self_leak.iter().filter(|c| cls.classes.contains_key(c)).copied().collect();
    let mut an = An {
        all,
        plans,
        kids,
        closed,
        const_funcs,
        globals: decls.lex.keys().map(|k| (k.clone(), BOT)).collect(),
        lex_mut: decls.lex.iter().map(|(k, m)| (k.clone(), *m && (!closed || decls.assigned.contains(k)))).collect(),
        gid: HashMap::default(),
        esc: vec![false; n],
        arg_in: all.iter().map(|c| vec![BOT; c.param_count as usize]).collect(),
        ret: vec![Av::default(); n],
        bail: vec![false; n],
        out: vec![FnFacts::default(); n],
        changed: false,
        callee_seen: vec![HashMap::default(); n],
        classes: cls.classes,
        methods: cls.methods,
        by_name: cls.by_name,
        cls_off: false,
        this_in: vec![Av::default(); n],
        accessors: cls.accessors,
        inst_leak: HashSet::default(),
        cls_leak: self_leak,
        dyn_cls: HashSet::default(),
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
    let open = if an.cls_off { an.classes.len() } else { an.dyn_cls.len() };
    let mut stats = Stats { funcs: n, rounds, classes: an.classes.len(), open_classes: open, leaked_classes: an.inst_leak.len(), ..Default::default() };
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
            "facts: closed={} sealed={} static={} funcs={} analyzed={} private={} params(typed={} num={}) rets(typed={} num={}) calls={} resolved={} const_globals={} fixed_loads={} typed_pcs={} num_pcs={} rounds={} classes={} open_classes={} leaked_instances={}",
            self.closed, self.sealed, self.static_code, s.funcs, s.analyzed, s.private, s.typed_params, s.num_params, s.typed_rets, s.num_rets, s.calls, s.resolved_calls, s.const_globals, s.fixed_loads, s.typed_pcs, s.num_pcs, s.rounds, s.classes, s.open_classes, s.leaked_classes
        )
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::new();
        let put = |v: &mut Vec<u8>, mut x: u32| loop {
            let b = (x & 0x7f) as u8;
            x >>= 7;
            if x == 0 {
                v.push(b);
                break;
            }
            v.push(b | 0x80);
        };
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
            let mut x = 0u32;
            let mut sh = 0;
            loop {
                let c = *b.get(p)?;
                p += 1;
                x |= ((c & 0x7f) as u32).checked_shl(sh)?;
                if c & 0x80 == 0 {
                    return Some(x);
                }
                sh += 7;
            }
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

    fn spec_of(src: &str) -> (Facts, Vec<Rc<FuncCode>>) {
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
        (run_analysis(&all, true, true, true), all)
    }

    const CLS: &str = "class V { constructor(x) { this.x = x; } len(k) { return this.x * k; } }\nfunction run(n) { const v = new V(n); let s = 0; for (let i = 0; i < n; i++) s += v.len(i); return s; }\nconsole.log(run(3));";

    #[test]
    fn class_methods_resolve_on_known_instances() {
        let (f, all) = spec_of(CLS);
        let run = idx(&all, "run");
        let len = idx(&all, "len");
        assert!(f.funcs[run].callee.values().any(|t| *t as usize == len));
        assert!(!f.funcs[len].escapes);
        assert_eq!(f.funcs[len].params, vec![NUM]);
        let (p, _) = facts_of(CLS, true);
        assert!(!p.funcs[run].callee.values().any(|t| *t as usize == len));
    }

    #[test]
    fn classes_with_fields_and_private_members_resolve() {
        let src = "class Q { #m = new Map(); hits = 0; static make() { return new Q(); } #bump() { this.hits++; } get(k) { this.#bump(); return this.#m.get(k); } }\nfunction run(n) { const q = new Q(); let s = 0; for (let i = 0; i < n; i++) s += q.get(i) ?? 1; return s; }\nconsole.log(run(3));";
        let (f, all) = spec_of(src);
        let run = idx(&all, "run");
        let get = idx(&all, "get");
        assert!(f.funcs[run].callee.values().any(|t| *t as usize == get));
        let shadow = format!("{src}\nclass R {{ get = 1; get(k) {{ return k; }} }}\nfunction z() {{ return new R().get(1); }}");
        let (f, all) = spec_of(&shadow);
        let z = idx(&all, "z");
        assert!(f.funcs[z].callee.is_empty());
    }

    #[test]
    fn class_methods_stay_open_when_shadowed_or_reflected() {
        let cases = [
            ("function z(o) { o.len = 1; }", false),
            ("V.prototype.len = function () { return 0; };", false),
            ("function z(o, k) { o[k] = 1; }\nz(new V(1), 'len');", false),
            ("function z(o, k) { o[k] = 1; }\nz({}, 'len');", true),
            ("const d = {};\nfunction z(k) { d[k] = new V(2); }\nz('a');", true),
            ("class W extends V { len() { return 2; } }\nnew W(1).len(1);", false),
            ("function z(o) { Reflect.set(o, 'len', 1); }\nz(new V(1));", false),
            ("function z(o) { Object.defineProperty(o, 'len', { value: 1 }); }\nz(new V(1));", false),
            ("function z(o) { Object.setPrototypeOf(o, null); }\nconst xs = [new V(1)];\nz(xs[0]);", false),
            ("function z(o) { return Object.keys(o); }\nz(new V(1));", true),
            ("function z(o) { return o.constructor.prototype; }\nz(new V(1));", false),
            ("const W = V;\nW.prototype.len = 3;", false),
        ];
        for (extra, want) in cases {
            let src = format!("{CLS}\n{extra}");
            let (f, all) = spec_of(&src);
            let run = idx(&all, "run");
            let len = idx(&all, "len");
            let resolved = f.funcs[run].callee.values().any(|t| *t as usize == len);
            assert_eq!(resolved, want, "{extra}");
        }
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
