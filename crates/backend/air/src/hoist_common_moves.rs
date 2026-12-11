// Ported from JavaScriptCore b3/air/AirHoistCommonMoves.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::is_any_def;
use crate::basic_block::{BlockId, FrequencyClass};
use crate::cfg::BitVector;
use crate::code::Code;
use crate::inst::Inst;
use crate::opcode::{preserves_flags, uses_flags, Opcode};
use crate::reg::IGNORE_VECTORS;
use crate::reg_liveness::RegLiveness;

fn is_move_to_register(inst: &Inst) -> bool {
    match inst.kind.opcode {
        Opcode::Move | Opcode::Move32 | Opcode::MoveFloat | Opcode::MoveDouble => {
            inst.args.len() == 2 && inst.args[1].is_reg() && (inst.args[0].is_reg() || inst.args[0].is_zero_reg())
        }
        _ => false,
    }
}

#[derive(Clone, Copy)]
struct BackEdgeBlock {
    latch: BlockId,
    block: BlockId,
    exit: BlockId,
}

fn find_back_edge_block(code: &Code, block_id: BlockId) -> Option<BackEdgeBlock> {
    let block = code.block(block_id);
    if block.size() < 2 || block.last().kind.opcode != Opcode::Jump || block.num_predecessors() != 1 || code.is_entrypoint(block_id) {
        return None;
    }
    let latch_id = block.predecessor(0);
    let latch = code.block(latch_id);
    if latch_id == block_id || latch.num_successors() != 2 || latch.last().kind.opcode == Opcode::Patch || latch.successor_block(0) == latch.successor_block(1) {
        return None;
    }
    let successor_index = if latch.successor_block(0) == block_id { 0 } else { 1 };
    let exit = latch.successor_block(1 - successor_index);
    if latch.successor(successor_index).frequency != FrequencyClass::Normal || 2.0 * block.frequency() <= latch.frequency() {
        return None;
    }
    for index in 0..block.size() - 1 {
        if !is_move_to_register(block.at(index)) || (uses_flags(latch.last().kind.opcode) && !preserves_flags(block.at(index).kind.opcode)) {
            return None;
        }
    }
    Some(BackEdgeBlock { latch: latch_id, block: block_id, exit })
}

fn find_blocks_ending_in_back_edge(code: &Code, candidates: &[BackEdgeBlock]) -> BitVector {
    let n = code.size();
    let mut is_candidate = BitVector::new(n);
    for candidate in candidates {
        is_candidate.quick_set(code.block(candidate.block).index() as usize);
    }
    let mut is_visited = BitVector::new(n);
    let mut is_on_stack = BitVector::new(n);
    let mut result = BitVector::new(n);
    let mut stack: Vec<(BlockId, usize)> = Vec::new();

    let enter = |block: BlockId, is_visited: &mut BitVector, is_on_stack: &mut BitVector, stack: &mut Vec<(BlockId, usize)>| {
        let index = code.block(block).index() as usize;
        if is_visited.quick_set(index) {
            return;
        }
        is_on_stack.quick_set(index);
        stack.push((block, 0));
    };

    for root in code.blocks() {
        if code.block(root).num_predecessors() != 0 && Some(root) != code.at(0) && !code.is_entrypoint(root) {
            continue;
        }
        enter(root, &mut is_visited, &mut is_on_stack, &mut stack);
        while let Some(&(block, next_successor)) = stack.last() {
            if next_successor == code.block(block).num_successors() {
                is_on_stack.quick_clear(code.block(block).index() as usize);
                stack.pop();
                continue;
            }
            stack.last_mut().unwrap().1 += 1;
            let successor = code.block(block).successor_block(next_successor);
            if is_candidate.quick_get(code.block(block).index() as usize) && is_on_stack.quick_get(code.block(successor).index() as usize) {
                result.quick_set(code.block(block).index() as usize);
            }
            enter(successor, &mut is_visited, &mut is_on_stack, &mut stack);
        }
    }
    result
}

fn hoist_moves_from_back_edge_blocks(code: &mut Code) -> bool {
    let mut candidates: Vec<BackEdgeBlock> = Vec::new();
    for block in code.blocks() {
        if let Some(candidate) = find_back_edge_block(code, block) {
            candidates.push(candidate);
        }
    }
    if candidates.is_empty() {
        return false;
    }

    let ends_in_back_edge = find_blocks_ending_in_back_edge(code, &candidates);
    if ends_in_back_edge.is_empty() {
        return false;
    }

    let liveness = RegLiveness::new(code);
    let mut did_hoist_into_latch = BitVector::new(code.size());
    let mut changed = false;
    for candidate in candidates {
        let BackEdgeBlock { latch, block, exit } = candidate;
        if !ends_in_back_edge.quick_get(code.block(block).index() as usize) || did_hoist_into_latch.quick_get(code.block(latch).index() as usize) {
            continue;
        }

        let live_at_exit = *liveness.live_at_head(code, exit);
        let mut clobbers_live_value = false;
        let b = code.block(block);
        for index in 0..b.size() - 1 {
            let destination = b.at(index).args[1].reg();
            clobbers_live_value |= live_at_exit.contains(destination, IGNORE_VECTORS);
            let source = b.at(index).args[0];
            code.block(latch).last().for_each_tmp_ref(|tmp, role, _, _| {
                clobbers_live_value |= tmp.reg() == destination || (is_any_def(role) && source.is_reg() && tmp.reg() == source.reg());
            });
        }
        if clobbers_live_value {
            continue;
        }

        let mut moved = std::mem::take(&mut code.block_mut(block).insts);
        let jump = moved.pop().unwrap();
        let latch_ref = code.block_mut(latch);
        let branch = latch_ref.insts.pop().unwrap();
        latch_ref.insts.extend(moved);
        latch_ref.insts.push(branch);
        code.block_mut(block).insts.push(jump);
        did_hoist_into_latch.quick_set(code.block(latch).index() as usize);
        changed = true;
    }
    changed
}

pub fn hoist_common_moves(code: &mut Code) -> bool {
    let mut changed = false;
    for block in code.blocks() {
        let b = code.block(block);
        if b.num_successors() != 2 || b.last().kind.opcode == Opcode::Patch {
            continue;
        }
        let taken = b.successor_block(0);
        let not_taken = b.successor_block(1);
        if taken == not_taken
            || taken == block
            || not_taken == block
            || code.block(taken).num_predecessors() != 1
            || code.block(not_taken).num_predecessors() != 1
            || code.is_entrypoint(taken)
            || code.is_entrypoint(not_taken)
        {
            continue;
        }
        while code.block(taken).size() > 1 && code.block(not_taken).size() > 1 {
            let mv = code.block(taken).at(0).clone();
            let other = code.block(not_taken).at(0);
            if !is_move_to_register(&mv) || mv.kind != other.kind || other.args.len() != 2 || mv.args[0] != other.args[0] || mv.args[1] != other.args[1] {
                break;
            }
            let branch = code.block(block).last();
            if uses_flags(branch.kind.opcode) && !preserves_flags(mv.kind.opcode) {
                break;
            }
            let mut matters_to_branch = false;
            branch.for_each_tmp_ref(|tmp, role, _, _| {
                matters_to_branch |= tmp == mv.args[1].tmp() || (is_any_def(role) && mv.args[0].is_tmp() && tmp == mv.args[0].tmp());
            });
            if matters_to_branch {
                break;
            }
            let block_ref = code.block_mut(block);
            let at = block_ref.size() - 1;
            block_ref.insts.insert(at, mv);
            code.block_mut(taken).insts.remove(0);
            code.block_mut(not_taken).insts.remove(0);
            changed = true;
        }
    }
    changed |= hoist_moves_from_back_edge_blocks(code);
    changed
}
