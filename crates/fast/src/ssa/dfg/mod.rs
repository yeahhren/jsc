pub mod backwards_propagation;
pub mod cfg_simplification;
pub mod constant_folding;
pub mod cse;
pub mod integer_check_combining;
pub mod integer_range_optimization;
pub mod licm;
pub mod object_allocation_sinking;
pub mod strength_reduction;
pub mod type_check_hoisting;

use super::ir::Graph;
use super::passes;

pub fn run_phases(g: &mut Graph) {
    let o = overture_base::options();
    if o.ssa_dfg_strength_reduction && strength_reduction::run(g) {
        passes::types::infer(g);
    }
    if o.ssa_dfg_constant_folding && constant_folding::run(g) {
        if o.ssa_dfg_strength_reduction {
            strength_reduction::run(g);
        }
        passes::simplify::prune_params(g);
        passes::types::infer(g);
    }
    if o.ssa_dfg_cfg_simplification && cfg_simplification::run(g) {
        passes::simplify::prune_params(g);
        passes::types::infer(g);
    }
    if o.ssa_dfg_type_check_hoisting && type_check_hoisting::run(g) {
        passes::simplify::prune_params(g);
        passes::types::infer(g);
    }
}

pub fn run_sinking(g: &mut Graph, fb: &crate::Feedback) {
    if overture_base::options().ssa_dfg_sink && object_allocation_sinking::run(g, fb) {
        passes::simplify::prune_params(g);
    }
}
