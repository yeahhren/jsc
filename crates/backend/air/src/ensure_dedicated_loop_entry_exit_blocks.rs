// Ported from JavaScriptCore b3/air/AirEnsureDedicatedLoopEntryExitBlocks.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::{BlockId, FrequentedBlock};
use crate::code::Code;
use crate::dominators::Dominators;
use crate::insertion_set::BlockInsertionSet;
use crate::inst::Inst;
use crate::natural_loops::NaturalLoops;
use crate::opcode::Opcode;

fn copy_block_entry_clobbers(code: &mut Code, from: BlockId, to: BlockId) {
    let first = code.block(from).at(0);
    if first.clobbers_at_block_entry() {
        let first = first.clone();
        code.block_mut(to).append(first);
    }
}

fn retarget(code: &mut Code, pred: BlockId, from: BlockId, to: BlockId) {
    for successor in code.block_mut(pred).successors.iter_mut() {
        if successor.block == from {
            successor.block = to;
        }
    }
}

pub fn ensure_dedicated_loop_entry_exit_blocks(code: &mut Code) {
    let dominators = Dominators::new(code);
    let loops = NaturalLoops::new(code, &dominators);
    let original_block_count = code.size() as u32;
    let mut insertion_set = BlockInsertionSet::new();

    for loop_index in (0..loops.num_loops()).rev() {
        let natural_loop = loops.loop_at(loop_index);
        for i in 0..natural_loop.size() {
            let successors: Vec<BlockId> = code.block(natural_loop.at(i)).successor_blocks().collect();
            for exit_block in successors {
                if code.block(exit_block).index() >= original_block_count {
                    continue;
                }
                if loops.belongs_to(exit_block, natural_loop) {
                    continue;
                }
                let mut loop_preds: Vec<BlockId> = Vec::new();
                for &pred in &code.block(exit_block).predecessors {
                    if code.block(pred).index() < original_block_count
                        && loops.inner_most_loop_of(pred).map(|l| l.index()) == Some(natural_loop.index())
                    {
                        loop_preds.push(pred);
                    }
                }
                if loop_preds.is_empty() {
                    continue;
                }
                if loop_preds.len() == code.block(exit_block).num_predecessors() {
                    continue;
                }
                let frequency = code.block(exit_block).frequency();
                let pad = insertion_set.insert_before(code, exit_block, frequency);
                copy_block_entry_clobbers(code, exit_block, pad);
                let origin = code.block(exit_block).at(0).origin;
                code.block_mut(pad).append(Inst::new(Opcode::Jump, origin, &[]));
                code.block_mut(pad).set_successors(&[FrequentedBlock::new(exit_block)]);
                for &loop_pred in &loop_preds {
                    retarget(code, loop_pred, exit_block, pad);
                    code.block_mut(pad).add_predecessor(loop_pred);
                    code.block_mut(exit_block).remove_predecessor(loop_pred);
                }
                code.block_mut(exit_block).add_predecessor(pad);
            }
        }
    }

    for loop_index in (0..loops.num_loops()).rev() {
        let natural_loop = loops.loop_at(loop_index);
        let header = natural_loop.header();
        let mut entry_preds: Vec<BlockId> = Vec::new();
        let mut needs_pre_header = false;
        for &pred in &code.block(header).predecessors {
            if code.block(pred).index() >= original_block_count {
                continue;
            }
            if loops.belongs_to(pred, natural_loop) {
                continue;
            }
            entry_preds.push(pred);
            if code.block(pred).num_successors() > 1 {
                needs_pre_header = true;
            }
        }
        if !needs_pre_header {
            continue;
        }
        let frequency = code.block(header).frequency();
        let pre_header = insertion_set.insert_before(code, header, frequency);
        copy_block_entry_clobbers(code, header, pre_header);
        let origin = code.block(header).at(0).origin;
        code.block_mut(pre_header).append(Inst::new(Opcode::Jump, origin, &[]));
        code.block_mut(pre_header).set_successors(&[FrequentedBlock::new(header)]);
        for &pred in &entry_preds {
            retarget(code, pred, header, pre_header);
            code.block_mut(pre_header).add_predecessor(pred);
            code.block_mut(header).remove_predecessor(pred);
        }
        code.block_mut(header).add_predecessor(pre_header);
    }

    insertion_set.execute(code);
}
