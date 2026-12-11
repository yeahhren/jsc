use overture_engine::bytecode::{FuncCode, Op};
use overture_engine::object::ClosureKind;
use overture_air::fx::HashMap;

pub const FN_SID: usize = usize::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    Num,
    Bool,
    Str,
    Any,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Use {
    Numeric,
    Other,
    Unknown,
}

#[derive(Clone)]
pub struct LocalInfo {
    pub sid: usize,
    pub layout: u32,
    pub slot: u32,
    pub tdz: bool,
    pub special: bool,
}

#[derive(Clone)]
pub struct Plan {
    pub depth: Vec<i32>,
    pub scopes: Vec<Vec<usize>>,
    pub max_depth: usize,
    pub locals: Vec<LocalInfo>,
    pub base: HashMap<usize, usize>,
    pub leaders: Vec<bool>,
    pub num_class: Vec<bool>,
    pub env_mode: bool,
    pub spec_class: Vec<bool>,
    pub int_class: Vec<bool>,
    pub idx_class: Vec<bool>,
    pub unread: Vec<bool>,
    pub entry_da: HashMap<usize, Vec<u64>>,
    pub spec: bool,
    pub try_at: Vec<Option<usize>>,
    pub da_ok: Vec<bool>,
    pub rets: HashMap<usize, Vec<usize>>,
    pub snap: Vec<bool>,
    pub snap_at: Vec<bool>,
    pub reg_sids: Vec<usize>,
    pub reg_local: Vec<bool>,
    pub live: Vec<Vec<u64>>,
}

thread_local! {
    static LAZY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn build_lazy(code: &FuncCode, hints: &[u8]) -> Option<Plan> {
    LAZY.with(|l| l.set(true));
    let p = build_with(code, hints);
    LAZY.with(|l| l.set(false));
    p
}

impl Plan {
    #[inline]
    pub fn live_at(&self, pc: usize, l: usize) -> bool {
        match self.live.get(pc) {
            Some(w) => w.get(l / 64).is_none_or(|x| x >> (l % 64) & 1 == 1),
            None => true,
        }
    }

    pub fn snap_closure(&self, pc: usize) -> bool {
        self.snap_at.get(pc).copied().unwrap_or(false)
    }

    #[inline]
    pub fn reg_scope(&self, sid: usize) -> bool {
        !self.reg_sids.is_empty() && self.reg_sids.binary_search(&sid).is_ok()
    }

    #[inline]
    pub fn reg(&self, l: usize) -> bool {
        self.reg_local.get(l).copied().unwrap_or(false)
    }

    pub fn in_mem(&self, l: usize) -> bool {
        !self.num_class[l] && (!self.env_mode || self.reg(l))
    }

    pub fn env_local(&self, pc: usize, h: u32, s: u32) -> Result<usize, u32> {
        let ch = &self.scopes[pc];
        if let Ok(sid) = resolve(ch, h) {
            let l = self.base[&sid] + s as usize;
            if self.reg(l) {
                return Ok(l);
            }
        }
        if self.reg_sids.is_empty() {
            return Err(h);
        }
        let k = (h as usize).min(ch.len());
        let skip = ch[ch.len() - k..].iter().filter(|s| self.reg_scope(**s)).count();
        Err(h - skip as u32)
    }
}

fn reg_locals(code: &FuncCode, depth: &[i32], scopes: &[Vec<usize>], base: &HashMap<usize, usize>, locals: &[LocalInfo], reg_sids: &[usize]) -> Vec<bool> {
    let nl = locals.len();
    if !overture_base::options().opt_reg_scopes || resumable(code) || code.kind == ClosureKind::DerivedConstructor || code.args_slot.is_some() || code.has_fields {
        return vec![false; nl];
    }
    let live = |pc: usize| depth[pc] >= 0;
    if code.ops.iter().enumerate().any(|(pc, o)| live(pc) && matches!(o, Op::DirectEval(..) | Op::TailDirectEval(..) | Op::DirectEvalSpread(_) | Op::CheckEvalVar(_) | Op::DeclareEvalVar(_) | Op::SetEvalVar(_) | Op::GetVarEnv(..) | Op::SetVarEnv(..))) {
        return vec![false; nl];
    }
    let mut cap = vec![false; nl];
    let pin_chain = |cap: &mut Vec<bool>, pc: usize| {
        for sid in &scopes[pc] {
            for (l, info) in locals.iter().enumerate() {
                if info.sid == *sid {
                    cap[l] = true;
                }
            }
        }
    };
    for pc in 0..code.ops.len() {
        if !live(pc) {
            continue;
        }
        match &code.ops[pc] {
            Op::Closure(i) => {
                let mut refs = Vec::new();
                if !outer_refs(&code.funcs[*i as usize], &mut refs) {
                    pin_chain(&mut cap, pc);
                    continue;
                }
                for (r, s, _) in refs {
                    if let Ok(sid) = resolve(&scopes[pc], r) {
                        match base.get(&sid) {
                            Some(b) if b + (s as usize) < nl => cap[b + s as usize] = true,
                            _ => pin_chain(&mut cap, pc),
                        }
                    }
                }
            }
            o if reg_blocked(o) => pin_chain(&mut cap, pc),
            _ => {}
        }
    }
    (0..nl)
        .map(|l| {
            let info = &locals[l];
            if reg_sids.binary_search(&info.sid).is_ok() {
                return true;
            }
            !cap[l] && !info.special
        })
        .collect()
}

fn reg_blocked(op: &Op) -> bool {
    matches!(
        op,
        Op::Closure(_)
            | Op::ClassCreate(_)
            | Op::DefineMethod(..)
            | Op::DefineMethodElem(_)
            | Op::DefinePrivateMethod(_)
            | Op::AddField(_)
            | Op::DefineStaticField(_)
            | Op::RunStaticBlock
            | Op::InitFields
            | Op::SuperCall(_)
            | Op::SuperCallSpread
            | Op::SuperBase
            | Op::GetSuperProp(_)
            | Op::GetSuperElem
            | Op::SetSuperProp(_)
            | Op::SetHome(_)
            | Op::GetPrivate
            | Op::SetPrivate
            | Op::HasPrivate
            | Op::AddDisposable(_)
            | Op::Dispose(..)
            | Op::Yield
            | Op::YieldDelegate
            | Op::Await
            | Op::GeneratorStart
            | Op::ForAwaitNext
            | Op::ForAwaitResult(_)
            | Op::DirectEval(..)
            | Op::TailDirectEval(..)
            | Op::DirectEvalSpread(_)
            | Op::CheckEvalVar(_)
            | Op::DeclareEvalVar(_)
            | Op::SetEvalVar(_)
            | Op::BindThis(..)
            | Op::GetVarEnv(..)
            | Op::SetVarEnv(..)
            | Op::CreateArguments
            | Op::DynamicImport
            | Op::Debugger
    )
}

fn reg_scopes(code: &FuncCode, depth: &[i32], scopes: &[Vec<usize>]) -> Vec<usize> {
    if !overture_base::options().opt_reg_scopes || resumable(code) || code.kind == ClosureKind::DerivedConstructor || code.args_slot.is_some() || code.has_fields {
        return Vec::new();
    }
    let live = |pc: usize| depth[pc] >= 0;
    if code.ops.iter().enumerate().any(|(pc, o)| live(pc) && matches!(o, Op::DirectEval(..) | Op::TailDirectEval(..) | Op::DirectEvalSpread(_) | Op::CheckEvalVar(_) | Op::DeclareEvalVar(_) | Op::SetEvalVar(_) | Op::GetVarEnv(..) | Op::SetVarEnv(..))) {
        return Vec::new();
    }
    let mut cand: Vec<usize> = (0..code.ops.len()).filter(|pc| live(*pc) && matches!(code.ops[*pc], Op::PushScope(_))).collect();
    let mut bad: Vec<usize> = Vec::new();
    for pc in 0..code.ops.len() {
        if !live(pc) || !reg_blocked(&code.ops[pc]) {
            continue;
        }
        for s in &scopes[pc] {
            bad.push(*s);
        }
    }
    bad.sort_unstable();
    bad.dedup();
    cand.retain(|s| bad.binary_search(s).is_err());
    cand
}

pub fn ret_sites(code: &FuncCode) -> HashMap<usize, Vec<usize>> {
    let n = code.ops.len();
    let mut entries: HashMap<usize, Vec<usize>> = HashMap::default();
    for (g, op) in code.ops.iter().enumerate() {
        if let Op::Gosub(t) = op {
            entries.entry(*t as usize).or_default().push(g + 1);
        }
    }
    let mut out: HashMap<usize, Vec<usize>> = HashMap::default();
    for (&t, sites) in &entries {
        let mut seen = vec![false; n];
        let mut work = vec![t];
        while let Some(q) = work.pop() {
            if q >= n || seen[q] {
                continue;
            }
            seen[q] = true;
            match &code.ops[q] {
                Op::Ret => {
                    let v = out.entry(q).or_default();
                    for s in sites {
                        if !v.contains(s) {
                            v.push(*s);
                        }
                    }
                }
                Op::Return | Op::Throw => {}
                Op::Gosub(_) => work.push(q + 1),
                Op::Jump(x) => work.push(*x as usize),
                op => {
                    if let Some(x) = target_of(op) {
                        work.push(x as usize);
                    }
                    work.push(q + 1);
                }
            }
        }
    }
    for v in out.values_mut() {
        v.sort_unstable();
    }
    out
}

pub fn generic_effect(op: &Op) -> Option<(usize, usize)> {
    use Op::*;
    Some(match op {
        Rot3 => (3, 3),
        Rot4 => (4, 4),
        Bury(n) => (*n as usize + 1, *n as usize + 1),
        Pick(n) => (*n as usize + 1, *n as usize + 2),
        SetHome(d) => (*d as usize + 1, *d as usize + 1),
        NewObject | NewArray | RegExp(..) | BigInt(_) | TemplateObject(_) | TypeofGlobal(_) => (0, 1),
        ArrayPush | ArrayPushPriv | ArraySpread | InitProp(_) | InitGetter(_) | InitSetter(_) | InitProto | ObjectSpread => (2, 1),
        Tni(_, n) => (*n as usize, 1),
        NewArrayCap | ArrayHole | DeleteProp(_) | ToPropertyKey | ToStr | CheckObjectCoercible => (1, 1),
        InitElem | InitGetterElem | InitSetterElem => (3, 1),
        DeleteElem => (2, 1),
        ToPropertyKeyOf | SetFunctionNameElem => (2, 2),
        CopyRest(n) => (*n as usize + 1, 1),
        Concat(n) => (*n as usize, 1),
        DeclareGlobalLex(..) | CheckGlobalLex(_) | CheckGlobalVar(_) | CheckGlobalFunc(_) | DeclareGlobalVar(_) => (0, 0),
        InitGlobalLex(_) | DeclareGlobalFunc(_) => (1, 0),
        GetIterator | GetAsyncIterator => (1, 2),
        ForAwaitNext => (2, 3),
        GetPrivate | HasPrivate => (2, 1),
        SetPrivate | CallSpread => (3, 1),
        IterNextValue | IterNextValueAt(_) | IterRest | IterRestAt(_) => (0, 1),
        SuperCall(n) => (*n as usize + 2, 1),
        SuperCallSpread => (3, 1),
        InitFields => (1, 0),
        SuperBase => (1, 1),
        GetSuperProp(_) => (2, 1),
        GetSuperElem | SetSuperProp(_) => (3, 1),
        ClassCreate(x) => ((*x % 2) as usize, 2),
        NewPrivateName(_) => (0, 1),
        DefineMethod(..) | RunStaticBlock => (3, 2),
        DefineMethodElem(_) | AddField(_) | DefinePrivateMethod(_) | DefineStaticField(_) => (4, 2),
        IterClose => (2, 0),
        IterCloseSilent => (3, 1),
        Empty | ImportMeta => (0, 1),
        ThrowConstAssign(_) | ThrowSuperReference | SetFunctionName(_) | Debugger | CheckThisInit => (0, 0),
        HolderThis | GetImport(_) => (1, 1),
        DefinePrivate => (3, 1),
        SetSuperElem => (4, 1),
        NewSpread | DynamicImport | DynamicImportDefer | DynamicImportSource => (2, 1),
        AddDisposable(_) => (2, 0),
        Dispose(_, true) => (2, 2),
        Dispose(_, false) => (1, 1),
        _ => return None,
    })
}

pub fn effect(op: &Op) -> Option<(usize, usize)> {
    use Op::*;
    if let Some(e) = generic_effect(op) {
        return Some(e);
    }
    Some(match op {
        Undefined | Null | True | False | Num(_) | Str(_) => (0, 1),
        Pop => (1, 0),
        Closure(_) => (0, 1),
        Dup => (1, 2),
        Dup2 => (2, 4),
        Swap => (2, 2),
        GetVar(..) | GetVarEnv(..) => (0, 1),
        SetVar(..) | InitVar(..) | SetVarEnv(..) => (1, 0),
        GetGlobal(_) => (0, 1),
        SetGlobal(_) => (1, 0),
        GetProp(_) | HasProp(_) => (1, 1),
        In | InstanceOf => (2, 1),
        SetProp(_) => (2, 1),
        GetElem => (2, 1),
        SetElem => (3, 1),
        Add | Sub | Mul | Div | Mod | Exp | BitAnd | BitOr | BitXor | Shl | Shr | UShr | Eq | Ne | StrictEq
        | StrictNe | Lt | Le | Gt | Ge => (2, 1),
        Neg | Plus | Not | BitNot | Typeof | Inc | Dec | ToNumeric => (1, 1),
        Jump(_) => (0, 0),
        GuardCall(..) | GuardAcc(..) => (0, 0),
        GuardFn(..) | GuardProp(..) => (1, 0),
        HofGuard(..) => (0, 0),
        HofElem(_) => (2, 1),
        ArgCount => (0, 1),
        ForOfNext(_) => (2, 3),
        ForInStart => (1, 1),
        Yield | Await | YieldDelegate | ForAwaitResult(_) => (1, 1),
        GeneratorStart => (0, 0),
        ForInNext(_) => (1, 2),
        VecLoop(k, _) => ((*k & 0xff) as usize, ((*k >> 8) & 0xff) as usize),
        TryStart(_) | TryEnd => (0, 0),
        Gosub(_) | UnstashRet => (0, 1),
        Ret | StashRet => (1, 0),
        JumpIfFalse(_) | JumpIfTrue(_) => (1, 0),
        JumpIfFalseKeep(_) | JumpIfTrueKeep(_) | JumpIfNotNullishKeep(_) | JumpIfNotUndefinedKeep(_) => (1, 1),
        Call(n) => (*n as usize + 2, 1),
        New(n) => (*n as usize + 1, 1),
        Return | Throw => (1, 0),
        GetArg(_) => (0, 1),
        GetRestArgs(_) => (0, 1),
        BindThis(..) => (1, 1),
        CreateArguments => (0, 0),
        LoadThis => (0, 1),
        PushScope(_) | PopScope | CopyScope | Nop => (0, 0),
        ClassCreate(x) if ANALYSIS.with(|a| a.get()) => ((*x % 2) as usize, 2),
        DefineMethod(..) if ANALYSIS.with(|a| a.get()) => (1, 0),
        DefineMethodElem(_) | AddField(_) | DefinePrivateMethod(_) | DefineStaticField(_) if ANALYSIS.with(|a| a.get()) => (2, 0),
        RunStaticBlock if ANALYSIS.with(|a| a.get()) => (1, 0),
        NewPrivateName(_) if ANALYSIS.with(|a| a.get()) => (0, 1),
        _ => return None,
    })
}

thread_local! {
    static ANALYSIS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub struct AnalysisMode(bool);

impl AnalysisMode {
    pub fn enter() -> Self {
        AnalysisMode(ANALYSIS.with(|a| a.replace(true)))
    }
}

impl Drop for AnalysisMode {
    fn drop(&mut self) {
        let prev = self.0;
        ANALYSIS.with(|a| a.set(prev));
    }
}

pub fn build_for_analysis(code: &FuncCode) -> Option<Plan> {
    let _m = AnalysisMode::enter();
    build(code)
}

pub fn ty_of(op: &Op, a: Ty, b: Ty) -> Ty {
    use Op::*;
    match op {
        Add | Sub | Mul | Div | Mod | BitAnd | BitOr | BitXor | Shl | Shr | UShr => {
            if a == Ty::Num && b == Ty::Num {
                Ty::Num
            } else {
                Ty::Any
            }
        }
        Eq | Ne | StrictEq | StrictNe | Lt | Le | Gt | Ge | Not => Ty::Bool,
        Neg | Inc | Dec | ToNumeric | Plus => {
            if a == Ty::Num {
                Ty::Num
            } else {
                Ty::Any
            }
        }
        Num(_) => Ty::Num,
        True | False => Ty::Bool,
        Str(_) => Ty::Str,
        _ => Ty::Any,
    }
}

pub fn spec_ty_of(op: &Op, a: Ty, b: Ty) -> Ty {
    use Op::*;
    match op {
        Sub | Mul | Div | Mod | BitAnd | BitOr | BitXor | Shl | Shr | UShr => Ty::Num,
        Add => {
            if (a == Ty::Num && b != Ty::Str) || (b == Ty::Num && a != Ty::Str) {
                Ty::Num
            } else {
                Ty::Any
            }
        }
        Neg | Inc | Dec | ToNumeric | Plus | BitNot => Ty::Num,
        _ => ty_of(op, a, b),
    }
}

pub fn consumer(code: &FuncCode, pc: usize) -> Option<(usize, usize)> {
    let mut h = 0usize;
    let mut i = pc + 1;
    while i < code.ops.len() && i < pc + 64 {
        let op = &code.ops[i];
        if let Op::GuardCall(_, n, g) = op {
            let g = *g as usize;
            let diamond = g >= 1 && matches!(code.ops.get(g - 1), Some(Op::Jump(j)) if *j as usize == g + 1) && matches!(code.ops.get(g), Some(Op::Call(_)));
            if diamond {
                let pops = *n as usize + 2;
                if pops > h {
                    return Some((g, pops - 1 - h));
                }
                h = h - pops + 1;
                i = g + 1;
                continue;
            }
        }
        if let Op::GuardAcc(_, g) = op {
            let g = *g as usize;
            let diamond = g >= 1 && matches!(code.ops.get(g - 1), Some(Op::Jump(j)) if *j as usize == g + 1) && matches!(code.ops.get(g), Some(Op::GetProp(_) | Op::SetProp(_)));
            if diamond {
                let (pops, pushes) = effect(&code.ops[g])?;
                if pops > h {
                    return Some((g, pops - 1 - h));
                }
                h = h - pops + pushes;
                i = g + 1;
                continue;
            }
        }
        let (pops, pushes) = effect(op)?;
        if pops > h {
            return Some((i, pops - 1 - h));
        }
        h = h - pops + pushes;
        if matches!(op, Op::Jump(_) | Op::Return | Op::Throw | Op::Gosub(_) | Op::Ret) {
            return None;
        }
        i += 1;
    }
    None
}

pub fn use_class(op: &Op, idx: usize) -> Use {
    use Op::*;
    match op {
        Sub | Mul | Div | Mod | BitAnd | BitOr | BitXor | Shl | Shr | UShr | Lt | Le | Gt | Ge | Neg | Inc | Dec | BitNot | ToNumeric | Plus | Exp => Use::Numeric,
        GetElem if idx == 1 => Use::Numeric,
        SetElem if idx == 1 => Use::Numeric,
        GetProp(_) | SetProp(_) if idx == 0 => Use::Other,
        GetElem | SetElem if idx == 0 => Use::Other,
        Call(_) if idx <= 1 => Use::Other,
        New(_) if idx == 0 => Use::Other,
        _ => Use::Unknown,
    }
}

pub const HINT_NUM: u8 = 1;
pub const HINT_OTHER: u8 = 2;
pub const HINT_RNUM: u8 = 4;

pub fn use_of(code: &FuncCode, pc: usize, hints: &[u8]) -> Use {
    match consumer(code, pc) {
        Some((i, idx)) => match use_class(&code.ops[i], idx) {
            Use::Unknown if matches!(code.ops[i], Op::Add) && hints.get(i) == Some(&HINT_NUM) => Use::Numeric,
            u => u,
        },
        None => Use::Unknown,
    }
}

pub fn is_leader_boundary(op: &Op) -> bool {
    matches!(
        op,
        Op::Jump(_)
            | Op::JumpIfFalse(_)
            | Op::JumpIfTrue(_)
            | Op::JumpIfFalseKeep(_)
            | Op::JumpIfTrueKeep(_)
            | Op::JumpIfNotNullishKeep(_)
            | Op::JumpIfNotUndefinedKeep(_)
            | Op::Return
            | Op::Throw
            | Op::HofGuard(..)
            | Op::HofElem(_)
            | Op::ForOfNext(_)
            | Op::ForAwaitResult(_)
            | Op::ForInNext(_)
            | Op::Yield
            | Op::YieldDelegate
            | Op::Await
            | Op::GeneratorStart
            | Op::VecLoop(..)
            | Op::TryStart(_)
            | Op::Gosub(_)
            | Op::Ret
    )
}

pub fn target_of(op: &Op) -> Option<u32> {
    match op {
        Op::Jump(t)
        | Op::GuardCall(_, _, t)
        | Op::GuardFn(_, t)
        | Op::GuardProp(_, t)
        | Op::GuardAcc(_, t)
        | Op::HofGuard(_, t)
        | Op::HofElem(t)
        | Op::ForOfNext(t)
        | Op::ForAwaitResult(t)
        | Op::ForInNext(t)
        | Op::VecLoop(_, t)
        | Op::TryStart(t)
        | Op::Gosub(t)
        | Op::JumpIfFalse(t)
        | Op::JumpIfTrue(t)
        | Op::JumpIfFalseKeep(t)
        | Op::JumpIfTrueKeep(t)
        | Op::JumpIfNotNullishKeep(t)
        | Op::JumpIfNotUndefinedKeep(t) => Some(*t),
        _ => None,
    }
}

pub fn resolve(plan_scopes: &[usize], hops: u32) -> Result<usize, u32> {
    let l = plan_scopes.len();
    if (hops as usize) < l {
        Ok(plan_scopes[l - 1 - hops as usize])
    } else {
        Err(hops - l as u32)
    }
}

thread_local! {
    static PLANS: std::cell::RefCell<HashMap<(usize, bool, bool), (Option<Plan>, (&'static str, usize))>> = std::cell::RefCell::new(HashMap::default());
}

pub fn build(code: &FuncCode) -> Option<Plan> {
    if !CAPTURES.with(|c| c.borrow().is_some()) {
        return build_with(code, &[]);
    }
    let key = (code as *const FuncCode as usize, LAZY.with(|l| l.get()), ANALYSIS.with(|a| a.get()));
    if let Some((p, why)) = PLANS.with(|m| m.borrow().get(&key).cloned()) {
        WHY.with(|w| w.set(why));
        return p;
    }
    let p = build_with(code, &[]);
    let why = WHY.with(|w| w.get());
    PLANS.with(|m| m.borrow_mut().insert(key, (p.clone(), why)));
    p
}

thread_local! {
    static WHY: std::cell::Cell<(&'static str, usize)> = const { std::cell::Cell::new(("malformed", 0)) };
}

fn fail(why: &'static str, pc: usize) -> Option<Plan> {
    WHY.with(|w| w.set((why, pc)));
    if std::env::var_os("OV_PLAN_FAIL").is_some() {
        eprintln!("plan-fail {why} at pc {pc}");
    }
    None
}

pub fn reject_reason(code: &FuncCode) -> Option<String> {
    if build(code).is_some() {
        return None;
    }
    let (why, pc) = WHY.with(|w| w.get());
    Some(match why {
        "kind" => format!("kind {:?}", code.kind),
        "unsupported op" | "stack underflow" | "stack or scope mismatch at merge" | "stack or scope mismatch at handler" => match code.ops.get(pc) {
            Some(op) => format!("{why}: {}", format!("{op:?}").split('(').next().unwrap_or("")),
            None => why.to_string(),
        },
        _ => why.to_string(),
    })
}

pub fn resumable(code: &FuncCode) -> bool {
    overture_engine::coro::resumable(code)
}

pub fn build_with(code: &FuncCode, hints: &[u8]) -> Option<Plan> {
    let lazy = LAZY.with(|l| l.replace(false));
    WHY.with(|w| w.set(("malformed", 0)));
    match code.kind {
        ClosureKind::Normal | ClosureKind::Arrow | ClosureKind::Method | ClosureKind::ClassConstructor | ClosureKind::DerivedConstructor => {}
        _ if resumable(code) => {}
        _ => return fail("kind", 0),
    }
    if !resumable(code) && code.ops.iter().any(|o| matches!(o, Op::Yield | Op::Await | Op::GeneratorStart)) {
        return fail("suspend in non-resumable", 0);
    }
    if resumable(code) {
        let starts = code.ops.iter().filter(|o| matches!(o, Op::GeneratorStart)).count();
        if starts != matches!(code.kind, ClosureKind::Generator | ClosureKind::AsyncGenerator) as usize {
            return fail("generator start count", 0);
        }
        if code.kind == ClosureKind::AsyncGenerator && code.ops.iter().any(|o| matches!(o, Op::YieldDelegate)) {
            return fail("yield* in async generator", 0);
        }
        if let Some(gs) = code.ops.iter().position(|o| matches!(o, Op::GeneratorStart | Op::Await)) {
            if code.ops.iter().enumerate().any(|(pc, o)| pc > gs && matches!(o, Op::GetArg(_) | Op::GetRestArgs(_) | Op::CreateArguments)) {
                return fail("arguments after first suspension", 0);
            }
        }
    }
    let args_ok = code.args_slot.is_none() || code.param_slots.is_empty() || code.strict || !code.simple_params;
    if code.has_fields && !matches!(code.kind, ClosureKind::ClassConstructor | ClosureKind::DerivedConstructor) {
        return fail("fields outside a class constructor", 0);
    }
    let n = code.ops.len();
    if n == 0 {
        return fail("empty body", 0);
    }
    let mut depth = vec![-1i32; n];
    let mut scopes: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut hs: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut base: HashMap<usize, usize> = HashMap::default();
    let mut locals: Vec<LocalInfo> = Vec::new();
    let mut leaders = vec![false; n + 1];
    leaders[0] = true;

    let fn_slots = code.fn_layout.names.len();
    base.insert(FN_SID, 0);
    for s in 0..fn_slots {
        let special = [code.this_slot, code.new_target_slot, code.func_slot, code.self_slot, code.home_slot, code.args_slot].contains(&Some(s as u32));
        locals.push(LocalInfo { sid: FN_SID, layout: u32::MAX, slot: s as u32, tdz: code.fn_layout.tdz[s], special });
    }

    let rets = ret_sites(code);
    let mut work: Vec<usize> = vec![0];
    depth[0] = 0;
    scopes[0] = vec![FN_SID];
    let mut max_depth = 0usize;
    while let Some(pc) = work.pop() {
        let op = &code.ops[pc];
        let Some((pops, pushes)) = effect(op) else { return fail("unsupported op", pc) };
        let d = depth[pc] as usize;
        if d < pops {
            return fail("stack underflow", pc);
        }
        let nd = d - pops + pushes;
        max_depth = max_depth.max(nd).max(d);
        if matches!(op, Op::YieldDelegate) {
            max_depth = max_depth.max(d + 1);
        }
        let mut sc = scopes[pc].clone();
        let mut hc = hs[pc].clone();
        match op {
            Op::TryStart(_) => hc.push(pc),
            Op::TryEnd => {
                if hc.pop().is_none() {
                    return fail("unbalanced try end", pc);
                }
            }
            Op::PushScope(l) => {
                let layout = code.layouts.get(*l as usize)?;
                if !base.contains_key(&pc) {
                    base.insert(pc, locals.len());
                    for s in 0..layout.names.len() {
                        locals.push(LocalInfo { sid: pc, layout: *l, slot: s as u32, tdz: layout.tdz[s], special: false });
                    }
                }
                sc.push(pc);
            }
            Op::PopScope => {
                if sc.len() <= 1 {
                    return fail("scope underflow", pc);
                }
                sc.pop();
            }
            Op::GetVar(h, s) | Op::SetVar(h, s) | Op::InitVar(h, s) => {
                if let Ok(sid) = resolve(&sc, *h) {
                    let b = *base.get(&sid)?;
                    let total = if sid == FN_SID { fn_slots } else { code.layouts[match &code.ops[sid] { Op::PushScope(l) => *l as usize, _ => return fail("bad scope", pc) }].names.len() };
                    let _ = b;
                    if *s as usize >= total {
                        return fail("var slot out of range", pc);
                    }
                }
            }
            Op::Str(i) | Op::GetGlobal(i) | Op::SetGlobal(i) | Op::GetProp(i) | Op::SetProp(i) | Op::HasProp(i) => {
                if *i as usize >= code.strs.len() {
                    return fail("string index out of range", pc);
                }
            }
            _ => {}
        }
        let fall = pc + 1;
        let mut succs: Vec<(usize, i32)> = Vec::new();
        match op {
            Op::Return | Op::Throw => {}
            Op::Jump(t) | Op::Gosub(t) => succs.push((*t as usize, nd as i32)),
            Op::Ret => {
                for s in rets.get(&pc).map(|v| v.as_slice()).unwrap_or(&[]) {
                    succs.push((*s, nd as i32));
                    if *s < n {
                        leaders[*s] = true;
                    }
                }
            }
            Op::JumpIfFalse(t) | Op::JumpIfTrue(t) | Op::GuardCall(_, _, t) | Op::GuardFn(_, t) | Op::GuardProp(_, t) | Op::GuardAcc(_, t) | Op::HofGuard(_, t) => {
                succs.push((*t as usize, nd as i32));
                succs.push((fall, nd as i32));
            }
            Op::HofElem(t) => {
                succs.push((*t as usize, nd as i32 - 1));
                succs.push((fall, nd as i32));
            }
            Op::ForOfNext(t) | Op::ForAwaitResult(t) => {
                succs.push((*t as usize, nd as i32 - 3));
                succs.push((fall, nd as i32));
            }
            Op::ForInNext(t) => {
                succs.push((*t as usize, nd as i32 - 2));
                succs.push((fall, nd as i32));
            }
            Op::VecLoop(k, t) => {
                succs.push((*t as usize, nd as i32 - ((*k >> 8) & 0xff) as i32));
                succs.push((fall, nd as i32));
            }
            Op::JumpIfFalseKeep(t) | Op::JumpIfTrueKeep(t) | Op::JumpIfNotNullishKeep(t) | Op::JumpIfNotUndefinedKeep(t) => {
                succs.push((*t as usize, nd as i32));
                succs.push((fall, nd as i32 - 1));
            }
            _ => succs.push((fall, nd as i32)),
        }
        if let Some(t) = target_of(op) {
            if t as usize >= n {
                return fail("jump target out of range", pc);
            }
            leaders[t as usize] = true;
        }
        if is_leader_boundary(op) && fall < n {
            leaders[fall] = true;
        }
        for (s, sd) in succs {
            if s >= n {
                return fail("successor out of range", pc);
            }
            if depth[s] == -1 {
                depth[s] = sd;
                scopes[s] = sc.clone();
                hs[s] = hc.clone();
                work.push(s);
            } else if depth[s] != sd || scopes[s] != sc || hs[s] != hc {
                return fail("stack or scope mismatch at merge", s);
            }
        }
        if let Op::TryStart(t) = op {
            let s = *t as usize;
            let sd = nd as i32 + 1 - overture_engine::bytecode::loop_value_below(&code.ops, pc) as i32;
            let outer = hs[pc].clone();
            max_depth = max_depth.max(sd as usize);
            if depth[s] == -1 {
                depth[s] = sd;
                scopes[s] = sc.clone();
                hs[s] = outer;
                work.push(s);
            } else if depth[s] != sd || scopes[s] != sc || hs[s] != outer {
                return fail("stack or scope mismatch at handler", s);
            }
        }
    }

    let mut num_class = vec![true; locals.len()];
    for (i, l) in locals.iter().enumerate() {
        if l.special {
            num_class[i] = false;
        }
    }
    let try_at: Vec<Option<usize>> = hs.iter().map(|h| h.last().copied()).collect();
    let class_caps = code.ops.iter().enumerate().any(|(pc, o)| depth[pc] >= 0 && class_op(o)) && code.funcs.iter().any(|f| captures(f));
    let mut env_mode = class_caps || code.ops.iter().enumerate().any(|(pc, o)| matches!(o, Op::Closure(i) if depth[pc] >= 0 && captures(&code.funcs[*i as usize])));
    let (mut snap, mut snap_at) = (Vec::new(), Vec::new());
    if env_mode && lazy && !class_caps {
        if let Some((s, a)) = snap_plan(code, &depth, &scopes, &base, locals.len(), &try_at) {
            env_mode = false;
            snap = s;
            snap_at = a;
        }
    }
    if env_mode && code.args_slot.is_some() {
        return fail("captured env with arguments object", 0);
    }
    if !args_ok && !arguments_unmappable(code, &depth, &scopes) {
        return fail("mapped arguments object", 0);
    }
    if code.kind == ClosureKind::DerivedConstructor && code.this_slot.is_none() {
        return fail("derived constructor without this slot", 0);
    }
    let reg_sids = if env_mode { reg_scopes(code, &depth, &scopes) } else { Vec::new() };
    let reg_local = if env_mode { reg_locals(code, &depth, &scopes, &base, &locals, &reg_sids) } else { Vec::new() };
    let mut plan = Plan { depth, scopes, max_depth, locals, base, leaders, num_class, env_mode, spec_class: Vec::new(), int_class: Vec::new(), idx_class: Vec::new(), unread: Vec::new(), entry_da: HashMap::default(), spec: false, try_at, da_ok: Vec::new(), rets, snap, snap_at, reg_sids, reg_local, live: Vec::new() };
    classify(code, &mut plan, hints);
    if env_mode {
        let reg = plan.reg_local.clone();
        plan.num_class.iter_mut().enumerate().for_each(|(l, c)| *c = *c && reg.get(l).copied().unwrap_or(false));
        plan.spec_class.iter_mut().enumerate().for_each(|(l, c)| *c = *c && reg.get(l).copied().unwrap_or(false));
    }
    let snapped: Vec<usize> = (0..plan.snap.len()).filter(|l| plan.snap[*l]).collect();
    for &l in &snapped {
        plan.num_class[l] = false;
        if let Some(c) = plan.spec_class.get_mut(l) {
            *c = false;
        }
    }
    plan.spec = spec_useful(code, &plan) && !(resumable(code) && (env_mode || code.ops.iter().any(|o| matches!(o, Op::YieldDelegate))));
    if !plan.spec {
        plan.spec_class = plan.num_class.clone();
    }
    plan.int_class = if plan.spec { int_classify(code, &plan, false) } else { vec![false; plan.locals.len()] };
    if plan.spec && overture_base::options().opt_int_useful {
        let useful = int_useful(code, &plan, &plan.int_class);
        for (c, u) in plan.int_class.iter_mut().zip(useful) {
            *c = *c && u;
        }
    }
    plan.idx_class = if plan.spec { int_classify(code, &plan, true) } else { vec![false; plan.locals.len()] };
    if env_mode {
        for l in 0..plan.locals.len() {
            if !plan.reg(l) {
                plan.int_class[l] = false;
                plan.idx_class[l] = false;
            }
        }
    }
    plan.unread = unread_locals(code, &plan);
    let tdz: Vec<bool> = snapped.iter().map(|&l| plan.locals[l].tdz).collect();
    refine_tdz(code, &mut plan);
    for (k, &l) in snapped.iter().enumerate() {
        plan.int_class[l] = false;
        plan.idx_class[l] = false;
        plan.unread[l] = false;
        plan.locals[l].tdz = tdz[k];
    }
    if overture_base::options().opt_live_bails {
        plan.live = liveness(code, &plan);
    }
    Some(plan)
}

fn liveness(code: &FuncCode, plan: &Plan) -> Vec<Vec<u64>> {
    let nl = plan.locals.len();
    let n = code.ops.len();
    let opaque = plan.env_mode
        || resumable(code)
        || code.args_slot.is_some()
        || code.ops.iter().any(|o| {
            matches!(
                o,
                Op::Gosub(_) | Op::Ret | Op::BindThis(..) | Op::DirectEval(..) | Op::TailDirectEval(..) | Op::CheckEvalVar(_) | Op::DeclareEvalVar(_) | Op::SetEvalVar(_) | Op::GetVarEnv(..) | Op::SetVarEnv(..)
            )
        });
    if opaque || nl == 0 || n == 0 {
        return Vec::new();
    }
    let w = nl.div_ceil(64);
    let mut always = vec![0u64; w];
    for l in 0..nl {
        if plan.locals[l].special {
            always[l / 64] |= 1 << (l % 64);
        }
    }
    let snaps: Vec<usize> = (0..plan.snap.len()).filter(|l| plan.snap[*l]).collect();
    let mut live = vec![vec![0u64; w]; n];
    let mut changed = true;
    while changed {
        changed = false;
        for pc in (0..n).rev() {
            if plan.depth[pc] < 0 {
                continue;
            }
            let mut cur = always.clone();
            let handler = plan.try_at[pc].and_then(|t| target_of(&code.ops[t])).map(|t| t as usize);
            for t in successors(code, pc).into_iter().chain(handler) {
                if t < n {
                    for k in 0..w {
                        cur[k] |= live[t][k];
                    }
                }
            }
            match &code.ops[pc] {
                Op::GetVar(h, s) => match local_of(plan, pc, *h, *s) {
                    Some(l) => cur[l / 64] |= 1 << (l % 64),
                    None => {}
                },
                Op::SetVar(h, s) if matches!(local_of(plan, pc, *h, *s), Some(l) if plan.locals[l].tdz) => {
                    if let Some(l) = local_of(plan, pc, *h, *s) {
                        cur[l / 64] |= 1 << (l % 64);
                    }
                }
                Op::SetVar(h, s) | Op::InitVar(h, s) => {
                    if let Some(l) = local_of(plan, pc, *h, *s) {
                        if !plan.locals[l].special {
                            cur[l / 64] &= !(1 << (l % 64));
                        }
                    }
                }
                Op::Closure(_) if plan.snap_closure(pc) => {
                    for &l in &snaps {
                        cur[l / 64] |= 1 << (l % 64);
                    }
                }
                _ => {}
            }
            if cur != live[pc] {
                live[pc] = cur;
                changed = true;
            }
        }
    }
    live
}

fn unread_locals(code: &FuncCode, plan: &Plan) -> Vec<bool> {
    let nl = plan.locals.len();
    let opaque = plan.env_mode
        || code.ops.iter().any(|o| matches!(o, Op::BindThis(..) | Op::DirectEval(..) | Op::TailDirectEval(..) | Op::CheckEvalVar(_) | Op::DeclareEvalVar(_) | Op::SetEvalVar(_)));
    if opaque {
        return vec![false; nl];
    }
    let mut unread: Vec<bool> = plan.locals.iter().map(|l| !l.special).collect();
    for (pc, op) in code.ops.iter().enumerate() {
        if plan.depth[pc] < 0 {
            continue;
        }
        if let Op::GetVar(h, s) = op {
            match local_of(plan, pc, *h, *s) {
                Some(l) => unread[l] = false,
                None => {}
            }
        }
    }
    unread
}

fn refine_tdz(code: &FuncCode, plan: &mut Plan) {
    let opaque = plan.env_mode
        || code.ops.iter().any(|o| matches!(o, Op::BindThis(..) | Op::DirectEval(..) | Op::TailDirectEval(..) | Op::CheckEvalVar(_) | Op::DeclareEvalVar(_) | Op::SetEvalVar(_)));
    let nl = plan.locals.len();
    if opaque || !plan.locals.iter().any(|l| l.tdz) {
        return;
    }
    let words = nl.div_ceil(64);
    let n = code.ops.len();
    let mut entry = vec![0u64; words];
    for (i, l) in plan.locals.iter().enumerate() {
        if !l.tdz {
            entry[i / 64] |= 1 << (i % 64);
        }
    }
    let scope_locals: HashMap<usize, Vec<usize>> = {
        let mut m: HashMap<usize, Vec<usize>> = HashMap::default();
        for (i, l) in plan.locals.iter().enumerate() {
            if l.tdz {
                m.entry(l.sid).or_default().push(i);
            }
        }
        m
    };
    let mut state: Vec<Option<Vec<u64>>> = vec![None; n];
    state[0] = Some(entry);
    let mut work = vec![0usize];
    let mut needed = vec![false; nl];
    while let Some(pc) = work.pop() {
        if plan.depth[pc] < 0 {
            continue;
        }
        let mut cur = state[pc].clone().unwrap();
        match &code.ops[pc] {
            Op::GetVar(h, s) | Op::SetVar(h, s) => {
                if let Some(l) = local_of(plan, pc, *h, *s) {
                    if plan.locals[l].tdz && cur[l / 64] >> (l % 64) & 1 == 0 {
                        needed[l] = true;
                    }
                }
            }
            Op::InitVar(h, s) => {
                if let Some(l) = local_of(plan, pc, *h, *s) {
                    cur[l / 64] |= 1 << (l % 64);
                }
            }
            Op::PushScope(_) => {
                if let Some(ls) = scope_locals.get(&pc) {
                    for &l in ls {
                        cur[l / 64] &= !(1 << (l % 64));
                    }
                }
            }
            _ => {}
        }
        for t in successors(code, pc) {
            if t >= n {
                continue;
            }
            match &mut state[t] {
                None => {
                    state[t] = Some(cur.clone());
                    work.push(t);
                }
                Some(old) => {
                    let mut changed = false;
                    for (o, c) in old.iter_mut().zip(cur.iter()) {
                        let m = *o & *c;
                        if m != *o {
                            *o = m;
                            changed = true;
                        }
                    }
                    if changed {
                        work.push(t);
                    }
                }
            }
        }
    }
    let keep = if code.kind == ClosureKind::DerivedConstructor { code.this_slot } else { None };
    for l in 0..nl {
        if keep.is_some_and(|s| plan.locals[l].sid == FN_SID && plan.locals[l].slot == s) {
            continue;
        }
        if plan.locals[l].tdz && !needed[l] {
            plan.locals[l].tdz = false;
        }
    }
}

fn class_op(op: &Op) -> bool {
    matches!(
        op,
        Op::ClassCreate(_) | Op::DefineMethod(..) | Op::DefineMethodElem(_) | Op::DefinePrivateMethod(_) | Op::AddField(_) | Op::DefineStaticField(_) | Op::RunStaticBlock
    )
}

fn arguments_unmappable(code: &FuncCode, depth: &[i32], scopes: &[Vec<usize>]) -> bool {
    let Some(args) = code.args_slot else { return true };
    let params: Vec<u32> = code.param_slots.iter().copied().filter(|s| *s != u32::MAX).collect();
    let fn_slot = |pc: usize, h: u32, s: u32| matches!(resolve(&scopes[pc], h), Ok(FN_SID)).then_some(s);
    for (pc, op) in code.ops.iter().enumerate() {
        if depth[pc] < 0 {
            continue;
        }
        match op {
            Op::SetVar(h, s) | Op::InitVar(h, s) => {
                if let Some(s) = fn_slot(pc, *h, *s) {
                    if params.contains(&s) && !(matches!(op, Op::InitVar(..)) && pc > 0 && matches!(code.ops[pc - 1], Op::GetArg(_))) {
                        return false;
                    }
                }
            }
            Op::GetVar(h, s) if fn_slot(pc, *h, *s) == Some(args) => match consumer(code, pc) {
                Some((c, 0)) if matches!(code.ops[c], Op::GetElem | Op::GetProp(_)) => {}
                _ => return false,
            },
            Op::BindThis(..) | Op::DirectEval(..) | Op::TailDirectEval(..) | Op::DirectEvalSpread(_) | Op::CheckEvalVar(_) | Op::DeclareEvalVar(_) | Op::SetEvalVar(_) => return false,
            _ => {}
        }
    }
    true
}

thread_local! {
    static CAPTURES: std::cell::RefCell<Option<HashMap<(usize, bool, bool, u8), bool>>> = const { std::cell::RefCell::new(None) };
}

pub struct CaptureMemo(bool);

impl CaptureMemo {
    pub fn enter() -> Self {
        CaptureMemo(CAPTURES.with(|c| {
            let mut c = c.borrow_mut();
            let had = c.is_some();
            if !had {
                *c = Some(HashMap::default());
            }
            had
        }))
    }
}

impl Drop for CaptureMemo {
    fn drop(&mut self) {
        if !self.0 {
            CAPTURES.with(|c| *c.borrow_mut() = None);
            PLANS.with(|m| m.borrow_mut().clear());
        }
    }
}

fn captures(code: &FuncCode) -> bool {
    memoized(code, 0, || captures_uncached(code))
}

pub fn memoized(code: &FuncCode, tag: u8, f: impl FnOnce() -> bool) -> bool {
    let key = (code as *const FuncCode as usize, LAZY.with(|l| l.get()), ANALYSIS.with(|a| a.get()), tag);
    if let Some(r) = CAPTURES.with(|c| c.borrow().as_ref().and_then(|m| m.get(&key).copied())) {
        return r;
    }
    let r = f();
    CAPTURES.with(|c| {
        if let Some(m) = c.borrow_mut().as_mut() {
            m.insert(key, r);
        }
    });
    r
}

fn captures_uncached(code: &FuncCode) -> bool {
    let Some(p) = build(code) else { return true };
    let direct = code.ops.iter().enumerate().any(|(pc, op)| {
        p.depth[pc] >= 0
            && match op {
                Op::GetVar(h, _) | Op::SetVar(h, _) | Op::InitVar(h, _) | Op::BindThis(h, _) => resolve(&p.scopes[pc], *h).is_err(),
                Op::Closure(i) => captures(&code.funcs[*i as usize]),
                _ => false,
            }
    });
    direct || (code.ops.iter().enumerate().any(|(pc, o)| p.depth[pc] >= 0 && class_op(o)) && code.funcs.iter().any(|f| captures(f)))
}

fn outer_refs(code: &FuncCode, out: &mut Vec<(u32, u32, bool)>) -> bool {
    let Some(p) = build(code) else { return false };
    for (pc, op) in code.ops.iter().enumerate() {
        if p.depth[pc] < 0 {
            continue;
        }
        match op {
            Op::GetVar(h, s) | Op::SetVar(h, s) | Op::InitVar(h, s) => {
                if let Err(r) = resolve(&p.scopes[pc], *h) {
                    out.push((r, *s, !matches!(op, Op::GetVar(..))));
                }
            }
            Op::Closure(i) => {
                let mut inner = Vec::new();
                if !outer_refs(&code.funcs[*i as usize], &mut inner) {
                    return false;
                }
                for (r, s, w) in inner {
                    if let Err(r2) = resolve(&p.scopes[pc], r) {
                        out.push((r2, s, w));
                    }
                }
            }
            o if class_op(o) => {
                for f in &code.funcs {
                    let mut inner = Vec::new();
                    if !outer_refs(f, &mut inner) {
                        return false;
                    }
                    for (r, s, w) in inner {
                        if let Err(r2) = resolve(&p.scopes[pc], r) {
                            out.push((r2, s, w));
                        }
                    }
                }
            }
            Op::BindThis(..) | Op::DirectEval(..) | Op::TailDirectEval(..) | Op::CheckEvalVar(_) | Op::DeclareEvalVar(_) | Op::SetEvalVar(_) | Op::GetVarEnv(..) | Op::SetVarEnv(..) => return false,
            _ => {}
        }
    }
    true
}

fn snap_plan(code: &FuncCode, depth: &[i32], scopes: &[Vec<usize>], base: &HashMap<usize, usize>, nl: usize, try_at: &[Option<usize>]) -> Option<(Vec<bool>, Vec<bool>)> {
    if !matches!(code.kind, ClosureKind::Normal | ClosureKind::Arrow | ClosureKind::Method) || resumable(code) || code.args_slot.is_some() || code.has_fields {
        return None;
    }
    if code.ops.iter().any(|o| class_op(o) || matches!(o, Op::BindThis(..) | Op::DirectEval(..) | Op::TailDirectEval(..) | Op::CheckEvalVar(_) | Op::DeclareEvalVar(_) | Op::SetEvalVar(_) | Op::GetVarEnv(..) | Op::SetVarEnv(..))) {
        return None;
    }
    let n = code.ops.len();
    let mut cap = vec![false; nl];
    let mut at = vec![false; n];
    for pc in 0..n {
        if depth[pc] < 0 {
            continue;
        }
        let Op::Closure(i) = &code.ops[pc] else { continue };
        let mut refs = Vec::new();
        if !outer_refs(&code.funcs[*i as usize], &mut refs) {
            return None;
        }
        if refs.is_empty() {
            continue;
        }
        at[pc] = true;
        for (r, s, w) in refs {
            if let Ok(sid) = resolve(&scopes[pc], r) {
                if w {
                    return None;
                }
                cap[*base.get(&sid)? + s as usize] = true;
            }
        }
    }
    let mut seen = vec![false; n];
    let mut work: Vec<usize> = (0..n).filter(|pc| at[*pc]).collect();
    while let Some(pc) = work.pop() {
        let handler = try_at[pc].and_then(|t| target_of(&code.ops[t])).map(|t| t as usize);
        for t in successors(code, pc).into_iter().chain(handler) {
            if t < n && !seen[t] {
                seen[t] = true;
                work.push(t);
            }
        }
    }
    for pc in 0..n {
        if !seen[pc] || depth[pc] < 0 {
            continue;
        }
        if let Op::SetVar(h, s) | Op::InitVar(h, s) = &code.ops[pc] {
            if let Ok(sid) = resolve(&scopes[pc], *h) {
                if cap[*base.get(&sid)? + *s as usize] {
                    return None;
                }
            }
        }
    }
    Some((cap, at))
}

pub fn block_starts(code: &FuncCode, plan: &Plan) -> Vec<usize> {
    (0..code.ops.len()).filter(|pc| plan.leaders[*pc] && plan.depth[*pc] >= 0).collect()
}

pub fn local_of(plan: &Plan, pc: usize, h: u32, s: u32) -> Option<usize> {
    match resolve(&plan.scopes[pc], h) {
        Ok(sid) => Some(plan.base[&sid] + s as usize),
        Err(_) => None,
    }
}

fn successors(code: &FuncCode, pc: usize) -> Vec<usize> {
    let op = &code.ops[pc];
    let mut v = Vec::new();
    if let Some(t) = target_of(op) {
        v.push(t as usize);
    }
    if !matches!(op, Op::Return | Op::Throw | Op::Jump(_) | Op::Ret) {
        v.push(pc + 1);
    }
    v
}

fn classify(code: &FuncCode, plan: &mut Plan, hints: &[u8]) {
    let n = code.ops.len();
    let nl = plan.locals.len();
    let starts = block_starts(code, plan);
    let words = nl.div_ceil(64).max(1);
    let full = vec![u64::MAX; words];
    let mut entry_da: HashMap<usize, Vec<u64>> = HashMap::default();
    for s in &starts {
        entry_da.insert(*s, if *s == 0 { vec![0; words] } else { full.clone() });
    }
    let set = |v: &mut Vec<u64>, i: usize| v[i / 64] |= 1 << (i % 64);
    let clear = |v: &mut Vec<u64>, i: usize| v[i / 64] &= !(1 << (i % 64));
    let get = |v: &Vec<u64>, i: usize| v[i / 64] >> (i % 64) & 1 == 1;

    let mut changed = true;
    while changed {
        changed = false;
        for &s in &starts {
            let mut st = entry_da[&s].clone();
            let mut pc = s;
            loop {
                let op = &code.ops[pc];
                match op {
                    Op::InitVar(h, sl) | Op::SetVar(h, sl) => {
                        if let Some(l) = local_of(plan, pc, *h, *sl) {
                            set(&mut st, l);
                        }
                    }
                    Op::PushScope(_) => {
                        if let Some(b) = plan.base.get(&pc) {
                            let cnt = plan.locals.iter().filter(|l| l.sid == pc).count();
                            for i in 0..cnt {
                                clear(&mut st, b + i);
                            }
                        }
                    }
                    _ => {}
                }
                let last = is_leader_boundary(op) || pc + 1 >= n || plan.leaders[pc + 1];
                if last {
                    for succ in successors(code, pc) {
                        if let Some(e) = entry_da.get_mut(&succ) {
                            for w in 0..words {
                                let nv = e[w] & st[w];
                                if nv != e[w] {
                                    e[w] = nv;
                                    changed = true;
                                }
                            }
                        }
                    }
                    break;
                }
                pc += 1;
            }
        }
    }

    for &s in &starts {
        let mut st = entry_da[&s].clone();
        let mut pc = s;
        loop {
            let op = &code.ops[pc];
            match op {
                Op::GetVar(h, sl) => {
                    if let Some(l) = local_of(plan, pc, *h, *sl) {
                        if !get(&st, l) {
                            plan.num_class[l] = false;
                        }
                    }
                }
                Op::SetVar(h, sl) => {
                    if let Some(l) = local_of(plan, pc, *h, *sl) {
                        if !get(&st, l) && plan.locals[l].tdz {
                            plan.num_class[l] = false;
                        }
                        set(&mut st, l);
                    }
                }
                Op::InitVar(h, sl) => {
                    if let Some(l) = local_of(plan, pc, *h, *sl) {
                        set(&mut st, l);
                    }
                }
                Op::PushScope(_) => {
                    if let Some(b) = plan.base.get(&pc) {
                        let cnt = plan.locals.iter().filter(|l| l.sid == pc).count();
                        for i in 0..cnt {
                            clear(&mut st, b + i);
                        }
                    }
                }
                _ => {}
            }
            if is_leader_boundary(op) || pc + 1 >= n || plan.leaders[pc + 1] {
                break;
            }
            pc += 1;
        }
    }

    let da_ok = plan.num_class.clone();
    plan.da_ok = da_ok.clone();
    plan.entry_da = entry_da;
    loop {
        let mut demoted = false;
        for &s in &starts {
            let mut tys: Vec<Ty> = vec![Ty::Any; plan.depth[s] as usize];
            let mut pc = s;
            loop {
                let op = &code.ops[pc];
                if !step_types(code, plan, pc, op, &mut tys, &mut demoted) {
                    break;
                }
                if is_leader_boundary(op) || pc + 1 >= n || plan.leaders[pc + 1] {
                    break;
                }
                pc += 1;
            }
        }
        if !demoted {
            break;
        }
    }
    spec_classify(code, plan, da_ok, hints);
}

fn spec_classify(code: &FuncCode, plan: &mut Plan, da_ok: Vec<bool>, hints: &[u8]) {
    let nl = plan.locals.len();
    let mut numeric = vec![false; nl];
    let mut other = vec![false; nl];
    for pc in 0..code.ops.len() {
        if plan.depth[pc] < 0 {
            continue;
        }
        if let Op::HofElem(_) = &code.ops[pc] {
            if let Some((c, _)) = consumer(code, pc) {
                if let Op::InitVar(h, s) | Op::SetVar(h, s) = &code.ops[c] {
                    if let Some(l) = local_of(plan, c, *h, *s) {
                        numeric[l] = true;
                    }
                }
            }
        }
        if let Op::ForInNext(_) = &code.ops[pc] {
            let mut q = pc + 1;
            while matches!(code.ops.get(q), Some(Op::PushScope(_))) {
                q += 1;
            }
            if let Some(Op::InitVar(h, s) | Op::SetVar(h, s)) = code.ops.get(q) {
                if let Some(l) = local_of(plan, q, *h, *s) {
                    other[l] = true;
                }
            }
        }
        if let Op::GetVar(h, s) = &code.ops[pc] {
            if let Some(l) = local_of(plan, pc, *h, *s) {
                match use_of(code, pc, hints) {
                    Use::Numeric => numeric[l] = true,
                    Use::Other => other[l] = true,
                    Use::Unknown => {}
                }
            }
        }
    }
    let mut cand: Vec<bool> = (0..nl).map(|l| da_ok[l] && !plan.locals[l].special).collect();
    let starts = block_starts(code, plan);
    loop {
        let entry = spec_entry_types(code, plan, hints, &cand, &starts);
        let mut demoted = false;
        for &s in &starts {
            let tys = entry.get(&s).cloned().unwrap_or_else(|| vec![Ty::Any; plan.depth[s] as usize]);
            spec_walk(code, plan, hints, &mut cand, Some((&numeric, &other)), &mut demoted, s, tys, &mut |_, _| {});
        }
        if !demoted {
            break;
        }
    }
    for l in 0..nl {
        cand[l] = cand[l] || plan.num_class[l];
    }
    plan.spec_class = cand;
}

fn edge_tys(tys: &[Ty], d: i32) -> Vec<Ty> {
    let d = d.max(0) as usize;
    (0..d).map(|i| tys.get(i).copied().unwrap_or(Ty::Any)).collect()
}

fn spec_entry_types(code: &FuncCode, plan: &Plan, hints: &[u8], cand: &[bool], starts: &[usize]) -> HashMap<usize, Vec<Ty>> {
    let mut entry: HashMap<usize, Vec<Ty>> = HashMap::default();
    entry.insert(0, Vec::new());
    let mut scratch = cand.to_vec();
    let mut changed = true;
    let mut rounds = 0;
    while changed && rounds < 64 {
        changed = false;
        rounds += 1;
        for &s in starts {
            let Some(tys) = entry.get(&s).cloned() else { continue };
            let mut out: Vec<(usize, Vec<Ty>)> = Vec::new();
            let mut no = false;
            spec_walk(code, plan, hints, &mut scratch, None, &mut no, s, tys, &mut |t, v| out.push((t, v)));
            for (t, v) in out {
                if plan.depth.get(t).copied().unwrap_or(-1) < 0 || !plan.leaders[t] {
                    continue;
                }
                let v = edge_tys(&v, plan.depth[t]);
                match entry.get_mut(&t) {
                    None => {
                        entry.insert(t, v);
                        changed = true;
                    }
                    Some(e) => {
                        for (a, b) in e.iter_mut().zip(v) {
                            if *a != b && *a != Ty::Any {
                                *a = Ty::Any;
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
    }
    if changed {
        return HashMap::default();
    }
    entry
}

#[allow(clippy::too_many_arguments)]
fn spec_walk(code: &FuncCode, plan: &Plan, hints: &[u8], cand: &mut [bool], uses: Option<(&[bool], &[bool])>, demoted: &mut bool, s: usize, mut tys: Vec<Ty>, edge: &mut dyn FnMut(usize, Vec<Ty>)) {
    let n = code.ops.len();
    let mut pc = s;
    loop {
        let op = &code.ops[pc];
        match op {
            Op::GetVar(h, sl) => {
                let t = match local_of(plan, pc, *h, *sl) {
                    Some(l) if cand[l] => Ty::Num,
                    _ => Ty::Any,
                };
                tys.push(t);
            }
            Op::SetVar(h, sl) | Op::InitVar(h, sl) => {
                let t = tys.pop().unwrap_or(Ty::Any);
                if let (Some(l), Some((numeric, other))) = (local_of(plan, pc, *h, *sl), uses) {
                    let ok = t == Ty::Num || (t == Ty::Any && numeric[l] && !other[l]);
                    if cand[l] && !ok {
                        cand[l] = false;
                        *demoted = true;
                    }
                }
            }
            Op::Pop => {
                tys.pop();
            }
            Op::Dup => {
                let t = tys.last().copied().unwrap_or(Ty::Any);
                tys.push(t);
            }
            Op::Dup2 => {
                let k = tys.len();
                let (a, b) = (tys[k - 2], tys[k - 1]);
                tys.push(a);
                tys.push(b);
            }
            Op::Swap => {
                let k = tys.len();
                tys.swap(k - 1, k - 2);
            }
            Op::JumpIfFalseKeep(_) | Op::JumpIfTrueKeep(_) | Op::JumpIfNotNullishKeep(_) | Op::JumpIfNotUndefinedKeep(_) => {
                for t in successors(code, pc) {
                    edge(t, Vec::new());
                }
                return;
            }
            _ => {
                let (pops, pushes) = effect(op).unwrap_or((0, 0));
                let k = tys.len();
                let a = if pops >= 2 { tys[k - 2] } else if pops == 1 { tys[k - 1] } else { Ty::Any };
                let b = if pops >= 2 { tys[k - 1] } else { Ty::Any };
                tys.truncate(k - pops);
                if pushes == 1 {
                    let mut t = if pops == 2 { spec_ty_of(op, a, b) } else if pops == 1 { spec_ty_of(op, a, Ty::Any) } else { spec_ty_of(op, Ty::Any, Ty::Any) };
                    if t == Ty::Any && hints.get(pc).is_some_and(|h| h & HINT_RNUM != 0) {
                        t = Ty::Num;
                    }
                    tys.push(t);
                } else {
                    let t = if matches!(op, Op::VecLoop(..)) { Ty::Num } else { Ty::Any };
                    tys.extend(std::iter::repeat(t).take(pushes));
                }
            }
        }
        let last = is_leader_boundary(op) || pc + 1 >= n || plan.leaders[pc + 1];
        if last {
            let plain = matches!(op, Op::Jump(_) | Op::JumpIfFalse(_) | Op::JumpIfTrue(_) | Op::Return | Op::Throw | Op::VecLoop(..)) || target_of(op).is_none();
            for t in successors(code, pc) {
                edge(t, if plain { tys.clone() } else { Vec::new() });
            }
            return;
        }
        if let Some(t) = target_of(op) {
            edge(t as usize, Vec::new());
        }
        pc += 1;
    }
}

fn int_literal(x: f64) -> bool {
    x.fract() == 0.0 && x.abs() < 2147483648.0 && !(x == 0.0 && x.is_sign_negative())
}

fn int_useful(code: &FuncCode, plan: &Plan, cand: &[bool]) -> Vec<bool> {
    let nl = plan.locals.len();
    let mut useful = vec![false; nl];
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for (pc, op) in code.ops.iter().enumerate() {
        if plan.depth[pc] < 0 {
            continue;
        }
        let Op::GetVar(h, sl) = op else { continue };
        let Some(l) = local_of(plan, pc, *h, *sl) else { continue };
        if !cand[l] || useful[l] {
            continue;
        }
        let mut p = pc;
        for _ in 0..8 {
            let Some((c, idx)) = consumer(code, p) else { break };
            match &code.ops[c] {
                Op::GetElem if idx == 1 => {
                    useful[l] = true;
                    break;
                }
                Op::SetElem if idx >= 1 => {
                    useful[l] = true;
                    break;
                }
                Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl | Op::Shr | Op::UShr | Op::Mod => {
                    useful[l] = true;
                    break;
                }
                Op::SetVar(th, ts) | Op::InitVar(th, ts) => {
                    if let Some(t) = local_of(plan, c, *th, *ts) {
                        if t != l {
                            edges.push((l, t));
                        }
                    }
                    break;
                }
                Op::Add | Op::Sub | Op::Mul | Op::Inc | Op::Dec | Op::ToNumeric | Op::Plus | Op::Dup => p = c,
                _ => break,
            }
        }
    }
    loop {
        let mut changed = false;
        for &(l, t) in &edges {
            if useful[t] && !useful[l] && cand[t] {
                useful[l] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    useful
}

fn int_classify(code: &FuncCode, plan: &Plan, strict: bool) -> Vec<bool> {
    let nl = plan.locals.len();
    let mut cand: Vec<bool> = (0..nl).map(|l| plan.spec_class[l] && !plan.locals[l].special).collect();
    let starts = block_starts(code, plan);
    let n = code.ops.len();
    loop {
        let mut demoted = false;
        for &s in &starts {
            let mut tys: Vec<u8> = vec![0; plan.depth[s] as usize];
            let mut pc = s;
            loop {
                let op = &code.ops[pc];
                let mut stop = false;
                match op {
                    Op::Num(x) => tys.push(if int_literal(*x) { 2 } else { 0 }),
                    Op::GetVar(h, sl) => tys.push(if matches!(local_of(plan, pc, *h, *sl), Some(l) if cand[l]) { 1 } else { 0 }),
                    Op::SetVar(h, sl) | Op::InitVar(h, sl) => {
                        let t = tys.pop().unwrap_or(0);
                        if let Some(l) = local_of(plan, pc, *h, *sl) {
                            if cand[l] && t == 0 {
                                cand[l] = false;
                                demoted = true;
                            }
                        }
                    }
                    Op::Pop => {
                        tys.pop();
                    }
                    Op::Dup => {
                        let t = tys.last().copied().unwrap_or(0);
                        tys.push(t);
                    }
                    Op::Dup2 => {
                        let k = tys.len();
                        let (a, b) = (tys[k - 2], tys[k - 1]);
                        tys.push(a);
                        tys.push(b);
                    }
                    Op::Swap => {
                        let k = tys.len();
                        tys.swap(k - 1, k - 2);
                    }
                    Op::JumpIfFalseKeep(_) | Op::JumpIfTrueKeep(_) | Op::JumpIfNotNullishKeep(_) | Op::JumpIfNotUndefinedKeep(_) => stop = true,
                    _ => {
                        let (pops, pushes) = effect(op).unwrap_or((0, 0));
                        let k = tys.len();
                        let a = if pops >= 2 { tys[k - 2] } else if pops == 1 { tys[k - 1] } else { 0 };
                        let b = if pops >= 2 { tys[k - 1] } else { 0 };
                        tys.truncate(k - pops);
                        if pushes == 1 {
                            let t: u8 = match op {
                                Op::Add | Op::Sub if strict => {
                                    if a > 0 && b > 0 && (a == 2 || b == 2) {
                                        1
                                    } else {
                                        0
                                    }
                                }
                                Op::Mul | Op::Mod if strict => 0,
                                Op::Add | Op::Sub | Op::Mul | Op::Mod => (a > 0 && b > 0) as u8,
                                Op::Inc | Op::Dec | Op::ToNumeric | Op::Plus => a.min(1),
                                Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl | Op::Shr | Op::UShr => 1,
                                Op::GetElem if !strict && overture_base::options().opt_int_elems => 1,
                                _ => 0,
                            };
                            tys.push(t);
                        } else {
                            tys.extend(std::iter::repeat(0u8).take(pushes));
                        }
                        if matches!(op, Op::Jump(_) | Op::JumpIfFalse(_) | Op::JumpIfTrue(_) | Op::Return) {
                            stop = true;
                        }
                    }
                }
                if stop || is_leader_boundary(op) || pc + 1 >= n || plan.leaders[pc + 1] {
                    if stop && !is_leader_boundary(op) {
                        let mut q = pc + 1;
                        while q < n && !plan.leaders[q] {
                            if let Op::SetVar(h, sl) | Op::InitVar(h, sl) = &code.ops[q] {
                                if let Some(l) = local_of(plan, q, *h, *sl) {
                                    if cand[l] {
                                        cand[l] = false;
                                        demoted = true;
                                    }
                                }
                            }
                            q += 1;
                        }
                    }
                    break;
                }
                pc += 1;
            }
        }
        if !demoted {
            break;
        }
    }
    cand
}

fn is_arith(o: &Op) -> bool {
    matches!(o, Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl | Op::Shr | Op::UShr | Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Add | Op::Neg | Op::Inc | Op::Dec)
}

pub fn spec_sparse(code: &FuncCode, plan: &Plan) -> bool {
    if (0..plan.locals.len()).any(|l| plan.spec_class[l] && !plan.num_class[l]) {
        return false;
    }
    let live: Vec<usize> = (0..code.ops.len()).filter(|pc| plan.depth[*pc] >= 0).collect();
    let loops: Vec<(usize, usize)> = live.iter().filter_map(|pc| target_of(&code.ops[*pc]).map(|t| t as usize).filter(|t| *t <= *pc).map(|t| (t, *pc))).collect();
    let mut n = 0;
    for pc in &live {
        if is_arith(&code.ops[*pc]) {
            if loops.iter().any(|(h, e)| h <= pc && pc <= e) {
                return false;
            }
            n += 1;
        }
    }
    n * 16 < live.len()
}

fn spec_useful(code: &FuncCode, plan: &Plan) -> bool {
    let extra = (0..plan.locals.len()).any(|l| plan.spec_class[l] && !plan.num_class[l]);
    let arith = code.ops.iter().enumerate().any(|(pc, o)| {
        plan.depth[pc] >= 0
            && matches!(o, Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl | Op::Shr | Op::UShr | Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Add | Op::Neg | Op::Inc | Op::Dec)
    });
    extra || arith
}

fn step_types(code: &FuncCode, plan: &mut Plan, pc: usize, op: &Op, tys: &mut Vec<Ty>, demoted: &mut bool) -> bool {
    let _ = code;
    match op {
        Op::Pop => {
            tys.pop();
        }
        Op::Dup => {
            let t = *tys.last().unwrap();
            tys.push(t);
        }
        Op::Dup2 => {
            let n = tys.len();
            let (a, b) = (tys[n - 2], tys[n - 1]);
            tys.push(a);
            tys.push(b);
        }
        Op::Swap => {
            let n = tys.len();
            tys.swap(n - 1, n - 2);
        }
        Op::GetVar(h, s) => {
            let t = match local_of(plan, pc, *h, *s) {
                Some(l) if plan.num_class[l] => Ty::Num,
                _ => Ty::Any,
            };
            tys.push(t);
        }
        Op::SetVar(h, s) | Op::InitVar(h, s) => {
            let t = tys.pop().unwrap();
            if let Some(l) = local_of(plan, pc, *h, *s) {
                if plan.num_class[l] && t != Ty::Num {
                    plan.num_class[l] = false;
                    *demoted = true;
                }
            }
        }
        Op::JumpIfFalseKeep(_) | Op::JumpIfTrueKeep(_) | Op::JumpIfNotNullishKeep(_) | Op::JumpIfNotUndefinedKeep(_) => {
            return false;
        }
        _ => {
            let (pops, pushes) = effect(op).unwrap_or((0, 0));
            let n = tys.len();
            let a = if pops >= 2 { tys[n - 2] } else if pops == 1 { tys[n - 1] } else { Ty::Any };
            let b = if pops >= 2 { tys[n - 1] } else { Ty::Any };
            tys.truncate(n - pops);
            if pushes == 1 {
                let t = if pops == 2 { ty_of(op, a, b) } else if pops == 1 { ty_of(op, a, Ty::Any) } else { ty_of(op, Ty::Any, Ty::Any) };
                tys.push(t);
            } else {
                tys.extend(std::iter::repeat(Ty::Any).take(pushes));
            }
            if matches!(op, Op::Jump(_) | Op::JumpIfFalse(_) | Op::JumpIfTrue(_) | Op::Return) {
                return false;
            }
        }
    }
    true
}
