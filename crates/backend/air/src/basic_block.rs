// Ported from JavaScriptCore b3/air/AirBasicBlock.h, AirBasicBlock.cpp and b3/B3FrequentedBlock.h, BSD-2-Clause, Copyright Apple Inc.

use crate::inst::Inst;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct BlockId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum FrequencyClass {
    #[default]
    Normal,
    Rare,
}

pub fn max_frequency(a: FrequencyClass, b: FrequencyClass) -> FrequencyClass {
    if a == FrequencyClass::Normal || b == FrequencyClass::Normal {
        FrequencyClass::Normal
    } else {
        FrequencyClass::Rare
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FrequentedBlock {
    pub block: BlockId,
    pub frequency: FrequencyClass,
}

impl FrequentedBlock {
    pub fn new(block: BlockId) -> Self {
        FrequentedBlock { block, frequency: FrequencyClass::Normal }
    }

    pub fn with_frequency(block: BlockId, frequency: FrequencyClass) -> Self {
        FrequentedBlock { block, frequency }
    }

    pub fn block(&self) -> BlockId {
        self.block
    }

    pub fn is_rare(&self) -> bool {
        self.frequency == FrequencyClass::Rare
    }
}

impl From<BlockId> for FrequentedBlock {
    fn from(b: BlockId) -> Self {
        FrequentedBlock::new(b)
    }
}

pub const UNINSERTED_INDEX: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub struct BasicBlock {
    pub(crate) id: BlockId,
    pub(crate) index: u32,
    pub insts: Vec<Inst>,
    pub successors: Vec<FrequentedBlock>,
    pub predecessors: Vec<BlockId>,
    pub(crate) frequency: f64,
}

impl BasicBlock {
    pub(crate) fn new(id: BlockId, index: u32, frequency: f64) -> Self {
        BasicBlock { id, index, insts: Vec::new(), successors: Vec::new(), predecessors: Vec::new(), frequency }
    }

    pub fn id(&self) -> BlockId {
        self.id
    }

    pub fn index(&self) -> u32 {
        self.index
    }

    pub fn set_index(&mut self, index: u32) {
        self.index = index;
    }

    pub fn size(&self) -> usize {
        self.insts.len()
    }

    pub fn at(&self, index: usize) -> &Inst {
        &self.insts[index]
    }

    pub fn at_mut(&mut self, index: usize) -> &mut Inst {
        &mut self.insts[index]
    }

    pub fn get(&self, index: usize) -> Option<&Inst> {
        self.insts.get(index)
    }

    pub fn last(&self) -> &Inst {
        self.insts.last().expect("empty block")
    }

    pub fn last_mut(&mut self) -> &mut Inst {
        self.insts.last_mut().expect("empty block")
    }

    pub fn append(&mut self, inst: Inst) -> &mut Inst {
        self.insts.push(inst);
        self.insts.last_mut().unwrap()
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

    pub fn set_successors(&mut self, successors: &[FrequentedBlock]) {
        self.successors = successors.to_vec();
    }

    pub fn num_predecessors(&self) -> usize {
        self.predecessors.len()
    }

    pub fn predecessor(&self, index: usize) -> BlockId {
        self.predecessors[index]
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
        self.predecessors.retain(|&b| b != block);
        before != self.predecessors.len()
    }

    pub fn replace_predecessor(&mut self, from: BlockId, to: BlockId) -> bool {
        let mut changed = false;
        for p in &mut self.predecessors {
            if *p == from {
                *p = to;
                changed = true;
            }
        }
        changed
    }

    pub fn contains_predecessor(&self, block: BlockId) -> bool {
        self.predecessors.contains(&block)
    }

    pub fn frequency(&self) -> f64 {
        self.frequency
    }
}
