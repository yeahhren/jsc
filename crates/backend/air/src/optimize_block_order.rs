// Ported from JavaScriptCore b3/air/AirOptimizeBlockOrder.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::{BlockId, FrequencyClass};
use crate::code::Code;
use crate::opcode::Opcode;
use std::collections::HashSet;

fn sorted_successors(code: &Code, mut succs: Vec<BlockId>) -> Vec<BlockId> {
    succs.sort_by(|a, b| {
        code.block(*a).frequency().partial_cmp(&code.block(*b).frequency()).unwrap_or(std::cmp::Ordering::Equal)
    });
    succs
}

pub fn blocks_in_optimized_order(code: &Code) -> Vec<BlockId> {
    let mut fast_blocks: Vec<BlockId> = Vec::new();
    let mut slow_blocks: Vec<BlockId> = Vec::new();
    let mut fast_worklist: Vec<BlockId> = Vec::new();
    let mut slow_worklist: Vec<BlockId> = Vec::new();
    let mut fast_seen: HashSet<BlockId> = HashSet::new();
    let mut slow_seen: HashSet<BlockId> = HashSet::new();

    let mut entries: Vec<BlockId> = Vec::new();
    if let Some(first) = code.at(0) {
        entries.push(first);
    }
    for e in code.entrypoints() {
        if !entries.contains(&e.block) {
            entries.push(e.block);
        }
    }
    for e in entries.into_iter().rev() {
        if fast_seen.insert(e) {
            fast_worklist.push(e);
        }
    }
    while let Some(block) = fast_worklist.pop() {
        fast_blocks.push(block);
        let mut fast_succs = Vec::new();
        for s in &code.block(block).successors {
            match s.frequency {
                FrequencyClass::Normal => fast_succs.push(s.block),
                FrequencyClass::Rare => {
                    if slow_seen.insert(s.block) {
                        slow_worklist.push(s.block);
                    }
                }
            }
        }
        for s in sorted_successors(code, fast_succs) {
            if fast_seen.insert(s) {
                fast_worklist.push(s);
            }
        }
    }
    while let Some(block) = slow_worklist.pop() {
        if fast_seen.contains(&block) {
            continue;
        }
        slow_blocks.push(block);
        let succs: Vec<BlockId> = code.block(block).successor_blocks().collect();
        for s in sorted_successors(code, succs) {
            if slow_seen.insert(s) {
                slow_worklist.push(s);
            }
        }
    }
    fast_blocks.extend(slow_blocks);
    fast_blocks
}

pub fn optimize_block_order(code: &mut Code) {
    code.set_last_phase_name("optimizeBlockOrder");
    let order = blocks_in_optimized_order(code);
    code.adopt_block_order(&order);
    for b in code.blocks() {
        let next = code.find_next_block(b);
        let block = code.block(b);
        use Opcode::*;
        let is_branch = matches!(
            block.last().kind.opcode,
            Branch8
                | Branch32
                | Branch64
                | BranchTest8
                | BranchTest32
                | BranchTest64
                | BranchFloat
                | BranchDouble
                | BranchAdd32
                | BranchAdd64
                | BranchMul32
                | BranchMul64
                | BranchSub32
                | BranchSub64
                | BranchNeg32
                | BranchNeg64
        );
        if !is_branch || block.num_successors() != 2 {
            continue;
        }
        if next == Some(block.successor_block(0)) && block.last().args[0].is_invertible() {
            let block = code.block_mut(b);
            block.successors.swap(0, 1);
            let inverted = block.last().args[0].inverted(true);
            block.last_mut().args[0] = inverted;
        }
    }
}
