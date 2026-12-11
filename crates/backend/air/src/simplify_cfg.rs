// Ported from JavaScriptCore b3/air/AirSimplifyCFG.cpp and b3/B3BasicBlockUtils.h, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::{BlockId, FrequencyClass};
use crate::code::Code;
use crate::inst::Inst;
use crate::opcode::Opcode;
use std::collections::HashMap;

pub const MIN_PREDECESSORS_FOR_INDEXED_LIST: usize = 64;

fn add_predecessor(code: &mut Code, block: BlockId, predecessor: BlockId) -> bool {
    let predecessors = &mut code.block_mut(block).predecessors;
    if predecessors.contains(&predecessor) {
        return false;
    }
    predecessors.push(predecessor);
    true
}

fn remove_predecessor(code: &mut Code, block: BlockId, predecessor: BlockId) -> bool {
    let predecessors = &mut code.block_mut(block).predecessors;
    for i in 0..predecessors.len() {
        if predecessors[i] == predecessor {
            let last = predecessors.pop().unwrap();
            if i < predecessors.len() {
                predecessors[i] = last;
            }
            debug_assert!(!predecessors.contains(&predecessor));
            return true;
        }
    }
    false
}

struct IndexedList {
    indices: HashMap<BlockId, usize>,
    has_duplicate_predecessor: bool,
}

#[derive(Default)]
pub struct LargePredecessorLists {
    lists: HashMap<BlockId, IndexedList>,
}

impl LargePredecessorLists {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, code: &mut Code, block: BlockId, predecessor: BlockId) -> bool {
        let Some(indices) = self.try_get_indices(code, block) else {
            return add_predecessor(code, block, predecessor);
        };
        let predecessors = &mut code.block_mut(block).predecessors;
        if indices.contains_key(&predecessor) {
            return false;
        }
        indices.insert(predecessor, predecessors.len());
        predecessors.push(predecessor);
        true
    }

    pub fn remove(&mut self, code: &mut Code, block: BlockId, predecessor: BlockId) -> bool {
        let Some(indices) = self.try_get_indices(code, block) else {
            return remove_predecessor(code, block, predecessor);
        };
        let Some(index) = indices.remove(&predecessor) else {
            return false;
        };
        let predecessors = &mut code.block_mut(block).predecessors;
        let last = predecessors.pop().unwrap();
        if index < predecessors.len() {
            predecessors[index] = last;
            indices.insert(last, index);
        }
        true
    }

    pub fn replace(&mut self, code: &mut Code, block: BlockId, from: BlockId, to: BlockId) -> bool {
        let mut changed = self.remove(code, block, from);
        changed |= self.add(code, block, to);
        changed
    }

    fn try_get_indices(&mut self, code: &Code, block: BlockId) -> Option<&mut HashMap<BlockId, usize>> {
        let is_small = code.block(block).num_predecessors() < MIN_PREDECESSORS_FOR_INDEXED_LIST;
        if is_small && self.lists.is_empty() {
            return None;
        }
        if !self.lists.contains_key(&block) {
            if is_small {
                return None;
            }
            let mut list = IndexedList { indices: HashMap::new(), has_duplicate_predecessor: false };
            let predecessors = &code.block(block).predecessors;
            for (i, &p) in predecessors.iter().enumerate() {
                if list.indices.contains_key(&p) {
                    list.has_duplicate_predecessor = true;
                } else {
                    list.indices.insert(p, i);
                }
            }
            self.lists.insert(block, list);
        }
        let found = self.lists.get_mut(&block).unwrap();
        if found.has_duplicate_predecessor {
            None
        } else {
            Some(&mut found.indices)
        }
    }
}

pub fn simplify_cfg(code: &mut Code) -> bool {
    code.set_last_phase_name("simplifyCFG");

    let mut changed = false;
    let validate_at_each_phase = code.proc().should_validate_ir_at_each_phase();
    let mut lists = LargePredecessorLists::new();
    let check_predecessor_validity = |code: &Code, block: BlockId| {
        for successor in code.block(block).successor_blocks() {
            assert!(code.block(successor).contains_predecessor(block));
        }
    };
    let check_predecessor_validity_of_all_blocks = |code: &Code| {
        if !validate_at_each_phase {
            return;
        }
        for block in code.blocks() {
            check_predecessor_validity(code, block);
        }
    };
    check_predecessor_validity_of_all_blocks(code);
    for block in code.blocks() {
        if validate_at_each_phase {
            check_predecessor_validity(code, block);
        }

        if code.block(block).num_successors() == 0 {
            continue;
        }

        for successor_index in 0..code.block(block).num_successors() {
            let successor = code.block(block).successor_block(successor_index);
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
                    lists.add(code, new_successor, current);
                    current = next;
                }
                lists.add(code, new_successor, block);
                code.block_mut(block).successors[successor_index].block = new_successor;
                changed = true;
            }
        }

        if code.block(block).num_successors() > 1 && !code.block(block).last().has_non_control_effects() {
            let b = code.block(block);
            let mut all_same = true;
            let first_successor = b.successor_block(0);
            for i in 1..b.num_successors() {
                if b.successor_block(i) != first_successor {
                    all_same = false;
                    break;
                }
            }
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

                let successor_insts = std::mem::take(&mut code.block_mut(successor).insts);
                code.block_mut(block).insts.reserve(successor_insts.len());
                code.block_mut(block).insts.extend(successor_insts);

                let successor_successors = std::mem::take(&mut code.block_mut(successor).successors);
                code.block_mut(block).successors = successor_successors;

                code.block_mut(successor).insts = vec![Inst::new(Opcode::Oops, origin, &[])];
                code.block_mut(successor).successors.clear();

                let new_successors: Vec<BlockId> = code.block(block).successor_blocks().collect();
                for new_successor in new_successors {
                    lists.replace(code, new_successor, successor, block);
                }

                changed = true;
            }
        }
    }
    check_predecessor_validity_of_all_blocks(code);

    if changed {
        code.reset_reachability();
    }

    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arg::Arg;
    use crate::basic_block::FrequentedBlock;
    use crate::inst::Origin;
    use crate::masm::RelationalCondition;
    use crate::width::GP;

    fn jump(code: &mut Code, from: BlockId, to: BlockId) {
        code.block_mut(from).append(Inst::new(Opcode::Jump, Origin::default(), &[]));
        code.block_mut(from).successors = vec![FrequentedBlock::new(to)];
    }

    #[test]
    fn forwards_through_jump_only_blocks_and_merges() {
        let mut code = Code::new(2);
        let root = code.add_block(1.0);
        let a = code.add_block(1.0);
        let b = code.add_block(1.0);
        let end = code.add_block(1.0);
        jump(&mut code, root, a);
        jump(&mut code, a, b);
        jump(&mut code, b, end);
        code.block_mut(end).append(Inst::new(Opcode::Ret64, Origin::default(), &[Arg::from(crate::reg::Reg::from(crate::reg::GPRInfo::RETURN_VALUE_GPR))]));
        code.reset_reachability();
        assert!(simplify_cfg(&mut code));
    while simplify_cfg(&mut code) {}
        assert_eq!(code.blocks().len(), 1);
        assert_eq!(code.block(root).last().kind.opcode, Opcode::Ret64);
    }

    #[test]
    fn branch_to_same_successor_becomes_jump() {
        let mut code = Code::new(2);
        let root = code.add_block(1.0);
        let left = code.add_block(1.0);
        let end = code.add_block(1.0);
        let x = code.new_tmp(GP);
        code.block_mut(root).append(Inst::new(
            Opcode::Branch32,
            Origin::default(),
            &[Arg::rel_cond(RelationalCondition::Equal), Arg::from(x), Arg::imm(0)],
        ));
        code.block_mut(root).successors = vec![FrequentedBlock::new(left), FrequentedBlock::new(left)];
        code.block_mut(left).append(Inst::new(Opcode::Move, Origin::default(), &[Arg::imm(1), Arg::from(x)]));
        jump(&mut code, left, end);
        code.block_mut(end).append(Inst::new(Opcode::Ret64, Origin::default(), &[Arg::from(x)]));
        code.reset_reachability();
        assert!(simplify_cfg(&mut code));
    while simplify_cfg(&mut code) {}
        assert_eq!(code.block(root).num_successors(), 0);
    }
}
