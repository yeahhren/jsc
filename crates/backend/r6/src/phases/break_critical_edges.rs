// Ported from JavaScriptCore b3/B3BreakCriticalEdges.cpp, B3EstimateStaticExecutionCounts.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::block::FrequentedBlock;
use crate::insertion_set::BlockInsertionSet;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::types::Type;

pub fn break_critical_edges(proc: &mut Procedure) {
    let mut insertion_set = BlockInsertionSet::new();
    for block in proc.block_ids() {
        let last = proc.block(block).last();
        if proc.block(block).num_successors() <= 1 && proc.ty(last) == Type::Void {
            continue;
        }
        for i in 0..proc.block(block).num_successors() {
            let successor = proc.block(block).successor_block(i);
            if proc.block(successor).num_predecessors() <= 1 {
                continue;
            }
            let frequency = proc.block(successor).frequency;
            let pad = insertion_set.insert_before(proc, successor, Some(frequency));
            let origin = proc.value(proc.block(successor).at(0)).origin;
            proc.append_typed(pad, Jump, Type::Void, origin, &[]);
            proc.set_successors(pad, &[FrequentedBlock::new(successor)]);
            proc.block_mut(pad).add_predecessor(block);
            if !proc.block_mut(successor).replace_predecessor(block, pad) {
                proc.block_mut(successor).add_predecessor(pad);
            }
            proc.block_mut(block).successors[i].block = pad;
        }
    }
    if insertion_set.execute(proc) {
        proc.invalidate_cfg();
    }
}

pub fn estimate_static_execution_counts(proc: &mut Procedure) -> bool {
    let natural_loops = proc.natural_loops();
    for block in proc.block_ids() {
        const BASE: f64 = 10.0;
        proc.block_mut(block).frequency = BASE.powi(natural_loops.loop_depth(block) as i32);
    }
    true
}
