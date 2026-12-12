// Ported from JavaScriptCore b3/air/AirEliminateDeadCode.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_any_def, Arg, ArgKind, Role};
use crate::basic_block::BlockId;
use crate::code::Code;
use crate::inst::Inst;
use crate::stack_slot::StackSlotId;
use crate::tmp::Tmp;
use crate::fx::HashSet;

struct State<'a> {
    code: &'a Code,
    live_tmps: HashSet<Tmp>,
    live_stack_slots: HashSet<u32>,
}

impl State<'_> {
    fn is_arg_live(&self, arg: &Arg) -> bool {
        match arg.kind() {
            ArgKind::Tmp => {
                if arg.is_reg() {
                    return true;
                }
                self.live_tmps.contains(&arg.tmp())
            }
            ArgKind::Stack => {
                if self.code.stack_slot(arg.stack_slot()).is_locked() {
                    return true;
                }
                self.live_stack_slots.contains(&arg.stack_slot().0)
            }
            _ => true,
        }
    }

    fn is_inst_live_by_defs(&self, inst: &Inst) -> bool {
        let mut stores_to_live = false;
        inst.for_each_arg_ref(|arg, role, _, _| {
            if !is_any_def(role) {
                return;
            }
            if role == Role::Scratch {
                return;
            }
            stores_to_live |= self.is_arg_live(arg);
        });
        stores_to_live
    }

    fn is_inst_live(&self, inst: &Inst) -> bool {
        inst.has_non_arg_effects() || self.is_inst_live_by_defs(inst)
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

    fn handle_inst(&mut self, inst: &Inst) -> bool {
        if !self.is_inst_live_by_defs(inst) {
            return false;
        }
        self.mark_args_live(inst);
        true
    }
}

fn key_of_tmp(tmp: Tmp) -> u64 {
    tmp.internal_value() as u64
}

fn key_of_stack_slot(slot: StackSlotId) -> u64 {
    1u64 << 32 | slot.0 as u64
}

pub fn eliminate_dead_code(code: &mut Code) -> bool {
    code.set_last_phase_name("eliminateDeadCode");

    let dead_candidates_in_backward_order: Vec<(BlockId, usize)> = {
        let code: &Code = code;
        let mut state = State { code, live_tmps: HashSet::default(), live_stack_slots: HashSet::default() };
        let mut backing_store: Vec<(BlockId, usize)> = Vec::new();

        for block_index in (0..code.size()).rev() {
            let Some(block) = code.at(block_index) else { continue };
            for inst_index in (0..code.block(block).size()).rev() {
                let inst = code.block(block).at(inst_index);
                if !state.is_inst_live(inst) {
                    backing_store.push((block, inst_index));
                } else {
                    state.mark_args_live(inst);
                }
            }
        }

        let mut candidates: Vec<(BlockId, usize)> = backing_store;

        let run_backward = |state: &mut State, candidates: &mut Vec<(BlockId, usize)>| -> bool {
            let mut changed = false;
            candidates.retain(|&(b, i)| {
                let result = state.handle_inst(code.block(b).at(i));
                changed |= result;
                !result
            });
            changed
        };

        let run_forward = |state: &mut State, candidates: &mut Vec<(BlockId, usize)>| -> bool {
            let mut changed = false;
            let mut kept: Vec<(BlockId, usize)> = Vec::with_capacity(candidates.len());
            for &(b, i) in candidates.iter().rev() {
                let result = state.handle_inst(code.block(b).at(i));
                changed |= result;
                if !result {
                    kept.push((b, i));
                }
            }
            kept.reverse();
            *candidates = kept;
            changed
        };

        let run_from_defs_that_become_live = |state: &mut State, candidates: &mut Vec<(BlockId, usize)>| {
            struct Def {
                key: u64,
                candidate: usize,
            }

            let mut defs: Vec<Def> = Vec::new();
            for (candidate, &(b, i)) in candidates.iter().enumerate() {
                code.block(b).at(i).for_each_arg_ref(|arg, role, _, _| {
                    if !is_any_def(role) || role == Role::Scratch {
                        return;
                    }
                    if arg.is_tmp() {
                        defs.push(Def { key: key_of_tmp(arg.tmp()), candidate });
                    } else if arg.is_stack() {
                        defs.push(Def { key: key_of_stack_slot(arg.stack_slot()), candidate });
                    }
                });
            }
            defs.sort_by_key(|d| d.key);

            let mut keys_that_became_live: Vec<u64> = Vec::new();
            let mut is_candidate_live = vec![false; candidates.len()];
            let mut mark_live = |state: &mut State, candidate: usize, keys_that_became_live: &mut Vec<u64>| {
                if std::mem::replace(&mut is_candidate_live[candidate], true) {
                    return;
                }
                let (b, i) = candidates[candidate];
                for arg in &code.block(b).at(i).args {
                    if arg.is_stack()
                        && !code.stack_slot(arg.stack_slot()).is_locked()
                        && state.live_stack_slots.insert(arg.stack_slot().0)
                    {
                        keys_that_became_live.push(key_of_stack_slot(arg.stack_slot()));
                    }
                    arg.for_each_tmp_fast_ref(|tmp| {
                        if !tmp.is_reg() && state.live_tmps.insert(tmp) {
                            keys_that_became_live.push(key_of_tmp(tmp));
                        }
                    });
                }
            };

            for candidate in 0..candidates.len() {
                let (b, i) = candidates[candidate];
                if state.is_inst_live_by_defs(code.block(b).at(i)) {
                    mark_live(state, candidate, &mut keys_that_became_live);
                }
            }
            while let Some(key) = keys_that_became_live.pop() {
                let begin = defs.partition_point(|d| d.key < key);
                let end = defs.partition_point(|d| d.key <= key);
                for def in &defs[begin..end] {
                    mark_live(state, def.candidate, &mut keys_that_became_live);
                }
            }

            let mut number_of_dead_candidates = 0;
            for candidate in 0..candidates.len() {
                if !is_candidate_live[candidate] {
                    candidates[number_of_dead_candidates] = candidates[candidate];
                    number_of_dead_candidates += 1;
                }
            }
            candidates.truncate(number_of_dead_candidates);
        };

        if run_backward(&mut state, &mut candidates)
            && run_backward(&mut state, &mut candidates)
            && run_forward(&mut state, &mut candidates)
        {
            run_from_defs_that_become_live(&mut state, &mut candidates);
        }

        candidates
    };

    if dead_candidates_in_backward_order.is_empty() {
        return false;
    }

    for &(b, i) in &dead_candidates_in_backward_order {
        code.block_mut(b).insts[i] = Inst::default();
    }

    for block in code.blocks() {
        code.block_mut(block).insts.retain(|inst| inst.is_set());
    }

    true
}
