// Ported from JavaScriptCore b3/B3EliminateDeadCode.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::opcode::*;
use crate::procedure::Procedure;
use crate::value::{BlockId, ValueId};

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    NotReached,
    Needed,
    PresumedDead,
    Live,
}

struct LiveValues {
    states: Vec<State>,
    blocks_with_possibly_dead_values: Vec<BlockId>,
}

impl LiveValues {
    fn contains(&self, v: ValueId) -> bool {
        self.states[v.index()] == State::Live
    }
}

fn mark_live_values(proc: &Procedure) -> LiveValues {
    let mut states = vec![State::NotReached; proc.num_value_slots()];
    let mut stack: Vec<ValueId> = Vec::new();
    let mut upsilons: Vec<ValueId> = Vec::new();
    let mut blocks_with_possibly_dead_values = Vec::new();

    fn mark_needed(states: &mut [State], stack: &mut Vec<ValueId>, v: ValueId) {
        let state = &mut states[v.index()];
        if *state == State::NotReached {
            *state = State::Needed;
        } else if *state == State::PresumedDead {
            *state = State::Live;
            stack.push(v);
        }
    }

    for &block in proc.block_order().iter().rev() {
        let mut may_contain_dead_values = false;
        for &v in proc.block(block).values.iter().rev() {
            let value = proc.value(v);
            if states[v.index()] != State::Needed {
                let opcode = value.opcode();
                let mut is_live = false;
                if opcode == Upsilon {
                    let phi_state = states[value.phi().unwrap().index()];
                    is_live = phi_state == State::Needed || phi_state == State::Live;
                    if !is_live {
                        upsilons.push(v);
                    }
                } else if opcode != Phi {
                    is_live = value.effects().must_execute();
                }
                if !is_live {
                    states[v.index()] = State::PresumedDead;
                    may_contain_dead_values = true;
                    continue;
                }
            }
            states[v.index()] = State::Live;
            for &c in value.children.iter() {
                mark_needed(&mut states, &mut stack, c);
            }
        }
        if may_contain_dead_values {
            blocks_with_possibly_dead_values.push(block);
        }
    }

    const MAX_SCANS_OF_ALL_UPSILONS: u32 = 3;
    let mut number_of_scans = 0;
    loop {
        while let Some(v) = stack.pop() {
            for &c in proc.value(v).children.iter() {
                mark_needed(&mut states, &mut stack, c);
            }
        }
        if number_of_scans == MAX_SCANS_OF_ALL_UPSILONS {
            let phi_of = |u: ValueId| proc.value(u).phi().unwrap().index();
            upsilons.sort_by_key(|&u| phi_of(u));
            for &u in &upsilons {
                let phi_state = states[phi_of(u)];
                if phi_state == State::Needed || phi_state == State::Live {
                    mark_needed(&mut states, &mut stack, u);
                }
            }
            while let Some(v) = stack.pop() {
                for &c in proc.value(v).children.iter() {
                    mark_needed(&mut states, &mut stack, c);
                }
                if proc.opcode(v) != Phi {
                    continue;
                }
                let start = upsilons.partition_point(|&u| phi_of(u) < v.index());
                let end = upsilons.partition_point(|&u| phi_of(u) <= v.index());
                for &u in &upsilons[start..end] {
                    mark_needed(&mut states, &mut stack, u);
                }
            }
            break;
        }
        number_of_scans += 1;
        let mut did_push = false;
        let mut i = 0;
        while i < upsilons.len() {
            let u = upsilons[i];
            let phi_state = states[proc.value(u).phi().unwrap().index()];
            if phi_state == State::Needed || phi_state == State::Live {
                mark_needed(&mut states, &mut stack, u);
                upsilons.swap_remove(i);
                did_push = true;
            } else {
                i += 1;
            }
        }
        if !did_push {
            break;
        }
    }
    LiveValues { states, blocks_with_possibly_dead_values }
}

fn delete_dead_values(proc: &mut Procedure, live: &LiveValues, blocks: &[BlockId]) -> (bool, Vec<bool>) {
    let mut changed = false;
    let mut live_variables = vec![false; proc.num_variable_slots()];
    for &block in blocks {
        let values = std::mem::take(&mut proc.block_mut(block).values);
        let mut kept = Vec::with_capacity(values.len());
        for v in values {
            if live.contains(v) {
                if matches!(proc.opcode(v), Get | Set) {
                    live_variables[proc.value(v).variable().index()] = true;
                }
                kept.push(v);
            } else {
                proc.delete_value(v);
                changed = true;
            }
        }
        proc.block_mut(block).values = kept;
    }
    (changed, live_variables)
}

pub fn eliminate_dead_code(proc: &mut Procedure) -> bool {
    proc.set_last_phase_name("eliminateDeadCode");
    let live = mark_live_values(proc);
    if proc.variables().next().is_none() {
        let blocks: Vec<BlockId> = live.blocks_with_possibly_dead_values.iter().rev().copied().collect();
        return delete_dead_values(proc, &live, &blocks).0;
    }
    let blocks = proc.block_ids();
    let (changed, live_variables) = delete_dead_values(proc, &live, &blocks);
    let all: Vec<_> = proc.variables().map(|v| v.index).collect();
    for index in all {
        if !live_variables[index as usize] {
            proc.delete_variable(crate::value::VariableId(index));
        }
    }
    changed
}
