use crate::{emit, SiteAddrs, Sites};
use anyhow::{anyhow, Result};
use cranelift_codegen::ir::{types, InstBuilder};
use cranelift_codegen::isa::{CallConv, TargetFrontendConfig};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_jit::JITModule;
use cranelift_module::{FuncId, Linkage, Module};
use overture_engine::bytecode::{FuncCode, Op};
use overture_air::fx::HashMap;

pub struct Jit<'a> {
    pub module: &'a mut JITModule,
    pub ctx: &'a mut Context,
    pub fbc: &'a mut FunctionBuilderContext,
    pub helpers: &'a HashMap<&'static str, FuncId>,
    pub cc: CallConv,
    pub frontend: TargetFrontendConfig,
    pub counter: &'a mut usize,
}

pub mod b3lower;
pub mod build;
pub mod dfg;
pub mod exit_profile;
pub mod ir;
pub mod land;
pub mod lower;
pub mod passes;
pub mod reopt;

pub fn wanted(code: &FuncCode) -> bool {
    let o = overture_base::options();
    if !(o.ssa_enabled || o.ssa_landing_test) {
        return false;
    }
    let name = code.name.to_string();
    if o.ssa_off.iter().any(|n| *n == name) {
        return false;
    }
    o.ssa_only.is_empty() || o.ssa_only.iter().any(|n| *n == name)
}

fn dump_on(what: &str, name: &str) -> bool {
    let o = overture_base::options();
    o.ssa_dump.iter().any(|d| d == what || d == "all" || d == name)
}

fn state_pcs(g: &ir::Graph) -> Vec<usize> {
    let mut pcs = Vec::new();
    for b in g.live_blocks() {
        let blk = g.block(b);
        for &n in &blk.insts {
            let node = g.node(n);
            for f in [node.fs, node.cfs].into_iter().flatten() {
                pcs.push(g.states[f.0 as usize].pc as usize);
            }
        }
        if let Some(f) = blk.term.fs() {
            pcs.push(g.states[f.0 as usize].pc as usize);
        }
    }
    pcs.sort_unstable();
    pcs.dedup();
    pcs
}

pub fn build_graph(fc: &FuncCode, plan: &crate::plan::Plan, sites: &SiteAddrs, osr: Option<usize>, exits: exit_profile::QueryableExitProfile) -> Result<ir::Graph> {
    let name = fc.name.to_string();
    let verify = overture_base::options().ssa_verify;
    let mut g = build::build(fc, plan, sites, osr, exits).map_err(|e| anyhow!(e))?;
    if dump_on("build", &name) {
        eprintln!("{}", ir::print::print(&g, &format!("{name} after build")));
    }
    if verify {
        ir::verify::verify(&g).map_err(|e| anyhow!("verify after build: {e}"))?;
    }
    if overture_base::options().ssa_preheader {
        passes::simplify::preheaders(&mut g);
    }
    passes::simplify::prune_params(&mut g);
    if verify {
        ir::verify::verify(&g).map_err(|e| anyhow!("verify after prune: {e}"))?;
    }
    passes::types::infer(&mut g);
    passes::types::specialize(&mut g);
    passes::types::infer(&mut g);
    dfg::run_phases(&mut g);
    if verify {
        ir::verify::verify(&g).map_err(|e| anyhow!("verify after dfg: {e}"))?;
    }
    passes::types::strip_int_states(&mut g);
    let gvn = overture_base::options().ssa_gvn;
    let cse = |g: &mut ir::Graph| {
        if gvn && overture_base::options().ssa_dfg_cse {
            dfg::cse::run(g);
        } else if gvn {
            passes::gvn::run(g);
        }
    };
    cse(&mut g);
    if overture_base::options().ssa_licm {
        if overture_base::options().ssa_dfg_licm {
            dfg::licm::run(&mut g);
        } else {
            passes::licm::run(&mut g);
        }
        cse(&mut g);
    }
    dfg::run_sinking(&mut g, &sites.fb);
    passes::types::infer(&mut g);
    if passes::types::relax_int_checks(&mut g) {
        passes::types::infer(&mut g);
    }
    if dump_on("types", &name) {
        eprintln!("{}", ir::print::print(&g, &format!("{name} after types")));
    }
    if verify {
        ir::verify::verify(&g).map_err(|e| anyhow!("verify after types: {e}"))?;
    }
    Ok(g)
}

fn define_ssa(
    j: &mut Jit,
    g: &ir::Graph,
    plan: &crate::plan::Plan,
    land: *mut land::Cell,
    ctx_code: Option<usize>,
    ocb: *mut reopt::OptimizedCodeBlock,
    fb: std::sync::Arc<crate::Feedback>,
    remap: Option<&emit::OsrMap>,
) -> Result<FuncId> {
    *j.counter += 1;
    let sig = if g.osr.is_some() { emit::osr_sig(j.cc) } else { emit::fast_sig(j.cc) };
    let id = j.module.declare_function(&format!("ov_ssa_{}", j.counter), Linkage::Local, &sig)?;
    j.ctx.clear();
    if crate::pcmap::enabled() {
        crate::pcmap::start(j.ctx);
    }
    j.ctx.func.signature = sig;
    let frontend = j.frontend;
    let mut lay = lower::Layout::new(plan);
    if let Some(m) = remap {
        let mem = m.mem.iter().map(|&(o, n)| (n, o)).collect();
        let num = m.num.iter().map(|&(k, l)| (l, k)).collect();
        lay.remap = Some((mem, num));
    }
    {
        let b = FunctionBuilder::new(&mut j.ctx.func, j.fbc);
        let mut hrefs = HashMap::default();
        for (name, fid) in j.helpers.iter() {
            hrefs.insert(*name, j.module.declare_func_in_func(*fid, b.func));
        }
        let mut lw = lower::Lower::new(b, g, &lay, hrefs, land as usize, ctx_code, fb);
        lw.ocb = ocb as usize;
        lw.run();
        let exits = std::mem::take(&mut lw.exit_sites);
        lw.b.finalize(frontend);
        unsafe { (*ocb).set_exits(exits) };
    }
    if overture_base::options().dumps("ir") {
        eprintln!("{}", j.ctx.func.display());
    }
    let asm = overture_base::options().ssa_dump.iter().any(|d| d == "asm");
    if asm {
        j.ctx.set_disasm(true);
    }
    crate::absolute_symbols(j.module.isa(), &mut j.ctx.func);
    j.module.define_function(id, j.ctx).map_err(|e| anyhow!("ssa codegen failed: {e:?}"))?;
    if asm {
        if let Some(v) = j.ctx.compiled_code().and_then(|c| c.vcode.as_ref()) {
            eprintln!("{v}");
        }
    }
    if overture_base::options().ssa_dump.iter().any(|d| d == "bin") {
        if let Some(c) = j.ctx.compiled_code() {
            static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let k = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let _ = std::fs::write(format!("ssa_{k}.bin"), c.code_buffer());
        }
    }
    if crate::pcmap::enabled() {
        if let Some(c) = j.ctx.compiled_code() {
            crate::pcmap::record(id, crate::pcmap::unit_of(&j.ctx.func, c));
        }
    }
    j.module.clear_context(j.ctx);
    Ok(id)
}

fn loop_heads(code: &FuncCode) -> Vec<usize> {
    let mut v: Vec<usize> = code
        .ops
        .iter()
        .enumerate()
        .filter_map(|(pc, o)| match o {
            Op::Jump(t) if (*t as usize) <= pc => Some(*t as usize),
            _ => None,
        })
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn register(j: &mut Jit, id: FuncId, owner: usize, pos: &FuncCode, osr: bool) -> usize {
    let start = j.module.get_finalized_function(id) as usize;
    if let Some(unit) = crate::pcmap::take(id) {
        overture_engine::stackmap::register_at(start, unit.size, owner as *const FuncCode, pos as *const FuncCode, osr, overture_engine::stackmap::Table::Owned(unit.rows));
    }
    start
}

pub fn define_landing(j: &mut Jit, fc: &FuncCode, sites: &SiteAddrs, pcs: Vec<usize>, cell: usize) -> Result<FuncId> {
    *j.counter += 1;
    let id = j.module.declare_function(&format!("ov_land_{}", j.counter), Linkage::Local, &emit::landing_sig(j.cc))?;
    let wrapped = Sites::Addrs(sites);
    let ok = crate::define(
        j.module,
        j.ctx,
        j.fbc,
        id,
        j.helpers,
        fc,
        j.cc,
        j.frontend,
        Some(&wrapped),
        &[],
        crate::Mode::Landing { pcs, cell },
    )?;
    if !ok {
        return Err(anyhow!("landing not definable"));
    }
    Ok(id)
}

pub fn place_landing(j: &mut Jit, fc: &FuncCode, sites: &SiteAddrs, owner: usize, pcs: Vec<usize>, cell: usize) -> Result<usize> {
    let land = define_landing(j, fc, sites, pcs, cell)?;
    j.module.finalize_definitions()?;
    Ok(register(j, land, owner, fc, true))
}

fn define_trampoline(j: &mut Jit, landing: FuncId) -> Result<FuncId> {
    *j.counter += 1;
    let id = j.module.declare_function(&format!("ov_lt_{}", j.counter), Linkage::Local, &emit::fast_sig(j.cc))?;
    j.ctx.clear();
    j.ctx.func.signature = emit::fast_sig(j.cc);
    let frontend = j.frontend;
    {
        let mut b = FunctionBuilder::new(&mut j.ctx.func, j.fbc);
        let lref = j.module.declare_func_in_func(landing, b.func);
        let e = b.create_block();
        b.append_block_params_for_function_params(e);
        b.switch_to_block(e);
        let p = b.block_params(e).to_vec();
        let z = b.ins().iconst(types::I64, 0);
        let fresh = b.ins().iconst(types::I32, u32::MAX as i64);
        let c = b.ins().call(lref, &[p[0], p[1], p[2], p[3], p[4], z, z, fresh]);
        let r = b.inst_results(c)[0];
        b.ins().return_(&[r]);
        b.seal_all_blocks();
        b.finalize(frontend);
    }
    crate::absolute_symbols(j.module.isa(), &mut j.ctx.func);
    j.module.define_function(id, j.ctx).map_err(|e| anyhow!("trampoline codegen failed: {e:?}"))?;
    j.module.clear_context(j.ctx);
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
fn compile_b3(g: &ir::Graph, plan: &crate::plan::Plan, fc: &FuncCode, owner: usize, cell: *mut land::Cell, sites: &SiteAddrs, ocb: *mut reopt::OptimizedCodeBlock, osr: bool, remap: Option<&emit::OsrMap>) -> Option<usize> {
    let r = overture_base::crash::guarded(std::panic::AssertUnwindSafe(|| b3lower::compile_jit(g, plan, cell as usize, sites.code_ptr, ocb as usize, remap)));
    let code = match r {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            if overture_base::log::enabled(overture_base::log::Level::Debug, "ssa") {
                overture_base::log::debug("ssa", format_args!("b3 lowering of {} falls back to cranelift: {e}", fc.name.to_string()));
            }
            return None;
        }
        Err(_) => {
            if overture_base::log::enabled(overture_base::log::Level::Debug, "ssa") {
                overture_base::log::debug("ssa", format_args!("b3 lowering of {} panicked, falling back to cranelift", fc.name.to_string()));
            }
            return None;
        }
    };
    unsafe { (*ocb).set_exits(code.exits) };
    if crate::pcmap::enabled() {
        let rows = code.rows.iter().map(|(off, pc)| overture_engine::stackmap::Row { off: *off, pc: *pc }).collect();
        overture_engine::stackmap::register_at(code.start, code.size, owner as *const FuncCode, fc as *const FuncCode, osr, overture_engine::stackmap::Table::Owned(rows));
    }
    reopt::did_compile(code.start, ocb);
    if overture_base::log::enabled(overture_base::log::Level::Debug, "ssa") {
        overture_base::log::debug("ssa", format_args!("compiled {} with b3 at {:#x} size={}", fc.name.to_string(), code.start, code.size));
    }
    Some(code.start)
}

pub fn compile_jit(
    j: &mut Jit,
    fc: &FuncCode,
    sites: &SiteAddrs,
    owner: usize,
    osr: Option<usize>,
    remap: Option<&emit::OsrMap>,
    entry_cell: usize,
) -> Result<usize> {
    let o = overture_base::options();
    if o.ssa_landing_test && !o.ssa_enabled {
        let mut pcs = loop_heads(fc);
        pcs.push(0);
        let land = define_landing(j, fc, sites, pcs, 0)?;
        let tr = define_trampoline(j, land)?;
        j.module.finalize_definitions()?;
        register(j, land, owner, fc, true);
        return Ok(register(j, tr, owner, fc, false));
    }
    let plan = crate::plan::build_with(fc, &sites.hints).ok_or_else(|| anyhow!("no plan"))?;
    if osr.is_some() && entry_cell == 0 && crate::plan::build(fc).is_none_or(|p| p.num_class != plan.num_class) {
        return Err(anyhow!("osr layout mismatch"));
    }
    if plan.env_mode && crate::layout().is_none() {
        return Err(anyhow!("landing not definable"));
    }
    let g = build_graph(fc, &plan, sites, osr, exit_profile::QueryableExitProfile::initialize(owner))?;
    let pcs = state_pcs(&g);
    let key = land::Key { fc: fc as *const FuncCode as usize, num: plan.num_class.clone(), env: plan.env_mode };
    let cell = land::cell(owner, fc as *const FuncCode as usize, sites.clone(), pcs.clone(), key);
    let ocb = reopt::OptimizedCodeBlock::create(owner, osr.is_some(), osr.filter(|_| entry_cell != 0).map(|p| (entry_cell, p as u32)));
    if b3lower::wanted() {
        if let Some(sa) = compile_b3(&g, &plan, fc, owner, cell, sites, ocb, osr.is_some(), remap) {
            return Ok(sa);
        }
    }
    let id = define_ssa(j, &g, &plan, cell, sites.code_ptr, ocb, sites.fb.clone(), remap)?;
    if overture_base::log::enabled(overture_base::log::Level::Debug, "ssa") {
        let live = g.nodes.iter().filter(|n| !n.dead).count();
        overture_base::log::debug(
            "ssa",
            format_args!(
                "compiled {} nodes={} blocks={} exits={}",
                fc.name.to_string(),
                live,
                g.live_blocks().len(),
                pcs.len()
            ),
        );
    }
    j.module.finalize_definitions()?;
    let sa = register(j, id, owner, fc, osr.is_some());
    reopt::did_compile(sa, ocb);
    if overture_base::log::enabled(overture_base::log::Level::Debug, "ssa") {
        let shared = unsafe { (*cell).addr.load(std::sync::atomic::Ordering::Relaxed) };
        overture_base::log::debug("ssa", format_args!("placed {} ssa={sa:#x} landing={shared:#x}", fc.name.to_string()));
    }
    Ok(sa)
}
