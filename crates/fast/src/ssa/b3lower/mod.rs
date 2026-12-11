// Ported from JavaScriptCore ftl/FTLLowerDFGToB3.cpp, ftl/FTLCompile.cpp and ftl/FTLState.cpp, BSD-2-Clause, Copyright Apple Inc.
pub mod abstract_heap;
pub mod exit;
pub mod lower;
pub mod output;
pub mod value_range;

#[cfg(test)]
mod tests;

use crate::ssa::exit_profile::ExitKind;
use crate::ssa::ir::Graph;
use crate::ssa::lower::Layout;
use abstract_heap::AbstractHeapRepository;
use lower::{LowerDfgToB3, Unsupported};
use output::Output;
use overture_b3::Procedure;

pub fn wanted() -> bool {
    cfg!(feature = "b3-host") && overture_base::options().ssa_backend == "b3"
}

pub fn lower_into(proc: &mut Procedure, g: &Graph, lay: &Layout, landing: usize, ctx_code: Option<usize>, ocb: usize) -> Result<Vec<(u32, ExitKind)>, Unsupported> {
    let layout = crate::layout();
    let heaps = AbstractHeapRepository::new(layout.as_ref());
    let out = Output::new(proc, heaps);
    let mut lowering = LowerDfgToB3::new(out, g, lay, landing, ctx_code, ocb);
    lowering.lower()?;
    Ok(std::mem::take(&mut lowering.exit_sites))
}

pub struct Compiled {
    pub start: usize,
    pub size: usize,
    pub rows: Vec<(u32, u32)>,
    pub exits: Vec<(u32, ExitKind)>,
}

pub fn compile_jit(g: &Graph, plan: &crate::plan::Plan, landing: usize, ctx_code: Option<usize>, ocb: usize, remap: Option<&crate::emit::OsrMap>) -> anyhow::Result<Compiled> {
    use crate::b3emit::backend::{Session, Target};
    use crate::b3emit::define::{compile_jit as generate, Built};
    lower::can_compile(g).map_err(|e| anyhow::anyhow!(e.0))?;
    let mut lay = Layout::new(plan);
    if let Some(m) = remap {
        let mem = m.mem.iter().map(|&(o, n)| (n, o)).collect();
        let num = m.num.iter().map(|&(k, l)| (l, k)).collect();
        lay.remap = Some((mem, num));
    }
    let mut session = Session::new(Target::Jit);
    let exits = lower_into(&mut session.proc, g, &lay, landing, ctx_code, ocb).map_err(|e| anyhow::anyhow!(e.0))?;
    if overture_base::options().ssa_verify {
        overture_b3::validate::validate_result(&session.proc).map_err(|e| anyhow::anyhow!("b3 validation failed: {e}"))?;
    }
    let code = generate(Built { session, ok: true })?;
    Ok(Compiled { start: code.start, size: code.size, rows: code.rows, exits })
}
