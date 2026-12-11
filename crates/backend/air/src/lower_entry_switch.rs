// Ported from JavaScriptCore b3/air/AirLowerEntrySwitch.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::{max_frequency, BlockId, FrequencyClass, FrequentedBlock};
use crate::code::Code;
use crate::opcode::Opcode;
use std::collections::{HashMap, HashSet};

pub fn lower_entry_switch(code: &mut Code) -> bool {
    code.set_last_phase_name("lowerEntrySwitch");
    let num_entrypoints = code.num_prologue_generators();
    let first = code.at(0).expect("no first block");

    let mut seen: HashSet<BlockId> = HashSet::new();
    let mut worklist: Vec<BlockId> = Vec::new();
    for b in code.blocks() {
        if code.block(b).last().kind.opcode == Opcode::EntrySwitch && seen.insert(b) {
            worklist.push(b);
        }
    }
    if seen.is_empty() {
        code.set_entrypoints(vec![FrequentedBlock::new(first); num_entrypoints]);
        return false;
    }
    while let Some(b) = worklist.pop() {
        for &p in &code.block(b).predecessors.clone() {
            if seen.insert(p) {
                worklist.push(p);
            }
        }
    }
    assert!(seen.contains(&first));
    let seen_in_order: Vec<BlockId> = code.blocks().into_iter().filter(|b| seen.contains(b)).collect();

    let mut entrypoint_frequencies = vec![FrequencyClass::Rare; num_entrypoints];
    for b in code.blocks() {
        let block = code.block(b);
        if block.last().kind.opcode != Opcode::EntrySwitch {
            continue;
        }
        for i in (0..num_entrypoints).rev() {
            entrypoint_frequencies[i] = max_frequency(entrypoint_frequencies[i], block.successor(i).frequency);
        }
    }

    let fix_entry_switch = |code: &mut Code, block: BlockId, entrypoint_index: usize| {
        let b = code.block_mut(block);
        if b.last().kind.opcode != Opcode::EntrySwitch {
            return;
        }
        let target = b.successor(entrypoint_index);
        b.last_mut().kind.opcode = Opcode::Jump;
        b.successors = vec![target];
    };

    let mut entrypoints = vec![FrequentedBlock::with_frequency(first, entrypoint_frequencies[0])];
    for entrypoint_index in 1..num_entrypoints {
        let mut map: HashMap<BlockId, BlockId> = HashMap::new();
        for &b in &seen_in_order {
            let freq = code.block(b).frequency();
            map.insert(b, code.add_block(freq));
        }
        entrypoints.push(FrequentedBlock::with_frequency(map[&first], entrypoint_frequencies[entrypoint_index]));
        for &b in &seen_in_order {
            let new_block = map[&b];
            let insts = code.block(b).insts.clone();
            let mut successors = code.block(b).successors.clone();
            for s in &mut successors {
                if let Some(&r) = map.get(&s.block) {
                    s.block = r;
                }
            }
            let nb = code.block_mut(new_block);
            nb.insts = insts;
            nb.successors = successors;
            fix_entry_switch(code, new_block, entrypoint_index);
        }
    }
    for &b in &seen_in_order {
        fix_entry_switch(code, b, 0);
    }
    code.set_entrypoints(entrypoints);
    code.reset_reachability();
    true
}
