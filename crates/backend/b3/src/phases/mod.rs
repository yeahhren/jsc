// Ported from JavaScriptCore b3/B3Generate.cpp, BSD-2-Clause, Copyright Apple Inc.

pub mod break_critical_edges;
pub mod eliminate_dead_code;
pub mod lower_relocatable_values;
pub mod move_constants;
pub mod pure_cse;

pub use break_critical_edges::{break_critical_edges, estimate_static_execution_counts};
pub use eliminate_dead_code::eliminate_dead_code;
pub use lower_relocatable_values::lower_relocatable_values;
pub use move_constants::move_constants;
pub use pure_cse::{legalize_memory_offsets, pure_cse, PureCSE};
