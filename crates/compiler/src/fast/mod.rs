pub mod emit;
pub mod plan;

use anyhow::{anyhow, Result};
use cranelift_codegen::ir::{types, AbiParam, Signature};
use cranelift_codegen::isa::{CallConv, TargetFrontendConfig};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataId, FuncId, Linkage, Module};
use jsc_engine::bytecode::Op;
use jsc_engine::bytecode::FuncCode;
use std::collections::HashMap;

pub const HELPERS: &[(&str, &str, bool)] = &[
    ("jsc_f_clone", "pp", false),
    ("jsc_f_drop", "p", false),
    ("jsc_f_str", "pip", false),
    ("jsc_f_binop", "pipppp", true),
    ("jsc_f_cmp", "pippp", true),
    ("jsc_f_unop", "pipp", true),
    ("jsc_f_truthy", "p", true),
    ("jsc_f_truthy_ref", "p", true),
    ("jsc_f_getglobal", "ppipp", true),
    ("jsc_f_setglobal", "ppipp", true),
    ("jsc_f_getglobal_cached", "ppippp", true),
    ("jsc_f_getprop", "ppipp", true),
    ("jsc_f_setprop", "ppipp", true),
    ("jsc_f_getprop_ic", "ppippp", true),
    ("jsc_f_setprop_ic", "ppippp", true),
    ("jsc_f_initprop_ic", "ppippp", true),
    ("jsc_f_newobject", "ppi", false),
    ("jsc_f_newarray", "pp", false),
    ("jsc_f_arraypush", "pp", false),
    ("jsc_f_getelem_ic", "ppp", true),
    ("jsc_f_setelem_ic", "pppp", true),
    ("jsc_f_getelem", "ppp", true),
    ("jsc_f_setelem", "pppp", true),
    ("jsc_f_call", "pipp", true),
    ("jsc_f_call_cached", "pippp", true),
    ("jsc_f_new", "pipp", true),
    ("jsc_f_tdz", "ppiip", true),
    ("jsc_f_env_enter", "pppp", true),
    ("jsc_f_env_push", "pipp", false),
    ("jsc_f_env_pop", "pp", false),
    ("jsc_f_env_copy", "pp", false),
    ("jsc_f_env_release", "p", false),
    ("jsc_f_closure", "ppipp", false),
    ("jsc_f_getvar_env", "ppiipp", true),
    ("jsc_f_setvar_env", "ppiipp", true),
    ("jsc_f_getouter", "ppiipp", true),
    ("jsc_f_setouter", "ppiipp", true),
    ("jsc_f_special", "ppipp", true),
    ("jsc_f_loadthis", "pp", false),
    ("jsc_f_tick", "pp", true),
    ("jsc_f_cleanup", "pi", false),
    ("jsc_f_unwind", "pipp", false),
    ("jsc_f_op", "ppppiiip", true),
    ("jsc_f_gen_drop", "p", false),
    ("jsc_f_numop", "iff:", false),
];

fn helper_sig(cc: CallConv, params: &str, ret: bool) -> Signature {
    let mut s = Signature::new(cc);
    let mut fret = false;
    for c in params.chars() {
        match c {
            'p' => s.params.push(AbiParam::new(types::I64)),
            'f' => s.params.push(AbiParam::new(types::F64)),
            ':' => fret = true,
            _ => s.params.push(AbiParam::new(types::I32)),
        }
    }
    if fret {
        s.returns.push(AbiParam::new(types::F64));
    } else if ret {
        s.returns.push(AbiParam::new(types::I32));
    }
    s
}

pub fn declare_helpers<M: Module>(module: &mut M, cc: CallConv) -> Result<HashMap<&'static str, FuncId>> {
    let mut m = HashMap::new();
    for (name, params, ret) in HELPERS {
        m.insert(*name, module.declare_function(name, Linkage::Import, &helper_sig(cc, params, *ret))?);
    }
    Ok(m)
}

pub fn eligible(code: &FuncCode) -> bool {
    plan::build(code).is_some()
}

pub fn definable(code: &FuncCode) -> bool {
    match plan::build(code) {
        Some(p) => !(p.env_mode && layout().is_none()),
        None => false,
    }
}

pub mod inline;

pub struct SiteData {
    pub calls: Vec<DataId>,
    pub globals: Vec<DataId>,
    pub props: Vec<DataId>,
    pub flag: Option<DataId>,
}

pub fn site_counts(code: &FuncCode) -> (usize, usize, usize) {
    let calls = code.ops.iter().filter(|o| matches!(o, Op::Call(_))).count();
    let globals = code.ops.iter().filter(|o| matches!(o, Op::GetGlobal(_))).count();
    let props = code.ops.iter().filter(|o| matches!(o, Op::GetProp(_) | Op::SetProp(_) | Op::InitProp(_))).count();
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
    sites: Option<&SiteData>,
    targets: &[FuncId],
) -> Result<bool> {
    let Some(plan) = plan::build(code) else { return Ok(false) };
    if plan.env_mode && layout().is_none() {
        return Ok(false);
    }
    ctx.clear();
    ctx.func.signature = emit::fast_sig(cc);
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, fbc);
        let mut hrefs = HashMap::new();
        for (name, fid) in helpers {
            hrefs.insert(*name, module.declare_func_in_func(*fid, b.func));
        }
        let mut em = emit::Emitter::new(b, code, &plan, hrefs);
        if let Some(sd) = sites {
            let calls = sd.calls.iter().rev().map(|d| module.declare_data_in_func(*d, em.b.func)).collect();
            let globals = sd.globals.iter().rev().map(|d| module.declare_data_in_func(*d, em.b.func)).collect();
            let props = sd.props.iter().rev().map(|d| module.declare_data_in_func(*d, em.b.func)).collect();
            let flag = sd.flag.map(|d| module.declare_data_in_func(d, em.b.func));
            em.set_sites(calls, globals, props, flag);
        }
        let refs = targets.iter().map(|t| module.declare_func_in_func(*t, em.b.func)).collect();
        em.set_inline_targets(refs);
        em.set_layout(layout());
        em.run(frontend);
    }
    if std::env::var_os("JSC_DUMP_IR").is_some() {
        eprintln!("{}", ctx.func.display());
    }
    let asm = std::env::var_os("JSC_DUMP_ASM").is_some();
    if asm {
        ctx.set_disasm(true);
    }
    module.define_function(id, ctx).map_err(|e| anyhow!("fast codegen failed: {e:?}"))?;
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

pub fn layout() -> Option<jsc_engine::layout::Layout> {
    static L: std::sync::OnceLock<Option<jsc_engine::layout::Layout>> = std::sync::OnceLock::new();
    *L.get_or_init(jsc_engine::layout::measure)
}
