// Ported from JavaScriptCore b3/air/AirTmpBoundaryRows.h, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_early_def, is_early_use, is_late_def, is_late_use, Role};
use crate::basic_block::BlockId;
use crate::bit_matrix_liveness::{BitMatrixAdapter, BitMatrixLiveness};
use crate::code::Code;
use crate::tmp::Tmp;
use std::rc::Rc;

#[derive(Clone, Copy, Default, Debug)]
pub struct BlockEnds {
    pub first_inst: u32,
    pub exposed_uses: u32,
    pub defs: u32,
    pub uses_at_tail: u32,
}

#[derive(Clone, Default)]
pub struct BlockFacts {
    pub block_ends: Rc<[BlockEnds]>,
    pub exposed_uses: Rc<[u32]>,
    pub defs_in_blocks: Rc<[u32]>,
    pub uses_at_tails: Rc<[u32]>,
    pub crosses_boundary: Rc<[u8]>,
    pub index_to_column: Rc<[u32]>,
    pub number_of_columns: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Gen,
    Kill,
    Tail,
}

#[derive(Clone, Copy)]
struct Fact {
    block_index: u32,
    column: u32,
    row: Row,
}

pub struct TmpBoundaryRows {
    facts: BlockFacts,
    facts_by_slice: Vec<Fact>,
    end_of_slice: Vec<usize>,
    words_per_slice: usize,
    next_fact: std::cell::Cell<usize>,
}

impl TmpBoundaryRows {
    pub fn new(facts: BlockFacts) -> Self {
        TmpBoundaryRows { facts, facts_by_slice: Vec::new(), end_of_slice: Vec::new(), words_per_slice: 0, next_fact: std::cell::Cell::new(0) }
    }

    fn for_each_fact_of(&self, block_index: u32, mut func: impl FnMut(u32, Row)) {
        let begin = if block_index != 0 { self.facts.block_ends[block_index as usize - 1] } else { BlockEnds::default() };
        let end = self.facts.block_ends[block_index as usize];
        for i in begin.exposed_uses..end.exposed_uses {
            func(self.facts.index_to_column[self.facts.exposed_uses[i as usize] as usize], Row::Gen);
        }
        for i in begin.defs..end.defs {
            let index = self.facts.defs_in_blocks[i as usize];
            if self.facts.crosses_boundary[index as usize] != 0 {
                func(self.facts.index_to_column[index as usize], Row::Kill);
            }
        }
        for i in begin.uses_at_tail..end.uses_at_tail {
            func(self.facts.index_to_column[self.facts.uses_at_tails[i as usize] as usize], Row::Tail);
        }
    }
}

impl BitMatrixAdapter for TmpBoundaryRows {
    const RECORDS_LAYOUT_BOUNDARIES: bool = true;

    fn num_indices(&self) -> u32 {
        self.facts.number_of_columns
    }

    fn needs_live_at_tail(&self, _code: &Code, _block: BlockId) -> bool {
        false
    }

    fn will_compute_in_slices(&mut self, words_per_slice: usize) {
        self.words_per_slice = words_per_slice;
        let words_per_set = (self.facts.number_of_columns as usize).div_ceil(64);
        let number_of_blocks = self.facts.block_ends.len() as u32;
        let mut end_of_slice = vec![0usize; words_per_set.div_ceil(words_per_slice)];
        for block_index in 0..number_of_blocks {
            self.for_each_fact_of(block_index, |column, _| {
                end_of_slice[column as usize / 64 / words_per_slice] += 1;
            });
        }
        let mut number_of_facts = 0usize;
        for end in end_of_slice.iter_mut() {
            let v = *end;
            *end = number_of_facts;
            number_of_facts += v;
        }
        let mut facts_by_slice = vec![Fact { block_index: 0, column: 0, row: Row::Gen }; number_of_facts];
        for block_index in 0..number_of_blocks {
            self.for_each_fact_of(block_index, |column, row| {
                let slot = &mut end_of_slice[column as usize / 64 / words_per_slice];
                facts_by_slice[*slot] = Fact { block_index, column, row };
                *slot += 1;
            });
        }
        self.end_of_slice = end_of_slice;
        self.facts_by_slice = facts_by_slice;
    }

    fn supports_next_block_in_slice(&self) -> bool {
        true
    }

    fn next_block_in_slice(&self, first_word: usize, _number_of_words: usize) -> Option<u32> {
        let next_fact = self.next_fact.get();
        if next_fact == self.end_of_slice[first_word / self.words_per_slice] {
            return None;
        }
        Some(self.facts_by_slice[next_fact].block_index)
    }

    fn fill_rows(&mut self, code: &Code, block: BlockId, first_word: usize, number_of_words: usize, gen: &mut [u64], kill: &mut [u64], tail: &mut [u64]) -> bool {
        let mut has_fact = false;
        let mut set_bit = |bit: u32, row: Row| {
            debug_assert!((bit as usize / 64) < number_of_words);
            let words: &mut [u64] = match row {
                Row::Gen => gen,
                Row::Kill => kill,
                Row::Tail => tail,
            };
            words[bit as usize / 64] |= 1u64 << (bit % 64);
            has_fact = true;
        };
        let block_index = code.block(block).index();
        if self.words_per_slice == 0 {
            let begin = if block_index != 0 { self.facts.block_ends[block_index as usize - 1] } else { BlockEnds::default() };
            let end = self.facts.block_ends[block_index as usize];
            for i in begin.exposed_uses..end.exposed_uses {
                set_bit(self.facts.index_to_column[self.facts.exposed_uses[i as usize] as usize], Row::Gen);
            }
            for i in begin.defs..end.defs {
                let index = self.facts.defs_in_blocks[i as usize];
                if self.facts.crosses_boundary[index as usize] != 0 {
                    set_bit(self.facts.index_to_column[index as usize], Row::Kill);
                }
            }
            for i in begin.uses_at_tail..end.uses_at_tail {
                set_bit(self.facts.index_to_column[self.facts.uses_at_tails[i as usize] as usize], Row::Tail);
            }
            return has_fact;
        }
        let slice = first_word / self.words_per_slice;
        let mut next_fact = self.next_fact.get();
        while next_fact < self.end_of_slice[slice] && self.facts_by_slice[next_fact].block_index == block_index {
            let fact = self.facts_by_slice[next_fact];
            set_bit(fact.column - (first_word * 64) as u32, fact.row);
            next_fact += 1;
        }
        self.next_fact.set(next_fact);
        has_fact
    }
}

#[derive(Clone, Default)]
pub struct UsesAndDefsByBlock {
    pub block_ends: Vec<BlockEnds>,
    pub exposed_uses: Vec<u32>,
    pub defs: Vec<u32>,
    pub uses_at_tails: Vec<u32>,
    pub crosses_boundary: Vec<u8>,
    pub index_to_column: Vec<u32>,
    pub column_to_index: Vec<u32>,
}

impl UsesAndDefsByBlock {
    pub fn new(code: &Code, counts: impl Fn(Tmp) -> bool) -> Self {
        let mut result = UsesAndDefsByBlock::default();
        let number_of_indices = Tmp::linear_index_end(code) as usize;
        let mut stamps = vec![0u32; number_of_indices];
        result.crosses_boundary = vec![0; number_of_indices];
        result.block_ends = vec![BlockEnds::default(); code.size()];
        let mut mentions: Vec<(u32, Role)> = Vec::new();
        for block_index in 0..code.size() {
            let use_stamp = ((block_index as u32) + 1) << 1;
            let def_stamp = use_stamp | 1;
            if let Some(block) = code.at(block_index) {
                let size = code.block(block).size();
                for inst_index in 0..size {
                    mentions.clear();
                    code.block(block).at(inst_index).for_each_tmp_ref(|tmp, role, _, _| {
                        if counts(tmp) {
                            mentions.push((tmp.linear_index(code), role));
                        }
                    });
                    let note_use = |result: &mut UsesAndDefsByBlock, stamps: &mut Vec<u32>, index: u32| {
                        if (stamps[index as usize] | 1) == def_stamp {
                            return;
                        }
                        stamps[index as usize] = use_stamp;
                        result.crosses_boundary[index as usize] = 1;
                        result.exposed_uses.push(index);
                    };
                    let note_def = |result: &mut UsesAndDefsByBlock, stamps: &mut Vec<u32>, index: u32| {
                        if stamps[index as usize] == def_stamp {
                            return;
                        }
                        stamps[index as usize] = def_stamp;
                        result.defs.push(index);
                    };
                    for &(index, role) in &mentions {
                        if is_early_def(role) {
                            note_def(&mut result, &mut stamps, index);
                        }
                    }
                    for &(index, role) in &mentions {
                        if is_early_use(role) {
                            note_use(&mut result, &mut stamps, index);
                        }
                    }
                    for &(index, role) in &mentions {
                        if is_late_def(role) {
                            note_def(&mut result, &mut stamps, index);
                        }
                    }
                    for &(index, role) in &mentions {
                        if is_late_use(role) {
                            if inst_index + 1 < size {
                                note_use(&mut result, &mut stamps, index);
                                continue;
                            }
                            result.crosses_boundary[index as usize] = 1;
                            result.uses_at_tails.push(index);
                        }
                    }
                }
            }
            result.block_ends[block_index].exposed_uses = result.exposed_uses.len() as u32;
            result.block_ends[block_index].defs = result.defs.len() as u32;
            result.block_ends[block_index].uses_at_tail = result.uses_at_tails.len() as u32;
        }
        result.index_to_column = vec![0; number_of_indices];
        for index in 0..number_of_indices {
            if result.crosses_boundary[index] == 0 {
                continue;
            }
            result.index_to_column[index] = result.column_to_index.len() as u32;
            result.column_to_index.push(index as u32);
        }
        result
    }

    pub fn facts(&self) -> BlockFacts {
        BlockFacts {
            block_ends: self.block_ends.clone().into(),
            exposed_uses: self.exposed_uses.clone().into(),
            defs_in_blocks: self.defs.clone().into(),
            uses_at_tails: self.uses_at_tails.clone().into(),
            crosses_boundary: self.crosses_boundary.clone().into(),
            index_to_column: self.index_to_column.clone().into(),
            number_of_columns: self.column_to_index.len() as u32,
        }
    }
}

pub fn for_each_block_backwards(
    code: &Code,
    liveness: &BitMatrixLiveness<TmpBoundaryRows>,
    uses_and_defs: &UsesAndDefsByBlock,
    mut set_is_live: impl FnMut(u32, bool),
    mut at_tail: impl FnMut(BlockId),
    mut at_head: impl FnMut(BlockId),
) {
    for block_index in (0..code.size()).rev() {
        let Some(block) = code.at(block_index) else {
            continue;
        };
        liveness.for_each_live_only_at_head_of_next_block(code, block, |column| {
            set_is_live(uses_and_defs.column_to_index[column as usize], false);
        });
        liveness.for_each_live_only_at_tail(code, block, |column| {
            set_is_live(uses_and_defs.column_to_index[column as usize], true);
        });
        at_tail(block);
        let begin = if block_index != 0 { uses_and_defs.block_ends[block_index - 1] } else { BlockEnds::default() };
        let end = uses_and_defs.block_ends[block_index];
        for i in begin.defs..end.defs {
            set_is_live(uses_and_defs.defs[i as usize], false);
        }
        for i in begin.exposed_uses..end.exposed_uses {
            set_is_live(uses_and_defs.exposed_uses[i as usize], true);
        }
        at_head(block);
    }
}
