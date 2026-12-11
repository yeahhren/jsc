// Ported from JavaScriptCore b3/air/AirBitMatrixLiveness.h, BSD-2-Clause, Copyright Oven, Inc.

use crate::basic_block::BlockId;
use crate::cfg::{append_node_indices_in_order, BitVector, GraphOrder};
use crate::code::Code;
use crate::limits::*;

pub struct LowestFirstWorklist {
    words: Vec<u64>,
    lower_bound: usize,
}

impl LowestFirstWorklist {
    pub fn new(size: usize) -> Self {
        LowestFirstWorklist { words: vec![0; size.div_ceil(64)], lower_bound: 0 }
    }

    pub fn add(&mut self, position: u32) {
        self.words[position as usize / 64] |= 1u64 << (position % 64);
        self.lower_bound = self.lower_bound.min(position as usize);
    }

    pub fn take_lowest(&mut self) -> Option<u32> {
        for word_index in self.lower_bound / 64..self.words.len() {
            let word = self.words[word_index];
            if word == 0 {
                continue;
            }
            self.words[word_index] = word & (word - 1);
            self.lower_bound = word_index * 64 + word.trailing_zeros() as usize;
            return Some(self.lower_bound as u32);
        }
        self.lower_bound = self.words.len() * 64;
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BitMatrixLivenessStatus {
    NotComputed,
    Solved,
    GaveUp,
}

pub trait BitMatrixAdapter {
    const RECORDS_LAYOUT_BOUNDARIES: bool = false;
    fn num_indices(&self) -> u32;
    fn needs_live_at_tail(&self, code: &Code, block: BlockId) -> bool;
    fn fill_rows(&mut self, code: &Code, block: BlockId, first_word: usize, number_of_words: usize, gen: &mut [u64], kill: &mut [u64], tail: &mut [u64]) -> bool;
    fn will_compute_in_slices(&mut self, _words_per_slice: usize) {}
    fn supports_next_block_in_slice(&self) -> bool {
        false
    }
    fn next_block_in_slice(&self, _first_word: usize, _number_of_words: usize) -> Option<u32> {
        None
    }
}

pub struct Workset {
    words: Vec<u64>,
}

impl Workset {
    pub fn new(number_of_words: usize) -> Self {
        Workset { words: vec![0; number_of_words] }
    }

    pub fn add(&mut self, index: u32) {
        self.words[index as usize / 64] |= 1u64 << (index % 64);
    }

    pub fn remove(&mut self, index: u32) {
        self.words[index as usize / 64] &= !(1u64 << (index % 64));
    }

    pub fn contains(&self, index: u32) -> bool {
        (self.words[index as usize / 64] >> (index % 64)) & 1 != 0
    }

    pub fn words(&self) -> &[u64] {
        &self.words
    }

    pub fn mutable_words(&mut self) -> &mut [u64] {
        &mut self.words
    }

    pub fn for_each_set_bit(&self, mut func: impl FnMut(u32)) {
        for (word_index, &w) in self.words.iter().enumerate() {
            let mut word = w;
            while word != 0 {
                func((word_index * 64 + word.trailing_zeros() as usize) as u32);
                word &= word - 1;
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct TailSegment {
    row: u32,
    first_word: u32,
    number_of_words: u32,
    offset_in_store: usize,
}

#[derive(Clone, Copy)]
struct IndexAtBlock {
    block_index: u32,
    index: u32,
}

#[derive(Default)]
struct IndicesByBlock {
    unsorted: Vec<IndexAtBlock>,
    first_of_block: Vec<u32>,
    indices: Vec<u32>,
}

impl IndicesByBlock {
    fn append(&mut self, block_index: u32, index: u32) {
        self.unsorted.push(IndexAtBlock { block_index, index });
    }

    fn size(&self) -> usize {
        self.unsorted.len()
    }

    fn shrink(&mut self, size: usize) {
        self.unsorted.truncate(size);
    }

    fn sort_by_block(&mut self, number_of_blocks: u32) {
        self.first_of_block = vec![0; number_of_blocks as usize + 1];
        for entry in &self.unsorted {
            self.first_of_block[entry.block_index as usize] += 1;
        }
        let mut sum = 0;
        for first in self.first_of_block.iter_mut() {
            let v = *first;
            *first = sum;
            sum += v;
        }
        self.indices = vec![0; self.unsorted.len()];
        for entry in &self.unsorted {
            let slot = &mut self.first_of_block[entry.block_index as usize];
            self.indices[*slot as usize] = entry.index;
            *slot += 1;
        }
        for block_index in (1..=number_of_blocks as usize).rev() {
            self.first_of_block[block_index] = self.first_of_block[block_index - 1];
        }
        self.first_of_block[0] = 0;
        self.unsorted.clear();
    }

    fn for_each_of(&self, block_index: u32, mut func: impl FnMut(u32)) {
        if self.first_of_block.is_empty() {
            return;
        }
        for i in self.first_of_block[block_index as usize]..self.first_of_block[block_index as usize + 1] {
            func(self.indices[i as usize]);
        }
    }
}

fn for_each_in_difference(minuend: &[u64], subtrahend: Option<&[u64]>, first_word: usize, number_of_words: usize, mut func: impl FnMut(u32)) {
    for word_index in 0..number_of_words {
        let mut word = minuend[word_index] & !subtrahend.map_or(0, |s| s[word_index]);
        while word != 0 {
            func(((first_word + word_index) * 64 + word.trailing_zeros() as usize) as u32);
            word &= word - 1;
        }
    }
}

#[derive(Clone, Copy)]
struct TransferWord {
    gen: u64,
    kill: u64,
    index: u32,
}

#[derive(Clone, Copy, Default)]
struct Union {
    a: u32,
    b: u32,
    result: u32,
}

struct SliceRows {
    words_per_row: usize,
    words_per_chunk: usize,
    rows_per_chunk_shift: u32,
    number_of_rows: u32,
    chunks: Vec<Vec<u64>>,
    number_of_slots_pointing_to: Vec<u32>,
    free_rows: Vec<u32>,
    scratch_rows: u32,
    scratch_gen: Vec<u64>,
    scratch_kill: Vec<u64>,
    scratch_tail: Vec<u64>,
    transfer_words: Vec<TransferWord>,
    first_transfer_word: Vec<u32>,
    number_of_transfer_words: Vec<u32>,
    head: Vec<u32>,
    tail: Vec<u32>,
    last_union: Union,
}

impl SliceRows {
    fn new(number_of_positions: u32) -> Self {
        let n = number_of_positions as usize;
        SliceRows {
            words_per_row: 0,
            words_per_chunk: 0,
            rows_per_chunk_shift: 0,
            number_of_rows: 0,
            chunks: Vec::new(),
            number_of_slots_pointing_to: Vec::new(),
            free_rows: Vec::new(),
            scratch_rows: 0,
            scratch_gen: Vec::new(),
            scratch_kill: Vec::new(),
            scratch_tail: Vec::new(),
            transfer_words: Vec::new(),
            first_transfer_word: vec![0; n],
            number_of_transfer_words: vec![0; n],
            head: vec![0; n],
            tail: vec![0; n],
            last_union: Union::default(),
        }
    }

    fn begin_slice(&mut self, words_per_row: usize) {
        if self.chunks.is_empty() {
            const WORDS_PER_CHUNK: usize = 1 << 17;
            self.words_per_chunk = WORDS_PER_CHUNK.max(words_per_row);
            self.rows_per_chunk_shift = (usize::BITS - (self.words_per_chunk / words_per_row).leading_zeros()) - 1;
        }
        assert!((words_per_row << self.rows_per_chunk_shift) <= self.words_per_chunk);
        self.words_per_row = words_per_row;
        self.number_of_rows = 0;
        self.free_rows.clear();
        self.last_union = Union::default();
        self.transfer_words.clear();
        self.add_rows(1);
        self.scratch_rows = self.add_rows(3);
        self.scratch_gen = vec![0; words_per_row];
        self.scratch_kill = vec![0; words_per_row];
        self.scratch_tail = vec![0; words_per_row];
    }

    fn offset_in_chunk(&self, row: u32) -> usize {
        (row & ((1u32 << self.rows_per_chunk_shift) - 1)) as usize * self.words_per_row
    }

    fn at(&self, row: u32) -> &[u64] {
        let offset = self.offset_in_chunk(row);
        &self.chunks[(row >> self.rows_per_chunk_shift) as usize][offset..offset + self.words_per_row]
    }

    fn at_mut(&mut self, row: u32) -> &mut [u64] {
        let offset = self.offset_in_chunk(row);
        let words = self.words_per_row;
        &mut self.chunks[(row >> self.rows_per_chunk_shift) as usize][offset..offset + words]
    }

    fn scratch_rows_mut(&mut self) -> (&mut [u64], &mut [u64], &mut [u64]) {
        let words = self.words_per_row;
        (&mut self.scratch_gen[..words], &mut self.scratch_kill[..words], &mut self.scratch_tail[..words])
    }

    fn take_scratch_rows(&mut self, position: u32) {
        let words = self.words_per_row;
        let p = position as usize;
        self.first_transfer_word[p] = self.transfer_words.len() as u32;
        let mut any_in_tail = 0u64;
        let mut transfers = Vec::new();
        let tail_copy: Vec<u64>;
        {
            let (gen, kill, tail) = self.scratch_rows_mut();
            for i in 0..words {
                any_in_tail |= tail[i];
                if gen[i] | kill[i] == 0 {
                    continue;
                }
                transfers.push(TransferWord { gen: gen[i], kill: kill[i], index: i as u32 });
                gen[i] = 0;
                kill[i] = 0;
            }
            tail_copy = tail.to_vec();
            if any_in_tail != 0 {
                tail.fill(0);
            }
        }
        self.transfer_words.extend(transfers);
        self.number_of_transfer_words[p] = self.transfer_words.len() as u32 - self.first_transfer_word[p];
        if any_in_tail == 0 {
            return;
        }
        let row = self.take_row();
        self.at_mut(row).copy_from_slice(&tail_copy);
        self.set_tail(position, row);
    }

    fn changes_set(&self, position: u32) -> bool {
        self.number_of_transfer_words[position as usize] != 0
    }

    fn for_each_word_of_named_indices(&self, position: u32, mut func: impl FnMut(u32, u64)) {
        if !self.changes_set(position) {
            return;
        }
        let first = self.first_transfer_word[position as usize] as usize;
        let n = self.number_of_transfer_words[position as usize] as usize;
        for transfer in &self.transfer_words[first..first + n] {
            func(transfer.index, transfer.gen | transfer.kill);
        }
    }

    fn head_of(&self, position: u32) -> u32 {
        self.head[position as usize]
    }

    fn tail_of(&self, position: u32) -> u32 {
        self.tail[position as usize]
    }

    fn set_head(&mut self, position: u32, row: u32) {
        let before = std::mem::replace(&mut self.head[position as usize], row);
        self.point_to(before, row);
    }

    fn set_tail(&mut self, position: u32, row: u32) {
        let before = std::mem::replace(&mut self.tail[position as usize], row);
        self.point_to(before, row);
    }

    fn forget(&mut self, position: u32) {
        self.head[position as usize] = 0;
        self.tail[position as usize] = 0;
        self.number_of_transfer_words[position as usize] = 0;
    }

    fn add_rows(&mut self, count: u32) -> u32 {
        let first = self.add_rows_without_clearing(count);
        for row in first..first + count {
            self.at_mut(row).fill(0);
        }
        first
    }

    fn unite(&mut self, a: u32, b: u32) -> u32 {
        if a == b || b == 0 {
            return a;
        }
        if a == 0 {
            return b;
        }
        if self.last_union.a == a && self.last_union.b == b {
            return self.last_union.result;
        }
        let mut result = self.take_row();
        let words_of_a = self.at(a).to_vec();
        let words_of_b = self.at(b).to_vec();
        let mut only_in_a = 0u64;
        let mut only_in_b = 0u64;
        {
            let words_of_result = self.at_mut(result);
            for i in 0..words_of_a.len() {
                words_of_result[i] = words_of_a[i] | words_of_b[i];
                only_in_a |= words_of_a[i] & !words_of_b[i];
                only_in_b |= words_of_b[i] & !words_of_a[i];
            }
        }
        if only_in_a == 0 || only_in_b == 0 {
            self.free_rows.push(result);
            result = if only_in_b != 0 { b } else { a };
        }
        self.last_union = Union { a, b, result };
        result
    }

    fn apply_transfer(&mut self, position: u32, current: u32) -> u32 {
        let tail_row = self.tail[position as usize];
        let result = self.take_row();
        let words_of_tail = self.at(tail_row).to_vec();
        let words_of_current = self.at(current).to_vec();
        let first = self.first_transfer_word[position as usize] as usize;
        let n = self.number_of_transfer_words[position as usize] as usize;
        let transfers: Vec<TransferWord> = self.transfer_words[first..first + n].to_vec();
        let mut differs_from_tail = 0u64;
        let mut differs_from_current = 0u64;
        let mut any = 0u64;
        {
            let words_of_result = self.at_mut(result);
            words_of_result.copy_from_slice(&words_of_tail);
            for transfer in &transfers {
                let word = transfer.gen | (words_of_tail[transfer.index as usize] & !transfer.kill);
                words_of_result[transfer.index as usize] = word;
                differs_from_tail |= word ^ words_of_tail[transfer.index as usize];
            }
            for i in 0..words_of_result.len() {
                differs_from_current |= words_of_result[i] ^ words_of_current[i];
                any |= words_of_result[i];
            }
        }
        if differs_from_current != 0 && differs_from_tail != 0 && any != 0 {
            return result;
        }
        self.free_rows.push(result);
        if differs_from_current == 0 {
            return current;
        }
        if any != 0 {
            tail_row
        } else {
            0
        }
    }

    fn add_rows_without_clearing(&mut self, count: u32) -> u32 {
        let first = self.number_of_rows;
        self.number_of_rows += count;
        while ((self.chunks.len() as u32) << self.rows_per_chunk_shift) < self.number_of_rows {
            self.chunks.push(vec![0; self.words_per_chunk]);
        }
        if (self.number_of_slots_pointing_to.len() as u32) < self.number_of_rows {
            self.number_of_slots_pointing_to.resize(self.number_of_rows as usize, 0);
        }
        for row in first..self.number_of_rows {
            self.number_of_slots_pointing_to[row as usize] = 0;
        }
        first
    }

    fn take_row(&mut self) -> u32 {
        match self.free_rows.pop() {
            Some(row) => row,
            None => self.add_rows_without_clearing(1),
        }
    }

    fn point_to(&mut self, before: u32, row: u32) {
        if row != 0 {
            self.number_of_slots_pointing_to[row as usize] += 1;
        }
        if before == 0 {
            return;
        }
        self.number_of_slots_pointing_to[before as usize] -= 1;
        if self.number_of_slots_pointing_to[before as usize] != 0 {
            return;
        }
        self.free_rows.push(before);
        if before == self.last_union.a || before == self.last_union.b || before == self.last_union.result {
            self.last_union = Union::default();
        }
    }
}

const NONE: u32 = u32::MAX;

#[derive(Default)]
struct BlocksInPostOrder {
    block_indexes: Vec<u32>,
    position_of_block: Vec<u32>,
    first_predecessor: Vec<u32>,
    predecessors: Vec<u32>,
    previous_in_layout: Vec<u32>,
    next_in_layout: Vec<u32>,
}

impl BlocksInPostOrder {
    fn predecessors_of(&self, position: u32) -> &[u32] {
        let begin = self.first_predecessor[position as usize] as usize;
        let end = self.first_predecessor[position as usize + 1] as usize;
        &self.predecessors[begin..end]
    }
}

pub struct BitMatrixLiveness<A: BitMatrixAdapter> {
    pub adapter: A,
    words_per_set: usize,
    store: Vec<u64>,
    row_of_block: Vec<Option<u32>>,
    first_segment_of_row: Vec<u32>,
    tail_segments: Vec<TailSegment>,
    live_only_at_tail: IndicesByBlock,
    live_only_at_head_of_next_block: IndicesByBlock,
    live_at_head_of_first_block: Vec<u32>,
    live_at_head_offset: usize,
    live_at_tail_offset: usize,
    uses_slices: bool,
    has_counted_gaps_as_live: bool,
    max_boundary_indices: usize,
    status: BitMatrixLivenessStatus,
}

impl<A: BitMatrixAdapter> BitMatrixLiveness<A> {
    pub fn new(adapter: A) -> Self {
        BitMatrixLiveness {
            adapter,
            words_per_set: 0,
            store: Vec::new(),
            row_of_block: Vec::new(),
            first_segment_of_row: Vec::new(),
            tail_segments: Vec::new(),
            live_only_at_tail: IndicesByBlock::default(),
            live_only_at_head_of_next_block: IndicesByBlock::default(),
            live_at_head_of_first_block: Vec::new(),
            live_at_head_offset: 0,
            live_at_tail_offset: 0,
            uses_slices: false,
            has_counted_gaps_as_live: false,
            max_boundary_indices: usize::MAX,
            status: BitMatrixLivenessStatus::NotComputed,
        }
    }

    pub fn compute(&mut self, code: &Code) {
        debug_assert!(self.status == BitMatrixLivenessStatus::NotComputed);
        self.words_per_set = (self.adapter.num_indices() as usize).div_ceil(64);
        if code.size() * self.words_per_set > MAX_WORDS_PER_LIVENESS_MATRIX {
            self.compute_in_slices(code);
        } else {
            self.compute_dense(code);
        }
    }

    pub fn status(&self) -> BitMatrixLivenessStatus {
        self.status
    }

    pub fn count_gaps_as_live_past(&mut self, max_boundary_indices: usize) {
        self.max_boundary_indices = max_boundary_indices;
    }

    pub fn has_counted_gaps_as_live(&self) -> bool {
        self.has_counted_gaps_as_live
    }

    pub fn words_per_set(&self) -> usize {
        self.words_per_set
    }

    pub fn make_workset(&self) -> Workset {
        Workset::new(self.words_per_set)
    }

    pub fn copy_live_at_tail_into(&self, code: &Code, workset: &mut Workset, block: BlockId) {
        debug_assert!(self.status == BitMatrixLivenessStatus::Solved);
        let block_index = code.block(block).index() as usize;
        let words = workset.mutable_words();
        if self.uses_slices {
            for w in words.iter_mut().take(self.words_per_set) {
                *w = 0;
            }
            let row = self.row_of_block[block_index].expect("block has no live-at-tail row") as usize;
            for i in self.first_segment_of_row[row]..self.first_segment_of_row[row + 1] {
                let segment = self.tail_segments[i as usize];
                let tail = &self.store[self.live_at_tail_offset + segment.offset_in_store..];
                for word in 0..segment.number_of_words as usize {
                    words[segment.first_word as usize + word] = tail[word];
                }
            }
            return;
        }
        let start = self.live_at_tail_offset + block_index * self.words_per_set;
        words[..self.words_per_set].copy_from_slice(&self.store[start..start + self.words_per_set]);
    }

    fn dense_row(&self, offset: usize, block_index: usize) -> &[u64] {
        let start = offset + block_index * self.words_per_set;
        &self.store[start..start + self.words_per_set]
    }

    pub fn for_each_live_only_at_tail(&self, code: &Code, block: BlockId, func: impl FnMut(u32)) {
        debug_assert!(A::RECORDS_LAYOUT_BOUNDARIES);
        debug_assert!(self.status == BitMatrixLivenessStatus::Solved);
        let block_index = code.block(block).index();
        if self.uses_slices {
            self.live_only_at_tail.for_each_of(block_index, func);
            return;
        }
        let next = code.find_next_block(block);
        let tail = self.dense_row(self.live_at_tail_offset, block_index as usize);
        let head_of_next = next.map(|n| self.dense_row(self.live_at_head_offset, code.block(n).index() as usize));
        for_each_in_difference(tail, head_of_next, 0, self.words_per_set, func);
    }

    pub fn for_each_live_only_at_head_of_next_block(&self, code: &Code, block: BlockId, func: impl FnMut(u32)) {
        debug_assert!(A::RECORDS_LAYOUT_BOUNDARIES);
        debug_assert!(self.status == BitMatrixLivenessStatus::Solved);
        let block_index = code.block(block).index();
        if self.uses_slices {
            self.live_only_at_head_of_next_block.for_each_of(block_index, func);
            return;
        }
        let Some(next) = code.find_next_block(block) else {
            return;
        };
        let head_of_next = self.dense_row(self.live_at_head_offset, code.block(next).index() as usize);
        let tail = self.dense_row(self.live_at_tail_offset, block_index as usize);
        for_each_in_difference(head_of_next, Some(tail), 0, self.words_per_set, func);
    }

    pub fn for_each_live_at_head_of_first_block(&self, code: &Code, mut func: impl FnMut(u32)) {
        debug_assert!(A::RECORDS_LAYOUT_BOUNDARIES);
        debug_assert!(self.status == BitMatrixLivenessStatus::Solved);
        if self.uses_slices {
            for &index in &self.live_at_head_of_first_block {
                func(index);
            }
            return;
        }
        let first = code.find_first_block_index(0);
        if first == code.size() {
            return;
        }
        let head = self.dense_row(self.live_at_head_offset, first);
        for_each_in_difference(head, None, 0, self.words_per_set, func);
    }

    fn propagate_liveness(code: &Code, store: &mut [u64], words: usize, words_per_matrix: usize, gens: &[u64], kills: &[u64], block_index: u32, mut did_change_tail: impl FnMut(u32)) {
        let bi = block_index as usize * words;
        let mut changed = 0u64;
        for i in 0..words {
            let new_head = gens[bi + i] | (store[words_per_matrix + bi + i] & !kills[bi + i]);
            changed |= new_head ^ store[bi + i];
            store[bi + i] = new_head;
        }
        if changed == 0 {
            return;
        }
        let block = code.at(block_index as usize).unwrap();
        for &predecessor in &code.block(block).predecessors {
            let pi = code.block(predecessor).index() as usize * words;
            let mut predecessor_changed = 0u64;
            for i in 0..words {
                let head = store[bi + i];
                let tail = &mut store[words_per_matrix + pi + i];
                predecessor_changed |= head & !*tail;
                *tail |= head;
            }
            if predecessor_changed != 0 {
                did_change_tail(code.block(predecessor).index());
            }
        }
    }

    fn compute_dense(&mut self, code: &Code) {
        let words_per_set = self.words_per_set;
        let words_per_matrix = code.size() * words_per_set;
        let mut store = vec![0u64; 2 * words_per_matrix];
        let mut gens = vec![0u64; words_per_matrix];
        let mut kills = vec![0u64; words_per_matrix];

        let mut worklist: Vec<u32> = Vec::new();
        let mut is_dirty = vec![0u8; code.size()];
        for block in code.blocks() {
            let bi = code.block(block).index() as usize;
            let range = bi * words_per_set..(bi + 1) * words_per_set;
            let tail_range = words_per_matrix + range.start..words_per_matrix + range.end;
            if !self.adapter.fill_rows(code, block, 0, words_per_set, &mut gens[range.clone()], &mut kills[range], &mut store[tail_range]) {
                continue;
            }
            is_dirty[bi] = 1;
            worklist.push(bi as u32);
        }

        if code.size() >= MIN_BLOCKS_TO_SOLVE_LIVENESS_IN_POST_ORDER as usize {
            let blocks_in_post_order = Self::compute_blocks_in_post_order(code);
            let mut position_of_block = vec![0u32; code.size()];
            for (position, &b) in blocks_in_post_order.iter().enumerate() {
                position_of_block[b as usize] = position as u32;
            }
            let mut ordered_worklist = LowestFirstWorklist::new(blocks_in_post_order.len());
            for &block_index in &worklist {
                ordered_worklist.add(position_of_block[block_index as usize]);
            }
            worklist.clear();
            while let Some(position) = ordered_worklist.take_lowest() {
                Self::propagate_liveness(code, &mut store, words_per_set, words_per_matrix, &gens, &kills, blocks_in_post_order[position as usize], |predecessor_index| {
                    ordered_worklist.add(position_of_block[predecessor_index as usize]);
                });
            }
        }

        while let Some(block_index) = worklist.pop() {
            is_dirty[block_index as usize] = 0;
            Self::propagate_liveness(code, &mut store, words_per_set, words_per_matrix, &gens, &kills, block_index, |predecessor_index| {
                if is_dirty[predecessor_index as usize] != 0 {
                    return;
                }
                is_dirty[predecessor_index as usize] = 1;
                worklist.push(predecessor_index);
            });
        }

        self.store = store;
        self.live_at_head_offset = 0;
        self.live_at_tail_offset = words_per_matrix;
        self.status = BitMatrixLivenessStatus::Solved;
    }

    fn compute_blocks_in_post_order(code: &Code) -> Vec<u32> {
        let mut blocks_in_post_order: Vec<u32> = Vec::new();
        let mut is_in_order = BitVector::new(code.size());
        append_node_indices_in_order(&code.cfg(), GraphOrder::PostOrder, &mut is_in_order, &mut blocks_in_post_order);
        for block in code.blocks() {
            let index = code.block(block).index() as usize;
            if !is_in_order.quick_set(index) {
                blocks_in_post_order.push(index as u32);
            }
        }
        blocks_in_post_order
    }

    fn sort_segments_by_row(&mut self, segments: &[TailSegment], number_of_rows: u32) {
        self.first_segment_of_row = vec![0; number_of_rows as usize + 1];
        for segment in segments {
            self.first_segment_of_row[segment.row as usize] += 1;
        }
        let mut sum = 0;
        for first in self.first_segment_of_row.iter_mut() {
            let v = *first;
            *first = sum;
            sum += v;
        }
        self.tail_segments = vec![TailSegment::default(); segments.len()];
        for segment in segments {
            let slot = &mut self.first_segment_of_row[segment.row as usize];
            self.tail_segments[*slot as usize] = *segment;
            *slot += 1;
        }
        for row in (1..=number_of_rows as usize).rev() {
            self.first_segment_of_row[row] = self.first_segment_of_row[row - 1];
        }
        self.first_segment_of_row[0] = 0;
    }

    fn order_blocks(code: &Code) -> BlocksInPostOrder {
        let mut order = BlocksInPostOrder { block_indexes: Self::compute_blocks_in_post_order(code), ..Default::default() };
        order.position_of_block = vec![0; code.size()];
        for (position, &b) in order.block_indexes.iter().enumerate() {
            order.position_of_block[b as usize] = position as u32;
        }
        for &block_index in &order.block_indexes {
            order.first_predecessor.push(order.predecessors.len() as u32);
            let block = code.at(block_index as usize).unwrap();
            for &predecessor in &code.block(block).predecessors {
                order.predecessors.push(order.position_of_block[code.block(predecessor).index() as usize]);
            }
        }
        order.first_predecessor.push(order.predecessors.len() as u32);
        if A::RECORDS_LAYOUT_BOUNDARIES {
            order.previous_in_layout = vec![NONE; order.block_indexes.len()];
            order.next_in_layout = vec![NONE; order.block_indexes.len()];
            let mut previous = NONE;
            for block in code.blocks() {
                let position = order.position_of_block[code.block(block).index() as usize];
                order.previous_in_layout[position as usize] = previous;
                if previous != NONE {
                    order.next_in_layout[previous as usize] = position;
                }
                previous = position;
            }
        }
        order
    }

    fn record_boundary_after(&mut self, rows: &SliceRows, order: &BlocksInPostOrder, first_word: usize, position: u32) {
        let words = rows.words_per_row;
        let next = order.next_in_layout[position as usize];
        let has_next = next != NONE;
        if has_next && rows.tail_of(position) == rows.head_of(next) {
            return;
        }
        let block_index = order.block_indexes[position as usize];
        let tail = rows.at(rows.tail_of(position));
        let head_of_next = if has_next { Some(rows.at(rows.head_of(next))) } else { None };
        let live_only_at_tail = &mut self.live_only_at_tail;
        for_each_in_difference(tail, head_of_next, first_word, words, |index| live_only_at_tail.append(block_index, index));
        let Some(head_of_next) = head_of_next else {
            return;
        };
        let live_only_at_head = &mut self.live_only_at_head_of_next_block;
        for_each_in_difference(head_of_next, Some(tail), first_word, words, |index| live_only_at_head.append(block_index, index));
    }

    fn record_boundaries_of_slice(
        &mut self,
        rows: &SliceRows,
        order: &BlocksInPostOrder,
        first_word: usize,
        visited_positions: &[u32],
        last_slice_recording_boundary_after: &mut [u32],
        slice_number: u32,
    ) {
        let size_at_tail = self.live_only_at_tail.size();
        let size_at_head = self.live_only_at_head_of_next_block.size();
        let size_at_first_block = self.live_at_head_of_first_block.len();
        let max_size = if self.max_boundary_indices == usize::MAX {
            self.max_boundary_indices
        } else {
            size_at_tail + size_at_head + self.max_boundary_indices / self.words_per_set * rows.words_per_row
        };
        for &position in visited_positions {
            if last_slice_recording_boundary_after[position as usize] != slice_number {
                last_slice_recording_boundary_after[position as usize] = slice_number;
                self.record_boundary_after(rows, order, first_word, position);
            }
            if self.live_only_at_tail.size() + self.live_only_at_head_of_next_block.size() > max_size {
                self.live_only_at_tail.shrink(size_at_tail);
                self.live_only_at_head_of_next_block.shrink(size_at_head);
                self.live_at_head_of_first_block.truncate(size_at_first_block);
                self.record_boundaries_of_slice_without_gaps(rows, order, first_word, visited_positions);
                return;
            }
            let previous = order.previous_in_layout[position as usize];
            if previous != NONE {
                if last_slice_recording_boundary_after[previous as usize] != slice_number {
                    last_slice_recording_boundary_after[previous as usize] = slice_number;
                    self.record_boundary_after(rows, order, first_word, previous);
                }
                continue;
            }
            let live_at_head_of_first_block = &mut self.live_at_head_of_first_block;
            for_each_in_difference(rows.at(rows.head_of(position)), None, first_word, rows.words_per_row, |index| {
                live_at_head_of_first_block.push(index)
            });
        }
    }

    fn record_boundaries_of_slice_without_gaps(&mut self, rows: &SliceRows, order: &BlocksInPostOrder, first_word: usize, visited_positions: &[u32]) {
        self.has_counted_gaps_as_live = true;
        let words = rows.words_per_row;
        let mut positions = visited_positions.to_vec();
        positions.sort_by_key(|&position| order.block_indexes[position as usize]);
        let number_of_positions = positions.len();

        struct LastBlock {
            ordinal: usize,
            bit: u32,
        }

        let mut last_blocks: Vec<LastBlock> = Vec::new();
        let mut live_later = vec![0u64; words];
        for ordinal in (0..number_of_positions).rev() {
            let head = rows.at(rows.head_of(positions[ordinal]));
            let tail = rows.at(rows.tail_of(positions[ordinal]));
            for i in 0..words {
                let live = head[i] | tail[i];
                let mut word = live & !live_later[i];
                while word != 0 {
                    last_blocks.push(LastBlock { ordinal, bit: (i * 64 + word.trailing_zeros() as usize) as u32 });
                    word &= word - 1;
                }
                live_later[i] |= live;
            }
        }

        let mut across_previous = vec![0u64; words];
        let mut across_next = vec![0u64; words];
        let mut named = vec![0u64; words];
        let mut head_of_this = vec![0u64; words];
        let mut tail_of_previous = vec![0u64; words];
        let mut tail_of_this = live_later;

        let live_only_at_tail = &mut self.live_only_at_tail;
        let live_only_at_head = &mut self.live_only_at_head_of_next_block;
        let mut record_boundary_after = |position: u32, tail: &[u64], head_of_next: Option<&[u64]>| {
            let block_index = order.block_indexes[position as usize];
            for_each_in_difference(tail, head_of_next, first_word, words, |index| live_only_at_tail.append(block_index, index));
            let Some(head_of_next) = head_of_next else {
                return;
            };
            for_each_in_difference(head_of_next, Some(tail), first_word, words, |index| live_only_at_head.append(block_index, index));
        };

        for ordinal in 0..number_of_positions {
            let position = positions[ordinal];
            let head = rows.at(rows.head_of(position));
            let tail = rows.at(rows.tail_of(position));
            for i in 0..words {
                across_next[i] = across_previous[i] | head[i] | tail[i];
                named[i] = 0;
            }
            while let Some(last) = last_blocks.last() {
                if last.ordinal != ordinal {
                    break;
                }
                across_next[last.bit as usize / 64] &= !(1u64 << (last.bit % 64));
                last_blocks.pop();
            }
            rows.for_each_word_of_named_indices(position, |word_index, named_in_word| {
                named[word_index as usize] = named_in_word;
            });
            for i in 0..words {
                let in_gap = across_previous[i] & across_next[i] & !named[i];
                head_of_this[i] = head[i] | in_gap;
                tail_of_this[i] = tail[i] | in_gap;
            }
            let previous = order.previous_in_layout[position as usize];
            if previous != NONE {
                let tail_for_previous = if ordinal != 0 && positions[ordinal - 1] == previous { &tail_of_previous } else { &across_previous };
                record_boundary_after(previous, tail_for_previous, Some(&head_of_this));
            } else {
                for_each_in_difference(&head_of_this, None, first_word, words, |index| self.live_at_head_of_first_block.push(index));
            }
            let next = order.next_in_layout[position as usize];
            if next == NONE {
                record_boundary_after(position, &tail_of_this, None);
            } else if ordinal + 1 == number_of_positions || positions[ordinal + 1] != next {
                record_boundary_after(position, &tail_of_this, Some(&across_next));
            }
            std::mem::swap(&mut tail_of_this, &mut tail_of_previous);
            std::mem::swap(&mut across_next, &mut across_previous);
        }
    }

    fn compute_in_slices(&mut self, code: &Code) {
        self.uses_slices = true;
        let number_of_blocks = code.size();
        self.row_of_block = vec![None; number_of_blocks];
        let mut number_of_rows = 0u32;
        for block in code.blocks() {
            if self.adapter.needs_live_at_tail(code, block) {
                self.row_of_block[code.block(block).index() as usize] = Some(number_of_rows);
                number_of_rows += 1;
            }
        }

        let mut segments: Vec<TailSegment> = Vec::new();
        let min_words_per_slice = if number_of_rows != 0 { MIN_WORDS_PER_LIVENESS_SLICE } else { MIN_WORDS_PER_LIVENESS_SLICE_WITHOUT_TAILS };
        let words_per_slice = min_words_per_slice.max(MAX_WORDS_PER_LIVENESS_MATRIX / number_of_blocks);
        self.adapter.will_compute_in_slices(words_per_slice);

        let order = Self::order_blocks(code);
        let number_of_positions = order.block_indexes.len() as u32;
        let mut rows = SliceRows::new(number_of_positions);
        let mut last_slice_visiting = vec![0u32; number_of_positions as usize];
        let mut last_slice_recording_boundary_after = if A::RECORDS_LAYOUT_BOUNDARIES { vec![0u32; number_of_positions as usize] } else { Vec::new() };
        let mut visited_positions: Vec<u32> = Vec::new();
        let mut slice_number = 0u32;
        let mut worklist = LowestFirstWorklist::new(number_of_positions as usize);

        let mut first_word = 0;
        while first_word < self.words_per_set {
            let words = words_per_slice.min(self.words_per_set - first_word);
            rows.begin_slice(words);
            slice_number += 1;
            visited_positions.clear();

            let mut fill_rows_of = |this: &mut Self, rows: &mut SliceRows, visited_positions: &mut Vec<u32>, worklist: &mut LowestFirstWorklist, block: BlockId| {
                let filled = {
                    let (gen, kill, tail) = rows.scratch_rows_mut();
                    this.adapter.fill_rows(code, block, first_word, words, gen, kill, tail)
                };
                if !filled {
                    return;
                }
                let position = order.position_of_block[code.block(block).index() as usize];
                rows.take_scratch_rows(position);
                if last_slice_visiting[position as usize] != slice_number {
                    last_slice_visiting[position as usize] = slice_number;
                    visited_positions.push(position);
                }
                worklist.add(position);
            };

            if self.adapter.supports_next_block_in_slice() {
                while let Some(block_index) = self.adapter.next_block_in_slice(first_word, words) {
                    let block = code.at(block_index as usize).unwrap();
                    fill_rows_of(self, &mut rows, &mut visited_positions, &mut worklist, block);
                }
            } else {
                for block in code.blocks() {
                    fill_rows_of(self, &mut rows, &mut visited_positions, &mut worklist, block);
                }
            }

            while let Some(position) = worklist.take_lowest() {
                let head = if rows.changes_set(position) { rows.apply_transfer(position, rows.head_of(position)) } else { rows.tail_of(position) };
                if head == rows.head_of(position) {
                    continue;
                }
                rows.set_head(position, head);
                for &predecessor in order.predecessors_of(position) {
                    let united = rows.unite(rows.tail_of(predecessor), head);
                    if united == rows.tail_of(predecessor) {
                        continue;
                    }
                    rows.set_tail(predecessor, united);
                    if last_slice_visiting[predecessor as usize] != slice_number {
                        last_slice_visiting[predecessor as usize] = slice_number;
                        visited_positions.push(predecessor);
                    }
                    worklist.add(predecessor);
                }
            }

            if A::RECORDS_LAYOUT_BOUNDARIES {
                self.record_boundaries_of_slice(&rows, &order, first_word, &visited_positions, &mut last_slice_recording_boundary_after, slice_number);
            }

            if number_of_rows != 0 {
                for &position in &visited_positions {
                    let row = self.row_of_block[order.block_indexes[position as usize] as usize];
                    if let Some(row) = row {
                        if rows.tail_of(position) != 0 {
                            segments.push(TailSegment { row, first_word: first_word as u32, number_of_words: words as u32, offset_in_store: self.store.len() });
                            self.store.extend_from_slice(rows.at(rows.tail_of(position)));
                        }
                    }
                }
            }

            for &position in &visited_positions {
                rows.forget(position);
            }

            if self.store.len() > MAX_WORDS_OF_LIVENESS_AT_TAILS {
                self.status = BitMatrixLivenessStatus::GaveUp;
                return;
            }
            first_word += words_per_slice;
        }

        self.live_at_tail_offset = 0;
        self.sort_segments_by_row(&segments, number_of_rows);
        if A::RECORDS_LAYOUT_BOUNDARIES {
            self.live_only_at_tail.sort_by_block(number_of_blocks as u32);
            self.live_only_at_head_of_next_block.sort_by_block(number_of_blocks as u32);
        }
        self.status = BitMatrixLivenessStatus::Solved;
    }
}
