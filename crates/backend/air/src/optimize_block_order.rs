// Ported from JavaScriptCore b3/air/AirOptimizeBlockOrder.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::{BlockId, FrequentedBlock};
use crate::cfg::{BlockSet, BlockWorklist};
use crate::code::Code;
use crate::inst::Inst;
use crate::limits::{
    ESTIMATED_BYTES_PER_INST, MAX_BYTES_FROM_GUARD_TO_RARE_BLOCK, MAX_BYTES_OF_RARE_BLOCK_NEAR_GUARD,
    MAX_RATIO_OF_BLOCK_TO_LIKELY_PREDECESSOR, MAX_SUCCESSORS_TO_BUBBLE_SORT, MIN_RATIO_OF_LIKELIER_EDGE,
};
use crate::opcode::Opcode;
use std::collections::VecDeque;
use crate::fx::HashMap;

fn is_x86() -> bool {
    cfg!(target_arch = "x86_64")
}

struct ChainWorklist {
    start_new_chain: bool,
    blocks: VecDeque<BlockId>,
}

impl ChainWorklist {
    fn new() -> ChainWorklist {
        ChainWorklist { start_new_chain: false, blocks: VecDeque::new() }
    }

    fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    fn size(&self) -> usize {
        self.blocks.len()
    }

    fn pop(&mut self, done: &BlockSet) -> Option<BlockId> {
        if self.start_new_chain {
            self.start_new_chain = false;
            return self.pop_new_chain(done);
        }
        self.pop_chain(done)
    }

    fn mark_start_new_chain(&mut self) {
        self.start_new_chain = true;
    }

    fn append(&mut self, block: BlockId) {
        self.blocks.push_back(block);
    }

    fn ends_with(&self, first: BlockId, rest: &[BlockId]) -> bool {
        if self.blocks.len() <= rest.len() {
            return false;
        }
        let mut added = self.blocks.iter().rev();
        for index in (0..rest.len()).rev() {
            if *added.next().unwrap() != rest[index] {
                return false;
            }
        }
        *added.next().unwrap() == first
    }

    fn pop_chain(&mut self, done: &BlockSet) -> Option<BlockId> {
        while let Some(block) = self.blocks.pop_back() {
            if done.contains(block) {
                continue;
            }
            return Some(block);
        }
        None
    }

    fn pop_new_chain(&mut self, done: &BlockSet) -> Option<BlockId> {
        while let Some(block) = self.blocks.pop_front() {
            if done.contains(block) {
                continue;
            }
            return Some(block);
        }
        None
    }
}

fn bubble_sort<T: Copy>(mut items: &mut [T], less_than: impl Fn(T, T) -> bool) {
    loop {
        let mut changed = false;
        let limit = items.len();
        let mut i = limit;
        while i > 1 {
            i -= 1;
            if less_than(items[i], items[i - 1]) {
                items.swap(i, i - 1);
                changed = true;
            }
        }
        if !changed {
            return;
        }
        items = &mut items[1..];
    }
}

#[derive(Default)]
struct SortedSuccessors {
    successors: Vec<BlockId>,
}

impl SortedSuccessors {
    fn append(&mut self, block: BlockId) {
        self.successors.push(block);
    }

    fn process_block_worklist(&mut self, code: &Code, worklist: &mut BlockWorklist) {
        self.sort(code);
        for i in 0..self.successors.len() {
            worklist.push(self.successors[i]);
        }
        self.successors.clear();
    }

    fn process_chain_worklist(&mut self, code: &Code, worklist: &mut ChainWorklist) {
        self.sort(code);
        for i in 0..self.successors.len() {
            worklist.append(self.successors[i]);
        }
        self.successors.clear();
    }

    fn sort(&mut self, code: &Code) {
        let is_less_frequent = |left: BlockId, right: BlockId| code.block(left).frequency() < code.block(right).frequency();
        let has_no_frequency = |block: &BlockId| code.block(*block).frequency().is_nan();
        if self.successors.len() > MAX_SUCCESSORS_TO_BUBBLE_SORT && !self.successors.iter().any(has_no_frequency) {
            self.successors.sort_by(|a, b| {
                if is_less_frequent(*a, *b) {
                    std::cmp::Ordering::Less
                } else if is_less_frequent(*b, *a) {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            });
            return;
        }
        bubble_sort(&mut self.successors, is_less_frequent);
    }
}

#[derive(Clone, Copy)]
struct WaitingBlock {
    rare: BlockId,
    bytes_placed_at_end_of_guard: u32,
}

struct RareBlockPlacer {
    done: BlockSet,
    blocks_in_order: Vec<BlockId>,
    slow_successors: SortedSuccessors,
    places_in_gaps: bool,
    places_after_guards: bool,
    makes_gaps: bool,
    placed_in_gaps: BlockSet,
    blocks_in_cycles: BlockSet,
    predecessors_that_have_passed: Vec<u32>,
    waiting_for_gap: Vec<WaitingBlock>,
    placed_bytes: u32,
    predecessors_read: u64,
}

fn blocks_in_outermost_cycles(code: &Code, nodes: &[BlockId], successors: &dyn Fn(BlockId) -> Vec<BlockId>) -> (BlockSet, usize) {
    let size = code.block_storage_size();
    let mut index_of: Vec<u32> = vec![u32::MAX; size];
    let mut low: Vec<u32> = vec![0; size];
    let mut on_stack: Vec<bool> = vec![false; size];
    let mut stack: Vec<BlockId> = Vec::new();
    let mut next_index: u32 = 0;
    let mut result = BlockSet::new();
    let mut number_of_cycles = 0;
    for &root in nodes {
        if index_of[root.0 as usize] != u32::MAX {
            continue;
        }
        let mut path: Vec<(BlockId, Vec<BlockId>, usize)> = Vec::new();
        index_of[root.0 as usize] = next_index;
        low[root.0 as usize] = next_index;
        next_index += 1;
        stack.push(root);
        on_stack[root.0 as usize] = true;
        path.push((root, successors(root), 0));
        while let Some(frame) = path.last_mut() {
            let node = frame.0;
            if frame.2 < frame.1.len() {
                let successor = frame.1[frame.2];
                frame.2 += 1;
                if index_of[successor.0 as usize] == u32::MAX {
                    index_of[successor.0 as usize] = next_index;
                    low[successor.0 as usize] = next_index;
                    next_index += 1;
                    stack.push(successor);
                    on_stack[successor.0 as usize] = true;
                    path.push((successor, successors(successor), 0));
                } else if on_stack[successor.0 as usize] {
                    low[node.0 as usize] = low[node.0 as usize].min(index_of[successor.0 as usize]);
                }
                continue;
            }
            let has_self_edge = frame.1.contains(&node);
            path.pop();
            if let Some(parent) = path.last() {
                low[parent.0 .0 as usize] = low[parent.0 .0 as usize].min(low[node.0 as usize]);
            }
            if low[node.0 as usize] != index_of[node.0 as usize] {
                continue;
            }
            let mut members: Vec<BlockId> = Vec::new();
            loop {
                let member = stack.pop().unwrap();
                on_stack[member.0 as usize] = false;
                members.push(member);
                if member == node {
                    break;
                }
            }
            if members.len() > 1 || has_self_edge {
                number_of_cycles += 1;
                for member in members {
                    result.add(member);
                }
            }
        }
    }
    (result, number_of_cycles)
}

impl RareBlockPlacer {
    fn new(code: &Code) -> RareBlockPlacer {
        let places_in_gaps = code.policy().layout.places_rare_blocks_in_gaps;
        let single_entry_at_root = code.num_entrypoints() == 1 && Some(code.entrypoint(0).block()) == code.at(0);
        let places_after_guards = places_in_gaps && code.policy().layout.places_rare_blocks_after_guards && single_entry_at_root;
        let makes_gaps = places_in_gaps && code.policy().layout.makes_gaps_for_rare_blocks && single_entry_at_root;
        let mut placer = RareBlockPlacer {
            done: BlockSet::new(),
            blocks_in_order: Vec::new(),
            slow_successors: SortedSuccessors::default(),
            places_in_gaps,
            places_after_guards,
            makes_gaps,
            placed_in_gaps: BlockSet::new(),
            blocks_in_cycles: BlockSet::new(),
            predecessors_that_have_passed: Vec::new(),
            waiting_for_gap: Vec::new(),
            placed_bytes: 0,
            predecessors_read: 0,
        };
        if places_in_gaps {
            placer.predecessors_that_have_passed.resize(code.block_storage_size(), 0);
        }
        if placer.places_after_guards || placer.makes_gaps {
            placer.find_blocks_in_cycles(code);
        }
        placer
    }

    fn finish(&self, code: &mut Code) {
        if self.places_in_gaps {
            code.proc_mut().count_by("PredecessorsVisitedForRareBlocks", self.predecessors_read.min(u32::MAX as u64) as u32);
        }
    }

    fn is_enabled(&self) -> bool {
        self.places_in_gaps
    }

    fn is_placed_in_gap(&self, block: BlockId) -> bool {
        self.placed_in_gaps.contains(block)
    }

    fn did_place(&mut self, code: &Code, block: BlockId) {
        if !self.places_in_gaps {
            return;
        }

        if self.makes_gaps && !self.blocks_in_cycles.contains(block) {
            self.make_gap_before(code, block);
        }
        self.placed_bytes += estimated_bytes(code, block);
        if !is_guard(code, block) {
            return;
        }

        let rare = rare_successor_of(code, block);
        if self.places_after_guards && !self.blocks_in_cycles.contains(block) {
            let branch_leads_to_rare_block = code.block(block).successor(0).is_rare();
            let last = code.block(block).last();
            let can_jump_over_rare_block = last.kind.opcode != Opcode::Patch && (!branch_leads_to_rare_block || can_invert_branch(last));
            if can_jump_over_rare_block && !self.done.contains(rare) && is_small(code, rare) && self.has_only_rare_predecessors(code, rare) {
                self.append(code, rare);
                for successor in code.block(rare).successor_blocks() {
                    self.slow_successors.append(successor);
                }
                return;
            }
        }
        self.waiting_for_gap.push(WaitingBlock { rare, bytes_placed_at_end_of_guard: self.placed_bytes });
    }

    fn did_end_chain(&mut self, code: &Code, last: BlockId) {
        if !self.places_in_gaps {
            return;
        }

        let mut i = self.waiting_for_gap.len();
        while i > 0 {
            i -= 1;
            let WaitingBlock { rare, bytes_placed_at_end_of_guard } = self.waiting_for_gap[i];
            if self.done.contains(rare) {
                continue;
            }
            let mut has_unplaced_successor = false;
            for successor in code.block(last).successor_blocks() {
                has_unplaced_successor |= successor != rare && !self.done.contains(successor);
            }
            if has_unplaced_successor
                || !is_small(code, rare)
                || self.placed_bytes.wrapping_sub(bytes_placed_at_end_of_guard).wrapping_add(estimated_bytes(code, rare))
                    > MAX_BYTES_FROM_GUARD_TO_RARE_BLOCK
                || !self.has_only_rare_predecessors(code, rare)
            {
                continue;
            }
            self.append(code, rare);
        }
        self.waiting_for_gap.clear();
    }

    fn fill_gaps_before_guards(&mut self, code: &Code) {
        if !self.places_in_gaps || !is_x86() {
            return;
        }

        let mut insertions: Vec<(usize, BlockId)> = Vec::new();
        let mut last_gap_index: Option<usize> = None;
        let mut bytes_since_last_gap: u32 = 0;
        for i in 0..self.blocks_in_order.len() {
            let block = self.blocks_in_order[i];
            bytes_since_last_gap += estimated_bytes(code, block);
            if let Some(gap_index) = last_gap_index {
                if is_guard(code, block) {
                    let rare = rare_successor_of(code, block);
                    if !self.done.contains(rare)
                        && is_small(code, rare)
                        && bytes_since_last_gap + estimated_bytes(code, rare) <= MAX_BYTES_FROM_GUARD_TO_RARE_BLOCK
                        && self.has_only_rare_predecessors(code, rare)
                    {
                        self.done.add(rare);
                        self.placed_in_gaps.add(rare);
                        insertions.push((gap_index, rare));
                        bytes_since_last_gap += estimated_bytes(code, rare);
                    }
                }
            }
            let mut falls_through = false;
            for successor in code.block(block).successor_blocks() {
                falls_through |= i + 1 < self.blocks_in_order.len() && successor == self.blocks_in_order[i + 1];
            }
            if !falls_through {
                last_gap_index = Some(i);
                bytes_since_last_gap = 0;
            }
        }
        if insertions.is_empty() {
            return;
        }

        let mut with_insertions: Vec<BlockId> = Vec::with_capacity(self.blocks_in_order.len() + insertions.len());
        let mut next = 0;
        for i in 0..self.blocks_in_order.len() {
            with_insertions.push(self.blocks_in_order[i]);
            while next < insertions.len() && insertions[next].0 == i {
                with_insertions.push(insertions[next].1);
                next += 1;
            }
        }
        self.blocks_in_order = with_insertions;
    }

    fn can_be_placed(&mut self, code: &Code, waiting: WaitingBlock, bytes_in_between: u32) -> bool {
        !self.done.contains(waiting.rare)
            && is_small(code, waiting.rare)
            && self
                .placed_bytes
                .wrapping_sub(waiting.bytes_placed_at_end_of_guard)
                .wrapping_add(bytes_in_between)
                .wrapping_add(estimated_bytes(code, waiting.rare))
                <= MAX_BYTES_FROM_GUARD_TO_RARE_BLOCK
            && self.has_only_rare_predecessors(code, waiting.rare)
    }

    fn make_gap_before(&mut self, code: &Code, placed_last: BlockId) {
        debug_assert_eq!(self.blocks_in_order.last(), Some(&placed_last));
        let mut some_block_cannot_wait = false;
        let waiting_for_gap = self.waiting_for_gap.clone();
        for &waiting in &waiting_for_gap {
            let fits_now = self.can_be_placed(code, waiting, 0);
            let fits_after = self.can_be_placed(code, waiting, estimated_bytes(code, placed_last));
            some_block_cannot_wait |= fits_now && !fits_after;
        }
        if !some_block_cannot_wait {
            return;
        }

        self.blocks_in_order.pop();
        for &waiting in &waiting_for_gap {
            if self.can_be_placed(code, waiting, 0) {
                self.append(code, waiting.rare);
            }
        }
        self.waiting_for_gap.clear();
        self.blocks_in_order.push(placed_last);
    }

    fn has_only_rare_predecessors(&mut self, code: &Code, block: BlockId) -> bool {
        let num_predecessors = code.block(block).num_predecessors() as u32;
        let mut passed = self.predecessors_that_have_passed[block.0 as usize];
        let mut result = true;
        while passed < num_predecessors {
            self.predecessors_read += 1;
            let predecessor = code.block(block).predecessor(passed as usize);
            if self.placed_in_gaps.contains(predecessor) {
                passed += 1;
                continue;
            }
            if !self.done.contains(predecessor) {
                result = false;
                break;
            }
            if code.block(predecessor).successors.iter().any(|successor| successor.block() == block && !successor.is_rare()) {
                result = false;
                break;
            }
            passed += 1;
        }
        self.predecessors_that_have_passed[block.0 as usize] = passed;
        result
    }

    fn append(&mut self, code: &Code, rare: BlockId) {
        self.done.add(rare);
        self.placed_in_gaps.add(rare);
        self.blocks_in_order.push(rare);
        self.placed_bytes += estimated_bytes(code, rare);
    }

    fn has_cycle(&self, code: &Code) -> bool {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum State {
            NotReached,
            OnPath,
            Done,
        }
        struct Frame {
            block: BlockId,
            next_successor: usize,
        }
        let mut states: Vec<State> = vec![State::NotReached; code.size()];
        let mut path: Vec<Frame> = Vec::new();
        for root in code.blocks() {
            if states[code.block(root).index() as usize] != State::NotReached {
                continue;
            }
            states[code.block(root).index() as usize] = State::OnPath;
            path.push(Frame { block: root, next_successor: 0 });
            while let Some(top) = path.last_mut() {
                let block = top.block;
                if top.next_successor == code.block(block).num_successors() {
                    states[code.block(block).index() as usize] = State::Done;
                    path.pop();
                    continue;
                }
                let successor = code.block(block).successor_block(top.next_successor);
                top.next_successor += 1;
                if states[code.block(successor).index() as usize] == State::OnPath {
                    return true;
                }
                if states[code.block(successor).index() as usize] == State::NotReached {
                    states[code.block(successor).index() as usize] = State::OnPath;
                    path.push(Frame { block: successor, next_successor: 0 });
                }
            }
        }
        false
    }

    fn find_blocks_in_cycles(&mut self, code: &Code) {
        if !self.has_cycle(code) {
            return;
        }
        let nodes = code.blocks();
        let (cycles, _) = blocks_in_outermost_cycles(code, &nodes, &|block| code.block(block).successor_blocks().collect());
        for block in code.blocks() {
            if cycles.contains(block) {
                self.blocks_in_cycles.add(block);
            }
        }
    }
}

fn estimated_bytes(code: &Code, block: BlockId) -> u32 {
    code.block(block).size() as u32 * ESTIMATED_BYTES_PER_INST
}

fn is_guard(code: &Code, block: BlockId) -> bool {
    let block = code.block(block);
    block.num_successors() == 2 && block.successor(0).is_rare() != block.successor(1).is_rare()
}

fn rare_successor_of(code: &Code, guard: BlockId) -> BlockId {
    let guard = code.block(guard);
    guard.successor(if guard.successor(0).is_rare() { 0 } else { 1 }).block()
}

fn is_small(code: &Code, rare: BlockId) -> bool {
    estimated_bytes(code, rare) <= MAX_BYTES_OF_RARE_BLOCK_NEAR_GUARD
}

fn frequency_of_edge_to_shared_successor(code: &Code, block: BlockId, exclusive: BlockId, shared: BlockId) -> f64 {
    let remainder = code.block(block).frequency() - code.block(exclusive).frequency();
    let mut arriving = code.block(shared).frequency();
    for &predecessor in &code.block(shared).predecessors {
        if predecessor == block {
            continue;
        }
        if code.block(predecessor).num_successors() != 1 {
            return remainder;
        }
        arriving -= code.block(predecessor).frequency();
    }
    remainder.min(arriving)
}

fn detect_triangle_structure(code: &Code, block_a: BlockId, worklist: &mut ChainWorklist, done: &BlockSet, has_frequencies: bool) -> bool {
    let a = code.block(block_a);
    if a.num_successors() != 2 {
        return false;
    }

    if a.successor(0).is_rare() {
        return false;
    }

    if a.successor(1).is_rare() {
        return false;
    }

    let mut attempt_to_detect = |block_b: BlockId, block_c: BlockId| -> bool {
        if has_frequencies
            && frequency_of_edge_to_shared_successor(code, block_a, block_c, block_b)
                > code.block(block_c).frequency() * MIN_RATIO_OF_LIKELIER_EDGE
        {
            return false;
        }
        let c = code.block(block_c);
        if (c.num_successors() >= 1 && c.successor(0).block() == block_b) || (c.num_successors() >= 2 && c.successor(1).block() == block_b) {
            if !done.contains(block_b) {
                worklist.append(block_b);
            }
            if !done.contains(block_c) {
                worklist.append(block_c);
            }
            return true;
        }
        false
    };

    let block0 = a.successor(0).block();
    let block1 = a.successor(1).block();
    attempt_to_detect(block0, block1) || attempt_to_detect(block1, block0)
}

fn detect_diamond_structure(code: &Code, block_b: BlockId, worklist: &mut ChainWorklist, done: &BlockSet, has_frequencies: bool) -> bool {
    let b = code.block(block_b);
    if b.num_successors() != 1 {
        return false;
    }

    if b.num_predecessors() != 1 {
        return false;
    }

    if b.successor(0).is_rare() {
        return false;
    }

    let block_d = b.successor(0).block();
    let block_a = b.predecessor(0);
    let a = code.block(block_a);

    if a.num_successors() != 2 {
        return false;
    }

    let block_c = if a.successor(0).block() == block_b {
        if a.successor(1).is_rare() {
            return false;
        }
        a.successor(1).block()
    } else if a.successor(1).block() == block_b {
        if a.successor(0).is_rare() {
            return false;
        }
        a.successor(0).block()
    } else {
        return false;
    };
    let c = code.block(block_c);

    if has_frequencies && c.frequency() < b.frequency() {
        return false;
    }

    if c.num_successors() != 1 {
        return false;
    }

    if c.num_predecessors() != 1 {
        return false;
    }

    if c.successor(0).block() != block_d {
        return false;
    }

    if !done.contains(block_d) {
        worklist.append(block_d);
    }
    if !done.contains(block_c) {
        worklist.append(block_c);
    }
    true
}

fn detect_other_arms_of_join(
    code: &Code,
    block_b: BlockId,
    worklist: &mut ChainWorklist,
    done: &BlockSet,
    blocks_with_rare_edges_in: &BlockSet,
    successors_already_wait: &mut bool,
) -> bool {
    let b = code.block(block_b);
    if b.num_successors() != 1 || b.successor(0).is_rare() {
        return false;
    }
    let block_d = b.successor(0).block();
    if done.contains(block_d) {
        return false;
    }
    let mut arms: Vec<BlockId> = Vec::new();
    for &block_c in &code.block(block_d).predecessors {
        if block_c == block_b || done.contains(block_c) {
            continue;
        }
        let c = code.block(block_c);
        if c.num_successors() != 1 || c.successor(0).is_rare() || c.frequency() < b.frequency() {
            continue;
        }
        let mut is_entered_from_placed_blocks = c.num_predecessors() != 0 && !blocks_with_rare_edges_in.contains(block_c);
        for &predecessor in &c.predecessors {
            is_entered_from_placed_blocks &= done.contains(predecessor);
        }
        if is_entered_from_placed_blocks {
            arms.push(block_c);
        }
    }
    if arms.is_empty() {
        return false;
    }
    if worklist.ends_with(block_d, &arms) {
        *successors_already_wait = true;
        return true;
    }
    worklist.append(block_d);
    for &block_c in &arms {
        worklist.append(block_c);
    }
    true
}

fn detect_exclusive_successor(code: &Code, block_a: BlockId, worklist: &mut ChainWorklist, done: &BlockSet) -> bool {
    let a = code.block(block_a);
    if a.num_successors() != 2 {
        return false;
    }
    if a.successor(0).is_rare() {
        return false;
    }
    if a.successor(1).is_rare() {
        return false;
    }
    if code.block(a.successor(0).block()).frequency() != code.block(a.successor(1).block()).frequency() {
        return false;
    }

    let block_b = a.successor(0).block();
    let block_c = a.successor(1).block();
    if code.block(block_b).num_predecessors() == 1 && code.block(block_c).num_predecessors() > 1 {
        if !done.contains(block_c) {
            worklist.append(block_c);
        }
        if !done.contains(block_b) {
            worklist.append(block_b);
        }
        return true;
    }

    false
}

fn has_one_likely_predecessor(code: &Code, block: BlockId) -> bool {
    let mut number_of_likely_predecessors = 0u32;
    for &predecessor in &code.block(block).predecessors {
        let mut is_likely = code.block(predecessor).frequency() * MAX_RATIO_OF_BLOCK_TO_LIKELY_PREDECESSOR >= code.block(block).frequency();
        for successor in &code.block(predecessor).successors {
            is_likely &= successor.block() != block || !successor.is_rare();
        }
        number_of_likely_predecessors += is_likely as u32;
    }
    number_of_likely_predecessors == 1
}

fn append_successors_by_edge_frequency(code: &Code, block: BlockId, worklist: &mut ChainWorklist, done: &BlockSet) -> bool {
    let b = code.block(block);
    if b.num_successors() != 2 {
        return false;
    }
    if b.successor(0).is_rare() {
        return false;
    }
    if b.successor(1).is_rare() {
        return false;
    }

    let first = b.successor(0).block();
    let second = b.successor(1).block();
    if first == second || done.contains(first) || done.contains(second) {
        return false;
    }

    let first_is_exclusive = has_one_likely_predecessor(code, first);
    if first_is_exclusive == has_one_likely_predecessor(code, second) {
        return false;
    }

    let exclusive = if first_is_exclusive { first } else { second };
    let shared = if first_is_exclusive { second } else { first };
    let shared_edge_is_likelier = frequency_of_edge_to_shared_successor(code, block, exclusive, shared)
        > code.block(exclusive).frequency() * MIN_RATIO_OF_LIKELIER_EDGE;
    worklist.append(if shared_edge_is_likelier { exclusive } else { shared });
    worklist.append(if shared_edge_is_likelier { shared } else { exclusive });
    true
}

fn is_unlikely_edge(code: &Code, block: BlockId, edge: &FrequentedBlock) -> bool {
    if !edge.is_rare() {
        return false;
    }
    for successor in &code.block(block).successors {
        if !successor.is_rare() {
            return true;
        }
    }
    false
}

fn find_rare_loop_blocks(code: &Code, placed: &BlockSet) -> BlockSet {
    let mut result = BlockSet::new();
    let nodes: Vec<BlockId> = (0..code.size()).filter_map(|index| code.at(index)).filter(|&block| !placed.contains(block)).collect();
    let successors = |node: BlockId| -> Vec<BlockId> {
        let mut result = Vec::new();
        if placed.contains(node) {
            return result;
        }
        for successor in &code.block(node).successors {
            if !placed.contains(successor.block()) && !is_unlikely_edge(code, node, successor) {
                result.push(successor.block());
            }
        }
        result
    };
    let (loops, number_of_loops) = blocks_in_outermost_cycles(code, &nodes, &successors);
    if number_of_loops == 0 {
        return result;
    }
    for block in code.blocks() {
        if loops.contains(block) {
            result.add(block);
        }
    }
    result
}

fn append_successor(slow: &mut SortedSuccessors, fast: &mut SortedSuccessors, block: FrequentedBlock) {
    if block.is_rare() {
        slow.append(block.block());
    } else {
        fast.append(block.block());
    }
}

pub fn blocks_in_optimized_order(code: &mut Code) -> Vec<BlockId> {
    let mut sorted_successors = SortedSuccessors::default();
    let mut chain_worklist = ChainWorklist::new();
    let mut placer = RareBlockPlacer::new(code);

    assert!(code.num_entrypoints() != 0);

    for i in 1..code.num_entrypoints() {
        append_successor(&mut placer.slow_successors, &mut sorted_successors, code.entrypoint(i));
    }

    chain_worklist.append(code.entrypoint(0).block());

    let has_frequencies = code.policy().layout.orders_blocks_by_edge_frequency;
    let mut blocks_with_rare_edges_in = BlockSet::new();
    if has_frequencies {
        for block in code.blocks() {
            for successor in &code.block(block).successors {
                if successor.is_rare() {
                    blocks_with_rare_edges_in.add(successor.block());
                }
            }
        }
    }

    while let Some(block) = chain_worklist.pop(&placer.done) {
        debug_assert!(!placer.done.contains(block));

        placer.done.add(block);
        placer.blocks_in_order.push(block);

        placer.did_place(code, block);
        let size = chain_worklist.size();

        let mut successors_already_wait = false;
        if !detect_triangle_structure(code, block, &mut chain_worklist, &placer.done, has_frequencies)
            && !detect_diamond_structure(code, block, &mut chain_worklist, &placer.done, has_frequencies)
            && !(has_frequencies
                && detect_other_arms_of_join(
                    code,
                    block,
                    &mut chain_worklist,
                    &placer.done,
                    &blocks_with_rare_edges_in,
                    &mut successors_already_wait,
                ))
            && !detect_exclusive_successor(code, block, &mut chain_worklist, &placer.done)
            && !(has_frequencies && append_successors_by_edge_frequency(code, block, &mut chain_worklist, &placer.done))
        {
            for successor in code.block(block).successors.clone() {
                if !placer.done.contains(successor.block()) {
                    append_successor(&mut placer.slow_successors, &mut sorted_successors, successor);
                }
            }
        }
        sorted_successors.process_chain_worklist(code, &mut chain_worklist);

        if size == chain_worklist.size() && !successors_already_wait {
            placer.did_end_chain(code, block);
            chain_worklist.mark_start_new_chain();
        }
    }

    placer.fill_gaps_before_guards(code);
    if code.policy().layout.records_rare_code_start {
        code.set_number_of_blocks_in_chains(placer.blocks_in_order.len() as u32);
    }

    let rare_loop_blocks = if placer.is_enabled() { find_rare_loop_blocks(code, &placer.done) } else { BlockSet::new() };

    let mut slow_worklist = BlockWorklist::new();
    let mut rare_loop_worklist = BlockWorklist::new();
    let mut sorted_rare_loop_successors = SortedSuccessors::default();
    placer.slow_successors.process_block_worklist(code, &mut slow_worklist);

    let stays_in_rare_loop = |block: BlockId, successor: &FrequentedBlock| -> bool {
        rare_loop_blocks.contains(block) && rare_loop_blocks.contains(successor.block()) && !is_unlikely_edge(code, block, successor)
    };
    let push_successors = |block: BlockId,
                           placer: &mut RareBlockPlacer,
                           sorted_rare_loop_successors: &mut SortedSuccessors,
                           rare_loop_worklist: &mut BlockWorklist,
                           slow_worklist: &mut BlockWorklist| {
        for successor in &code.block(block).successors {
            if stays_in_rare_loop(block, successor) {
                sorted_rare_loop_successors.append(successor.block());
            } else {
                placer.slow_successors.append(successor.block());
            }
        }
        sorted_rare_loop_successors.process_block_worklist(code, rare_loop_worklist);
        placer.slow_successors.process_block_worklist(code, slow_worklist);
    };
    let most_frequent_unplaced_successor = |block: BlockId, must_stay_in_rare_loop: bool, done: &BlockSet| -> Option<BlockId> {
        let mut result: Option<BlockId> = None;
        for successor in &code.block(block).successors {
            if done.contains(successor.block()) || (must_stay_in_rare_loop && !stays_in_rare_loop(block, successor)) {
                continue;
            }
            if result.is_none() || code.block(successor.block()).frequency() > code.block(result.unwrap()).frequency() {
                result = Some(successor.block());
            }
        }
        result
    };

    while let Some(popped) = slow_worklist.pop() {
        let mut block = popped;
        if placer.done.contains(block) && !placer.is_placed_in_gap(block) {
            continue;
        }

        if !placer.done.contains(block) {
            placer.done.add(block);
            placer.blocks_in_order.push(block);
        }
        while placer.is_enabled() {
            let mut next = most_frequent_unplaced_successor(block, rare_loop_blocks.contains(block), &placer.done);
            push_successors(block, &mut placer, &mut sorted_rare_loop_successors, &mut rare_loop_worklist, &mut slow_worklist);
            while next.is_none() && rare_loop_worklist.not_empty() {
                next = rare_loop_worklist.pop();
                if let Some(candidate) = next {
                    if placer.done.contains(candidate) {
                        next = None;
                    }
                }
            }
            if next.is_none() {
                next = most_frequent_unplaced_successor(block, false, &placer.done);
            }
            let Some(next) = next else {
                break;
            };
            block = next;
            placer.done.add(block);
            placer.blocks_in_order.push(block);
        }
        push_successors(block, &mut placer, &mut sorted_rare_loop_successors, &mut rare_loop_worklist, &mut slow_worklist);
    }

    debug_assert!(chain_worklist.is_empty());
    debug_assert!(slow_worklist.is_empty());

    placer.finish(code);
    std::mem::take(&mut placer.blocks_in_order)
}

pub fn can_invert_branch(branch: &Inst) -> bool {
    use Opcode::*;
    match branch.kind.opcode {
        BranchOnFlags | Branch8 | Branch32 | Branch64 | BranchTest8 | BranchTest32 | BranchTest64 | BranchTestBit32 | BranchTestBit64
        | BranchFloat | BranchDouble | BranchFloatWithZero | BranchDoubleWithZero | BranchAdd32 | BranchAdd64 | BranchMul32 | BranchMul64
        | BranchSub32 | BranchSub64 | BranchNeg32 | BranchNeg64 | BranchAtomicStrongCAS8 | BranchAtomicStrongCAS16
        | BranchAtomicStrongCAS32 | BranchAtomicStrongCAS64 => branch.args[0].is_invertible(),
        #[cfg(target_arch = "x86_64")]
        Branch16 => branch.args[0].is_invertible(),
        _ => false,
    }
}

pub fn invert_branch(code: &mut Code, block: BlockId) {
    let block = code.block_mut(block);
    block.successors.swap(0, 1);
    let inverted = block.last().args[0].inverted(true);
    block.last_mut().args[0] = inverted;
}

fn is_inverted_only_with_extended_selection(opcode: Opcode) -> bool {
    matches!(opcode, Opcode::BranchTestBit32 | Opcode::BranchTestBit64 | Opcode::BranchFloatWithZero | Opcode::BranchDoubleWithZero)
}

pub fn optimize_block_order(code: &mut Code) {
    code.set_last_phase_name("optimizeBlockOrder");

    let blocks_in_order = blocks_in_optimized_order(code);

    code.adopt_block_order(&blocks_in_order);

    let extends_selection = code.proc().policy().selection.extends_instruction_selection;
    let branches_to_likely_successor = code.policy().layout.places_rare_blocks_in_gaps;
    for block in code.blocks() {
        if !extends_selection && is_inverted_only_with_extended_selection(code.block(block).last().kind.opcode) {
            continue;
        }
        if !can_invert_branch(code.block(block).last()) {
            continue;
        }
        let next = code.find_next_block(block);
        let b = code.block(block);
        let jumps_to_likely_successor = branches_to_likely_successor
            && next != Some(b.successor_block(1))
            && b.successor(0).is_rare()
            && !b.successor(1).is_rare();
        if next == Some(b.successor_block(0)) || jumps_to_likely_successor {
            invert_branch(code, block);
        }
    }
}

const ESTIMATED_BYTES_PER_PATCH: u32 = 4 * ESTIMATED_BYTES_PER_INST;
const SIZE_OF_JUMP: u32 = 5;
const REACH: u32 = MAX_BYTES_FROM_GUARD_TO_RARE_BLOCK;
const MIN_BRANCHES_PER_NEW_JUMP: usize = 2;

#[derive(Clone, Copy)]
struct Branch {
    position: u32,
    target: BlockId,
    is_routed: bool,
}

struct RareBranchRouter<'a> {
    code: &'a mut Code,
    order: Vec<BlockId>,
    start: Vec<u32>,
    position_of: Vec<u32>,
    first_rare_position: u32,
    branches: Vec<Branch>,
    gaps: Vec<u32>,
    jumps_to: HashMap<BlockId, Vec<u32>>,
    split_jumps: HashMap<u32, BlockId>,
    blocks_behind: HashMap<u32, Vec<BlockId>>,
}

fn distance(a: u32, b: u32) -> u32 {
    if a > b {
        a - b
    } else {
        b - a
    }
}

fn lower_bound_by_key<T: Copy>(items: &[T], value: u32, key: impl Fn(T) -> u32) -> usize {
    items.partition_point(|&item| key(item) < value)
}

fn upper_bound_by_key<T: Copy>(items: &[T], value: u32, key: impl Fn(T) -> u32) -> usize {
    items.partition_point(|&item| key(item) <= value)
}

impl<'a> RareBranchRouter<'a> {
    fn new(code: &'a mut Code) -> RareBranchRouter<'a> {
        RareBranchRouter {
            code,
            order: Vec::new(),
            start: Vec::new(),
            position_of: Vec::new(),
            first_rare_position: 0,
            branches: Vec::new(),
            gaps: Vec::new(),
            jumps_to: HashMap::default(),
            split_jumps: HashMap::default(),
            blocks_behind: HashMap::default(),
        }
    }

    fn run(&mut self) {
        self.collect_blocks();
        self.collect_branches();
        if self.branches.is_empty() {
            return;
        }
        self.collect_jumps();
        self.route_through_jumps_of_the_code();
        self.route_through_new_jumps();
        if self.blocks_behind.is_empty() {
            return;
        }
        self.adopt_order();
    }

    fn estimated_bytes(&self, block: BlockId) -> u32 {
        let mut bytes = 0;
        for inst in &self.code.block(block).insts {
            bytes += if inst.kind.opcode == Opcode::Patch { ESTIMATED_BYTES_PER_PATCH } else { ESTIMATED_BYTES_PER_INST };
        }
        bytes
    }

    fn next(&self, position: u32) -> Option<BlockId> {
        if (position as usize) + 1 < self.order.len() {
            Some(self.order[position as usize + 1])
        } else {
            None
        }
    }

    fn end_of(&self, position: u32) -> u32 {
        self.start[position as usize + 1]
    }

    fn target_of_final_jump(&self, position: u32) -> Option<BlockId> {
        let block = self.code.block(self.order[position as usize]);
        if block.last().kind.opcode == Opcode::Patch {
            return None;
        }
        match block.num_successors() {
            1 => {
                if block.last().kind.opcode == Opcode::Jump && Some(block.successor_block(0)) != self.next(position) {
                    Some(block.successor_block(0))
                } else {
                    None
                }
            }
            2 => {
                if Some(block.successor_block(1)) != self.next(position) {
                    Some(block.successor_block(1))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn falls_through(&self, position: u32) -> bool {
        let block = self.code.block(self.order[position as usize]);
        if block.num_successors() == 0 {
            return false;
        }
        if block.last().kind.opcode == Opcode::Patch {
            return true;
        }
        self.target_of_final_jump(position).is_none()
    }

    fn collect_blocks(&mut self) {
        let first_rare_index = self.code.number_of_blocks_in_chains();
        self.position_of.resize(self.code.block_storage_size(), 0);
        self.start.push(0);
        for block in self.code.blocks() {
            if self.code.block(block).index() < first_rare_index {
                self.first_rare_position = self.order.len() as u32 + 1;
            }
            self.position_of[block.0 as usize] = self.order.len() as u32;
            self.order.push(block);
            let bytes = self.estimated_bytes(block);
            let last = *self.start.last().unwrap();
            self.start.push(last + bytes);
        }
    }

    fn collect_branches(&mut self) {
        for position in 0..self.order.len() as u32 {
            let block = self.code.block(self.order[position as usize]);
            if block.num_successors() != 2 || !can_invert_branch(block.last()) {
                continue;
            }
            if !block.successor(0).is_rare() && position < self.first_rare_position {
                continue;
            }
            let target = block.successor_block(0);
            if distance(self.start[self.position_of[target.0 as usize] as usize], self.end_of(position)) <= REACH {
                continue;
            }
            if !block.successor(0).is_rare() && self.position_of[target.0 as usize] <= position {
                continue;
            }
            self.branches.push(Branch { position, target, is_routed: false });
        }
    }

    fn collect_jumps(&mut self) {
        for position in 0..self.order.len() as u32 {
            if let Some(target) = self.target_of_final_jump(position) {
                self.jumps_to.entry(target).or_default().push(position);
            }
            if !self.falls_through(position) {
                self.gaps.push(position);
            }
        }
    }

    fn split_off_final_jump(&mut self, position: u32) -> BlockId {
        if let Some(&jump) = self.split_jumps.get(&position) {
            return jump;
        }
        let block = self.order[position as usize];
        let successor_index = self.code.block(block).num_successors() - 1;
        let target = self.code.block(block).successor(successor_index);
        let frequency = self.code.block(block).frequency();
        let origin = self.code.block(block).last().origin;
        let jump = self.code.add_block(frequency);
        self.code.block_mut(jump).append(Inst::new(Opcode::Jump, origin, &[]));
        self.code.block_mut(jump).set_successors(&[target]);
        self.code.block_mut(block).successors[successor_index] = FrequentedBlock::with_frequency(jump, target.frequency);
        self.blocks_behind.entry(position).or_default().insert(0, jump);
        self.split_jumps.insert(position, jump);
        jump
    }

    fn route(&mut self, branch: usize, jump: BlockId) {
        let block = self.order[self.branches[branch].position as usize];
        let edge = self.code.block(block).successor(0);
        self.code.block_mut(block).successors[0] = FrequentedBlock::with_frequency(jump, edge.frequency);
        self.branches[branch].is_routed = true;
    }

    fn route_through_jumps_of_the_code(&mut self) {
        for branch in 0..self.branches.len() {
            let Some(jumps) = self.jumps_to.get(&self.branches[branch].target).cloned() else {
                continue;
            };
            let end = self.end_of(self.branches[branch].position);
            let mut in_reach =
                lower_bound_by_key(&jumps, (if end > REACH { end - REACH } else { 0 }) + SIZE_OF_JUMP, |position| self.end_of(position));
            while in_reach < jumps.len() && self.end_of(jumps[in_reach]) <= end + REACH + SIZE_OF_JUMP {
                if jumps[in_reach] == self.branches[branch].position {
                    in_reach += 1;
                    continue;
                }
                let jump = self.split_off_final_jump(jumps[in_reach]);
                self.route(branch, jump);
                break;
            }
        }
    }

    fn waiting_near(&self, waiting: &[u32], place: u32) -> (usize, usize) {
        let end_of_branch = |index: u32| self.end_of(self.branches[index as usize].position);
        let begin = lower_bound_by_key(waiting, if place > REACH { place - REACH } else { 0 }, end_of_branch);
        let end = begin + upper_bound_by_key(&waiting[begin..], place + REACH, end_of_branch);
        (begin, end)
    }

    fn route_through_new_jumps(&mut self) {
        let mut branches_to: HashMap<BlockId, Vec<u32>> = HashMap::default();
        for index in 0..self.branches.len() {
            if !self.branches[index].is_routed {
                branches_to.entry(self.branches[index].target).or_default().push(index as u32);
            }
        }
        for first in 0..self.branches.len() {
            if self.branches[first].is_routed {
                continue;
            }
            let first_branch = self.branches[first];
            let waiting = branches_to.get(&first_branch.target).unwrap().clone();
            if waiting.len() < MIN_BRANCHES_PER_NEW_JUMP {
                continue;
            }
            let mut best_gap: Option<u32> = None;
            let mut most_branches = 0usize;
            let end_of_first = self.end_of(first_branch.position);
            let first_gap = lower_bound_by_key(&self.gaps, if end_of_first > REACH { end_of_first - REACH } else { 0 }, |gap| self.end_of(gap));
            let mut gap = first_gap;
            while gap < self.gaps.len() && self.end_of(self.gaps[gap]) <= end_of_first + REACH {
                let (begin, end) = self.waiting_near(&waiting, self.end_of(self.gaps[gap]));
                let mut number_of_branches = 0usize;
                for &index in &waiting[begin..end] {
                    number_of_branches += !self.branches[index as usize].is_routed as usize;
                }
                if number_of_branches > most_branches {
                    most_branches = number_of_branches;
                    best_gap = Some(self.gaps[gap]);
                }
                gap += 1;
            }
            if most_branches < MIN_BRANCHES_PER_NEW_JUMP {
                continue;
            }
            let best_gap = best_gap.unwrap();
            let first_block = self.order[first_branch.position as usize];
            let target_frequency = self.code.block(first_branch.target).frequency();
            let origin = self.code.block(first_block).last().origin;
            let edge_frequency = self.code.block(first_block).successor(0).frequency;
            let jump = self.code.add_block(target_frequency);
            self.code.block_mut(jump).append(Inst::new(Opcode::Jump, origin, &[]));
            self.code.block_mut(jump).set_successors(&[FrequentedBlock::with_frequency(first_branch.target, edge_frequency)]);
            self.blocks_behind.entry(best_gap).or_default().push(jump);
            let (begin, end) = self.waiting_near(&waiting, self.end_of(best_gap));
            for &index in &waiting[begin..end] {
                if !self.branches[index as usize].is_routed {
                    self.route(index as usize, jump);
                }
            }
        }
    }

    fn adopt_order(&mut self) {
        let mut order: Vec<BlockId> = Vec::new();
        let mut first_rare_index = 0u32;
        for position in 0..self.order.len() as u32 {
            order.push(self.order[position as usize]);
            if let Some(added) = self.blocks_behind.get(&position) {
                order.extend_from_slice(added);
            }
            if position + 1 == self.first_rare_position {
                first_rare_index = order.len() as u32;
            }
        }
        let records_rare_code = self.code.number_of_blocks_in_chains() != u32::MAX;
        self.code.adopt_block_order(&order);
        if records_rare_code {
            self.code.set_number_of_blocks_in_chains(first_rare_index);
        }
        self.code.reset_reachability();
    }
}

pub fn route_rare_branches_through_jumps(code: &mut Code) {
    code.set_last_phase_name("routeRareBranchesThroughJumps");
    RareBranchRouter::new(code).run();
}

pub fn move_blocks_without_successors_to_end(code: &mut Code) {
    code.set_last_phase_name("moveBlocksWithoutSuccessorsToEnd");

    let mut order: Vec<BlockId> = Vec::with_capacity(code.size());
    let first = code.at(0);
    for block in code.blocks() {
        if code.block(block).num_successors() != 0 || Some(block) == first {
            order.push(block);
        }
    }
    for block in code.blocks() {
        if code.block(block).num_successors() == 0 && Some(block) != first {
            order.push(block);
        }
    }
    code.adopt_block_order(&order);
}
