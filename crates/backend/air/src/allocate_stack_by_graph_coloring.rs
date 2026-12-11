// Ported from JavaScriptCore b3/air/AirAllocateStackByGraphColoring.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_any_def, is_any_use, is_early_def, is_late_def};
use crate::code::Code;
use crate::inst::Inst;
use crate::liveness::Liveness;
use crate::stack_allocation::{allocate_and_get_escaped_stack_slots_without_changing_frame_size, assign, update_frame_size_based_on_stack_slots};
use crate::stack_slot::StackSlotId;
use std::collections::HashSet;

pub fn allocate_stack_by_graph_coloring(code: &mut Code) {
    code.set_last_phase_name("allocateStackByGraphColoring");
    code.set_frame_size(crate::code::stack_adjustment_for_alignment());
    let assigned_escaped = allocate_and_get_escaped_stack_slots_without_changing_frame_size(code);

    let num_slots = code.stack_slots().len();
    let mut interference: Vec<HashSet<u32>> = vec![HashSet::new(); num_slots];
    let liveness = Liveness::stack_slot(code);
    let is_unlocked = |code: &Code, s: u32| !code.stack_slot(StackSlotId(s)).is_locked();

    for b in code.blocks() {
        let mut local = liveness.local_calc(code, b);
        let mut kills: Vec<usize> = Vec::new();
        let size = code.block(b).size();
        for inst_index in (0..size).rev() {
            let inst = code.block(b).at(inst_index);
            if !inst.has_non_arg_effects() {
                let mut ok = true;
                let mut any_dead_def = false;
                inst.for_each_arg_ref(|arg, role, _, _| {
                    if !is_any_def(role) {
                        return;
                    }
                    if !arg.is_stack() {
                        ok = false;
                        return;
                    }
                    let s = arg.stack_slot().0;
                    if !is_unlocked(code, s) || local.is_live(s) {
                        ok = false;
                    } else {
                        any_dead_def = true;
                    }
                });
                if ok && any_dead_def {
                    kills.push(inst_index);
                    local.execute(inst_index);
                    continue;
                }
            }
            let live: Vec<u32> = local.live().to_vec();
            let mut add_edges = |defs: &[u32]| {
                for &d in defs {
                    if !is_unlocked(code, d) {
                        continue;
                    }
                    for &l in &live {
                        if l != d && is_unlocked(code, l) {
                            interference[d as usize].insert(l);
                            interference[l as usize].insert(d);
                        }
                    }
                }
            };
            let mut defs: Vec<u32> = Vec::new();
            inst.for_each_arg_ref(|arg, role, _, _| {
                if arg.is_stack() && (is_late_def(role) || is_early_def(role)) {
                    defs.push(arg.stack_slot().0);
                }
            });
            add_edges(&defs);
            let mut touched: Vec<u32> = Vec::new();
            inst.for_each_arg_ref(|arg, role, _, _| {
                if arg.is_stack() && (is_any_use(role) || is_any_def(role)) {
                    touched.push(arg.stack_slot().0);
                }
            });
            for i in 0..touched.len() {
                for j in 0..touched.len() {
                    if touched[i] != touched[j] && is_unlocked(code, touched[i]) && is_unlocked(code, touched[j]) {
                        interference[touched[i] as usize].insert(touched[j]);
                    }
                }
            }
            local.execute(inst_index);
        }
        if !kills.is_empty() {
            let block = code.block_mut(b);
            for i in kills {
                block.insts[i] = Inst::default();
            }
            block.insts.retain(|i| i.is_set());
        }
    }

    let escaped: Vec<(isize, u32)> = assigned_escaped
        .iter()
        .map(|&s| (code.stack_slot(s).offset_from_fp(), code.stack_slot(s).byte_size()))
        .collect();
    let mut used = vec![false; num_slots];
    for b in code.blocks() {
        for inst in &code.block(b).insts {
            inst.for_each_arg_ref(|arg, _, _, _| {
                if arg.is_stack() {
                    used[arg.stack_slot().0 as usize] = true;
                }
            });
        }
    }
    for i in 0..num_slots {
        if !is_unlocked(code, i as u32) {
            continue;
        }
        if !used[i] {
            code.stack_slot_mut(StackSlotId(i as u32)).set_offset_from_fp(0);
            continue;
        }
        let mut others = escaped.clone();
        for &o in &interference[i] {
            let os = code.stack_slot(StackSlotId(o));
            if os.offset_from_fp() != 0 {
                others.push((os.offset_from_fp(), os.byte_size()));
            }
        }
        others.sort_by(|a, b| b.0.cmp(&a.0));
        assign(code.stack_slot_mut(StackSlotId(i as u32)), &others);
    }
    update_frame_size_based_on_stack_slots(code);
}
