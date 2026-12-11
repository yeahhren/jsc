// Ported from JavaScriptCore b3/air/AirEliminateDeadCode.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_any_def, Arg, ArgKind, Role};
use crate::basic_block::BlockId;
use crate::code::Code;
use crate::inst::Inst;
use std::collections::HashSet;

struct State<'a> {
    code: &'a Code,
    live_tmps: HashSet<crate::tmp::Tmp>,
    live_stack_slots: HashSet<u32>,
}

impl State<'_> {
    fn is_arg_live(&self, arg: &Arg) -> bool {
        match arg.kind() {
            ArgKind::Tmp => arg.is_reg() || self.live_tmps.contains(&arg.tmp()),
            ArgKind::Stack => {
                self.code.stack_slot(arg.stack_slot()).is_locked() || self.live_stack_slots.contains(&arg.stack_slot().0)
            }
            _ => true,
        }
    }

    fn is_inst_live_by_defs(&self, inst: &Inst) -> bool {
        let mut stores_to_live = false;
        inst.for_each_arg_ref(|arg, role, _, _| {
            if !is_any_def(role) || role == Role::Scratch {
                return;
            }
            stores_to_live |= self.is_arg_live(arg);
        });
        stores_to_live
    }

    fn mark_args_live(&mut self, inst: &Inst) -> bool {
        let mut changed = false;
        for arg in &inst.args {
            if arg.is_stack() && !self.code.stack_slot(arg.stack_slot()).is_locked() {
                changed |= self.live_stack_slots.insert(arg.stack_slot().0);
            }
            let live_tmps = &mut self.live_tmps;
            arg.for_each_tmp_fast_ref(|tmp| {
                if !tmp.is_reg() {
                    changed |= live_tmps.insert(tmp);
                }
            });
        }
        changed
    }
}

pub fn eliminate_dead_code(code: &mut Code) -> bool {
    code.set_last_phase_name("eliminateDeadCode");
    let mut dead: Vec<(BlockId, usize)> = Vec::new();
    {
        let mut state = State { code, live_tmps: HashSet::new(), live_stack_slots: HashSet::new() };
        for block_index in (0..code.size()).rev() {
            let Some(b) = code.at(block_index) else { continue };
            for inst_index in (0..code.block(b).size()).rev() {
                let inst = code.block(b).at(inst_index);
                if inst.has_non_arg_effects() || state.is_inst_live_by_defs(inst) {
                    state.mark_args_live(inst);
                } else {
                    dead.push((b, inst_index));
                }
            }
        }
        let mut candidates = dead;
        let mut forward = false;
        loop {
            let mut changed = false;
            let mut remaining = Vec::with_capacity(candidates.len());
            let order: Vec<(BlockId, usize)> =
                if forward { candidates.iter().rev().copied().collect() } else { candidates.clone() };
            for (b, i) in order {
                let inst = code.block(b).at(i);
                if state.is_inst_live_by_defs(inst) {
                    state.mark_args_live(inst);
                    changed = true;
                } else {
                    remaining.push((b, i));
                }
            }
            if forward {
                remaining.reverse();
            }
            candidates = remaining;
            forward = !forward;
            if !changed {
                break;
            }
        }
        dead = candidates;
    }
    if dead.is_empty() {
        return false;
    }
    let mut by_block: std::collections::HashMap<BlockId, HashSet<usize>> = std::collections::HashMap::new();
    for (b, i) in dead {
        by_block.entry(b).or_default().insert(i);
    }
    for (b, set) in by_block {
        let block = code.block_mut(b);
        let mut index = 0;
        block.insts.retain(|_| {
            let keep = !set.contains(&index);
            index += 1;
            keep
        });
    }
    true
}
