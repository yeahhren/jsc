use crate::plan::{self, effect, is_leader_boundary, local_of, target_of, Plan, HINT_RNUM};
use overture_engine::bytecode::{FuncCode, Op};
use overture_engine::object::ClosureKind;
use std::collections::BTreeSet;
use overture_air::fx::HashMap;
use std::rc::Rc;

pub const SYM_BASE: u64 = 0x7FFF_0000_0000_0000;

pub fn is_sym(s: u64) -> bool {
    s >> 32 == 0x7FFF_0000
}

pub fn sym_id(s: u64) -> u32 {
    s as u32
}

pub fn sym(id: u32) -> u64 {
    SYM_BASE | id as u64
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum T {
    Bot,
    Num,
    Any,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Org {
    None,
    Global(u32),
    Method(u32),
    Math(u32),
}

#[derive(Clone, Copy)]
struct Ab {
    t: T,
    org: Org,
}

const ANY: Ab = Ab { t: T::Any, org: Org::None };
const NUM: Ab = Ab { t: T::Num, org: Org::None };

#[derive(Clone, Copy, Debug)]
pub struct SitePred {
    pub shape: u32,
    pub idx: u32,
    pub write: bool,
}

#[derive(Default, Clone)]
pub struct FnPred {
    pub hints: Vec<u8>,
    pub props: HashMap<usize, SitePred>,
}

#[derive(Default)]
pub struct Prediction {
    pub shapes: Vec<Vec<String>>,
    pub funcs: Vec<Rc<FnPred>>,
}

struct Names {
    map: HashMap<String, u32>,
    list: Vec<String>,
}

impl Names {
    fn id(&mut self, s: &str) -> u32 {
        if let Some(i) = self.map.get(s) {
            return *i;
        }
        let i = self.list.len() as u32;
        self.list.push(s.to_string());
        self.map.insert(s.to_string(), i);
        i
    }

    fn get(&self, i: u32) -> &str {
        &self.list[i as usize]
    }
}

const DENY: &[&str] = &[
    "length", "name", "prototype", "constructor", "message", "stack", "cause", "index", "input", "groups", "value", "done", "next", "then", "catch", "finally", "size", "key", "raw", "lastIndex", "source", "flags", "global", "get", "set", "has", "add", "delete", "status", "code", "toString", "valueOf", "__proto__", "callee", "caller", "arguments", "default", "byteLength", "buffer", "errors", "return", "throw", "writable", "enumerable", "configurable", "join", "push", "pop", "map", "filter", "reduce", "forEach",
];

const MATH_NUM: &[&str] = &[
    "sqrt", "abs", "floor", "ceil", "round", "trunc", "sign", "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh", "exp", "expm1", "log", "log2", "log10", "log1p", "pow", "min", "max", "random", "hypot", "cbrt", "imul", "fround", "clz32",
];

fn array_index_like(s: &str) -> bool {
    !s.is_empty() && s.len() <= 10 && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
}

struct An<'a> {
    all: &'a [Rc<FuncCode>],
    names: Names,
    plans: Vec<Option<Plan>>,
    local: Vec<Vec<T>>,
    param: Vec<Vec<T>>,
    ret: Vec<T>,
    field: HashMap<u32, T>,
    by_name: HashMap<u32, Vec<usize>>,
    by_meth: HashMap<u32, Vec<usize>>,
    tracked: Vec<bool>,
    loads_g: HashMap<u32, u32>,
    calls_g: HashMap<u32, u32>,
    loads_m: HashMap<u32, u32>,
    calls_m: HashMap<u32, u32>,
    esc: Vec<bool>,
    changed: bool,
    hints: Vec<Vec<u8>>,
}

fn bump(m: &mut HashMap<u32, u32>, k: u32) {
    *m.entry(k).or_insert(0) += 1;
}

impl<'a> An<'a> {
    fn new(all: &'a [Rc<FuncCode>]) -> An<'a> {
        let plans: Vec<Option<Plan>> = all.iter().map(|c| plan::build(c)).collect();
        let n = all.len();
        let mut an = An {
            all,
            names: Names { map: HashMap::default(), list: Vec::new() },
            local: plans.iter().map(|p| p.as_ref().map(|p| p.locals.iter().map(|l| if l.special { T::Any } else { T::Bot }).collect()).unwrap_or_default()).collect(),
            plans,
            param: Vec::new(),
            ret: vec![T::Bot; n],
            field: HashMap::default(),
            by_name: HashMap::default(),
            by_meth: HashMap::default(),
            tracked: vec![false; n],
            loads_g: HashMap::default(),
            calls_g: HashMap::default(),
            loads_m: HashMap::default(),
            calls_m: HashMap::default(),
            esc: vec![false; n],
            changed: false,
            hints: all.iter().map(|c| vec![0u8; c.ops.len()]).collect(),
        };
        let len = an.names.id("length");
        an.field.insert(len, T::Num);
        an.register();
        an
    }

    fn register(&mut self) {
        let n = self.all.len();
        let mut top: Vec<usize> = Vec::new();
        if n > 0 {
            for c in &self.all[0].funcs {
                if let Some(j) = self.all.iter().position(|x| Rc::ptr_eq(x, c)) {
                    top.push(j);
                }
            }
        }
        for f in 0..n {
            let code = self.all[f].clone();
            let name = code.name.to_string();
            if name.is_empty() || self.plans[f].is_none() || !code.simple_params {
                continue;
            }
            let id = self.names.id(&name);
            match code.kind {
                ClosureKind::Method => self.by_meth.entry(id).or_default().push(f),
                ClosureKind::Normal | ClosureKind::Arrow | ClosureKind::ClassConstructor => {
                    if top.contains(&f) {
                        self.by_name.entry(id).or_default().push(f);
                    }
                }
                _ => {}
            }
        }
        for v in self.by_name.values() {
            if v.len() == 1 {
                self.tracked[v[0]] = true;
            }
        }
        for v in self.by_meth.values() {
            if v.len() == 1 {
                self.tracked[v[0]] = true;
            }
        }
        self.param = (0..n).map(|f| vec![if self.tracked[f] { T::Bot } else { T::Any }; self.all[f].param_count as usize]).collect();
    }

    fn field_t(&self, k: u32) -> T {
        if DENY.contains(&self.names.get(k)) && self.names.get(k) != "length" {
            return T::Any;
        }
        self.field.get(&k).copied().unwrap_or(T::Bot)
    }

    fn raise_field(&mut self, k: u32, t: T) {
        let c = self.field.entry(k).or_insert(T::Bot);
        let n = (*c).max(t);
        if n != *c {
            *c = n;
            self.changed = true;
        }
    }

    fn raise_local(&mut self, f: usize, l: usize, t: T) {
        if let Some(c) = self.local[f].get_mut(l) {
            let n = (*c).max(t);
            if n != *c {
                *c = n;
                self.changed = true;
            }
        }
    }

    fn raise_param(&mut self, f: usize, i: usize, t: T) {
        if let Some(c) = self.param[f].get_mut(i) {
            let n = (*c).max(t);
            if n != *c {
                *c = n;
                self.changed = true;
            }
        }
    }

    fn raise_ret(&mut self, f: usize, t: T) {
        let n = self.ret[f].max(t);
        if n != self.ret[f] {
            self.ret[f] = n;
            self.changed = true;
        }
    }

    fn resolve(&self, org: Org) -> Option<usize> {
        match org {
            Org::Global(g) => self.by_name.get(&g).filter(|v| v.len() == 1).map(|v| v[0]),
            Org::Method(m) => self.by_meth.get(&m).filter(|v| v.len() == 1).map(|v| v[0]),
            _ => None,
        }
    }

    fn param_t(&self, f: usize, i: usize) -> T {
        if self.esc[f] {
            return T::Any;
        }
        self.param[f].get(i).copied().unwrap_or(T::Any)
    }

    fn note_call(&mut self, org: Org) {
        match org {
            Org::Global(g) => bump(&mut self.calls_g, g),
            Org::Method(m) => bump(&mut self.calls_m, m),
            _ => {}
        }
    }

    fn feed_args(&mut self, target: Option<usize>, args: &[Ab]) {
        let Some(t) = target else { return };
        let k = self.param[t].len();
        for i in 0..k {
            let at = args.get(i).map(|a| a.t).unwrap_or(T::Any);
            self.raise_param(t, i, at);
        }
    }

    fn sim(&mut self, f: usize, fin: bool) {
        let Some(plan) = self.plans[f].take() else { return };
        let code = self.all[f].clone();
        let starts = plan::block_starts(&code, &plan);
        for s in starts {
            let mut st: Vec<Ab> = vec![ANY; plan.depth[s].max(0) as usize];
            let mut pc = s;
            loop {
                let op = &code.ops[pc];
                let stop = self.step(f, &code, &plan, pc, &mut st, fin);
                if stop || is_leader_boundary(op) || pc + 1 >= code.ops.len() || plan.leaders[pc + 1] {
                    break;
                }
                pc += 1;
            }
        }
        self.plans[f] = Some(plan);
    }

    fn mark(&mut self, f: usize, pc: usize, t: T, fin: bool) {
        if fin && t == T::Num {
            self.hints[f][pc] |= HINT_RNUM;
        }
    }

    fn step(&mut self, f: usize, code: &FuncCode, plan: &Plan, pc: usize, st: &mut Vec<Ab>, fin: bool) -> bool {
        let op = &code.ops[pc];
        match op {
            Op::Num(_) => st.push(NUM),
            Op::Pop => {
                st.pop();
            }
            Op::Dup => {
                let a = st.last().copied().unwrap_or(ANY);
                st.push(a);
            }
            Op::Dup2 => {
                let n = st.len();
                if n >= 2 {
                    let (a, b) = (st[n - 2], st[n - 1]);
                    st.push(a);
                    st.push(b);
                } else {
                    st.push(ANY);
                    st.push(ANY);
                }
            }
            Op::Swap => {
                let n = st.len();
                if n >= 2 {
                    st.swap(n - 1, n - 2);
                }
            }
            Op::JumpIfFalseKeep(_) | Op::JumpIfTrueKeep(_) | Op::JumpIfNotNullishKeep(_) | Op::JumpIfNotUndefinedKeep(_) => return true,
            Op::GetVar(h, s) => {
                let t = match local_of(plan, pc, *h, *s) {
                    Some(l) if plan.da_ok.get(l).copied().unwrap_or(false) && !plan.locals[l].special => self.local[f].get(l).copied().unwrap_or(T::Any),
                    _ => T::Any,
                };
                st.push(Ab { t, org: Org::None });
            }
            Op::SetVar(h, s) | Op::InitVar(h, s) => {
                let v = st.pop().unwrap_or(ANY);
                if let Some(l) = local_of(plan, pc, *h, *s) {
                    if !plan.locals[l].special {
                        self.raise_local(f, l, v.t);
                    }
                }
            }
            Op::GetArg(i) => {
                let t = self.param_t(f, *i as usize);
                self.mark(f, pc, t, fin);
                st.push(Ab { t, org: Org::None });
            }
            Op::GetGlobal(i) => {
                let name = code.strs[*i as usize].to_string();
                let id = self.names.id(&name);
                bump(&mut self.loads_g, id);
                st.push(Ab { t: T::Any, org: Org::Global(id) });
            }
            Op::GetProp(k) => {
                let r = st.pop().unwrap_or(ANY);
                let kid = {
                    let s = code.strs[*k as usize].to_string();
                    self.names.id(&s)
                };
                let t = self.field_t(kid);
                let org = match r.org {
                    Org::Global(g) if self.names.get(g) == "Math" => Org::Math(kid),
                    _ => {
                        bump(&mut self.loads_m, kid);
                        Org::Method(kid)
                    }
                };
                self.mark(f, pc, t, fin);
                st.push(Ab { t, org });
            }
            Op::SetProp(k) => {
                let v = st.pop().unwrap_or(ANY);
                st.pop();
                let kid = {
                    let s = code.strs[*k as usize].to_string();
                    self.names.id(&s)
                };
                self.raise_field(kid, v.t);
                st.push(Ab { t: v.t, org: Org::None });
            }
            Op::InitProp(k) => {
                let v = st.pop().unwrap_or(ANY);
                let o = st.pop().unwrap_or(ANY);
                let kid = {
                    let s = code.strs[*k as usize].to_string();
                    self.names.id(&s)
                };
                self.raise_field(kid, v.t);
                st.push(Ab { t: T::Any, org: o.org });
            }
            Op::GuardCall(_, n, _) => {
                let n = *n as usize;
                let len = st.len();
                if len >= n + 2 {
                    let callee = st[len - n - 2];
                    let args: Vec<Ab> = st[len - n..].to_vec();
                    self.note_call(callee.org);
                    let target = self.resolve(callee.org);
                    self.feed_args(target, &args);
                }
            }
            Op::Call(n) => {
                let n = *n as usize;
                let mut args: Vec<Ab> = Vec::with_capacity(n);
                for _ in 0..n {
                    args.push(st.pop().unwrap_or(ANY));
                }
                args.reverse();
                st.pop();
                let callee = st.pop().unwrap_or(ANY);
                self.note_call(callee.org);
                let mut t = T::Any;
                if let Org::Math(k) = callee.org {
                    if MATH_NUM.contains(&self.names.get(k)) {
                        t = T::Num;
                    }
                } else {
                    let target = self.resolve(callee.org);
                    self.feed_args(target, &args);
                    if let Some(tf) = target {
                        t = self.ret[tf];
                    }
                }
                self.mark(f, pc, t, fin);
                st.push(Ab { t, org: Org::None });
            }
            Op::New(n) => {
                let n = *n as usize;
                let mut args: Vec<Ab> = Vec::with_capacity(n);
                for _ in 0..n {
                    args.push(st.pop().unwrap_or(ANY));
                }
                args.reverse();
                let ctor = st.pop().unwrap_or(ANY);
                self.note_call(ctor.org);
                let target = self.resolve(ctor.org);
                self.feed_args(target, &args);
                st.push(ANY);
            }
            Op::Return => {
                let v = st.pop().unwrap_or(ANY);
                self.raise_ret(f, v.t);
            }
            Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::Exp | Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl | Op::Shr | Op::UShr => {
                let b = st.pop().unwrap_or(ANY);
                let a = st.pop().unwrap_or(ANY);
                let t = if a.t == T::Bot || b.t == T::Bot { T::Bot } else { T::Num };
                st.push(Ab { t, org: Org::None });
            }
            Op::Add => {
                let b = st.pop().unwrap_or(ANY);
                let a = st.pop().unwrap_or(ANY);
                let t = if a.t == T::Bot || b.t == T::Bot {
                    T::Bot
                } else if a.t == T::Num && b.t == T::Num {
                    T::Num
                } else {
                    T::Any
                };
                st.push(Ab { t, org: Org::None });
            }
            Op::Neg | Op::Inc | Op::Dec | Op::Plus | Op::ToNumeric | Op::BitNot => {
                let a = st.pop().unwrap_or(ANY);
                let t = if a.t == T::Bot { T::Bot } else { T::Num };
                st.push(Ab { t, org: Org::None });
            }
            _ => {
                let Some((pops, pushes)) = effect(op) else { return true };
                for _ in 0..pops {
                    st.pop();
                }
                for _ in 0..pushes {
                    st.push(ANY);
                }
            }
        }
        false
    }

    fn round(&mut self, fin: bool) {
        self.loads_g.clear();
        self.calls_g.clear();
        self.loads_m.clear();
        self.calls_m.clear();
        for f in 0..self.all.len() {
            self.sim(f, fin);
        }
        let mut esc = vec![false; self.all.len()];
        for (id, v) in &self.by_name {
            if v.len() == 1 {
                let l = self.loads_g.get(id).copied().unwrap_or(0);
                let c = self.calls_g.get(id).copied().unwrap_or(0);
                esc[v[0]] = l > c;
            }
        }
        for (id, v) in &self.by_meth {
            if v.len() == 1 {
                let l = self.loads_m.get(id).copied().unwrap_or(0);
                let c = self.calls_m.get(id).copied().unwrap_or(0);
                esc[v[0]] = l > c;
            }
        }
        if esc != self.esc {
            self.esc = esc;
            self.changed = true;
        }
    }

    fn solve(&mut self) {
        for _ in 0..12 {
            self.changed = false;
            self.round(false);
            if !self.changed {
                break;
            }
        }
        for h in self.hints.iter_mut() {
            h.iter_mut().for_each(|x| *x = 0);
        }
        self.round(true);
    }
}

struct Shapes {
    ids: HashMap<Vec<u32>, u32>,
    keys: Vec<Vec<u32>>,
}

impl Shapes {
    fn intern(&mut self, keys: &[u32]) -> u32 {
        if let Some(i) = self.ids.get(keys) {
            return *i;
        }
        let i = self.keys.len() as u32;
        self.keys.push(keys.to_vec());
        self.ids.insert(keys.to_vec(), i);
        i
    }
}

struct Found {
    finals: BTreeSet<u32>,
    sites: HashMap<(usize, usize), Option<SitePred>>,
}

fn leader_set(code: &FuncCode) -> Vec<bool> {
    let mut l = vec![false; code.ops.len() + 1];
    l[0] = true;
    for (pc, op) in code.ops.iter().enumerate() {
        if let Some(t) = target_of(op) {
            if (t as usize) < l.len() {
                l[t as usize] = true;
            }
        }
        if is_leader_boundary(op) && pc + 1 < l.len() {
            l[pc + 1] = true;
        }
    }
    l
}

fn scan_object(an: &mut An, sh: &mut Shapes, found: &mut Found, f: usize, start: usize, ctor: bool) {
    let code = an.all[f].clone();
    let leaders = leader_set(&code);
    let mut st: Vec<bool> = if ctor { Vec::new() } else { vec![true] };
    let mut keys: Vec<u32> = Vec::new();
    let mut bound: Option<(u32, u32)> = if ctor { code.this_slot.map(|s| (0, s)) } else { None };
    let mut lit = !ctor;
    let mut valid = true;
    let mut sites: Vec<(usize, Vec<u32>, usize, bool)> = Vec::new();
    let mut adds: Vec<usize> = Vec::new();
    let mut pc = if ctor { 0 } else { start + 1 };
    let first = pc;
    let mut stopped_at = code.ops.len();
    let mut ended = false;
    let key_of = |an: &mut An, k: u32| -> u32 {
        let s = code.strs[k as usize].to_string();
        an.names.id(&s)
    };
    while pc < code.ops.len() {
        if pc != first && leaders[pc] {
            stopped_at = pc;
            break;
        }
        let op = &code.ops[pc];
        match op {
            Op::GetVar(h, s) => st.push(bound == Some((*h, *s))),
            Op::LoadThis => st.push(ctor),
            Op::SetVar(h, s) | Op::InitVar(h, s) => {
                let v = st.pop().unwrap_or(false);
                if v {
                    if lit && bound.is_none() {
                        bound = Some((*h, *s));
                        lit = false;
                    } else if bound != Some((*h, *s)) {
                        stopped_at = pc;
                        break;
                    }
                } else if bound == Some((*h, *s)) {
                    stopped_at = pc;
                    break;
                }
            }
            Op::Dup => {
                let a = st.last().copied().unwrap_or(false);
                st.push(a);
            }
            Op::Dup2 => {
                let n = st.len();
                if n >= 2 {
                    let (a, b) = (st[n - 2], st[n - 1]);
                    st.push(a);
                    st.push(b);
                } else {
                    st.push(false);
                    st.push(false);
                }
            }
            Op::Swap => {
                let n = st.len();
                if n >= 2 {
                    st.swap(n - 1, n - 2);
                }
            }
            Op::Pop => {
                st.pop();
            }
            Op::GetProp(k) => {
                let r = st.pop().unwrap_or(false);
                if r {
                    let kid = key_of(an, *k);
                    if let Some(pos) = keys.iter().position(|x| *x == kid) {
                        sites.push((pc, keys.clone(), pos, false));
                    }
                }
                st.push(false);
            }
            Op::SetProp(k) => {
                st.pop();
                let r = st.pop().unwrap_or(false);
                if r {
                    let kid = key_of(an, *k);
                    if let Some(pos) = keys.iter().position(|x| *x == kid) {
                        sites.push((pc, keys.clone(), pos, true));
                    } else {
                        keys.push(kid);
                        adds.push(pc);
                    }
                }
                st.push(false);
            }
            Op::InitProp(k) => {
                st.pop();
                let r = st.pop().unwrap_or(false);
                if r {
                    let kid = key_of(an, *k);
                    if !keys.contains(&kid) {
                        keys.push(kid);
                    }
                }
                st.push(r);
            }
            Op::InitGetter(_) | Op::InitSetter(_) | Op::InitProto | Op::ObjectSpread => {
                let n = st.len();
                if n >= 2 && st[n - 2] {
                    valid = false;
                    break;
                }
                st.pop();
                st.pop();
                st.push(false);
            }
            Op::InitElem | Op::InitGetterElem | Op::InitSetterElem => {
                let n = st.len();
                if n >= 3 && st[n - 3] {
                    valid = false;
                    break;
                }
                st.pop();
                st.pop();
                st.pop();
                st.push(false);
            }
            Op::SuperCall(_) | Op::SuperCallSpread | Op::PushScope(_) | Op::PopScope | Op::CopyScope | Op::PushWith | Op::TryStart(_) | Op::TryEnd => {
                if ctor && matches!(op, Op::SuperCall(_) | Op::SuperCallSpread) {
                    valid = false;
                }
                stopped_at = pc;
                break;
            }
            _ => {
                if is_leader_boundary(op) {
                    stopped_at = pc;
                    ended = matches!(op, Op::Return);
                    break;
                }
                let Some((pops, pushes)) = effect(op) else {
                    stopped_at = pc;
                    break;
                };
                let mut consumed = false;
                for _ in 0..pops {
                    if st.pop().unwrap_or(false) {
                        consumed = true;
                    }
                }
                if consumed && lit && bound.is_none() {
                    stopped_at = pc + 1;
                    ended = true;
                    for _ in 0..pushes {
                        st.push(false);
                    }
                    break;
                }
                for _ in 0..pushes {
                    st.push(false);
                }
            }
        }
        pc += 1;
        if pc >= code.ops.len() {
            ended = true;
        }
    }
    if !valid || keys.is_empty() || keys.len() > 60 {
        return;
    }
    for k in &keys {
        let s = an.names.get(*k);
        if array_index_like(s) || s == "__proto__" {
            return;
        }
    }
    if !ended {
        for q in stopped_at..code.ops.len() {
            if let Op::SetProp(k) = &code.ops[q] {
                let kid = key_of(an, *k);
                if !keys.contains(&kid) {
                    return;
                }
            }
        }
    }
    let fin = sh.intern(&keys);
    found.finals.insert(fin);
    for (pc, prefix, pos, write) in sites {
        let id = sh.intern(&prefix);
        found.sites.insert((f, pc), Some(SitePred { shape: id, idx: pos as u32, write }));
    }
    for pc in adds {
        found.sites.insert((f, pc), None);
    }
}

fn scan_shapes(an: &mut An, sh: &mut Shapes) -> Found {
    let mut found = Found { finals: BTreeSet::new(), sites: HashMap::default() };
    for f in 0..an.all.len() {
        let code = an.all[f].clone();
        if an.plans[f].is_none() && code.kind != ClosureKind::ClassConstructor {
            continue;
        }
        for pc in 0..code.ops.len() {
            if matches!(code.ops[pc], Op::NewObject) {
                scan_object(an, sh, &mut found, f, pc, false);
            }
        }
        let upper = code.name.to_string().chars().next().is_some_and(|c| c.is_ascii_uppercase());
        let ctor_like = (code.kind == ClosureKind::ClassConstructor || (code.kind == ClosureKind::Normal && upper)) && !code.has_fields && code.this_slot.is_some();
        if ctor_like && !code.ops.iter().any(|o| matches!(o, Op::SuperCall(_) | Op::SuperCallSpread)) {
            scan_object(an, sh, &mut found, f, 0, true);
        }
    }
    found
}

pub fn run(all: &[Rc<FuncCode>]) -> Prediction {
    let mut an = An::new(all);
    an.solve();
    let mut sh = Shapes { ids: HashMap::default(), keys: Vec::new() };
    let found = scan_shapes(&mut an, &mut sh);
    let finals: Vec<u32> = found.finals.iter().copied().collect();
    let mut props: Vec<HashMap<usize, SitePred>> = (0..all.len()).map(|_| HashMap::default()).collect();
    for ((f, pc), sp) in &found.sites {
        if let Some(sp) = sp {
            let kid = key_at(&mut an, *f, *pc);
            if kid.is_some_and(|k| !DENY.contains(&an.names.get(k))) {
                props[*f].insert(*pc, *sp);
            }
        }
    }
    for f in 0..all.len() {
        let Some(reach) = an.plans[f].as_ref().map(|p| p.depth.iter().map(|d| *d >= 0).collect::<Vec<bool>>()) else { continue };
        let code = all[f].clone();
        for pc in 0..code.ops.len() {
            if !reach[pc] || found.sites.contains_key(&(f, pc)) {
                continue;
            }
            let (k, write) = match &code.ops[pc] {
                Op::GetProp(k) => (*k, false),
                Op::SetProp(k) => (*k, true),
                _ => continue,
            };
            let name = code.strs[k as usize].to_string();
            if DENY.contains(&name.as_str()) || array_index_like(&name) {
                continue;
            }
            let kid = an.names.id(&name);
            let mut cand: Option<(u32, usize)> = None;
            let mut count = 0;
            for s in &finals {
                if let Some(pos) = sh.keys[*s as usize].iter().position(|x| *x == kid) {
                    count += 1;
                    cand = Some((*s, pos));
                }
            }
            if let (1, Some((s, pos))) = (count, cand) {
                props[f].insert(pc, SitePred { shape: s, idx: pos as u32, write });
            }
        }
    }
    let mut used: BTreeSet<u32> = BTreeSet::new();
    for m in &props {
        for sp in m.values() {
            used.insert(sp.shape);
        }
    }
    let remap: HashMap<u32, u32> = used.iter().enumerate().map(|(i, s)| (*s, i as u32)).collect();
    let shapes: Vec<Vec<String>> = used.iter().map(|s| sh.keys[*s as usize].iter().map(|k| an.names.get(*k).to_string()).collect()).collect();
    let funcs = (0..all.len())
        .map(|f| {
            let mut p = FnPred { hints: std::mem::take(&mut an.hints[f]), props: HashMap::default() };
            for (pc, sp) in &props[f] {
                p.props.insert(*pc, SitePred { shape: remap[&sp.shape], idx: sp.idx, write: sp.write });
            }
            Rc::new(p)
        })
        .collect();
    Prediction { shapes, funcs }
}

fn key_at(an: &mut An, f: usize, pc: usize) -> Option<u32> {
    let code = an.all[f].clone();
    let k = match code.ops.get(pc)? {
        Op::GetProp(k) | Op::SetProp(k) | Op::InitProp(k) => *k,
        _ => return None,
    };
    let s = code.strs[k as usize].to_string();
    Some(an.names.id(&s))
}

pub fn prop_rank(code: &FuncCode, pc: usize) -> usize {
    code.ops[..pc.min(code.ops.len())].iter().filter(|o| o.prop_site()).count()
}

fn put_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

pub fn encode_shapes(p: &Prediction) -> Vec<u8> {
    let mut v = Vec::new();
    put_u32(&mut v, p.shapes.len() as u32);
    for s in &p.shapes {
        put_u32(&mut v, s.len() as u32);
        for k in s {
            put_u32(&mut v, k.len() as u32);
            v.extend_from_slice(k.as_bytes());
        }
    }
    v
}

pub fn encode_prime(p: &Prediction, all: &[Rc<FuncCode>]) -> Vec<u8> {
    let mut entries: Vec<(u32, u32, u32, u32, u32)> = Vec::new();
    for (f, fp) in p.funcs.iter().enumerate() {
        let mut pcs: Vec<&usize> = fp.props.keys().collect();
        pcs.sort();
        for pc in pcs {
            let sp = fp.props[pc];
            let kind = if sp.write { overture_engine::fast_ic::KIND_OWN_WRITE } else { overture_engine::fast_ic::KIND_OWN_READ };
            entries.push((f as u32, prop_rank(&all[f], *pc) as u32, sp.shape, sp.idx, kind));
        }
    }
    let mut v = Vec::new();
    put_u32(&mut v, entries.len() as u32);
    for e in entries {
        put_u32(&mut v, e.0);
        put_u32(&mut v, e.1);
        put_u32(&mut v, e.2);
        put_u32(&mut v, e.3);
        put_u32(&mut v, e.4);
    }
    v
}

fn rd(b: &[u8], p: &mut usize) -> u32 {
    let x = u32::from_le_bytes([b[*p], b[*p + 1], b[*p + 2], b[*p + 3]]);
    *p += 4;
    x
}

pub unsafe fn init_shapes(keys: &[u8], table: *mut u64) {
    if keys.len() < 4 {
        return;
    }
    let mut p = 0usize;
    let n = rd(keys, &mut p) as usize;
    for i in 0..n {
        let k = rd(keys, &mut p) as usize;
        let mut s = Some(overture_engine::shape::Shape::root());
        for _ in 0..k {
            let l = rd(keys, &mut p) as usize;
            let name = std::str::from_utf8_unchecked(&keys[p..p + l]);
            p += l;
            s = s.and_then(|s| s.add(&overture_engine::property::PropKey::name(name)));
        }
        *table.add(i) = s.map_or(0, |s| overture_engine::property::shape_raw(s) as u64);
    }
}

pub unsafe fn prime(blob: &[u8], sites: *const usize, table: *const u64) {
    if blob.len() < 4 {
        return;
    }
    let mut p = 0usize;
    let n = rd(blob, &mut p) as usize;
    for _ in 0..n {
        let f = rd(blob, &mut p) as usize;
        let rank = rd(blob, &mut p) as usize;
        let shape = rd(blob, &mut p) as usize;
        let idx = rd(blob, &mut p);
        let kind = rd(blob, &mut p);
        let raw = *table.add(shape);
        if raw == 0 {
            continue;
        }
        let base = *sites.add(f * crate::SITE_COLS + 2);
        if base == 0 {
            continue;
        }
        let c = (base + rank * crate::PROP_STRIDE) as *mut overture_engine::fast_ic::PropCache;
        (*c).shape = raw as usize;
        (*c).idx = idx;
        (*c).kind = kind;
    }
}
