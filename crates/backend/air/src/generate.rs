// Ported from JavaScriptCore b3/air/AirGenerate.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::allocate_stack_by_graph_coloring::allocate_stack_by_graph_coloring;
use crate::code::Code;
use crate::eliminate_dead_code::eliminate_dead_code;
use crate::fix_partial_register_stalls::fix_partial_register_stalls;
use crate::generation_context::GenerationContext;
use crate::lower_entry_switch::lower_entry_switch;
use crate::lower_stack_args::lower_stack_args;
use crate::masm::{Jump, Label, MacroAssembler};
use crate::opcode::Opcode;
use crate::optimize_block_order::optimize_block_order;
use crate::report_used_registers::report_used_registers;
use crate::simplify_cfg::simplify_cfg;
use crate::validate::validate;
use crate::duplicate_returns::duplicate_returns;
use crate::fold_traps_into_accesses::fold_traps_into_accesses;
use crate::forward_register_copies::forward_register_copies;
use crate::hoist_common_moves::hoist_common_moves;
use crate::log_register_pressure::log_register_pressure;
use crate::merge_identical_blocks::merge_identical_blocks;
use crate::optimize_block_order::{move_blocks_without_successors_to_end, route_rare_branches_through_jumps};
use crate::release_dead_values::release_dead_values;
use crate::resequence_moves_before_patches::resequence_moves_before_patches;
use crate::reuse_condition_flags::reuse_condition_flags;
use crate::split_live_ranges_around_frame::split_live_ranges_around_frame;
use std::cell::Cell;
use std::rc::Rc;

pub type RegisterAllocator = fn(&mut Code);

pub struct PipelineOptions {
    pub opt_level: u32,
    pub validate_each_phase: bool,
    pub allocate_registers: Option<RegisterAllocator>,
    pub lower_after_reg_alloc: Option<RegisterAllocator>,
    pub fix_obvious_spills: Option<RegisterAllocator>,
}

impl Default for PipelineOptions {
    fn default() -> Self {
        PipelineOptions {
            opt_level: 2,
            validate_each_phase: cfg!(debug_assertions),
            allocate_registers: Some(crate::allocate_registers_by_greedy::allocate_registers_by_greedy),
            lower_after_reg_alloc: Some(crate::lower_after_reg_alloc::lower_after_reg_alloc),
            fix_obvious_spills: Some(crate::fix_obvious_spills::fix_obvious_spills),
        }
    }
}

fn begin(code: &mut Code, options: &PipelineOptions) {
    code.reset_reachability();
    if options.validate_each_phase {
        validate(code);
    }
}

fn run_phase(code: &mut Code, options: &PipelineOptions, phase: impl FnOnce(&mut Code)) {
    phase(code);
    if options.validate_each_phase {
        validate(code);
    }
}

pub fn prepare_for_generation(code: &mut Code, options: &PipelineOptions) {
    begin(code, options);
    if options.opt_level == 0 {
        if let Some(f) = options.lower_after_reg_alloc {
            run_phase(code, options, f);
        }
        run_phase(code, options, |c| {
            lower_entry_switch(c);
        });
        run_phase(code, options, optimize_block_order);
        let mut g = Box::new(crate::allocate_registers_and_stack_and_generate_code::GenerateAndAllocateRegisters::new(code));
        g.prepare_for_generation(code);
        code.set_generate_and_allocate_registers(g);
        return;
    }
    let policy = code.policy().clone();
    let emits_frame = policy.frame.emits_frame;
    assert!(!emits_frame, "planFrame is not ported");
    run_phase(code, options, |c| {
        simplify_cfg(c);
    });
    run_phase(code, options, |c| {
        eliminate_dead_code(c);
    });
    if policy.peepholes.trap_reach != 0 {
        run_phase(code, options, |c| {
            fold_traps_into_accesses(c);
        });
    }
    if policy.layout.moves_blocks_without_successors_to_end {
        run_phase(code, options, move_blocks_without_successors_to_end);
    }
    if emits_frame && policy.splitting.splits_around_frame {
        run_phase(code, options, |c| {
            split_live_ranges_around_frame(c);
        });
    }
    let allocate = options.allocate_registers.expect("no register allocator for optimizing tiers");
    run_phase(code, options, allocate);
    if code.proc().log_air_register_pressure() {
        log_register_pressure(code);
    }
    if let Some(f) = options.lower_after_reg_alloc {
        run_phase(code, options, f);
    }
    if let Some(f) = options.fix_obvious_spills {
        run_phase(code, options, f);
    }
    let mut coloring = None;
    run_phase(code, options, |c| {
        coloring = Some(allocate_stack_by_graph_coloring(c));
    });
    let coloring = coloring.unwrap();
    if code.proc().releases_dead_values() {
        run_phase(code, options, |c| release_dead_values(c, &coloring));
    }
    drop(coloring);
    run_phase(code, options, lower_stack_args);
    run_phase(code, options, |c| {
        simplify_cfg(c);
    });
    if policy.peepholes.hoists_common_moves {
        let mut changed = false;
        run_phase(code, options, |c| {
            changed = hoist_common_moves(c);
        });
        if changed {
            run_phase(code, options, |c| {
                simplify_cfg(c);
            });
        }
    }
    let mut cfg_may_have_changed = false;
    if code.needs_used_registers() {
        if policy.peepholes.forwards_register_copies {
            run_phase(code, options, forward_register_copies);
        }
        run_phase(code, options, |c| {
            cfg_may_have_changed |= report_used_registers(c);
        });
    }
    run_phase(code, options, fix_partial_register_stalls);
    run_phase(code, options, |c| {
        cfg_may_have_changed |= lower_entry_switch(c);
    });
    if cfg_may_have_changed {
        run_phase(code, options, |c| {
            simplify_cfg(c);
        });
    }
    run_phase(code, options, optimize_block_order);
    if policy.peepholes.resequences_moves_before_patches {
        run_phase(code, options, |c| {
            resequence_moves_before_patches(c);
        });
    }
    if policy.layout.merges_identical_blocks {
        run_phase(code, options, |c| {
            merge_identical_blocks(c);
        });
    }
    if policy.layout.duplicates_returns {
        run_phase(code, options, |c| {
            duplicate_returns(c);
        });
    }
    if cfg!(target_arch = "x86_64") && policy.layout.places_rare_blocks_in_gaps {
        run_phase(code, options, route_rare_branches_through_jumps);
    }
    if policy.peepholes.reuses_condition_flags {
        run_phase(code, options, |c| {
            reuse_condition_flags(c);
        });
    }
}

pub fn generate_with_already_allocated_registers(code: &mut Code, jit: &mut dyn MacroAssembler) {
    code.set_last_phase_name("generate");
    let mut context = GenerationContext::new(code);
    context.block_labels = (0..code.size()).map(|_| Some(Rc::new(Cell::new(Label::default())))).collect();
    let mut block_jumps: Vec<Vec<Jump>> = vec![Vec::new(); code.size()];

    let link = |jit: &mut dyn MacroAssembler,
                context: &GenerationContext,
                block_jumps: &mut Vec<Vec<Jump>>,
                jump: Jump,
                target_index: usize| {
        let label = context.block_labels[target_index].as_ref().unwrap().get();
        if label.is_set() {
            jit.link_jump_to(jump, label);
            return;
        }
        block_jumps[target_index].push(jump);
    };

    let blocks = code.blocks();
    for &b in &blocks {
        let block = code.block(b);
        let bi = block.index() as usize;
        context.current_block = Some(b);
        context.index_in_block = usize::MAX;
        let label = jit.label();
        context.block_labels[bi].as_ref().unwrap().set(label);
        for jump in std::mem::take(&mut block_jumps[bi]) {
            jit.link_jump_to(jump, label);
        }

        if let Some(entry) = code.entrypoint_index(b) {
            let generator = code.prologue_generator_for_entrypoint(entry);
            generator(jit, &mut context);
        }

        let size = block.size();
        for i in 0..size {
            context.index_in_block = i;
            let inst = block.at(i);
            if i == size - 1 && inst.kind.opcode == Opcode::Jump {
                break;
            }
            if crate::opcode::is_return(inst.kind.opcode) {
                code.emit_epilogue(jit);
                continue;
            }
            let jump = inst.generate(jit, &mut context);
            if i == size - 1 && jump.is_set() {
                match block.num_successors() {
                    1 => {
                        let t = code.block(block.successor_block(0)).index() as usize;
                        link(jit, &context, &mut block_jumps, jump, t);
                    }
                    2 => {
                        let t = code.block(block.successor_block(0)).index() as usize;
                        link(jit, &context, &mut block_jumps, jump, t);
                        let s1 = block.successor_block(1);
                        if code.find_next_block(b) != Some(s1) {
                            let j = jit.jump();
                            let t = code.block(s1).index() as usize;
                            link(jit, &context, &mut block_jumps, j, t);
                        }
                    }
                    _ => unreachable!("branch with unexpected successor count"),
                }
            }
        }

        if size > 0 && block.last().kind.opcode == Opcode::Jump {
            let target = block.successor_block(0);
            if code.find_next_block(b) != Some(target) {
                let j = jit.jump();
                let t = code.block(target).index() as usize;
                link(jit, &context, &mut block_jumps, j, t);
            }
        }
    }

    context.current_block = None;
    context.index_in_block = usize::MAX;
    let mut i = 0;
    while i < context.late_paths.len() {
        let (_, path) = &mut context.late_paths[i];
        if let Some(f) = path.take() {
            f(jit, &mut context);
        }
        i += 1;
    }

    let labels: Vec<Label> =
        code.entrypoints().iter().map(|e| context.block_labels[code.block(e.block).index() as usize].as_ref().unwrap().get()).collect();
    code.set_entrypoint_labels(labels);
    code.set_frame_ranges(std::mem::take(&mut context.frame_ranges));
}

pub fn generate(code: &mut Code, jit: &mut dyn MacroAssembler) {
    if let Some(mut g) = code.take_generate_and_allocate_registers() {
        g.generate(code, jit);
        return;
    }
    generate_with_already_allocated_registers(code, jit);
}
