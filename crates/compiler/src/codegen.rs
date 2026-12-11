use crate::mir::*;
use crate::rtabi;
use anyhow::{anyhow, Result};
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    self, types, AbiParam, ExtFuncData, ExternalName, InstBuilder, MemFlagsData, Signature, TrapCode, Type,
    UserExternalName, UserFuncName, Value,
};
use cranelift_codegen::isa::{CallConv, OwnedTargetIsa};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module, ModuleReloc};
use rayon::prelude::*;
use overture_fast::fxmap::HashMap;
use std::str::FromStr;
use std::sync::Arc;

pub type Isa = OwnedTargetIsa;

#[derive(Clone)]
pub struct IsaOptions {
    pub triple: Option<String>,
    pub opt_speed: bool,
    pub pic: bool,
    pub verify: bool,

    pub native_cpu: bool,

    pub fast_regalloc: bool,

    pub frame_pointers: bool,
}

pub fn make_isa(o: &IsaOptions) -> Result<Isa> {
    let mut flags = settings::builder();
    let windows_arm = match &o.triple {
        Some(t) => t.contains("windows") && t.contains("aarch64"),
        None => cfg!(all(windows, target_arch = "aarch64")),
    };
    flags.set("opt_level", if o.opt_speed { "speed" } else { "none" })?;
    flags.set("is_pic", if o.pic && !windows_arm { "true" } else { "false" })?;
    flags.set("enable_verifier", if o.verify { "true" } else { "false" })?;
    flags.set("enable_probestack", "true")?;
    flags.set("probestack_strategy", "inline")?;
    flags.set("preserve_frame_pointers", if o.frame_pointers { "true" } else { "false" })?;
    flags.set("regalloc_algorithm", if o.fast_regalloc { "single_pass" } else { "backtracking" })?;
    let flags = settings::Flags::new(flags);
    match &o.triple {
        Some(t) => {
            let triple = target_lexicon::Triple::from_str(t).map_err(|e| anyhow!("bad target triple {t}: {e}"))?;
            let b = cranelift_codegen::isa::lookup(triple).map_err(|e| anyhow!("unsupported target {t}: {e}"))?;
            Ok(b.finish(flags)?)
        }
        None => {
            if o.native_cpu {
                let b = cranelift_native::builder().map_err(|e| anyhow!("host not supported: {e}"))?;
                Ok(b.finish(flags)?)
            } else {
                let b = cranelift_codegen::isa::lookup(target_lexicon::Triple::host())
                    .map_err(|e| anyhow!("host not supported: {e}"))?;
                Ok(b.finish(flags)?)
            }
        }
    }
}

pub struct Env<'m> {
    pub m: &'m Module_,
    pub isa: Arc<dyn cranelift_codegen::isa::TargetIsa>,
    pub funcs: Vec<FuncId>,
    pub rt: HashMap<&'static str, FuncId>,
    pub strings: Vec<DataId>,
    pub globals: Vec<DataId>,

    pub abs_globals: Option<Vec<usize>>,

    pub fn_table: Option<(usize, Vec<u32>)>,
    pub call_conv: CallConv,
}
pub use crate::mir::Module as Module_;
mod tr;

fn clif_ty(m: MTy) -> Type {
    match m {
        MTy::F64 => types::F64,
        MTy::I8 => types::I8,
        MTy::I32 => types::I32,
        MTy::I64 | MTy::Ptr | MTy::Rc => types::I64,
    }
}

fn make_sig(cc: CallConv, params: &[MTy], ret: Option<MTy>) -> Signature {
    let mut s = Signature::new(cc);
    for p in params {
        s.params.push(AbiParam::new(clif_ty(*p)));
    }
    if let Some(r) = ret {
        s.returns.push(AbiParam::new(clif_ty(r)));
    }
    s
}

fn func_sig(cc: CallConv, f: &Func) -> Signature {
    let ps: Vec<MTy> = f.params.iter().map(|p| f.vtys[*p as usize]).collect();
    make_sig(cc, &ps, f.ret)
}

pub fn declare_all<'m, M: Module>(
    module: &mut M,
    m: &'m Module_,
    isa: Arc<dyn cranelift_codegen::isa::TargetIsa>,
    only: Option<&[Fid]>,
    jit_mode: bool,
) -> Result<Env<'m>> {
    let cc = isa.default_call_conv();
    let mut funcs = vec![];
    for (i, f) in m.funcs.iter().enumerate() {
        let sig = func_sig(cc, f);
        let defined = only.map(|o| o.contains(&(i as Fid))).unwrap_or(true);
        let linkage = if jit_mode {
            if defined {
                Linkage::Export
            } else {
                Linkage::Import
            }
        } else if f.name == "__main" {
            Linkage::Export
        } else {
            Linkage::Local
        };
        let name = if f.name == "__main" { "js_main".to_string() } else { format!("f{}_{}", i, sanitize(&f.name)) };
        funcs.push(module.declare_function(&name, linkage, &sig)?);
    }
    let mut rt = HashMap::default();
    for s in rtabi::SIGS {
        let sig = make_sig(cc, s.params, s.ret);
        rt.insert(s.name, module.declare_function(s.name, Linkage::Import, &sig)?);
    }
    let mut strings = vec![];
    for (i, s) in m.strings.iter().enumerate() {
        let id = module.declare_data(&format!("__str{}", i), Linkage::Local, true, false)?;
        let mut d = DataDescription::new();
        let mut bytes = Vec::with_capacity(24 + s.len());
        bytes.extend_from_slice(&overture_rt::STATIC_RC.to_le_bytes());
        bytes.push(overture_rt::KIND_STR);
        bytes.push(if s.is_ascii() { overture_rt::FLAG_ASCII } else { 0 });
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u64.to_le_bytes());
        bytes.extend_from_slice(&(s.len() as u64).to_le_bytes());
        bytes.extend_from_slice(s.as_bytes());
        d.define(bytes.into_boxed_slice());
        d.set_align(8);
        module.define_data(id, &d)?;
        strings.push(id);
    }
    let mut globals = vec![];
    if !jit_mode {
        for (i, _) in m.globals.iter().enumerate() {
            let id = module.declare_data(&format!("__g{}", i), Linkage::Local, true, false)?;
            let mut d = DataDescription::new();
            d.define_zeroinit(8);
            d.set_align(8);
            module.define_data(id, &d)?;
            globals.push(id);
        }
    }
    Ok(Env { m, isa, funcs, rt, strings, globals, abs_globals: None, fn_table: None, call_conv: cc })
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect()
}

pub fn compile_all<M: Module>(module: &mut M, env: &Env, only: Option<&[Fid]>, threads_hint: bool) -> Result<()> {
    let ids: Vec<Fid> = match only {
        Some(o) => o.to_vec(),
        None => (0..env.m.funcs.len() as Fid).collect(),
    };
    let work = |fid: &Fid| -> Result<(Fid, Context)> {
        let mut fbctx = FunctionBuilderContext::new();
        let mut func = translate(env, *fid, &mut fbctx);
        crate::fast::absolute_symbols(&*env.isa, &mut func);
        let mut ctx = Context::for_function(func);
        if let Some(e) = ctx.compile(&*env.isa, &mut ControlPlane::default()).err().map(|e| format!("{:?}", e.inner)) {
            return Err(anyhow!(
                "codegen of `{}` failed: {}\n{}",
                env.m.funcs[*fid as usize].name,
                e,
                ctx.func.display()
            ));
        }
        Ok((*fid, ctx))
    };
    let compiled: Vec<Result<(Fid, Context)>> =
        if threads_hint { ids.par_iter().map(work).collect() } else { ids.iter().map(work).collect() };
    for r in compiled {
        let (fid, ctx) = r?;
        let code = ctx.compiled_code().expect("compiled");
        let id = env.funcs[fid as usize];
        let relocs: Vec<ModuleReloc> =
            code.buffer.relocs().iter().map(|r| ModuleReloc::from_mach_reloc(r, &ctx.func, id)).collect();
        let align = env.isa.function_alignment().minimum as u64;
        module.define_function_bytes(id, align.max(16), code.code_buffer(), &relocs)?;
    }
    Ok(())
}

struct Tr<'a, 'b> {
    env: &'a Env<'a>,
    b: FunctionBuilder<'b>,
    f: &'a Func,
    vars: Vec<Variable>,
    blocks: Vec<Option<ir::Block>>,
    rt_refs: HashMap<&'static str, ir::FuncRef>,
    fn_refs: HashMap<Fid, ir::FuncRef>,
    str_gv: HashMap<u32, ir::GlobalValue>,
    glob_gv: HashMap<u32, ir::GlobalValue>,
}

pub fn translate(env: &Env, fid: Fid, fbctx: &mut FunctionBuilderContext) -> ir::Function {
    let f = &env.m.funcs[fid as usize];
    let sig = func_sig(env.call_conv, f);
    let mut func = ir::Function::with_name_signature(UserFuncName::user(0, fid), sig);
    let reach = reachable(f);
    {
        let b = FunctionBuilder::new(&mut func, fbctx);
        let tr = Tr {
            env,
            b,
            f,
            vars: vec![],
            blocks: vec![],
            rt_refs: HashMap::default(),
            fn_refs: HashMap::default(),
            str_gv: HashMap::default(),
            glob_gv: HashMap::default(),
        };
        tr.run(&reach);
    }
    func
}

fn reachable(f: &Func) -> Vec<bool> {
    let mut seen = vec![false; f.blocks.len()];
    let mut st = vec![0usize];
    while let Some(b) = st.pop() {
        if seen[b] {
            continue;
        }
        seen[b] = true;
        for s in f.blocks[b].term.succs() {
            st.push(s as usize);
        }
    }
    seen
}

pub fn emit_c_main<M: Module>(module: &mut M, env: &Env, js_main: FuncId) -> Result<()> {
    let cc = env.call_conv;
    let mut sig = Signature::new(cc);
    sig.params.push(AbiParam::new(types::I32));
    sig.params.push(AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I32));
    let id = module.declare_function("main", Linkage::Export, &sig)?;
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    let mut fbc = FunctionBuilderContext::new();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
        let blk = b.create_block();
        b.append_block_params_for_function_params(blk);
        b.switch_to_block(blk);
        let init = module.declare_func_in_func(env.rt["rt_init"], b.func);
        let shut = module.declare_func_in_func(env.rt["rt_shutdown"], b.func);
        let run = module.declare_func_in_func(js_main, b.func);
        b.ins().call(init, &[]);
        b.ins().call(run, &[]);
        let c = b.ins().call(shut, &[]);
        let r = b.inst_results(c)[0];
        b.ins().return_(&[r]);
        b.seal_all_blocks();
        b.finalize(env.isa.frontend_config());
    }
    crate::fast::absolute_symbols(&*env.isa, &mut ctx.func);
    module.define_function(id, &mut ctx)?;
    Ok(())
}
