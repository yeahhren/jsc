// Ported from JavaScriptCore b3/air/AirPhaseInsertionSet.h and AirPhaseInsertionSet.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::BasicBlock;
use crate::inst::Inst;

pub struct PhaseInsertion {
    index: usize,
    phase: u32,
    element: Inst,
}

impl PhaseInsertion {
    pub fn new(index: usize, phase: u32, element: Inst) -> Self {
        PhaseInsertion { index, phase, element }
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn phase(&self) -> u32 {
        self.phase
    }

    fn less_than(&self, other: &PhaseInsertion) -> bool {
        if self.index != other.index {
            return self.index < other.index;
        }
        self.phase < other.phase
    }
}

#[derive(Default)]
pub struct PhaseInsertionSet {
    insertions: Vec<PhaseInsertion>,
}

impl PhaseInsertionSet {
    pub fn new() -> Self {
        PhaseInsertionSet { insertions: Vec::new() }
    }

    pub fn append_insertion(&mut self, insertion: PhaseInsertion) {
        self.insertions.push(insertion);
    }

    pub fn insert_inst(&mut self, index: usize, phase: u32, inst: Inst) {
        self.append_insertion(PhaseInsertion::new(index, phase, inst));
    }

    pub fn insert(&mut self, index: usize, phase: u32, inst: Inst) {
        self.insert_inst(index, phase, inst);
    }

    pub fn is_empty(&self) -> bool {
        self.insertions.is_empty()
    }

    pub fn execute(&mut self, block: &mut BasicBlock) {
        let n = self.insertions.len();
        for i in 0..n {
            let mut swapped = false;
            for j in 0..n - 1 - i {
                if self.insertions[j + 1].less_than(&self.insertions[j]) {
                    self.insertions.swap(j, j + 1);
                    swapped = true;
                }
            }
            if !swapped {
                break;
            }
        }
        if self.insertions.is_empty() {
            return;
        }
        let old = std::mem::take(&mut block.insts);
        let mut result = Vec::with_capacity(old.len() + self.insertions.len());
        let mut ins = std::mem::take(&mut self.insertions).into_iter().peekable();
        for (i, inst) in old.into_iter().enumerate() {
            while let Some(next) = ins.peek() {
                if next.index > i {
                    break;
                }
                result.push(ins.next().unwrap().element);
            }
            result.push(inst);
        }
        for insertion in ins {
            result.push(insertion.element);
        }
        block.insts = result;
    }
}
