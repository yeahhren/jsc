// Ported from JavaScriptCore b3/air/AirFixSpillsAfterTerminals.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::is_any_def;
use crate::basic_block::{BlockId, FrequentedBlock};
use crate::bit_matrix_liveness::{BitMatrixLiveness, BitMatrixLivenessStatus};
use crate::cfg::BitVector;
use crate::code::Code;
use crate::insertion_set::{BlockInsertionSet, InsertionSet};
use crate::inst::Inst;
use crate::opcode::Opcode;
use crate::tmp::Tmp;
use crate::tmp_boundary_rows::{for_each_block_backwards, TmpBoundaryRows, UsesAndDefsByBlock};

#[derive(Default)]
struct InstsAfterTerminal {
    block: Option<BlockId>,
    defined_tmps: Vec<Tmp>,
    successors_where_defined_tmps_are_live: Vec<BlockId>,
    has_non_tmp_effects: bool,
}

fn has_insts_after_terminal(code: &Code) -> bool {
    for b in code.blocks() {
        let block = code.block(b);
        if block.size() != 0 && !block.last().is_terminal() {
            return true;
        }
    }
    false
}

fn find_terminal_index(code: &Code, block: BlockId) -> usize {
    let block = code.block(block);
    let mut terminal_index = block.size();
    let mut found_terminal = false;
    while terminal_index > 0 {
        terminal_index -= 1;
        if block.at(terminal_index).is_terminal() {
            found_terminal = true;
            break;
        }
    }
    debug_assert!(found_terminal);
    terminal_index
}

fn collect_insts_after_terminals(code: &mut Code) -> Vec<InstsAfterTerminal> {
    let mut result = Vec::new();
    for b in code.blocks() {
        let terminal_index = find_terminal_index(code, b);
        if terminal_index == code.block(b).size() - 1 {
            continue;
        }
        if code.block(b).num_successors() == 0 {
            code.block_mut(b).insts.truncate(terminal_index + 1);
            continue;
        }
        let mut insts = InstsAfterTerminal { block: Some(b), ..Default::default() };
        let block = code.block(b);
        for i in terminal_index + 1..block.size() {
            let inst = block.at(i);
            insts.has_non_tmp_effects |= inst.has_non_arg_effects();
            inst.for_each_arg_ref(|arg, role, _, _| {
                if !is_any_def(role) {
                    return;
                }
                if arg.is_tmp() {
                    insts.defined_tmps.push(arg.tmp());
                } else {
                    insts.has_non_tmp_effects = true;
                }
            });
        }
        result.push(insts);
    }
    result
}

fn find_successors_where_defined_tmps_are_live(code: &Code, insts_after_terminals: &mut [InstsAfterTerminal]) {
    let mut is_defined = BitVector::new(Tmp::linear_index_end(code) as usize);
    let mut insts_of_block: Vec<Option<usize>> = vec![None; code.block_storage_size()];
    for (i, insts) in insts_after_terminals.iter().enumerate() {
        if insts.has_non_tmp_effects {
            continue;
        }
        insts_of_block[insts.block.unwrap().0 as usize] = Some(i);
        for &tmp in &insts.defined_tmps {
            is_defined.quick_set(tmp.linear_index(code) as usize);
        }
    }
    if is_defined.is_empty() {
        return;
    }

    let uses_and_defs = UsesAndDefsByBlock::new(code, |tmp| is_defined.quick_get(tmp.linear_index(code) as usize));
    let mut liveness = BitMatrixLiveness::new(TmpBoundaryRows::new(uses_and_defs.facts()));
    liveness.compute(code);
    assert!(liveness.status() == BitMatrixLivenessStatus::Solved);

    let mut is_live = BitVector::new(Tmp::linear_index_end(code) as usize);
    let is_live_cell = std::cell::RefCell::new(&mut is_live);
    let mut additions: Vec<(usize, BlockId)> = Vec::new();
    for_each_block_backwards(
        code,
        &liveness,
        &uses_and_defs,
        |index, value| {
            is_live_cell.borrow_mut().quick_set_value(index as usize, value);
        },
        |_| {},
        |block| {
            for &predecessor in &code.block(block).predecessors {
                if let Some(i) = insts_of_block[predecessor.0 as usize] {
                    let live = is_live_cell.borrow();
                    if insts_after_terminals[i].defined_tmps.iter().any(|&tmp| live.quick_get(tmp.linear_index(code) as usize)) {
                        additions.push((i, block));
                    }
                }
            }
        },
    );
    for (i, block) in additions {
        insts_after_terminals[i].successors_where_defined_tmps_are_live.push(block);
    }
}

pub fn fix_spills_after_terminals(code: &mut Code) -> bool {
    if !has_insts_after_terminal(code) {
        return false;
    }

    code.reset_reachability();

    let mut insts_after_terminals = collect_insts_after_terminals(code);
    find_successors_where_defined_tmps_are_live(code, &mut insts_after_terminals);

    let mut block_insertion_set = BlockInsertionSet::new();
    let mut insertion_set = InsertionSet::new();

    for insts in &insts_after_terminals {
        let block = insts.block.unwrap();
        let terminal_index = find_terminal_index(code, block);
        debug_assert!(terminal_index < code.block(block).size() - 1);
        let insts_to_move: Vec<Inst> = code.block(block).insts[terminal_index + 1..].to_vec();
        assert!(!insts_to_move.is_empty());

        let successors: Vec<BlockId> = code.block(block).successor_blocks().collect();
        for s in 0..code.block(block).num_successors() {
            let successor = code.block(block).successor_block(s);
            if !insts.has_non_tmp_effects && !insts.successors_where_defined_tmps_are_live.contains(&successor) {
                continue;
            }

            if code.block(successor).num_predecessors() == 1 && successors.iter().filter(|&&b| b == successor).count() == 1 {
                let index = if code.block(successor).at(0).clobbers_at_block_entry() { 1 } else { 0 };
                insertion_set.insert_insts(index, insts_to_move.clone());
                insertion_set.execute(code, successor);
            } else {
                let frequency = code.block(successor).frequency();
                let new_block = block_insertion_set.insert_before(code, successor, frequency);
                if code.block(successor).at(0).clobbers_at_block_entry() {
                    let first = code.block(successor).at(0).clone();
                    code.block_mut(new_block).append(first);
                }
                for inst in &insts_to_move {
                    code.block_mut(new_block).append(inst.clone());
                }
                let origin = insts_to_move.last().unwrap().origin;
                code.block_mut(new_block).append(Inst::new(Opcode::Jump, origin, &[]));
                code.block_mut(new_block).successors.push(FrequentedBlock::new(successor));
                code.block_mut(block).successors[s].block = new_block;
            }
        }

        code.block_mut(block).insts.truncate(terminal_index + 1);
    }

    if block_insertion_set.execute(code) {
        code.reset_reachability();
    }
    true
}
