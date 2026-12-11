// Ported from JavaScriptCore b3/B3Generate.cpp, BSD-2-Clause, Copyright Apple Inc.

pub mod break_critical_edges;
pub mod duplicate_tails;
pub mod fix_ssa;
pub mod hoist_loop_invariant_values;
pub mod infer_switches;
pub mod eliminate_common_subexpressions;
pub mod eliminate_dead_code;
pub mod lower_macros;
pub mod lower_macros_after_optimizations;
pub mod lower_relocatable_values;
pub mod move_constants;
pub mod optimize_associative_expression_trees;
pub mod pure_cse;
pub mod reduce_strength;

pub use break_critical_edges::{break_critical_edges, estimate_static_execution_counts};
pub use duplicate_tails::duplicate_tails;
pub use eliminate_common_subexpressions::eliminate_common_subexpressions;
pub use eliminate_dead_code::eliminate_dead_code;
pub use fix_ssa::{demote_values, fix_ssa};
pub use hoist_loop_invariant_values::{ensure_loop_pre_headers, hoist_loop_invariant_values};
pub use lower_macros::lower_macros;
pub use lower_macros_after_optimizations::lower_macros_after_optimizations;
pub use lower_relocatable_values::lower_relocatable_values;
pub use infer_switches::infer_switches;
pub use move_constants::move_constants;
pub use optimize_associative_expression_trees::optimize_associative_expression_trees;
pub use pure_cse::{legalize_memory_offsets, pure_cse, PureCSE};
pub use reduce_strength::{reduce_strength, reduce_strength_pass, ReduceStrengthPass};

use crate::procedure::Procedure;

fn after_phase(proc: &Procedure) -> bool {
    if proc.policy().validates_after_each_phase {
        crate::validate::validate(proc);
    }
    proc.report().failure.is_none()
}

pub fn optimize(proc: &mut Procedure) -> bool {
    let opt_level = proc.opt_level();
    if proc.policy().validates_after_each_phase {
        crate::validate::validate(proc);
    }
    if opt_level >= 1 {
        reduce_strength_pass(proc, ReduceStrengthPass::Initial);
        if !after_phase(proc) {
            return false;
        }
    }
    if opt_level >= 2 {
        hoist_loop_invariant_values(proc);
        if !after_phase(proc) {
            return false;
        }
        pure_cse(proc);
        if !after_phase(proc) {
            return false;
        }
        infer_switches(proc);
        if !after_phase(proc) {
            return false;
        }
        if proc.policy().duplicates_tails {
            duplicate_tails(proc);
            if !after_phase(proc) {
                return false;
            }
        }
    }
    fix_ssa(proc);
    if !after_phase(proc) {
        return false;
    }
    if opt_level >= 2 {
        optimize_associative_expression_trees(proc);
        if !after_phase(proc) {
            return false;
        }
        reduce_strength_pass(proc, ReduceStrengthPass::Final);
        if !after_phase(proc) {
            return false;
        }
    }
    lower_relocatable_values(proc);
    if !after_phase(proc) {
        return false;
    }
    legalize_memory_offsets(proc);
    move_constants(proc);
    if !after_phase(proc) {
        return false;
    }
    if !proc.data_sections().is_empty() {
        lower_relocatable_values(proc);
        if !after_phase(proc) {
            return false;
        }
    }
    legalize_memory_offsets(proc);
    eliminate_dead_code(proc);
    after_phase(proc)
}
