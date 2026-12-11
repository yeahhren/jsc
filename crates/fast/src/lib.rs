pub mod argelim;
pub mod b3emit;
pub use overture_air::fx as fxmap;
pub mod emit;
pub mod facts;
pub mod pcmap;
pub mod tier;
pub mod plan;
pub mod predict;
pub mod regex;
pub mod ssa;

use anyhow::{anyhow, Result};

pub fn absolute_symbols(isa: &dyn cranelift_codegen::isa::TargetIsa, func: &mut cranelift_codegen::ir::Function) {
    let t = isa.triple();
    if t.operating_system != target_lexicon::OperatingSystem::Windows || !matches!(t.architecture, target_lexicon::Architecture::Aarch64(_)) {
        return;
    }
    for (_, f) in func.dfg.ext_funcs.iter_mut() {
        f.colocated = false;
    }
    for (_, g) in func.global_values.iter_mut() {
        if let cranelift_codegen::ir::GlobalValueData::Symbol { colocated, .. } = g {
            *colocated = false;
        }
    }
}
use cranelift_codegen::ir::{types, AbiParam, Signature};
use cranelift_codegen::isa::{CallConv, TargetFrontendConfig};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataId, FuncId, Linkage, Module};
use overture_engine::bytecode::Op;
use overture_engine::bytecode::FuncCode;
use overture_air::fx::HashMap;
use std::rc::Rc;

pub const HELPERS: &[(&str, &str, bool)] = &[
    ("ov_f_str", "pip", false),
    ("ov_f_binop", "pipppp", true),
    ("ov_f_concat", "ppip", true),
    ("ov_f_tostr", "ppp", true),
    ("ov_f_cmp", "pippp", true),
    ("ov_f_unop", "pipp", true),
    ("ov_f_truthy", "p", true),
    ("ov_f_truthy_ref", "p", true),
    ("ov_f_coercible", "ppp", true),
    ("ov_f_getglobal", "ppipp", true),
    ("ov_f_setglobal", "ppipp", true),
    ("ov_f_setglobal_cached", "ppippp", true),
    ("ov_f_typeofglobal", "ppipp", true),
    ("ov_f_typeof_obj", "p", true),
    ("ov_f_str_eq", "pip", true),
    ("ov_f_getglobal_cached", "ppippp", true),
    ("ov_f_getprop", "ppipp", true),
    ("ov_f_setprop", "ppipp", true),
    ("ov_f_getprop_ic", "ppippp", true),
    ("ov_f_hasprop_ic", "ppippp", true),
    ("ov_f_in_ic", "pppp", true),
    ("ov_f_instanceof", "ppp", true),
    ("ov_f_setprop_ic", "ppippp", true),
    ("ov_f_initprop_ic", "ppippp", true),
    ("ov_f_newobject", "ppi", false),
    ("ov_f_newarray", "pp", false),
    ("ov_f_cell_alloc", "ip;", false),
    ("ov_f_newlit", "pppppip", false),
    ("ov_f_newarray_n", "piip", false),
    ("ov_f_restargs", "ppiip", false),
    ("ov_f_createargs", "pppip", false),
    ("ov_f_call_frame", "ppppiiip", true),
    ("ov_f_apply_frame", "ppppip", true),
    ("ov_f_link_note", "pp", false),
    ("ov_f_derived_ret", "pppp", true),
    ("ov_f_derived_ret_env", "ppppp", true),
    ("ov_f_arraypush", "pp", false),
    ("ov_f_objspread", "ppp", true),
    ("ov_f_streq_k", "pip", true),
    ("ov_f_typeof_is", "ppip", true),
    ("ov_f_barrier", "p", false),
    ("ov_f_getelem_ic", "ppp", true),
    ("ov_f_setelem_ic", "pppp", true),
    ("ov_f_hofguard", "ppi", true),
    ("ov_f_hofelem", "pp", true),
    ("ov_f_forof_next", "ppp", true),
    ("ov_f_forof_pair", "ppp", true),
    ("ov_f_forof_arr", "pp", true),
    ("ov_f_destr", "pppi", true),
    ("ov_f_pack2", "ppp", false),
    ("ov_f_vecloop", "ppipp", true),
    ("ov_f_getelem", "ppp", true),
    ("ov_f_setelem", "pppp", true),
    ("ov_f_call", "pipp", true),
    ("ov_f_call_cached", "pippp", true),
    ("ov_f_new", "pipp", true),
    ("ov_f_supercall", "pipp", true),
    ("ov_f_tdz", "ppiip", true),
    ("ov_f_env_enter", "pppp", true),
    ("ov_f_env_specials", "pppp", true),
    ("ov_f_env_push", "pipp", false),
    ("ov_f_env_pop", "pp", false),
    ("ov_f_env_copy", "pp", false),
    ("ov_f_env_release", "p", false),
    ("ov_f_env_put", "pip", false),
    ("ov_f_closure", "ppipp", false),
    ("ov_f_closure_plain", "ppip", false),
    ("ov_f_getvar_env", "ppiipp", true),
    ("ov_f_setvar_env", "ppiipp", true),
    ("ov_f_getouter", "ppiipp", true),
    ("ov_f_setouter", "ppiipp", true),
    ("ov_f_special", "ppipp", true),
    ("ov_f_loadthis", "pp", false),
    ("ov_f_tick", "pppi", true),
    ("ov_f_hot", "pp;", false),
    ("ov_f_guardcode", "ppp", true),
    ("ov_f_cleanup", "pi", false),
    ("ov_f_unwind", "pipp", false),
    ("ov_f_op", "ppppiiip", true),
    ("ov_f_op_env", "ppppiiipp", true),
    ("ov_f_bind_twice", "pp", false),
    ("ov_f_gen_drop", "p", false),
    ("ov_f_numop", "iff:", false),
    ("ov_f_overflow", "p", false),
    ("ov_f_guardfn", "ppp", true),
    ("ov_f_guardprop", "ppip", true),
    ("ov_f_forin_start", "ppp", true),
    ("ov_f_forin_next", "pppp", true),
    ("ov_f_forin_state", "p;", false),
    ("ov_f_forin_fast", "pp;", false),
    ("ov_f_forin_end", "pp", false),
    ("ov_f_await_mark", "pp", false),
    ("ov_r_enter", "p;", false),
    ("ov_r_restore", "pppp", true),
    ("ov_r_await_now", "ppp", true),
    ("ov_r_try", "pi;", false),
    ("ov_r_val", "pp", false),
    ("ov_r_save", "ppippi", false),
    ("ov_r_save_try", "pip", false),
    ("ov_r_delegate", "ppppppi", true),
    ("ov_f_forawait_result", "ppp", true),
    ("ov_r_unwind", "pippp", true),
];

fn helper_sig(cc: CallConv, params: &str, ret: bool) -> Signature {
    let mut s = Signature::new(cc);
    let mut fret = false;
    let mut pret = false;
    for c in params.chars() {
        match c {
            'p' => s.params.push(AbiParam::new(types::I64)),
            'f' => s.params.push(AbiParam::new(types::F64)),
            ':' => fret = true,
            ';' => pret = true,
            _ => s.params.push(AbiParam::new(types::I32)),
        }
    }
    if pret {
        s.returns.push(AbiParam::new(types::I64));
    } else if fret {
        s.returns.push(AbiParam::new(types::F64));
    } else if ret {
        s.returns.push(AbiParam::new(types::I32));
    }
    s
}

pub fn declare_helpers<M: Module>(module: &mut M, cc: CallConv) -> Result<HashMap<&'static str, FuncId>> {
    let mut m = HashMap::default();
    for (name, params, ret) in HELPERS {
        m.insert(*name, module.declare_function(name, Linkage::Import, &helper_sig(cc, params, *ret))?);
    }
    for d in overture_engine::tni::TABLE.iter() {
        m.insert(d.sym, module.declare_function(d.sym, Linkage::Import, &tni_sig(cc, d))?);
    }
    Ok(m)
}

pub fn tni_ty(t: overture_engine::tni::Ty) -> Option<types::Type> {
    use overture_engine::tni::Ty;
    match t {
        Ty::Void => None,
        Ty::F64 => Some(types::F64),
        Ty::I32 | Ty::Bool => Some(types::I32),
        Ty::Str | Ty::Obj | Ty::Any => Some(types::I64),
    }
}

pub fn tni_sig(cc: CallConv, d: &overture_engine::tni::Decl) -> Signature {
    let mut s = Signature::new(cc);
    s.params.push(AbiParam::new(types::I64));
    if let Some(t) = tni_ty(d.recv) {
        s.params.push(AbiParam::new(t));
    }
    for p in d.params {
        if let Some(t) = tni_ty(*p) {
            s.params.push(AbiParam::new(t));
        }
    }
    if let Some(t) = tni_ty(d.ret) {
        s.returns.push(AbiParam::new(t));
    }
    s
}

pub fn numeric_arity(code: &FuncCode) -> Option<usize> {
    use overture_engine::object::ClosureKind;
    if !matches!(code.kind, ClosureKind::Normal | ClosureKind::Arrow) || !code.simple_params || code.param_count > 6 {
        return None;
    }
    if code.has_fields
        || code.is_class_constructor
        || code.this_slot.is_some()
        || code.new_target_slot.is_some()
        || code.home_slot.is_some()
        || code.func_slot.is_some()
        || code.args_slot.is_some()
        || code.self_slot.is_some()
    {
        return None;
    }
    let p = plan::build(code)?;
    if !p.spec || p.env_mode {
        return None;
    }
    for (pc, op) in code.ops.iter().enumerate() {
        if p.depth[pc] >= 0 && (!inline::allowed(op) || matches!(op, Op::Tni(..) | Op::ArgCount)) {
            return None;
        }
    }
    Some(code.param_count as usize)
}

pub fn pure_arity(code: &FuncCode) -> Option<usize> {
    let k = numeric_arity(code)?;
    if code.name.is_empty() {
        return None;
    }
    let p = plan::build(code)?;
    for l in 0..p.locals.len() {
        if !(p.num_class[l] || p.spec_class[l]) {
            return None;
        }
    }
    let is_self = |i: u32| code.strs[i as usize] == code.name;
    let mut seen = false;
    for (pc, op) in code.ops.iter().enumerate() {
        if p.depth[pc] < 0 {
            continue;
        }
        match op {
            Op::Num(_) | Op::GetArg(_) | Op::GetVar(..) | Op::SetVar(..) | Op::InitVar(..) | Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::BitAnd | Op::BitOr
            | Op::BitXor | Op::Shl | Op::Shr | Op::UShr | Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::StrictEq | Op::StrictNe | Op::Eq | Op::Ne | Op::Neg | Op::Plus
            | Op::Inc | Op::Dec | Op::Pop | Op::Return | Op::PushScope(_) | Op::PopScope | Op::Nop | Op::ToNumeric | Op::Call(_) => {}
            Op::Jump(t) | Op::JumpIfFalse(t) | Op::JumpIfTrue(t) => {
                if *t as usize <= pc {
                    return None;
                }
            }
            Op::Undefined => {
                if pc == 0 || !matches!(&code.ops[pc - 1], Op::GetGlobal(i) if is_self(*i)) {
                    return None;
                }
            }
            Op::GetGlobal(i) => {
                if !is_self(*i) || !matches!(code.ops.get(pc + 1), Some(Op::Undefined)) {
                    return None;
                }
                let d0 = p.depth[pc];
                let mut q = pc + 2;
                loop {
                    if q >= code.ops.len() || p.depth[q] < 0 {
                        return None;
                    }
                    if p.depth[q] < d0 + 2 {
                        match &code.ops[q - 1] {
                            Op::Call(n) if p.depth[q - 1] == d0 + 2 + *n as i32 && p.depth[q] == d0 + 1 => break,
                            _ => return None,
                        }
                    }
                    q += 1;
                }
                seen = true;
            }
            _ => return None,
        }
    }
    if seen {
        Some(k)
    } else {
        None
    }
}

thread_local! {
    static DEFER: std::cell::RefCell<Option<Vec<(FuncId, cranelift_codegen::ir::Function)>>> = const { std::cell::RefCell::new(None) };
}

pub fn defer_begin() {
    DEFER.with(|d| *d.borrow_mut() = Some(Vec::new()));
}

pub fn defer_take() -> Vec<(FuncId, cranelift_codegen::ir::Function)> {
    DEFER.with(|d| d.borrow_mut().take().unwrap_or_default())
}

pub fn defer_push(id: FuncId, ctx: &mut Context) -> bool {
    if overture_base::options().dumps("asm") {
        return false;
    }
    DEFER.with(|d| match d.borrow_mut().as_mut() {
        Some(v) => {
            v.push((id, std::mem::replace(&mut ctx.func, cranelift_codegen::ir::Function::new())));
            ctx.clear();
            true
        }
        None => false,
    })
}

pub enum Mode {
    Fast,
    Osr { pc: usize, map: Option<emit::OsrMap> },
    Num { arity: usize, pure_target: Option<FuncId> },
    Pure { arity: usize, this_id: FuncId },
    Landing { pcs: Vec<usize>, cell: usize },
}

pub fn eligible(code: &FuncCode) -> bool {
    plan::build(code).is_some()
}

pub fn site_of(code: &FuncCode) -> String {
    let at = (code.span.0 as usize).min(code.source.len());
    let line = code.source.as_bytes()[..at].iter().filter(|b| **b == b'\n').count() + 1;
    let name = code.name.to_string();
    format!("{}@{}:{}", if name.is_empty() { "<anon>" } else { &name }, code.origin, line)
}

pub fn report_fallback(code: &FuncCode, stage: &str) {
    if !overture_base::log::enabled(overture_base::log::Level::Info, "fallback") {
        return;
    }
    let why = plan::reject_reason(code).unwrap_or_else(|| if plan::build(code).is_some_and(|p| p.env_mode) && layout().is_none() { "env without layout".into() } else { "emitter refused".into() });
    overture_base::log::info("fallback", format_args!("{stage} {} kind={:?} ops={}: {why}", site_of(code), code.kind, code.ops.len()));
}

pub fn outside_loops(code: &FuncCode) -> Vec<bool> {
    let mut out = vec![true; code.ops.len()];
    for (pc, op) in code.ops.iter().enumerate() {
        let t = match op {
            Op::Jump(t) | Op::JumpIfFalse(t) | Op::JumpIfTrue(t) | Op::JumpIfFalseKeep(t) | Op::JumpIfTrueKeep(t) | Op::JumpIfNotNullishKeep(t) | Op::JumpIfNotUndefinedKeep(t) => *t as usize,
            _ => continue,
        };
        if t <= pc {
            for o in &mut out[t..=pc] {
                *o = false;
            }
        }
    }
    out
}

pub fn definable(code: &FuncCode) -> bool {
    plan::memoized(code, 1, || match plan::build(code) {
        Some(p) => !(p.env_mode && layout().is_none()),
        None => false,
    })
}

pub mod inline;
pub mod hof;
pub mod autovec;
pub mod ea;

pub const SITE_COLS: usize = 5;

pub struct SiteData {
    pub calls: Option<DataId>,
    pub globals: Option<DataId>,
    pub props: Option<DataId>,
    pub flag: Option<DataId>,
    pub hot: Option<DataId>,
    pub prof: Option<DataId>,
    pub shapes: Option<DataId>,
    pub pred: Option<Rc<predict::FnPred>>,
    pub compact: bool,
    pub split: bool,
}

#[derive(Clone)]
pub struct SiteAddrs {
    pub calls: Vec<usize>,
    pub globals: Vec<usize>,
    pub props: Vec<usize>,
    pub codes: Vec<usize>,
    pub code_ptr: Option<usize>,
    pub hints: Vec<u8>,
    pub fb: std::sync::Arc<Feedback>,
    pub flag: usize,
    pub accs: HashMap<usize, Vec<overture_engine::poly_ic::AccEnt>>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct IcSnap {
    pub shape: usize,
    pub to: usize,
    pub holder: usize,
    pub hshape: usize,
    pub h2shape: usize,
    pub idx: u32,
    pub kind: u32,
    pub h2: usize,
    pub chain: usize,
    pub poly: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PolyEnt {
    pub addr: usize,
    pub shape: usize,
    pub to: usize,
    pub idx: u32,
    pub kind: u8,
    pub depth: u8,
    pub p1: usize,
    pub holder: usize,
    pub armed: bool,
    pub getter: Option<AccFn>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AccFn {
    pub fun: u64,
    pub code: usize,
    pub env: usize,
    pub realm: u32,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct PolySnap {
    pub mega: bool,
    pub ents: Vec<PolyEnt>,
}

impl PolySnap {
    pub unsafe fn read(poly: usize) -> Option<Self> {
        let (mega, ents) = overture_engine::poly_ic::site_ents(poly)?;
        let ents = ents
            .into_iter()
            .map(|(addr, e)| {
                let getter = if e.kind == overture_engine::poly_ic::G_GETTER && overture_base::options().opt_access_cases {
                    overture_engine::poly_ic::ent_accessor(addr, false, true).map(|a| AccFn { fun: a.fun, code: a.code, env: a.env, realm: a.realm })
                } else {
                    None
                };
                PolyEnt { addr, shape: e.shape, to: e.to, idx: e.idx, kind: e.kind, depth: e.depth, p1: e.p1, holder: e.holder, armed: e.set != 0, getter }
            })
            .collect::<Vec<_>>();
        if ents.is_empty() {
            return None;
        }
        Some(PolySnap { mega, ents })
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct CallSnap {
    pub obj: usize,
    pub ff: usize,
    pub code: usize,
    pub env: usize,
    pub realm: u32,
    pub nobj: usize,
    pub intr: u32,
    pub narity: u32,
    pub nf: usize,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct GlobalSnap {
    pub slot: usize,
    pub gen: u32,
    pub epoch: u32,
    pub realm: u32,
}

impl IcSnap {
    pub unsafe fn read(a: usize) -> Self {
        let c = &overture_engine::poly_ic::mono_view(&*(a as *const overture_engine::fast_ic::PropCache));
        IcSnap { shape: c.shape, to: c.to, holder: c.holder, hshape: c.hshape, h2shape: c.h2shape, idx: c.idx, kind: c.kind, h2: c.h2, chain: c.chain, poly: c.poly }
    }

    pub fn same(&self, live: &IcSnap) -> bool {
        self.shape == 0 || live.shape == 0 || (live.shape == self.shape && live.kind == self.kind && live.idx == self.idx && live.hshape == self.hshape)
    }
}

impl CallSnap {
    pub unsafe fn read(a: usize) -> Self {
        let c = &*(a as *const overture_engine::fast::CallCache);
        CallSnap { obj: c.obj, ff: c.ff, code: c.code, env: c.env, realm: c.realm, nobj: c.nobj, intr: c.intr, narity: c.narity, nf: c.nf }
    }

    pub fn same(&self, live: &CallSnap) -> bool {
        let empty = |c: &CallSnap| c.obj == 0 && c.nobj == 0;
        empty(self) || empty(live) || (live.code == self.code && live.nobj == self.nobj && live.intr == self.intr)
    }
}

impl GlobalSnap {
    pub unsafe fn read(a: usize) -> Self {
        let c = &*(a as *const overture_engine::fast::GlobalCache);
        GlobalSnap { slot: c.slot, gen: c.gen, epoch: c.epoch, realm: c.realm }
    }

    pub fn same(&self, live: &GlobalSnap) -> bool {
        self.slot == 0 || live.slot == 0 || (live.slot == self.slot && live.epoch == self.epoch && live.realm == self.realm)
    }
}

#[derive(Default)]
pub struct Feedback {
    pub props: HashMap<usize, IcSnap>,
    pub calls: HashMap<usize, CallSnap>,
    pub globals: HashMap<usize, GlobalSnap>,
    pub polys: HashMap<usize, PolySnap>,
    pub prof: Vec<u8>,
    pub multi: HashMap<usize, Vec<(usize, u32)>>,
    used: std::sync::Mutex<Vec<(u8, usize)>>,
}

impl Feedback {
    pub unsafe fn capture(calls: &[usize], globals: &[usize], props: &[usize], prof: Vec<u8>) -> Self {
        let props: HashMap<usize, IcSnap> = props.iter().map(|a| (*a, IcSnap::read(*a))).collect();
        let polys = props.iter().filter_map(|(a, s)| PolySnap::read(s.poly).map(|p| (*a, p))).collect();
        Feedback {
            multi: props.keys().filter_map(|a| overture_engine::poly_ic::own_cases(&*(*a as *const overture_engine::fast_ic::PropCache)).map(|v| (*a, v))).collect(),
            props,
            polys,
            calls: calls.iter().map(|a| (*a, CallSnap::read(*a))).collect(),
            globals: globals.iter().map(|a| (*a, GlobalSnap::read(*a))).collect(),
            prof,
            used: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn mark(&self, kind: u8, a: usize) {
        if let Ok(mut u) = self.used.lock() {
            if !u.contains(&(kind, a)) {
                u.push((kind, a));
            }
        }
    }

    pub fn prop(&self, a: usize) -> IcSnap {
        self.mark(2, a);
        self.props.get(&a).copied().unwrap_or_default()
    }

    pub fn peek_prop(&self, a: usize) -> Option<IcSnap> {
        self.props.get(&a).copied()
    }

    pub fn poly(&self, a: usize) -> Option<&PolySnap> {
        self.polys.get(&a)
    }

    pub fn peek_call(&self, a: usize) -> Option<CallSnap> {
        self.calls.get(&a).copied()
    }

    pub fn call(&self, a: usize) -> CallSnap {
        self.mark(1, a);
        self.calls.get(&a).copied().unwrap_or_default()
    }

    pub fn global(&self, a: usize) -> GlobalSnap {
        self.mark(0, a);
        self.globals.get(&a).copied().unwrap_or_default()
    }

    pub fn used(&self) -> Vec<(u8, usize)> {
        self.used.lock().map(|u| u.clone()).unwrap_or_default()
    }

    pub unsafe fn holds(&self) -> bool {
        self.used().iter().all(|(k, a)| match k {
            2 => self.props.get(a).is_none_or(|s| s.same(&IcSnap::read(*a))) && self.multi.get(a).is_none_or(|m| overture_engine::poly_ic::own_cases(&*(*a as *const overture_engine::fast_ic::PropCache)).as_ref() == Some(m)),
            1 => self.calls.get(a).is_none_or(|s| s.same(&CallSnap::read(*a))),
            _ => self.globals.get(a).is_none_or(|s| s.same(&GlobalSnap::read(*a))),
        })
    }

}

pub enum Sites<'a> {
    Packed(&'a SiteData),
    Addrs(&'a SiteAddrs),
}

pub const CALL_STRIDE: usize = std::mem::size_of::<overture_engine::fast::CallCache>();
pub const GLOBAL_STRIDE: usize = std::mem::size_of::<overture_engine::fast::GlobalCache>();
pub const PROP_STRIDE: usize = overture_engine::fast_ic::PROP_CACHE_SIZE;

pub fn write_globals(code: &FuncCode) -> Vec<usize> {
    let read: overture_air::fx::HashSet<std::borrow::Cow<[u16]>> = code.ops.iter().filter_map(|o| match o {
        Op::GetGlobal(i) => code.strs.get(*i as usize).map(|s| s.units()),
        _ => None,
    }).collect();
    code.ops.iter().enumerate().filter_map(|(pc, o)| match o {
        Op::SetGlobal(i) if code.strs.get(*i as usize).is_some_and(|s| !read.contains(&s.units())) => Some(pc),
        _ => None,
    }).collect()
}

pub fn site_counts(code: &FuncCode) -> (usize, usize, usize) {
    let calls = code.ops.iter().filter(|o| matches!(o, Op::Call(_))).count();
    let globals = code.ops.iter().filter(|o| matches!(o, Op::GetGlobal(_))).count() + write_globals(code).len();
    let props = code.ops.iter().filter(|o| o.prop_site()).count();
    (calls, globals, props)
}

pub fn define<M: Module>(
    module: &mut M,
    ctx: &mut Context,
    fbc: &mut FunctionBuilderContext,
    id: FuncId,
    helpers: &HashMap<&'static str, FuncId>,
    code: &FuncCode,
    cc: CallConv,
    frontend: TargetFrontendConfig,
    sites: Option<&Sites>,
    targets: &[FuncId],
    mut mode: Mode,
) -> Result<bool> {
    if overture_base::options().dumps("ops") {
        eprintln!("-- define {} kind={:?} ops={}", code.name.to_string(), code.kind, code.ops.len());
    }
    let hints: &[u8] = match sites {
        Some(Sites::Addrs(sa)) => &sa.hints,
        Some(Sites::Packed(sd)) => sd.pred.as_ref().map(|p| &p.hints[..]).unwrap_or(&[]),
        _ => &[],
    };
    let lazy = matches!(mode, Mode::Fast) && overture_base::options().opt_lazy_env;
    let Some(mut plan) = (if lazy { plan::build_lazy(code, hints) } else { plan::build_with(code, hints) }) else { return Ok(false) };
    if plan.spec && matches!(sites, Some(Sites::Addrs(_))) && matches!(mode, Mode::Fast | Mode::Osr { .. }) && !overture_engine::coro::resumable(code) && plan::spec_sparse(code, &plan) {
        plan.spec = false;
    }
    let compact = matches!(sites, Some(Sites::Packed(sd)) if sd.compact);
    let split = !compact && matches!(sites, Some(Sites::Packed(sd)) if sd.split);
    if split {
        plan.spec = false;
    }
    if compact {
        plan.spec = false;
    }
    if overture_base::options().dumps("ops") {
        eprintln!("== {} kind={:?} this={:?}", code.name.to_string(), code.kind, code.this_slot);
        eprintln!("num={:?} spec={:?} int={:?} spec_on={} hints={:?}", plan.num_class, plan.spec_class, plan.int_class, plan.spec, hints);
        for (l, li) in plan.locals.iter().enumerate() {
            eprintln!("local {l}: sid={} slot={} tdz={} special={} num={} spec={}", li.sid, li.slot, li.tdz, li.special, plan.num_class[l], plan.spec_class[l]);
        }
        for (pc, op) in code.ops.iter().enumerate() {
            eprintln!("{pc:4} d={:2} {op:?}", plan.depth[pc]);
        }
    }
    if plan.env_mode && layout().is_none() {
        return Ok(false);
    }
    ctx.clear();
    if pcmap::enabled() {
        pcmap::start(ctx);
    }
    ctx.func.signature = match &mode {
        Mode::Num { arity, .. } => emit::num_sig(cc, *arity),
        Mode::Pure { arity, .. } => emit::pure_sig(cc, *arity),
        Mode::Fast => emit::fast_sig(cc),
        Mode::Osr { .. } => emit::osr_sig(cc),
        Mode::Landing { .. } => emit::landing_sig(cc),
    };
    let mut pure_ok = true;
    let t_ir = std::time::Instant::now();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, fbc);
        let mut hrefs = HashMap::default();
        for (name, fid) in helpers {
            hrefs.insert(*name, module.declare_func_in_func(*fid, b.func));
        }
        let mut em = emit::Emitter::new(b, code, &plan, hrefs);
        em.compact = compact;
        if split {
            em.compact_mask = Some(outside_loops(code));
        }
        match sites {
            Some(Sites::Packed(sd)) => {
                let mut pool = |d: Option<DataId>, stride: usize, f: &mut emit::Emitter| match d {
                    Some(d) => emit::Pool::Packed(module.declare_data_in_func(d, f.b.func), stride as i32),
                    None => emit::Pool::Addrs(Vec::new()),
                };
                let calls = pool(sd.calls, CALL_STRIDE, &mut em);
                let globals = pool(sd.globals, GLOBAL_STRIDE, &mut em);
                let props = pool(sd.props, PROP_STRIDE, &mut em);
                let flag = sd.flag.map(|d| module.declare_data_in_func(d, em.b.func));
                let hot = sd.hot.map(|d| module.declare_data_in_func(d, em.b.func));
                em.set_sites(calls, globals, props, flag, hot);
                let prof = sd.prof.map(|d| module.declare_data_in_func(d, em.b.func));
                em.set_prof(prof);
                if matches!(mode, Mode::Fast) {
                    if let (Some(p), Some(t)) = (&sd.pred, sd.shapes) {
                        if !p.props.is_empty() {
                            let gv = module.declare_data_in_func(t, em.b.func);
                            em.set_pred(p.clone(), gv);
                        }
                    }
                }
            }
            Some(Sites::Addrs(sa)) => {
                em.set_sites(emit::Pool::Addrs(sa.calls.clone()), emit::Pool::Addrs(sa.globals.clone()), emit::Pool::Addrs(sa.props.clone()), None, None);
                em.set_inline_codes(sa.codes.clone());
                em.set_feedback(sa.fb.clone(), sa.flag);
                em.set_accs(sa.accs.clone());
                if let Some(p) = sa.code_ptr {
                    em.set_ctx_code(p);
                }
                em.tier2 = true;
            }
            None => {}
        }
        let refs = targets.iter().map(|t| module.declare_func_in_func(*t, em.b.func)).collect();
        em.set_inline_targets(refs);
        em.set_layout(layout());
        if let Ok(d) = module.declare_data(overture_engine::inline_alloc::SYMBOL, Linkage::Import, true, false) {
            let gv = module.declare_data_in_func(d, em.b.func);
            em.set_alloc_symbol(gv);
        }
        match &mut mode {
            Mode::Fast => em.run(frontend),
            Mode::Osr { pc, map } => {
                em.set_osr(*pc, map.take());
                em.run(frontend);
            }
            Mode::Num { arity, pure_target } => {
                em.set_numeric(*arity);
                if let Some(pt) = pure_target {
                    let r = module.declare_func_in_func(*pt, em.b.func);
                    em.set_pure_target(r);
                }
                em.run(frontend);
            }
            Mode::Landing { pcs, cell } => {
                em.set_landing(std::mem::take(pcs), *cell);
                em.run(frontend);
            }
            Mode::Pure { this_id, .. } => {
                let r = module.declare_func_in_func(*this_id, em.b.func);
                em.set_pure_self(r);
                pure_ok = em.run_pure(frontend);
            }
        }
    }
    if !pure_ok {
        ctx.clear();
        if let Mode::Pure { arity, .. } = &mode {
            ctx.func.signature = emit::pure_sig(cc, *arity);
            let mut b = FunctionBuilder::new(&mut ctx.func, fbc);
            let blk = b.create_block();
            b.switch_to_block(blk);
            cranelift_codegen::ir::InstBuilder::trap(b.ins(), cranelift_codegen::ir::TrapCode::unwrap_user(7));
            b.seal_all_blocks();
            b.finalize(frontend);
        }
        absolute_symbols(module.isa(), &mut ctx.func);
        if !defer_push(id, ctx) {
            module.define_function(id, ctx).map_err(|e| anyhow!("fast codegen failed: {e:?}"))?;
            module.clear_context(ctx);
        }
        return Ok(false);
    }
    if matches!(sites, Some(Sites::Addrs(_))) && !matches!(mode, Mode::Landing { .. }) && ctx.func.dfg.num_insts() > overture_base::options().tier_max_insts {
        if overture_base::log::enabled(overture_base::log::Level::Debug, "tier") {
            overture_base::log::debug("tier", format_args!("define {}: {} insts over budget", code.name.to_string(), ctx.func.dfg.num_insts()));
        }
        ctx.clear();
        return Ok(false);
    }
    if overture_base::options().dumps("ir") {
        eprintln!("{}", ctx.func.display());
    }
    let asm = overture_base::options().dumps("asm");
    if asm {
        ctx.set_disasm(true);
    }
    absolute_symbols(module.isa(), &mut ctx.func);
    if defer_push(id, ctx) {
        return Ok(true);
    }
    let t_cg = std::time::Instant::now();
    module.define_function(id, ctx).map_err(|e| anyhow!("fast codegen failed: {e:?}"))?;
    if pcmap::enabled() {
        if let Some(c) = ctx.compiled_code() {
            pcmap::record(id, pcmap::unit_of(&ctx.func, c));
        }
    }
    if overture_base::log::enabled(overture_base::log::Level::Debug, "tier") {
        overture_base::log::debug("tier", format_args!("define {}: ir {:?} codegen {:?} insts {}", code.name.to_string(), t_cg.duration_since(t_ir), t_cg.elapsed(), ctx.func.dfg.num_insts()));
    }
    if asm {
        if let Some(c) = ctx.compiled_code() {
            if let Some(v) = &c.vcode {
                eprintln!("{v}");
            }
        }
    }
    module.clear_context(ctx);
    Ok(true)
}

pub fn layout() -> Option<overture_engine::layout::Layout> {
    static L: std::sync::OnceLock<Option<overture_engine::layout::Layout>> = std::sync::OnceLock::new();
    *L.get_or_init(overture_engine::layout::measure)
}
