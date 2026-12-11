// Ported from JavaScriptCore b3/air/AirLowerEntrySwitch.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::{max_frequency, BlockId, FrequencyClass, FrequentedBlock};
use crate::code::Code;
use crate::opcode::Opcode;

pub fn lower_entry_switch(code: &mut Code) -> bool {
    code.set_last_phase_name("lowerEntrySwitch");

    let num_entrypoints = code.proc().num_entrypoints();
    let first = code.at(0).expect("no first block");

    if !code.proc().uses_entry_switch() {
        code.set_entrypoints(vec![FrequentedBlock::new(first); num_entrypoints]);
        return false;
    }

    let mut seen = vec![false; code.size()];
    let mut any_seen = false;
    let mut worklist: Vec<BlockId> = Vec::new();
    for b in code.blocks() {
        if code.block(b).last().kind.opcode == Opcode::EntrySwitch {
            let index = code.block(b).index() as usize;
            if !seen[index] {
                seen[index] = true;
                any_seen = true;
                worklist.push(b);
            }
        }
    }

    if !any_seen {
        code.set_entrypoints(vec![FrequentedBlock::new(first); num_entrypoints]);
        return false;
    }

    while let Some(b) = worklist.pop() {
        for i in 0..code.block(b).num_predecessors() {
            let p = code.block(b).predecessor(i);
            let index = code.block(p).index() as usize;
            if !seen[index] {
                seen[index] = true;
                worklist.push(p);
            }
        }
    }

    assert!(seen[code.block(first).index() as usize]);

    let seen_values: Vec<BlockId> = (0..seen.len()).filter(|&i| seen[i]).filter_map(|i| code.at(i)).collect();

    let mut entrypoint_frequencies = vec![FrequencyClass::Rare; num_entrypoints];
    for b in code.blocks() {
        let block = code.block(b);
        if block.last().kind.opcode != Opcode::EntrySwitch {
            continue;
        }
        for entrypoint_index in (0..num_entrypoints).rev() {
            entrypoint_frequencies[entrypoint_index] =
                max_frequency(entrypoint_frequencies[entrypoint_index], block.successor(entrypoint_index).frequency);
        }
    }

    let fix_entry_switch = |code: &mut Code, block: BlockId, entrypoint_index: usize| {
        let b = code.block_mut(block);
        if b.last().kind.opcode != Opcode::EntrySwitch {
            return;
        }
        let target = b.successor(entrypoint_index);
        b.last_mut().kind.opcode = Opcode::Jump;
        b.successors.truncate(1);
        b.successors[0] = target;
    };

    let mut entrypoints = vec![FrequentedBlock::with_frequency(first, entrypoint_frequencies[0])];
    let mut map: Vec<Option<BlockId>> = vec![None; code.size()];
    for entrypoint_index in 1..num_entrypoints {
        map.clear();
        map.resize(code.size(), None);
        for &block in &seen_values {
            let frequency = code.block(block).frequency();
            map[code.block(block).index() as usize] = Some(code.add_block(frequency));
        }
        entrypoints.push(FrequentedBlock::with_frequency(
            map[code.block(first).index() as usize].unwrap(),
            entrypoint_frequencies[entrypoint_index],
        ));
        for &block in &seen_values {
            let new_block = map[code.block(block).index() as usize].unwrap();
            let insts = code.block(block).insts.clone();
            for inst in insts {
                code.block_mut(new_block).append(inst);
            }
            let mut successors = code.block(block).successors.clone();
            for successor in &mut successors {
                if let Some(Some(replacement)) = map.get(code.block(successor.block).index() as usize) {
                    successor.block = *replacement;
                }
            }
            code.block_mut(new_block).successors = successors;
            fix_entry_switch(code, new_block, entrypoint_index);
        }
    }
    for &block in &seen_values {
        fix_entry_switch(code, block, 0);
    }

    code.set_entrypoints(entrypoints);
    code.reset_reachability();
    true
}
