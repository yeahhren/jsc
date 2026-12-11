// Ported from JavaScriptCore b3/B3Generate.cpp, BSD-2-Clause, Copyright Apple Inc.

pub mod break_critical_edges;
pub mod canonicalize_pre_post_increments;
pub mod duplicate_tails;
pub mod eliminate_common_subexpressions;
pub mod eliminate_dead_code;
pub mod egraph;
pub mod fix_ssa;
pub mod fold_path_constants;
pub mod hoist_loop_invariant_values;
pub mod infer_switches;
pub mod legalize_memory_offsets;
pub mod lower_macros;
pub mod lower_macros_after_optimizations;
pub mod lower_relocatable_values;
pub mod move_constants;
pub mod optimize_associative_expression_trees;
pub mod pure_cse;
pub mod reduce_strength;

pub use break_critical_edges::{break_critical_edges, estimate_static_execution_counts};
pub use canonicalize_pre_post_increments::canonicalize_pre_post_increments;
pub use duplicate_tails::duplicate_tails;
pub use eliminate_common_subexpressions::eliminate_common_subexpressions;
pub use egraph::{egraph_rule_names, rewrite_with_egraph};
pub use eliminate_dead_code::eliminate_dead_code;
pub use fix_ssa::{demote_values, fix_ssa};
pub use fold_path_constants::fold_path_constants;
pub use hoist_loop_invariant_values::{ensure_loop_pre_headers, hoist_loop_invariant_values};
pub use infer_switches::infer_switches;
pub use legalize_memory_offsets::legalize_memory_offsets;
pub use lower_macros::lower_macros;
pub use lower_macros_after_optimizations::lower_macros_after_optimizations;
pub use lower_relocatable_values::lower_relocatable_values;
pub use move_constants::move_constants;
pub use optimize_associative_expression_trees::optimize_associative_expression_trees;
pub use pure_cse::{pure_cse, PureCSE};
pub use reduce_strength::{reduce_strength, reduce_strength_pass, ReduceStrengthPass};

use crate::procedure::Procedure;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
enum Cleanup {
    FixSSA = 1 << 0,
    FoldPathConstants = 1 << 1,
    EliminateDeadCode = 1 << 3,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Cleanups(u8);

impl Cleanups {
    const NONE: Cleanups = Cleanups(0);
    fn of(cleanups: &[Cleanup]) -> Cleanups {
        Cleanups(cleanups.iter().fold(0, |acc, &c| acc | c as u8))
    }
    fn contains(self, cleanup: Cleanup) -> bool {
        self.0 & cleanup as u8 != 0
    }
    fn is_empty(self) -> bool {
        self.0 == 0
    }
}

#[derive(Default)]
struct PipelineState {
    pending_cleanups: Cleanups,
}

struct Step {
    name: &'static str,
    is_enabled: fn(&Procedure, &PipelineState) -> bool,
    run: fn(&mut Procedure, &mut PipelineState) -> Cleanups,
}

fn always(_: &Procedure, _: &PipelineState) -> bool {
    true
}

fn hoists_invariant_values(proc: &Procedure) -> bool {
    proc.policy().hoists_loop_invariant_values
}

fn should_validate_ir(proc: &Procedure) -> bool {
    proc.policy().validates_after_each_phase
}

const STEPS: &[Step] = &[
    Step {
        name: "reduceStrength",
        is_enabled: |p, _| p.opt_level() >= 1,
        run: |p, _| {
            reduce_strength_pass(p, ReduceStrengthPass::Initial);
            Cleanups::NONE
        },
    },
    Step {
        name: "hoistLoopInvariantValues",
        is_enabled: |p, _| p.opt_level() >= 2 && hoists_invariant_values(p),
        run: |p, _| {
            hoist_loop_invariant_values(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "eliminateCommonSubexpressions",
        is_enabled: |p, _| p.opt_level() >= 2 && p.policy().eliminates_common_subexpressions,
        run: |p, _| {
            eliminate_common_subexpressions(p);
            Cleanups::of(&[Cleanup::EliminateDeadCode])
        },
    },
    Step {
        name: "inferSwitches",
        is_enabled: |p, _| p.opt_level() >= 2 && !p.is_wasm(),
        run: |p, _| {
            infer_switches(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "duplicateTails",
        is_enabled: |p, _| p.opt_level() >= 2 && p.policy().duplicates_tails,
        run: |p, _| {
            duplicate_tails(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "fixSSA",
        is_enabled: always,
        run: |p, _| {
            fix_ssa(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "foldPathConstants",
        is_enabled: |p, _| p.opt_level() >= 2,
        run: |p, _| {
            fold_path_constants(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "lowerMacros",
        is_enabled: always,
        run: |p, _| {
            lower_macros(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "optimizeAssociativeExpressionTrees",
        is_enabled: |p, _| p.opt_level() >= 2,
        run: |p, _| {
            optimize_associative_expression_trees(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "reduceStrength",
        is_enabled: |p, _| p.opt_level() >= 2,
        run: |p, _| {
            reduce_strength_pass(p, ReduceStrengthPass::Final);
            Cleanups::NONE
        },
    },
    Step {
        name: "rewriteWithEGraph",
        is_enabled: |p, _| p.opt_level() >= 2 && p.policy().rewrites_with_egraph,
        run: |p, _| {
            if rewrite_with_egraph(p) {
                Cleanups::of(&[Cleanup::EliminateDeadCode])
            } else {
                Cleanups::NONE
            }
        },
    },
    Step {
        name: "lowerMacrosAfterOptimizations",
        is_enabled: always,
        run: |p, _| {
            lower_macros_after_optimizations(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "lowerRelocatableValues",
        is_enabled: always,
        run: |p, _| {
            lower_relocatable_values(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "legalizeMemoryOffsets",
        is_enabled: always,
        run: |p, _| {
            legalize_memory_offsets(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "moveConstants",
        is_enabled: always,
        run: |p, _| {
            move_constants(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "lowerRelocatableValues",
        is_enabled: |p, _| !p.data_sections().is_empty(),
        run: |p, _| {
            lower_relocatable_values(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "legalizeMemoryOffsets",
        is_enabled: always,
        run: |p, _| {
            legalize_memory_offsets(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "eliminateDeadCode",
        is_enabled: always,
        run: |p, _| {
            eliminate_dead_code(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "canonicalizePrePostIncrements",
        is_enabled: |p, _| p.opt_level() >= 2 && p.policy().canonicalizes_increments,
        run: |p, _| {
            canonicalize_pre_post_increments(p);
            Cleanups::NONE
        },
    },
    Step {
        name: "validate",
        is_enabled: |p, _| should_validate_ir(p),
        run: |p, _| {
            crate::validate::validate(p);
            Cleanups::NONE
        },
    },
];

fn run_cleanups(proc: &mut Procedure, state: &mut PipelineState) {
    const CLEANUP_PASSES: &[(Cleanup, fn(&mut Procedure))] = &[
        (Cleanup::FixSSA, |p| {
            fix_ssa(p);
        }),
        (Cleanup::FoldPathConstants, |p| {
            fold_path_constants(p);
        }),
        (Cleanup::EliminateDeadCode, |p| {
            eliminate_dead_code(p);
        }),
    ];
    for &(cleanup, run) in CLEANUP_PASSES {
        if state.pending_cleanups.contains(cleanup) && proc.report().failure.is_none() {
            run(proc);
        }
    }
    state.pending_cleanups = Cleanups::NONE;
}

pub fn run_steps(proc: &mut Procedure, mut observer: Option<&mut dyn FnMut(&Procedure, &'static str)>) {
    let mut state = PipelineState::default();
    for step in STEPS {
        let did_run_step = proc.report().failure.is_none() && (step.is_enabled)(proc, &state);
        if !did_run_step {
            continue;
        }
        state.pending_cleanups = overture_air::timing::time(step.name, || (step.run)(proc, &mut state));
        if !state.pending_cleanups.is_empty() {
            overture_air::timing::time("cleanups", || run_cleanups(proc, &mut state));
        }
        if let Some(observer) = observer.as_mut() {
            observer(proc, step.name);
        }
    }
}

pub fn list_enabled_steps(proc: &Procedure) -> Vec<&'static str> {
    let state = PipelineState::default();
    STEPS.iter().filter(|step| (step.is_enabled)(proc, &state)).map(|step| step.name).collect()
}

pub fn optimize(proc: &mut Procedure) -> bool {
    run_steps(proc, None);
    proc.report().failure.is_none()
}
