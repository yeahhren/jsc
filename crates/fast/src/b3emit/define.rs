use super::backend::{ObjCode, Session, Target};
use super::cl::frontend::FunctionBuilder;
use super::cl::ir::{types, AbiParam, InstBuilder, Signature, TrapCode};
use super::cl::isa::{CallConv, TargetFrontendConfig};
use super::{Emitter, OsrMap, Pool};
use crate::{plan, predict, SiteAddrs, CALL_STRIDE, GLOBAL_STRIDE, HELPERS, PROP_STRIDE};
use anyhow::{anyhow, Result};
use overture_engine::bytecode::FuncCode;
use overture_air::fx::HashMap;
use std::rc::Rc;

pub enum Mode {
    Fast,
    Osr { pc: usize, map: Option<OsrMap> },
    Num { arity: usize, pure_target: Option<String> },
    Pure { arity: usize, this: String },
    Landing { pcs: Vec<usize>, cell: usize },
}

pub struct Packed {
    pub calls: Option<String>,
    pub globals: Option<String>,
    pub props: Option<String>,
    pub flag: Option<String>,
    pub hot: Option<String>,
    pub prof: Option<String>,
    pub shapes: Option<String>,
    pub pred: Option<Rc<predict::FnPred>>,
    pub compact: bool,
    pub split: bool,
    pub root: bool,
}

pub enum Sites<'a> {
    Packed(&'a Packed),
    Addrs(&'a SiteAddrs),
}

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

fn tni_ty(t: overture_engine::tni::Ty) -> Option<types::Type> {
    use overture_engine::tni::Ty;
    match t {
        Ty::Void => None,
        Ty::F64 => Some(types::F64),
        Ty::I32 | Ty::Bool => Some(types::I32),
        Ty::Str | Ty::Obj | Ty::Any => Some(types::I64),
    }
}

fn tni_sig(cc: CallConv, d: &overture_engine::tni::Decl) -> Signature {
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

pub fn signature(mode: &Mode, cc: CallConv) -> Signature {
    match mode {
        Mode::Num { arity, .. } => super::num_sig(cc, *arity),
        Mode::Pure { arity, .. } => super::pure_sig(cc, *arity),
        Mode::Fast => super::fast_sig(cc),
        Mode::Osr { .. } => super::osr_sig(cc),
        Mode::Landing { .. } => super::landing_sig(cc),
    }
}

fn same_layout(a: &plan::Plan, b: &plan::Plan) -> bool {
    a.locals.len() == b.locals.len()
        && a.max_depth == b.max_depth
        && a.num_class == b.num_class
        && a.env_mode == b.env_mode
        && (0..a.locals.len()).all(|l| a.in_mem(l) == b.in_mem(l))
        && a.depth == b.depth
}

pub struct Built {
    pub session: Session,
    pub ok: bool,
}

pub fn trap_stub(target: Target, sig: Signature) -> Session {
    let mut s = Session::new(target);
    {
        let mut b = FunctionBuilder::new(&mut s.proc, sig, s.syms.clone());
        let blk = b.create_block();
        b.append_block_params_for_function_params(blk);
        b.switch_to_block(blk);
        b.ins().trap(TrapCode::unwrap_user(7));
        b.finalize(TargetFrontendConfig::host());
    }
    s
}

fn loop_free(code: &FuncCode) -> Vec<bool> {
    let mut out = vec![true; code.ops.len()];
    for (pc, op) in code.ops.iter().enumerate() {
        if let Some(t) = plan::target_of(op) {
            let t = t as usize;
            if t <= pc {
                for o in &mut out[t..=pc] {
                    *o = false;
                }
            }
        }
    }
    out
}

fn is_root(code: &FuncCode, sites: Option<&Sites>, mode: &Mode) -> bool {
    match sites {
        Some(Sites::Packed(sd)) => sd.root,
        Some(Sites::Addrs(_)) => matches!(mode, Mode::Osr { .. }) && code.span == (0, 0) && code.param_count == 0 && code.name.units().is_empty(),
        None => false,
    }
}

fn copy_map(m: &Option<OsrMap>) -> Option<OsrMap> {
    m.as_ref().map(|m| OsrMap { mem: m.mem.clone(), num: m.num.clone() })
}

pub fn define(target: Target, code: &FuncCode, sites: Option<&Sites>, targets: &[String], mut mode: Mode) -> Result<Option<Built>> {
    let hints: &[u8] = match sites {
        Some(Sites::Addrs(sa)) => &sa.hints,
        Some(Sites::Packed(sd)) => sd.pred.as_ref().map(|p| &p.hints[..]).unwrap_or(&[]),
        _ => &[],
    };
    let o = overture_base::options();
    let lazy = matches!(mode, Mode::Fast) && o.opt_lazy_env;
    let Some(mut plan) = (if lazy { plan::build_lazy(code, hints) } else { plan::build_with(code, hints) }) else { return Ok(None) };
    if plan.spec && matches!(sites, Some(Sites::Addrs(_))) && matches!(mode, Mode::Fast | Mode::Osr { .. }) && !overture_engine::coro::resumable(code) && plan::spec_sparse(code, &plan) {
        plan.spec = false;
    }
    if plan.env_mode && crate::layout().is_none() {
        return Ok(None);
    }
    let compact = matches!(sites, Some(Sites::Packed(sd)) if sd.compact);
    let split = !compact && matches!(sites, Some(Sites::Packed(sd)) if sd.split);
    let cold_top = !compact && o.b3_cold_top && matches!(mode, Mode::Fast | Mode::Osr { .. }) && is_root(code, sites, &mode);
    let mask = loop_free(code);
    let has_loops = mask.iter().any(|x| !*x);
    let budget = matches!(mode, Mode::Fast | Mode::Osr { .. });
    let top = if matches!(mode, Mode::Fast) { 2 } else { 1 };
    let mut level = if compact {
        2
    } else if (split || cold_top) && has_loops {
        1
    } else if split || cold_top {
        2
    } else {
        0
    };
    loop {
        if level > 0 {
            plan.spec = false;
        }
        let (session, pure_ok) = attempt(target, code, sites, targets, &mut mode, &plan, level, &mask);
        if !pure_ok {
            return Ok(Some(Built { session: trap_stub(target, signature(&mode, CallConv::host())), ok: false }));
        }
        let n = session.num_values();
        if budget && level < top && n > o.b3_max_values {
            let next = if level == 0 && has_loops { 1 } else { top };
            if overture_base::log::enabled(overture_base::log::Level::Debug, "tier") {
                overture_base::log::debug("tier", format_args!("b3 define {}: {} values over budget, level {} -> {}", code.name.to_string(), n, level, next));
            }
            level = next;
            continue;
        }
        if target == Target::Jit && !matches!(mode, Mode::Landing { .. }) && session.syms.lock().map(|s| s.insts).unwrap_or(0) > o.tier_max_insts && n > o.b3_max_values {
            if overture_base::log::enabled(overture_base::log::Level::Debug, "tier") {
                overture_base::log::debug("tier", format_args!("b3 define {}: {} values over budget", code.name.to_string(), n));
            }
            return Ok(None);
        }
        if o.dumps("ir") {
            eprintln!("b3 procedure {}: {} values", code.name.to_string(), n);
        }
        return Ok(Some(Built { session, ok: true }));
    }
}

#[allow(clippy::too_many_arguments)]
fn attempt(target: Target, code: &FuncCode, sites: Option<&Sites>, targets: &[String], mode: &mut Mode, plan: &plan::Plan, level: u8, mask: &[bool]) -> (Session, bool) {
    let cc = CallConv::host();
    let frontend = TargetFrontendConfig::host();
    let sig = signature(mode, cc);
    let mut session = Session::new(target);
    let mut pure_ok = true;
    {
        let mut b = FunctionBuilder::new(&mut session.proc, sig, session.syms.clone());
        let mut hrefs = HashMap::default();
        for (name, params, ret) in HELPERS {
            let r = b.declare_func(name, helper_sig(cc, params, *ret));
            hrefs.insert(*name, r);
        }
        for d in overture_engine::tni::TABLE.iter() {
            let r = b.declare_func(d.sym, tni_sig(cc, d));
            hrefs.insert(d.sym, r);
        }
        let mut em = Emitter::new(b, code, plan, hrefs);
        em.compact = level == 2;
        if level == 1 {
            em.compact_mask = Some(mask.to_vec());
        }
        match sites {
            Some(Sites::Packed(sd)) => {
                let pool = |d: &Option<String>, stride: usize, f: &mut Emitter| match d {
                    Some(d) => Pool::Packed(f.b.declare_data(d), stride as i32),
                    None => Pool::Addrs(Vec::new()),
                };
                let calls = pool(&sd.calls, CALL_STRIDE, &mut em);
                let globals = pool(&sd.globals, GLOBAL_STRIDE, &mut em);
                let props = pool(&sd.props, PROP_STRIDE, &mut em);
                let flag = sd.flag.as_ref().map(|d| em.b.declare_data(d));
                let hot = sd.hot.as_ref().map(|d| em.b.declare_data(d));
                em.set_sites(calls, globals, props, flag, hot);
                let prof = sd.prof.as_ref().map(|d| em.b.declare_data(d));
                em.set_prof(prof);
                if matches!(*mode, Mode::Fast) {
                    if let (Some(p), Some(t)) = (&sd.pred, &sd.shapes) {
                        if !p.props.is_empty() {
                            let gv = em.b.declare_data(t);
                            em.set_pred(p.clone(), gv);
                        }
                    }
                }
            }
            Some(Sites::Addrs(sa)) => {
                em.set_sites(Pool::Addrs(sa.calls.clone()), Pool::Addrs(sa.globals.clone()), Pool::Addrs(sa.props.clone()), None, None);
                em.set_inline_codes(sa.codes.clone());
                em.set_feedback(sa.fb.clone(), sa.flag);
                em.set_accs(sa.accs.clone());
                if let Some(p) = sa.code_ptr {
                    em.set_ctx_code(p);
                }
                em.tier2 = true;
                if matches!(*mode, Mode::Fast) && target == Target::Jit && plan::build_with(code, &sa.hints).is_some_and(|p| same_layout(&p, &plan)) {
                    em.enable_osr_exits(sa);
                }
            }
            None => {}
        }
        let refs = targets.iter().map(|t| em.b.declare_func(t, super::fast_sig(cc))).collect();
        em.set_inline_targets(refs);
        em.set_layout(crate::layout());
        let gv = em.b.declare_data(overture_engine::inline_alloc::SYMBOL);
        em.set_alloc_symbol(gv);
        match mode {
            Mode::Fast => em.run(frontend),
            Mode::Osr { pc, map } => {
                em.set_osr(*pc, copy_map(map));
                em.run(frontend);
            }
            Mode::Num { arity, pure_target } => {
                em.set_numeric(*arity);
                if let Some(pt) = pure_target {
                    let r = em.b.declare_func(pt, super::pure_sig(cc, *arity));
                    em.set_pure_target(r);
                }
                em.run(frontend);
            }
            Mode::Landing { pcs, cell } => {
                em.set_landing(std::mem::take(pcs), *cell);
                em.run(frontend);
            }
            Mode::Pure { arity, this } => {
                let r = em.b.declare_func(this, super::pure_sig(cc, *arity));
                em.set_pure_self(r);
                pure_ok = em.run_pure(frontend);
            }
        }
    }
    (session, pure_ok)
}

#[cfg(feature = "b3-host")]
type HostMasm = overture_assembler::x86::macro_assembler::MacroAssemblerX86_64;

#[cfg(feature = "b3-host")]
pub fn compile_object(built: Built) -> Result<ObjCode> {
    let mut s = built.session;
    let mut masm = HostMasm::new();
    let frame = s.generate(&mut masm)?;
    s.finish_object(&mut masm, frame)
}

#[cfg(not(feature = "b3-host"))]
pub fn compile_object(_built: Built) -> Result<ObjCode> {
    Err(anyhow!("the b3 backend is not linked into this build (enable the b3-host feature of overture-fast)"))
}

#[cfg(feature = "b3-host")]
pub fn compile_jit(built: Built) -> Result<super::backend::JitCode> {
    let mut s = built.session;
    let mut masm = HostMasm::new();
    let frame = s.generate(&mut masm)?;
    s.finish_jit(&mut masm, frame)
}

#[cfg(not(feature = "b3-host"))]
pub fn compile_jit(_built: Built) -> Result<super::backend::JitCode> {
    Err(anyhow!("the b3 backend is not linked into this build (enable the b3-host feature of overture-fast)"))
}
