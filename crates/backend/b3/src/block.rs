// Ported from JavaScriptCore b3/B3BasicBlock.h, B3BasicBlock.cpp, B3FrequencyClass.h, B3FrequentedBlock.h, BSD-2-Clause, Copyright Apple Inc.

use crate::value::{BlockId, ValueId};
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum FrequencyClass {
    #[default]
    Normal,
    Rare,
}

pub fn max_frequency(a: FrequencyClass, b: FrequencyClass) -> FrequencyClass {
    if a == FrequencyClass::Normal || b == FrequencyClass::Normal { FrequencyClass::Normal } else { FrequencyClass::Rare }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FrequentedBlock {
    pub block: BlockId,
    pub frequency: FrequencyClass,
}

impl FrequentedBlock {
    pub fn new(block: BlockId) -> FrequentedBlock {
        FrequentedBlock { block, frequency: FrequencyClass::Normal }
    }
    pub fn with(block: BlockId, frequency: FrequencyClass) -> FrequentedBlock {
        FrequentedBlock { block, frequency }
    }
    pub fn is_rare(&self) -> bool {
        self.frequency == FrequencyClass::Rare
    }
}

impl From<BlockId> for FrequentedBlock {
    fn from(block: BlockId) -> FrequentedBlock {
        FrequentedBlock::new(block)
    }
}

impl fmt::Display for FrequentedBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.block.0)?;
        if self.is_rare() {
            write!(f, "/Rare")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct BasicBlock {
    pub(crate) index: u32,
    pub values: Vec<ValueId>,
    pub successors: Vec<FrequentedBlock>,
    pub predecessors: Vec<BlockId>,
    pub frequency: f64,
}

impl BasicBlock {
    pub(crate) fn new(index: u32, frequency: f64) -> BasicBlock {
        BasicBlock { index, values: Vec::new(), successors: Vec::new(), predecessors: Vec::new(), frequency }
    }
    pub fn id(&self) -> BlockId {
        BlockId(self.index)
    }
    pub fn index(&self) -> usize {
        self.index as usize
    }
    pub fn size(&self) -> usize {
        self.values.len()
    }
    pub fn at(&self, index: usize) -> ValueId {
        self.values[index]
    }
    pub fn last(&self) -> ValueId {
        *self.values.last().expect("empty block")
    }
    pub fn num_successors(&self) -> usize {
        self.successors.len()
    }
    pub fn successor(&self, index: usize) -> FrequentedBlock {
        self.successors[index]
    }
    pub fn successor_block(&self, index: usize) -> BlockId {
        self.successors[index].block
    }
    pub fn successor_blocks(&self) -> impl Iterator<Item = BlockId> + '_ {
        self.successors.iter().map(|s| s.block)
    }
    pub fn taken(&self) -> FrequentedBlock {
        self.successors[0]
    }
    pub fn not_taken(&self) -> FrequentedBlock {
        self.successors[1]
    }
    pub fn fall_through(&self) -> FrequentedBlock {
        *self.successors.last().unwrap()
    }
    pub fn num_predecessors(&self) -> usize {
        self.predecessors.len()
    }
    pub fn predecessor(&self, index: usize) -> BlockId {
        self.predecessors[index]
    }
    pub fn contains_predecessor(&self, block: BlockId) -> bool {
        self.predecessors.contains(&block)
    }
    pub fn add_predecessor(&mut self, block: BlockId) -> bool {
        if self.predecessors.contains(&block) {
            return false;
        }
        self.predecessors.push(block);
        true
    }
    pub fn remove_predecessor(&mut self, block: BlockId) -> bool {
        let before = self.predecessors.len();
        self.predecessors.retain(|&p| p != block);
        before != self.predecessors.len()
    }
    pub fn replace_predecessor(&mut self, from: BlockId, to: BlockId) -> bool {
        let mut changed = false;
        for p in self.predecessors.iter_mut() {
            if *p == from {
                *p = to;
                changed = true;
            }
        }
        if changed {
            let mut seen = Vec::new();
            self.predecessors.retain(|p| {
                if seen.contains(p) {
                    false
                } else {
                    seen.push(*p);
                    true
                }
            });
        }
        changed
    }
    pub fn replace_successor(&mut self, from: BlockId, to: BlockId) -> bool {
        let mut changed = false;
        for s in self.successors.iter_mut() {
            if s.block == from {
                s.block = to;
                changed = true;
            }
        }
        changed
    }
    pub fn successor_for_frequency(&self, index: usize) -> FrequencyClass {
        self.successors[index].frequency
    }
}
