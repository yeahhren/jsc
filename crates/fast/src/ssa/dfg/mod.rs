pub mod backwards_propagation;
pub mod cfg_simplification;
pub mod constant_folding;
pub mod cse;
pub mod integer_check_combining;
pub mod integer_range_optimization;
pub mod licm;
pub mod strength_reduction;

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
}
