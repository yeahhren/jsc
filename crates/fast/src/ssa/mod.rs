use crate::{emit, SiteAddrs, Sites};
use anyhow::{anyhow, Result};
use cranelift_codegen::ir::{types, InstBuilder};
use cranelift_codegen::isa::{CallConv, TargetFrontendConfig};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_jit::JITModule;
use cranelift_module::{FuncId, Linkage, Module};
use overture_engine::bytecode::{FuncCode, Op};
use std::collections::HashMap;

pub struct Jit<'a> {
    pub module: &'a mut JITModule,
    pub ctx: &'a mut Context,
    pub fbc: &'a mut FunctionBuilderContext,
    pub helpers: &'a HashMap<&'static str, FuncId>,
    pub cc: CallConv,
    pub frontend: TargetFrontendConfig,
    pub counter: &'a mut usize,
}

pub fn wanted(code: &FuncCode) -> bool {
    let o = overture_base::options();
    if !(o.ssa_enabled || o.ssa_landing_test) {
        return false;
    }
    o.ssa_only.is_empty() || o.ssa_only.iter().any(|n| *n == code.name.to_string())
}

fn loop_heads(code: &FuncCode) -> Vec<usize> {
    let mut v: Vec<usize> = code.ops.iter().enumerate().filter_map(|(pc, o)| match o {
        Op::Jump(t) if (*t as usize) <= pc => Some(*t as usize),
        _ => None,
    }).collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn register(j: &mut Jit, id: FuncId, owner: usize, osr: bool, outer: Option<&[u32]>) -> usize {
    let start = j.module.get_finalized_function(id) as usize;
    if let Some(mut unit) = crate::pcmap::take(id) {
        if let Some(outer) = outer {
            for r in unit.rows.iter_mut() {
                r.pc = outer.get(r.pc as usize).copied().unwrap_or(r.pc);
            }
        }
        overture_engine::stackmap::register(start, unit.size, owner as *const FuncCode, osr, overture_engine::stackmap::Table::Owned(unit.rows));
    }
    start
}

pub fn define_landing(j: &mut Jit, fc: &FuncCode, sites: &SiteAddrs, pcs: Vec<usize>) -> Result<FuncId> {
    *j.counter += 1;
    let id = j.module.declare_function(&format!("ov_land_{}", j.counter), Linkage::Local, &emit::landing_sig(j.cc))?;
    let wrapped = Sites::Addrs(sites);
    let ok = crate::define(j.module, j.ctx, j.fbc, id, j.helpers, fc, j.cc, j.frontend, Some(&wrapped), &[], crate::Mode::Landing { pcs })?;
    if !ok {
        return Err(anyhow!("landing not definable"));
    }
    Ok(id)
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

pub fn compile_jit(j: &mut Jit, fc: &FuncCode, sites: &SiteAddrs, owner: usize, outer: Option<&[u32]>) -> Result<usize> {
    let o = overture_base::options();
    if o.ssa_landing_test && !o.ssa_enabled {
        let mut pcs = loop_heads(fc);
        pcs.push(0);
        let land = define_landing(j, fc, sites, pcs)?;
        let tr = define_trampoline(j, land)?;
        j.module.finalize_definitions()?;
        register(j, land, owner, true, outer);
        return Ok(register(j, tr, owner, false, outer));
    }
    Err(anyhow!("ssa tier not available"))
}
