// Ported from JavaScriptCore b3/air/AirInsertionSet.h, AirInsertionSet.cpp and AirBlockInsertionSet.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::{BasicBlock, BlockId};
use crate::code::Code;
use crate::inst::Inst;

#[derive(Default)]
pub struct InsertionSet {
    insertions: Vec<(usize, Inst)>,
}

impl InsertionSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_inst(&mut self, index: usize, inst: Inst) {
        self.insertions.push((index, inst));
    }

    pub fn insert(&mut self, index: usize, inst: Inst) {
        self.insert_inst(index, inst);
    }

    pub fn insert_insts(&mut self, index: usize, insts: Vec<Inst>) {
        for inst in insts {
            self.insertions.push((index, inst));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.insertions.is_empty()
    }

    pub fn execute_on(&mut self, block: &mut BasicBlock) {
        for (_, inst) in &self.insertions {
            debug_assert!(inst.is_set());
            let _ = inst;
        }
        if self.insertions.is_empty() {
            return;
        }
        self.insertions.sort_by_key(|(i, _)| *i);
        let old = std::mem::take(&mut block.insts);
        let mut result = Vec::with_capacity(old.len() + self.insertions.len());
        let mut ins = std::mem::take(&mut self.insertions).into_iter().peekable();
        for (i, inst) in old.into_iter().enumerate() {
            while let Some((idx, _)) = ins.peek() {
                if *idx > i {
                    break;
                }
                result.push(ins.next().unwrap().1);
            }
            result.push(inst);
        }
        for (_, inst) in ins {
            result.push(inst);
        }
        block.insts = result;
    }

    pub fn execute(&mut self, code: &mut Code, block: BlockId) {
        let b = code.block_mut(block);
        self.execute_on(b);
    }
}

pub struct BlockInsertionSet {
    insertions: Vec<(usize, BlockId)>,
}

impl BlockInsertionSet {
    pub fn new() -> Self {
        BlockInsertionSet { insertions: Vec::new() }
    }

    pub fn insert(&mut self, code: &mut Code, index: usize, frequency: f64) -> BlockId {
        let id = code.add_block(frequency);
        code.block_list().pop();
        self.insertions.push((index, id));
        id
    }

    pub fn insert_before(&mut self, code: &mut Code, before: BlockId, frequency: f64) -> BlockId {
        let index = code.block(before).index() as usize;
        self.insert(code, index, frequency)
    }

    pub fn insert_after(&mut self, code: &mut Code, after: BlockId, frequency: f64) -> BlockId {
        let index = code.block(after).index() as usize + 1;
        self.insert(code, index, frequency)
    }

    pub fn execute(&mut self, code: &mut Code) -> bool {
        if self.insertions.is_empty() {
            return false;
        }
        self.insertions.sort_by_key(|(i, _)| *i);
        let old: Vec<Option<BlockId>> = std::mem::take(code.block_list());
        let mut result: Vec<Option<BlockId>> = Vec::with_capacity(old.len() + self.insertions.len());
        let mut ins = std::mem::take(&mut self.insertions).into_iter().peekable();
        for (i, b) in old.into_iter().enumerate() {
            while let Some((idx, _)) = ins.peek() {
                if *idx > i {
                    break;
                }
                result.push(Some(ins.next().unwrap().1));
            }
            result.push(b);
        }
        for (_, b) in ins {
            result.push(Some(b));
        }
        let order: Vec<BlockId> = result.into_iter().flatten().collect();
        code.adopt_block_order(&order);
        true
    }
}

impl Default for BlockInsertionSet {
    fn default() -> Self {
        Self::new()
    }
}
