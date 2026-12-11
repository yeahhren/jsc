// Ported from JavaScriptCore b3/B3InsertionSet.h, B3InsertionSet.cpp, B3BlockInsertionSet.h, B3BlockInsertionSet.cpp, B3GenericBlockInsertionSet.h, BSD-2-Clause, Copyright Apple Inc.

use crate::block::FrequentedBlock;
use crate::opcode::*;
use crate::origin::Origin;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::value::{BlockId, ValueId};

#[derive(Default)]
pub struct InsertionSet {
    insertions: Vec<(usize, ValueId)>,
}

impl InsertionSet {
    pub fn new() -> InsertionSet {
        InsertionSet::default()
    }
    pub fn is_empty(&self) -> bool {
        self.insertions.is_empty()
    }
    pub fn insert_value(&mut self, index: usize, value: ValueId) -> ValueId {
        self.insertions.push((index, value));
        value
    }
    pub fn insert(&mut self, proc: &mut Procedure, index: usize, kind: impl Into<Kind>, origin: Origin, children: &[ValueId]) -> ValueId {
        let v = proc.new_value(kind, origin, children);
        self.insert_value(index, v)
    }
    pub fn insert_typed(&mut self, proc: &mut Procedure, index: usize, kind: impl Into<Kind>, ty: Type, origin: Origin, children: &[ValueId]) -> ValueId {
        let v = proc.new_typed_value(kind, ty, origin, children);
        self.insert_value(index, v)
    }
    pub fn insert_int_constant(&mut self, proc: &mut Procedure, index: usize, origin: Origin, ty: Type, value: i64) -> ValueId {
        let v = proc.add_int_constant(origin, ty, value);
        self.insert_value(index, v)
    }
    pub fn insert_int_constant_like(&mut self, proc: &mut Procedure, index: usize, like: ValueId, value: i64) -> ValueId {
        let v = proc.add_int_constant_like(like, value);
        self.insert_value(index, v)
    }
    pub fn insert_bottom(&mut self, proc: &mut Procedure, index: usize, origin: Origin, ty: Type) -> ValueId {
        let v = proc.add_bottom(origin, ty);
        self.insert_value(index, v)
    }
    pub fn insert_bottom_like(&mut self, proc: &mut Procedure, index: usize, like: ValueId) -> ValueId {
        let v = proc.add_bottom_like(like);
        self.insert_value(index, v)
    }
    pub fn insert_clone(&mut self, proc: &mut Procedure, index: usize, value: ValueId) -> ValueId {
        let v = proc.clone_value(value);
        self.insert_value(index, v)
    }
    pub fn execute(&mut self, proc: &mut Procedure, block: BlockId) {
        if self.insertions.is_empty() {
            return;
        }
        for &(_, v) in &self.insertions {
            proc.value_mut(v).owner = Some(block);
        }
        self.insertions.sort_by_key(|&(index, _)| index);
        let old = std::mem::take(&mut proc.block_mut(block).values);
        let mut result = Vec::with_capacity(old.len() + self.insertions.len());
        let mut next = 0;
        for (i, v) in old.into_iter().enumerate() {
            while next < self.insertions.len() && self.insertions[next].0 <= i {
                result.push(self.insertions[next].1);
                next += 1;
            }
            result.push(v);
        }
        while next < self.insertions.len() {
            result.push(self.insertions[next].1);
            next += 1;
        }
        proc.block_mut(block).values = result;
        self.insertions.clear();
    }
}

#[derive(Default)]
pub struct BlockInsertionSet {
    insertions: Vec<(usize, BlockId)>,
}

impl BlockInsertionSet {
    pub fn new() -> BlockInsertionSet {
        BlockInsertionSet::default()
    }
    fn position_of(proc: &Procedure, block: BlockId) -> usize {
        proc.block_order().iter().position(|&b| b == block).expect("block not in procedure")
    }
    fn insert_at(&mut self, proc: &mut Procedure, index: usize, frequency: f64) -> BlockId {
        let block = proc.add_block(frequency);
        self.insertions.push((index, block));
        block
    }
    pub fn insert(&mut self, proc: &mut Procedure, index: usize, frequency: f64) -> BlockId {
        self.insert_at(proc, index, frequency)
    }
    pub fn insert_before(&mut self, proc: &mut Procedure, before: BlockId, frequency: Option<f64>) -> BlockId {
        let freq = frequency.unwrap_or_else(|| proc.block(before).frequency);
        let index = Self::position_of(proc, before);
        self.insert_at(proc, index, freq)
    }
    pub fn insert_after(&mut self, proc: &mut Procedure, after: BlockId, frequency: Option<f64>) -> BlockId {
        let freq = frequency.unwrap_or_else(|| proc.block(after).frequency);
        let index = Self::position_of(proc, after) + 1;
        self.insert_at(proc, index, freq)
    }
    pub fn split_forward(&mut self, proc: &mut Procedure, block: BlockId, value_index: &mut usize, insertion_set: Option<&mut InsertionSet>, frequency: Option<f64>) -> BlockId {
        let value = proc.block(block).at(*value_index);
        let origin = proc.value(value).origin;
        let result = self.insert_before(proc, block, frequency);
        let moved: Vec<ValueId> = proc.block(block).values[..*value_index].to_vec();
        for &v in &moved {
            proc.value_mut(v).owner = Some(result);
        }
        proc.block_mut(result).values = moved;
        let jump = proc.new_typed_value(Jump, Type::Void, origin, &[]);
        proc.append(result, jump);
        proc.set_successors(result, &[FrequentedBlock::new(block)]);
        if let Some(set) = insertion_set {
            set.execute(proc, result);
        }
        proc.block_mut(block).values.drain(..*value_index);
        *value_index = 0;
        let preds = std::mem::take(&mut proc.block_mut(block).predecessors);
        proc.block_mut(result).predecessors = preds.clone();
        proc.block_mut(block).add_predecessor(result);
        for p in preds {
            proc.block_mut(p).replace_successor(block, result);
        }
        result
    }
    pub fn execute(&mut self, proc: &mut Procedure) -> bool {
        if self.insertions.is_empty() {
            return false;
        }
        let inserted: std::collections::HashSet<BlockId> = self.insertions.iter().map(|&(_, b)| b).collect();
        let base: Vec<BlockId> = proc.block_order().iter().copied().filter(|b| !inserted.contains(b)).collect();
        self.insertions.sort_by_key(|&(index, _)| index);
        let mut order = Vec::with_capacity(base.len() + self.insertions.len());
        let mut next = 0;
        for (i, b) in base.into_iter().enumerate() {
            while next < self.insertions.len() && self.insertions[next].0 <= i {
                order.push(self.insertions[next].1);
                next += 1;
            }
            order.push(b);
        }
        while next < self.insertions.len() {
            order.push(self.insertions[next].1);
            next += 1;
        }
        self.insertions.clear();
        proc.set_block_order(order);
        true
    }
}
