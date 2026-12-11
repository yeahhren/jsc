// Ported from JavaScriptCore b3/air/AirSimplifyCFG.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::{BlockId, FrequencyClass};
use crate::code::Code;
use crate::inst::Inst;
use crate::opcode::Opcode;

pub fn simplify_cfg(code: &mut Code) -> bool {
    code.set_last_phase_name("simplifyCFG");
    let mut changed = false;
    for block in code.blocks() {
        if code.block(block).num_successors() == 0 {
            continue;
        }
        for si in 0..code.block(block).num_successors() {
            let successor = code.block(block).successor_block(si);
            let is_forwardable = |code: &Code, candidate: BlockId| {
                let c = code.block(candidate);
                candidate != block && c.size() == 1 && c.last().kind.opcode == Opcode::Jump && c.successor_block(0) != candidate
            };
            let mut saw_cycle = false;
            let mut slow = successor;
            let mut fast = successor;
            loop {
                if !is_forwardable(code, fast) {
                    break;
                }
                fast = code.block(fast).successor_block(0);
                if !is_forwardable(code, fast) {
                    break;
                }
                fast = code.block(fast).successor_block(0);
                slow = code.block(slow).successor_block(0);
                if slow == fast {
                    saw_cycle = true;
                    break;
                }
            }
            if !saw_cycle && fast != successor {
                let new_successor = fast;
                let mut current = successor;
                while current != new_successor {
                    let next = code.block(current).successor_block(0);
                    code.block_mut(current).successors[0].block = new_successor;
                    code.block_mut(new_successor).add_predecessor(current);
                    current = next;
                }
                code.block_mut(new_successor).add_predecessor(block);
                code.block_mut(block).successors[si].block = new_successor;
                changed = true;
            }
        }

        if code.block(block).num_successors() > 1 && !code.block(block).last().has_non_control_effects() {
            let b = code.block(block);
            let first = b.successor_block(0);
            let all_same = (1..b.num_successors()).all(|i| b.successor_block(i) == first);
            if all_same {
                let b = code.block_mut(block);
                let origin = b.last().origin;
                *b.last_mut() = Inst::new(Opcode::Jump, origin, &[]);
                b.successors.truncate(1);
                b.successors[0].frequency = FrequencyClass::Normal;
                changed = true;
            }
        }

        if code.block(block).num_successors() == 1 && !code.block(block).last().has_non_control_effects() {
            let successor = code.block(block).successor_block(0);
            if successor != block
                && code.block(successor).num_predecessors() == 1
                && !code.block(successor).at(0).clobbers_at_block_entry()
            {
                assert_eq!(code.block(successor).predecessor(0), block);
                let origin = code.block_mut(block).insts.pop().unwrap().origin;
                let succ_insts = std::mem::take(&mut code.block_mut(successor).insts);
                let succ_succs = std::mem::take(&mut code.block_mut(successor).successors);
                code.block_mut(block).insts.extend(succ_insts);
                code.block_mut(block).successors = succ_succs;
                code.block_mut(successor).insts = vec![Inst::new(Opcode::Oops, origin, &[])];
                let new_succs: Vec<BlockId> = code.block(block).successor_blocks().collect();
                for ns in new_succs {
                    code.block_mut(ns).replace_predecessor(successor, block);
                }
                changed = true;
            }
        }
    }
    if changed {
        code.reset_reachability();
    }
    changed
}
