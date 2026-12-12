// Ported from JavaScriptCore b3/B3HoistLoopInvariantValues.cpp, B3EnsureLoopPreHeaders.cpp, BSD-2-Clause, Copyright Apple Inc. and Oven, Inc.

use crate::block::FrequentedBlock;
use crate::dominators::{NaturalLoop, NaturalLoops};
use crate::effects::{Effects, Mutability};
use crate::heap::HeapRange;
use crate::insertion_set::BlockInsertionSet;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::value::{BlockId, Value};
use overture_air::fx::HashSet;

pub fn ensure_loop_pre_headers(proc: &mut Procedure) -> bool {
    let loops = proc.natural_loops();
    let mut insertion_set = BlockInsertionSet::new();
    for loop_index in (0..loops.num_loops()).rev() {
        let l = loops.loop_at(loop_index);
        let header = l.header;
        let mut out_of_body: Vec<BlockId> = Vec::new();
        let mut total_frequency = 0.0;
        for &p in &proc.block(header).predecessors {
            if loops.belongs_to(p, l) {
                continue;
            }
            out_of_body.push(p);
            total_frequency += proc.block(p).frequency;
        }
        if out_of_body.len() <= 1 {
            continue;
        }
        let pre_header = insertion_set.insert_before(proc, header, Some(total_frequency));
        let origin = proc.value(proc.block(header).at(0)).origin;
        proc.append_typed(pre_header, Jump, Type::Void, origin, &[]);
        proc.set_successors(pre_header, &[FrequentedBlock::new(header)]);
        for p in out_of_body {
            proc.block_mut(p).replace_successor(header, pre_header);
            proc.block_mut(pre_header).add_predecessor(p);
            proc.block_mut(header).remove_predecessor(p);
        }
        proc.block_mut(header).add_predecessor(pre_header);
    }
    if insertion_set.execute(proc) {
        proc.invalidate_cfg();
        return true;
    }
    false
}

fn is_trapping_load(value: &Value) -> bool {
    if !value.traps() {
        return false;
    }
    is_load(value.opcode()) && !value.memory().unwrap().has_fence()
}

fn is_barrier(effects: &Effects) -> bool {
    effects.is_trap_barrier()
}

fn is_reached_without_trap_barrier(proc: &Procedure, loops: &NaturalLoops, l: &NaturalLoop, block: BlockId, block_barriers: &HashSet<BlockId>) -> bool {
    if block == l.header {
        return true;
    }
    let mut worklist: Vec<BlockId> = Vec::new();
    let mut seen: HashSet<BlockId> = HashSet::default();
    let mut push = |p: BlockId, worklist: &mut Vec<BlockId>| -> bool {
        if loops.belongs_to(p, l) && seen.insert(p) {
            if block_barriers.contains(&p) {
                return false;
            }
            if p == l.header {
                return true;
            }
            worklist.push(p);
        }
        true
    };
    for &p in &proc.block(block).predecessors {
        if !push(p, &mut worklist) {
            return false;
        }
    }
    while let Some(current) = worklist.pop() {
        for &p in &proc.block(current).predecessors {
            if !push(p, &mut worklist) {
                return false;
            }
        }
    }
    true
}

#[derive(Default, Clone)]
struct LoopData {
    writes: Vec<HeapRange>,
    writes_local_state: bool,
    writes_pinned: bool,
    exits_sideways: bool,
    pre_header: Option<BlockId>,
}

impl LoopData {
    fn overlaps(&self, effects: &Effects) -> bool {
        self.writes.iter().any(|w| effects.reads.overlaps_range(w))
    }
}

pub fn hoist_loop_invariant_values(proc: &mut Procedure) -> bool {
    proc.set_last_phase_name("hoistLoopInvariantValues");
    ensure_loop_pre_headers(proc);
    let loops = proc.natural_loops();
    if loops.num_loops() == 0 {
        return false;
    }
    proc.reset_value_owners();
    let dominators = proc.dominators();
    let backwards_dominators = proc.backwards_dominators();

    let mut data: Vec<LoopData> = vec![LoopData::default(); loops.num_loops()];
    let mut block_barriers: HashSet<BlockId> = HashSet::default();

    for loop_index in (0..loops.num_loops()).rev() {
        let l = loops.loop_at(loop_index);
        for &p in &proc.block(l.header).predecessors {
            if loops.belongs_to(p, l) {
                continue;
            }
            assert!(data[loop_index].pre_header.is_none());
            data[loop_index].pre_header = Some(p);
        }
    }

    for block in proc.block_ids() {
        let l = match loops.inner_most_loop_of(block) {
            Some(l) => l.index,
            None => continue,
        };
        for &v in &proc.block(block).values {
            let effects = proc.value(v).effects();
            data[l].writes.extend_from_slice(effects.writes.ranges());
            data[l].writes_local_state |= effects.writes_local_state;
            data[l].writes_pinned |= effects.writes_pinned;
            data[l].exits_sideways |= effects.exits_sideways;
            if is_barrier(&effects) {
                block_barriers.insert(block);
            }
        }
    }

    for loop_index in (0..loops.num_loops()).rev() {
        let l = loops.loop_at(loop_index);
        let mut current = loops.inner_most_outer_loop(l);
        while let Some(c) = current {
            let inner = data[loop_index].clone();
            let outer = &mut data[c.index];
            outer.writes.extend_from_slice(&inner.writes);
            outer.writes_local_state |= inner.writes_local_state;
            outer.writes_pinned |= inner.writes_pinned;
            outer.exits_sideways |= inner.exits_sideways;
            current = loops.inner_most_outer_loop(c);
        }
    }

    let mut changed = false;
    for block in proc.blocks_in_pre_order() {
        let block_loops: Vec<usize> = loops.loops_of(block).iter().map(|l| l.index).collect();
        if block_loops.is_empty() {
            continue;
        }
        let mut trap_barrier_in_block = false;
        for index in 0..proc.block(block).size() {
            let v = proc.block(block).at(index);
            let effects = proc.value(v).effects();
            let is_control_dependent = effects.control_dependent;
            let trapping_load = is_trapping_load(proc.value(v));
            let mut hoisted = false;
            if !effects.must_execute() || trapping_load {
                for &loop_index in block_loops.iter().rev() {
                    let l = loops.loop_at(loop_index);
                    let pre_header = data[loop_index].pre_header.unwrap();
                    let ok = proc.value(v).children.iter().all(|&c| dominators.dominates(proc.value(c).owner.unwrap(), pre_header));
                    if !ok {
                        continue;
                    }
                    if effects.reads_pinned && data[loop_index].writes_pinned {
                        continue;
                    }
                    if effects.reads_local_state && data[loop_index].writes_local_state {
                        continue;
                    }
                    let ignores_writes = effects.reads_mutability == Mutability::Immutable;
                    if !ignores_writes && data[loop_index].overlaps(&effects) {
                        continue;
                    }
                    if is_control_dependent || trapping_load {
                        if !backwards_dominators.dominates(block, pre_header) {
                            continue;
                        }
                        if data[loop_index].exits_sideways
                            && (trap_barrier_in_block || !is_reached_without_trap_barrier(proc, &loops, l, block, &block_barriers))
                        {
                            continue;
                        }
                    }
                    let size = proc.block(pre_header).size();
                    proc.block_mut(pre_header).values.insert(size - 1, v);
                    proc.value_mut(v).owner = Some(pre_header);
                    let origin = proc.value(v).origin;
                    let nop = proc.new_typed_value(Nop, Type::Void, origin, &[]);
                    proc.value_mut(nop).owner = Some(block);
                    proc.block_mut(block).values[index] = nop;
                    changed = true;
                    hoisted = true;
                    break;
                }
            }
            if !hoisted {
                trap_barrier_in_block |= is_barrier(&effects);
            }
        }
    }
    changed
}
