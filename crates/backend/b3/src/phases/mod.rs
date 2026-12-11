// Ported from JavaScriptCore b3/B3Generate.cpp, BSD-2-Clause, Copyright Apple Inc.

pub mod break_critical_edges;
pub mod duplicate_tails;
pub mod fix_ssa;
pub mod hoist_loop_invariant_values;
pub mod eliminate_dead_code;
pub mod lower_relocatable_values;
pub mod move_constants;
pub mod pure_cse;
pub mod reduce_strength;

pub use break_critical_edges::{break_critical_edges, estimate_static_execution_counts};
pub use duplicate_tails::duplicate_tails;
pub use eliminate_dead_code::eliminate_dead_code;
pub use fix_ssa::{demote_values, fix_ssa};
pub use hoist_loop_invariant_values::{ensure_loop_pre_headers, hoist_loop_invariant_values};
pub use lower_relocatable_values::lower_relocatable_values;
pub use move_constants::move_constants;
pub use pure_cse::{legalize_memory_offsets, pure_cse, PureCSE};
pub use reduce_strength::{reduce_strength, reduce_strength_pass, ReduceStrengthPass};
