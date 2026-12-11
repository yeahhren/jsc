// Ported from JavaScriptCore b3/air/AirBreakCriticalEdges.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::FrequentedBlock;
use crate::code::Code;
use crate::insertion_set::BlockInsertionSet;
use crate::inst::Inst;
use crate::opcode::Opcode;

pub fn break_critical_edges(code: &mut Code) {
    let mut insertion_set = BlockInsertionSet::new();
    for block in code.blocks() {
        if code.block(block).num_successors() <= 1 {
            continue;
        }
        for s in 0..code.block(block).num_successors() {
            let successor = code.block(block).successor_block(s);
            if code.block(successor).num_predecessors() <= 1 {
                continue;
            }
            let frequency = code.block(successor).frequency();
            let origin = code.block(successor).at(0).origin;
            let pad = insertion_set.insert_before(code, successor, frequency);
            code.block_mut(pad).append(Inst::new(Opcode::Jump, origin, &[]));
            code.block_mut(pad).set_successors(&[FrequentedBlock::new(successor)]);
            code.block_mut(pad).add_predecessor(block);
            code.block_mut(successor).replace_predecessor(block, pad);
            code.block_mut(block).successors[s].block = pad;
        }
    }
    insertion_set.execute(code);
}
