use super::super::inline::allowed;
use super::super::plan::{self, resolve, Plan};
use overture_engine::bytecode::{FuncCode, Op};
use overture_engine::object::ClosureKind;
use overture_engine::string::JsStr;
use std::cell::RefCell;
use overture_air::fx::{HashMap, HashSet};
use std::rc::Rc;

pub type Name = Vec<u16>;

pub fn name_of(s: &JsStr) -> Name {
    s.units().to_vec()
}

const MAX_CALLEE_OPS: usize = 96;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Callee {
    Ctor(usize),
    Func(usize),
    Method(usize),
}

impl Callee {
    pub fn idx(&self) -> usize {
        match self {
            Callee::Ctor(i) | Callee::Func(i) | Callee::Method(i) => *i,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SiteKind {
    Global,
    Method,
    New,
}

#[derive(Clone, Debug)]
pub struct SiteInfo {
    pub start: usize,
    pub call: usize,
    pub kind: SiteKind,
    pub argc: u32,
    pub skip: usize,
    pub name: u32,
    pub outer: Option<(u32, u32)>,
}

pub struct Prog {
    pub all: Vec<Rc<FuncCode>>,
    pub definable: Vec<bool>,
    parent: Vec<Option<(usize, Vec<u32>)>>,
    classes: HashMap<Name, Vec<usize>>,
    funcs: HashMap<Name, Vec<usize>>,
    methods: HashMap<Name, Vec<usize>>,
    assigned: HashSet<Name>,
    global_lex: HashSet<Name>,
    plans: RefCell<HashMap<usize, Option<Rc<Plan>>>>,
    sites: RefCell<HashMap<usize, Rc<HashMap<usize, SiteInfo>>>>,
}

fn number(c: &Rc<FuncCode>, out: &mut Vec<Vec<usize>>, next: &mut usize) -> usize {
    let me = *next;
    *next += 1;
    out.push(Vec::new());
    for f in &c.funcs {
        let ch = number(f, out, next);
        out[me].push(ch);
    }
    me
}

impl Prog {
    pub fn build(all: &[Rc<FuncCode>], definable: &[bool]) -> Prog {
        let mut children: Vec<Vec<usize>> = Vec::new();
        let mut next = 0;
        if let Some(root) = all.first() {
            number(root, &mut children, &mut next);
        }
        let mut parent: Vec<Option<(usize, Vec<u32>)>> = vec![None; all.len()];
        let mut classes: HashMap<Name, Vec<usize>> = HashMap::default();
        let mut funcs: HashMap<Name, Vec<usize>> = HashMap::default();
        let mut methods: HashMap<Name, Vec<usize>> = HashMap::default();
        let mut assigned = HashSet::default();
        let mut global_lex = HashSet::default();
        for (i, c) in all.iter().enumerate() {
            let name = name_of(&c.name);
            if !name.is_empty() {
                match c.kind {
                    ClosureKind::ClassConstructor => classes.entry(name).or_default().push(i),
                    ClosureKind::Normal | ClosureKind::Arrow => funcs.entry(name).or_default().push(i),
                    ClosureKind::Method => methods.entry(name).or_default().push(i),
                    _ => {}
                }
            }
            let mut stack: Vec<u32> = Vec::new();
            for op in &c.ops {
                match op {
                    Op::PushScope(l) => stack.push(*l),
                    Op::PopScope => {
                        stack.pop();
                    }
                    Op::Closure(k) => {
                        if let Some(ch) = children[i].get(*k as usize) {
                            parent[*ch] = Some((i, stack.clone()));
                        }
                    }
                    Op::ClassCreate(x) => {
                        if let Some(ch) = children[i].get((*x / 2) as usize) {
                            parent[*ch] = Some((i, stack.clone()));
                        }
                    }
                    Op::SetGlobal(s) => {
                        if let Some(n) = c.strs.get(*s as usize) {
                            assigned.insert(name_of(n));
                        }
                    }
                    Op::InitGlobalLex(s) => {
                        if let Some(n) = c.strs.get(*s as usize) {
                            global_lex.insert(name_of(n));
                        }
                    }
                    _ => {}
                }
            }
        }
        Prog {
            all: all.to_vec(),
            definable: definable.to_vec(),
            parent,
            classes,
            funcs,
            methods,
            assigned,
            global_lex,
            plans: RefCell::new(HashMap::default()),
            sites: RefCell::new(HashMap::default()),
        }
    }

    pub fn plan(&self, idx: usize) -> Option<Rc<Plan>> {
        if let Some(p) = self.plans.borrow().get(&idx) {
            return p.clone();
        }
        let p = plan::build(&self.all[idx]).map(Rc::new);
        self.plans.borrow_mut().insert(idx, p.clone());
        p
    }

    fn outer_name(&self, mut idx: usize, mut hop: usize, slot: usize) -> Option<JsStr> {
        loop {
            let (p, stack) = self.parent[idx].as_ref()?;
            let pc = &self.all[*p];
            if hop < stack.len() {
                let l = stack[stack.len() - 1 - hop];
                return pc.layouts.get(l as usize)?.names.get(slot).cloned();
            }
            if hop == stack.len() {
                return pc.fn_layout.names.get(slot).cloned();
            }
            hop -= stack.len() + 1;
            idx = *p;
        }
    }

    pub fn class_named(&self, name: &JsStr) -> Option<usize> {
        let key = name_of(name);
        if self.assigned.contains(&key) || !self.global_lex.contains(&key) {
            return None;
        }
        let c = self.classes.get(&key)?;
        if c.len() != 1 || !self.definable[c[0]] {
            return None;
        }
        Some(c[0])
    }

    pub fn func_named(&self, name: &JsStr) -> Option<usize> {
        let key = name_of(name);
        if self.assigned.contains(&key) {
            return None;
        }
        let c = self.funcs.get(&key)?;
        if c.len() != 1 || !self.definable[c[0]] {
            return None;
        }
        Some(c[0])
    }

    pub fn method_named(&self, name: &JsStr) -> Option<usize> {
        let c = self.methods.get(&name_of(name))?;
        if c.len() != 1 || !self.definable[c[0]] {
            return None;
        }
        Some(c[0])
    }

    pub fn resolve_start(&self, idx: usize, site: &SiteInfo) -> Option<(Callee, JsStr)> {
        let code = &self.all[idx];
        match site.kind {
            SiteKind::Global => {
                let name = code.strs.get(site.name as usize)?;
                self.func_named(name).map(|i| (Callee::Func(i), name.clone()))
            }
            SiteKind::New => {
                let name = match site.outer {
                    Some((hop, slot)) => self.outer_name(idx, hop as usize, slot as usize)?,
                    None => code.strs.get(site.name as usize)?.clone(),
                };
                self.class_named(&name).map(|i| (Callee::Ctor(i), name))
            }
            SiteKind::Method => None,
        }
    }

    pub fn inlinable(&self, idx: usize, ctor: bool) -> bool {
        let c = &*self.all[idx];
        let kind_ok = if ctor { c.kind == ClosureKind::ClassConstructor } else { matches!(c.kind, ClosureKind::Normal | ClosureKind::Arrow | ClosureKind::Method) };
        if !kind_ok || !self.definable[idx] || c.ops.len() > MAX_CALLEE_OPS {
            return false;
        }
        if c.home_slot.is_some() || c.args_slot.is_some() || c.new_target_slot.is_some() || c.func_slot.is_some() || c.self_slot.is_some() || c.has_fields {
            return false;
        }
        if c.this_slot.is_some() && !c.strict {
            return false;
        }
        let Some(p) = self.plan(idx) else { return false };
        if p.env_mode {
            return false;
        }
        let sites = self.sites_of(idx);
        for (pc, op) in c.ops.iter().enumerate() {
            if p.depth[pc] < 0 {
                continue;
            }
            if !allowed(op) {
                return false;
            }
            if let Op::GetVar(h, s) | Op::SetVar(h, s) | Op::InitVar(h, s) = op {
                if resolve(&p.scopes[pc], *h).is_err() {
                    let starts_new = sites.values().any(|si| si.kind == SiteKind::New && si.start == pc);
                    if !starts_new || !matches!(op, Op::GetVar(..)) {
                        return false;
                    }
                    let _ = s;
                }
            }
            if ctor && matches!(op, Op::Return) && !(pc > 0 && matches!(c.ops[pc - 1], Op::Undefined)) {
                return false;
            }
        }
        true
    }

    pub fn sites_of(&self, idx: usize) -> Rc<HashMap<usize, SiteInfo>> {
        if let Some(s) = self.sites.borrow().get(&idx) {
            return s.clone();
        }
        let r = Rc::new(self.find_sites(idx));
        self.sites.borrow_mut().insert(idx, r.clone());
        r
    }

    fn find_sites(&self, idx: usize) -> HashMap<usize, SiteInfo> {
        let mut out = HashMap::default();
        let Some(p) = self.plan(idx) else { return out };
        let code = &*self.all[idx];
        for pc in 0..code.ops.len() {
            if p.depth[pc] < 0 {
                continue;
            }
            match code.ops[pc] {
                Op::Call(n) => {
                    let d = p.depth[pc];
                    if d < n as i32 + 2 {
                        continue;
                    }
                    let base = d - (n as i32 + 2);
                    let mut q = pc;
                    let mut steps = 0;
                    while q > 0 && steps < 64 {
                        q -= 1;
                        steps += 1;
                        if p.depth[q] < 0 || p.leaders[q + 1] {
                            break;
                        }
                        if p.depth[q] == base {
                            if let (Op::GetGlobal(s), Some(Op::Undefined)) = (&code.ops[q], code.ops.get(q + 1)) {
                                if p.depth[q + 2] == base + 2 && q + 2 <= pc {
                                    out.insert(q, SiteInfo { start: q, call: pc, kind: SiteKind::Global, argc: n, skip: 2, name: *s, outer: None });
                                    break;
                                }
                            }
                        }
                        if p.depth[q] == base + 1 && q + 3 <= pc {
                            if let (Op::Dup, Some(Op::GetProp(s)), Some(Op::Swap)) = (&code.ops[q], code.ops.get(q + 1), code.ops.get(q + 2)) {
                                if p.depth[q + 3] == base + 2 {
                                    out.insert(q, SiteInfo { start: q, call: pc, kind: SiteKind::Method, argc: n, skip: 3, name: *s, outer: None });
                                    break;
                                }
                            }
                        }
                    }
                }
                Op::New(n) => {
                    let d = p.depth[pc];
                    if d < n as i32 + 1 {
                        continue;
                    }
                    let base = d - (n as i32 + 1);
                    let mut q = pc;
                    let mut steps = 0;
                    while q > 0 && steps < 64 {
                        q -= 1;
                        steps += 1;
                        if p.depth[q] < 0 || p.leaders[q + 1] {
                            break;
                        }
                        if p.depth[q] == base && p.depth[q + 1] == base + 1 {
                            match &code.ops[q] {
                                Op::GetGlobal(s) => {
                                    out.insert(q, SiteInfo { start: q, call: pc, kind: SiteKind::New, argc: n, skip: 1, name: *s, outer: None });
                                    break;
                                }
                                Op::GetVar(h, s) => {
                                    if let Err(hop) = resolve(&p.scopes[q], *h) {
                                        out.insert(q, SiteInfo { start: q, call: pc, kind: SiteKind::New, argc: n, skip: 1, name: 0, outer: Some((hop, *s)) });
                                    }
                                    break;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }
}
