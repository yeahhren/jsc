use crate::SiteAddrs;
use anyhow::{anyhow, Result};
use overture_engine::bytecode::FuncCode;

pub mod r6lower;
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

pub fn place_landing(fc: &FuncCode, sites: &SiteAddrs, owner: usize, pcs: Vec<usize>, cell: usize) -> Result<usize> {
    use crate::r6emit::backend::Target;
    use crate::r6emit::define as b3;
    let wrapped = b3::Sites::Addrs(sites);
    let built = b3::define(Target::Jit, fc, Some(&wrapped), &[], b3::Mode::Landing { pcs, cell })?.ok_or_else(|| anyhow!("landing not definable"))?;
    let code = b3::compile_jit(built)?;
    overture_engine::stackmap::name_code(code.start, code.size, format!("landing {}", fc.name.to_string()));
    if crate::pcmap::enabled() {
        let rows = code.rows.iter().map(|(off, pc)| overture_engine::stackmap::Row { off: *off, pc: *pc }).collect();
        overture_engine::stackmap::register_at(code.start, code.size, owner as *const FuncCode, fc as *const FuncCode, true, overture_engine::stackmap::Table::Owned(rows));
    }
    Ok(code.start)
}

#[allow(clippy::too_many_arguments)]
fn compile_b3(g: &ir::Graph, plan: &crate::plan::Plan, fc: &FuncCode, owner: usize, cell: *mut land::Cell, sites: &SiteAddrs, ocb: *mut reopt::OptimizedCodeBlock, osr: bool, remap: Option<&crate::r6emit::OsrMap>) -> Option<usize> {
    let r = overture_base::crash::guarded(std::panic::AssertUnwindSafe(|| r6lower::compile_jit(g, plan, cell as usize, sites.code_ptr, ocb as usize, remap)));
    let code = match r {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            if overture_base::log::enabled(overture_base::log::Level::Debug, "ssa") {
                overture_base::log::debug("ssa", format_args!("b3 lowering of {} failed: {e}", fc.name.to_string()));
            }
            return None;
        }
        Err(_) => {
            if overture_base::log::enabled(overture_base::log::Level::Debug, "ssa") {
                overture_base::log::debug("ssa", format_args!("b3 lowering of {} panicked", fc.name.to_string()));
            }
            return None;
        }
    };
    unsafe { (*ocb).set_exits(code.exits) };
    overture_engine::stackmap::name_code(code.start, code.size, format!("ssa {}", fc.name.to_string()));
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

pub fn compile_jit(fc: &FuncCode, sites: &SiteAddrs, owner: usize, osr: Option<usize>, remap: Option<&crate::r6emit::OsrMap>, entry_cell: usize) -> Result<usize> {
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
    let cell = land::cell(owner, fc as *const FuncCode as usize, sites.clone(), pcs, key);
    let ocb = reopt::OptimizedCodeBlock::create(owner, osr.is_some(), osr.filter(|_| entry_cell != 0).map(|p| (entry_cell, p as u32)));
    let start = compile_b3(&g, &plan, fc, owner, cell, sites, ocb, osr.is_some(), remap).ok_or_else(|| anyhow!("b3 lowering failed"))?;
    crate::tier::compile_landing(unsafe { &*cell });
    Ok(start)
}
