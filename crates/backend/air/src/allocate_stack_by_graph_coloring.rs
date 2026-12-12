// Ported from JavaScriptCore b3/air/AirAllocateStackByGraphColoring.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::Arg;
use crate::basic_block::BlockId;
use crate::bit_matrix_liveness::{BitMatrixAdapter, BitMatrixLiveness, BitMatrixLivenessStatus, Workset};
use crate::code::{stack_adjustment_for_alignment, Code};
use crate::form_traits::Mentions;
use crate::handle_callee_saves::handle_callee_saves;
use crate::inst::Inst;
use crate::limits::{
    BYTES_PER_NEIGHBOR_IN_SPARSE_INTERFERENCE, MAX_BOUNDARY_INDICES_PER_INST, MAX_INTERFERENCE_EDGES_ABOVE_DENSE_LIMIT, MAX_SLOTS_FOR_DENSE_INTERFERENCE,
    MIN_ASSIGNED_SLOTS_TO_WALK_COMPLEMENT, MIN_RATIO_OF_ASSIGNED_TO_NON_INTERFERING, MIN_SLOTS_TO_ORDER_BY_USE,
};
use crate::liveness::Liveness;
use crate::opcode::Opcode;
use crate::stack_allocation::{allocate_and_get_escaped_stack_slots_without_changing_frame_size, update_frame_size_based_on_stack_slots};
use crate::stack_allocator_stats::AirStackAllocatorStats;
use crate::stack_coloring::{StackColoring, UnitRange};
use crate::stack_slot::{StackSlotId, StackSlotKind};
use crate::width::{bytes_for_width, pointer_width, Width};
use std::collections::BTreeSet;
use crate::fx::HashSet;
use std::ops::Bound;

fn is_coalescable_move(code: &Code, inst: &Inst, coalesce_spill_slots: bool) -> bool {
    if !coalesce_spill_slots {
        return false;
    }
    let width = match inst.kind.opcode {
        Opcode::Move => pointer_width(),
        Opcode::Move32 | Opcode::MoveFloat => Width::W32,
        Opcode::MoveDouble => Width::W64,
        Opcode::MoveVector => Width::W128,
        _ => return false,
    };
    if inst.args.len() != 3 {
        return false;
    }
    for i in 0..2 {
        let arg = &inst.args[i];
        if !arg.is_stack() {
            return false;
        }
        let slot = code.stack_slot(arg.stack_slot());
        if slot.kind() != StackSlotKind::Spill {
            return false;
        }
        if slot.byte_size() != bytes_for_width(width) {
            return false;
        }
    }
    true
}

fn is_useless_move(code: &Code, inst: &Inst, coalesce_spill_slots: bool) -> bool {
    is_coalescable_move(code, inst, coalesce_spill_slots) && inst.args[0] == inst.args[1]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ActionKind {
    Use,
    EarlyDef,
    LateDef,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Action {
    pub boundary: u32,
    pub slot_index: u32,
    pub kind: ActionKind,
    pub is_spill: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct MoveSite {
    pub inst_index: u32,
    pub src: u32,
    pub dst: u32,
}

#[derive(Clone, Copy, Default)]
struct BlockData {
    action_start: u32,
    action_end: u32,
    kill_start: u32,
    kill_end: u32,
    move_start: u32,
    move_end: u32,
}

struct InstScan {
    is_kill_candidate: bool,
    number_of_late_actions: usize,
}

pub(crate) struct StackSlotActions {
    num_indices: u32,
    saw_useless_move: bool,
    actions: Vec<Action>,
    kill_candidates: Vec<u32>,
    move_sites: Vec<MoveSite>,
    block_data: Vec<BlockData>,
    blocks_in_order: Vec<u32>,
}

impl StackSlotActions {
    pub(crate) fn new(code: &Code, coalesce_spill_slots: bool) -> Self {
        let mut this = StackSlotActions {
            num_indices: code.stack_slots().len() as u32,
            saw_useless_move: false,
            actions: Vec::new(),
            kill_candidates: Vec::new(),
            move_sites: Vec::new(),
            block_data: vec![BlockData::default(); code.size()],
            blocks_in_order: Vec::new(),
        };
        for b in code.blocks() {
            let block = code.block(b);
            let mut data = BlockData {
                action_start: this.actions.len() as u32,
                kill_start: this.kill_candidates.len() as u32,
                move_start: this.move_sites.len() as u32,
                ..Default::default()
            };
            for (inst_index, inst) in block.insts.iter().enumerate() {
                let inst_index = inst_index as u32;
                let mut scan = InstScan { is_kill_candidate: true, number_of_late_actions: 0 };
                inst.for_each_arg_ref(|arg, role, bank, width| {
                    this.collect_arg(code, arg, Mentions::traits_of(role, bank, width), inst_index, &mut scan);
                });
                this.finish_inst(code, inst, inst_index, &scan, coalesce_spill_slots);
            }
            data.action_end = this.actions.len() as u32;
            data.kill_end = this.kill_candidates.len() as u32;
            data.move_end = this.move_sites.len() as u32;
            this.block_data[block.index() as usize] = data;
            this.blocks_in_order.push(block.index());
        }
        this
    }

    pub(crate) fn num_indices(&self) -> u32 {
        self.num_indices
    }

    pub(crate) fn saw_useless_move(&self) -> bool {
        self.saw_useless_move
    }

    pub(crate) fn actions_for(&self, block_index: u32) -> &[Action] {
        let data = &self.block_data[block_index as usize];
        &self.actions[data.action_start as usize..data.action_end as usize]
    }

    pub(crate) fn all_actions(&self) -> &[Action] {
        &self.actions
    }

    pub(crate) fn end_of_actions_for(&self, block_index: u32) -> u32 {
        self.block_data[block_index as usize].action_end
    }

    pub(crate) fn kill_candidates_for(&self, block_index: u32) -> &[u32] {
        let data = &self.block_data[block_index as usize];
        &self.kill_candidates[data.kill_start as usize..data.kill_end as usize]
    }

    pub(crate) fn move_sites_for(&self, block_index: u32) -> &[MoveSite] {
        let data = &self.block_data[block_index as usize];
        &self.move_sites[data.move_start as usize..data.move_end as usize]
    }

    pub(crate) fn consume_last_group<'a>(actions: &mut &'a [Action]) -> &'a [Action] {
        let all: &'a [Action] = actions;
        let boundary = all.last().expect("no actions left").boundary;
        let mut start = all.len();
        while start > 0 && all[start - 1].boundary == boundary {
            start -= 1;
        }
        *actions = &all[..start];
        &all[start..]
    }

    fn collect_arg(&mut self, code: &Code, arg: &Arg, traits: u32, inst_index: u32, scan: &mut InstScan) {
        if !arg.is_stack() {
            if traits & (Mentions::EARLY_DEF | Mentions::LATE_DEF) != 0 {
                scan.is_kill_candidate = false;
            }
            return;
        }
        let slot = code.stack_slot(arg.stack_slot());
        let index = slot.index();
        let is_spill = slot.kind() == StackSlotKind::Spill;
        if traits & Mentions::EARLY_USE != 0 {
            let at = self.actions.len() - scan.number_of_late_actions;
            self.actions.insert(at, Action { boundary: inst_index, slot_index: index, kind: ActionKind::Use, is_spill });
        }
        if traits & Mentions::EARLY_DEF != 0 {
            let at = self.actions.len() - scan.number_of_late_actions;
            self.actions.insert(at, Action { boundary: inst_index, slot_index: index, kind: ActionKind::EarlyDef, is_spill });
        }
        if traits & Mentions::LATE_USE != 0 {
            self.actions.push(Action { boundary: inst_index + 1, slot_index: index, kind: ActionKind::Use, is_spill });
            scan.number_of_late_actions += 1;
        }
        if traits & Mentions::LATE_DEF != 0 {
            self.actions.push(Action { boundary: inst_index + 1, slot_index: index, kind: ActionKind::LateDef, is_spill });
            scan.number_of_late_actions += 1;
        }
        if traits & Mentions::EARLY_DEF != 0 || (traits & Mentions::LATE_DEF != 0 && !is_spill) {
            scan.is_kill_candidate = false;
        }
    }

    fn finish_inst(&mut self, code: &Code, inst: &Inst, inst_index: u32, scan: &InstScan, coalesce_spill_slots: bool) {
        if scan.is_kill_candidate && !inst.has_non_arg_effects() {
            self.kill_candidates.push(inst_index);
        }
        if inst.args.len() == 3 && is_coalescable_move(code, inst, coalesce_spill_slots) {
            self.move_sites.push(MoveSite { inst_index, src: inst.args[0].stack_slot().0, dst: inst.args[1].stack_slot().0 });
            if inst.args[0] == inst.args[1] {
                self.saw_useless_move = true;
            }
        }
    }
}

fn for_each_use_in_group(group: &[Action], mut func: impl FnMut(u32)) {
    for action in group {
        if action.kind == ActionKind::Use {
            func(action.slot_index);
        }
    }
}

fn for_each_def_in_group(group: &[Action], mut func: impl FnMut(u32)) {
    for action in group {
        if action.kind != ActionKind::Use {
            func(action.slot_index);
        }
    }
}

#[derive(Clone, Copy)]
struct BlockWithActions {
    end_of_actions: u32,
    block_index: u32,
}

pub(crate) struct StackSlotRows<'a> {
    actions: &'a StackSlotActions,
    suspending_blocks: Option<&'a [bool]>,
    actions_by_slice: Vec<u32>,
    blocks_with_actions: Vec<BlockWithActions>,
    next_action: usize,
    is_listed_by_slice: bool,
}

impl<'a> StackSlotRows<'a> {
    fn new(actions: &'a StackSlotActions) -> Self {
        StackSlotRows {
            actions,
            suspending_blocks: None,
            actions_by_slice: Vec::new(),
            blocks_with_actions: Vec::new(),
            next_action: 0,
            is_listed_by_slice: false,
        }
    }

    fn of_suspending_blocks(actions: &'a StackSlotActions, suspending_blocks: &'a [bool]) -> Self {
        let mut rows = Self::new(actions);
        rows.suspending_blocks = Some(suspending_blocks);
        rows
    }

    fn is_next_action_in(&self, first_word: usize, number_of_words: usize) -> bool {
        self.next_action < self.actions_by_slice.len()
            && ((self.actions.all_actions()[self.actions_by_slice[self.next_action] as usize].slot_index / 64) as usize).wrapping_sub(first_word)
                < number_of_words
    }

    fn fill_rows_of_slice(&mut self, block_index: u32, block_size: u32, first_word: usize, number_of_words: usize, gen: &mut [u64], kill: &mut [u64], tail: &mut [u64]) -> bool {
        let all = self.actions.all_actions();
        let end_of_block = self.actions.end_of_actions_for(block_index);
        let first = self.next_action;
        while self.is_next_action_in(first_word, number_of_words) && self.actions_by_slice[self.next_action] < end_of_block {
            self.next_action += 1;
        }
        let listed = &self.actions_by_slice[first..self.next_action];
        let mut end = listed.len();
        while end > 0 {
            let boundary = all[listed[end - 1] as usize].boundary;
            let mut start = end;
            while start > 0 && all[listed[start - 1] as usize].boundary == boundary {
                start -= 1;
            }
            let to_tail = boundary == block_size;
            for &index in &listed[start..end] {
                let action = &all[index as usize];
                if action.kind == ActionKind::Use {
                    let word = action.slot_index as usize / 64 - first_word;
                    let bit = 1u64 << (action.slot_index % 64);
                    if to_tail {
                        tail[word] |= bit;
                    } else {
                        gen[word] |= bit;
                    }
                }
            }
            for &index in &listed[start..end] {
                let action = &all[index as usize];
                if action.kind != ActionKind::Use {
                    let word = action.slot_index as usize / 64 - first_word;
                    let bit = 1u64 << (action.slot_index % 64);
                    gen[word] &= !bit;
                    kill[word] |= bit;
                }
            }
            end = start;
        }
        !listed.is_empty()
    }
}

impl<'a> BitMatrixAdapter for StackSlotRows<'a> {
    fn num_indices(&self) -> u32 {
        self.actions.num_indices()
    }

    fn needs_live_at_tail(&self, code: &Code, block: BlockId) -> bool {
        let index = code.block(block).index();
        if let Some(suspending) = self.suspending_blocks {
            return suspending[index as usize];
        }
        !self.actions.actions_for(index).is_empty()
            || !self.actions.kill_candidates_for(index).is_empty()
            || !self.actions.move_sites_for(index).is_empty()
    }

    fn will_compute_in_slices(&mut self, words_per_slice: usize) {
        let slots_per_slice = words_per_slice * 64;
        let all = self.actions.all_actions();
        let mut end_of_slice = vec![0usize; self.actions.num_indices() as usize / slots_per_slice + 1];
        for action in all {
            end_of_slice[action.slot_index as usize / slots_per_slice] += 1;
        }
        let mut number_of_actions = 0;
        for end in end_of_slice.iter_mut() {
            number_of_actions += std::mem::replace(end, number_of_actions);
        }
        self.actions_by_slice = vec![0; all.len()];
        for (index, action) in all.iter().enumerate() {
            let slot = &mut end_of_slice[action.slot_index as usize / slots_per_slice];
            self.actions_by_slice[*slot] = index as u32;
            *slot += 1;
        }
        for &block_index in &self.actions.blocks_in_order {
            if !self.actions.actions_for(block_index).is_empty() {
                self.blocks_with_actions.push(BlockWithActions { end_of_actions: self.actions.end_of_actions_for(block_index), block_index });
            }
        }
        self.is_listed_by_slice = true;
    }

    fn supports_next_block_in_slice(&self) -> bool {
        true
    }

    fn next_block_in_slice(&self, first_word: usize, number_of_words: usize) -> Option<u32> {
        if !self.is_next_action_in(first_word, number_of_words) {
            return None;
        }
        let value = self.actions_by_slice[self.next_action];
        let position = self.blocks_with_actions.partition_point(|b| b.end_of_actions <= value);
        Some(self.blocks_with_actions[position].block_index)
    }

    fn fill_rows(&mut self, code: &Code, block: BlockId, first_word: usize, number_of_words: usize, gen: &mut [u64], kill: &mut [u64], tail: &mut [u64]) -> bool {
        let block_index = code.block(block).index();
        let block_size = code.block(block).size() as u32;
        if self.is_listed_by_slice {
            return self.fill_rows_of_slice(block_index, block_size, first_word, number_of_words, gen, kill, tail);
        }
        let mut block_actions = self.actions.actions_for(block_index);
        let mut is_named_here = false;
        while !block_actions.is_empty() {
            let group = StackSlotActions::consume_last_group(&mut block_actions);
            let to_tail = group[0].boundary == block_size;
            for action in group {
                let word = (action.slot_index as usize / 64).wrapping_sub(first_word);
                if action.kind == ActionKind::Use && word < number_of_words {
                    let bit = 1u64 << (action.slot_index % 64);
                    if to_tail {
                        tail[word] |= bit;
                    } else {
                        gen[word] |= bit;
                    }
                    is_named_here = true;
                }
            }
            for action in group {
                let word = (action.slot_index as usize / 64).wrapping_sub(first_word);
                if action.kind != ActionKind::Use && word < number_of_words {
                    let bit = 1u64 << (action.slot_index % 64);
                    gen[word] &= !bit;
                    kill[word] |= bit;
                    is_named_here = true;
                }
            }
        }
        is_named_here
    }
}

pub(crate) trait SlotLiveness {
    fn did_give_up(&self) -> bool;
    fn make_workset(&self) -> Workset;
    fn copy_live_at_tail_into(&self, code: &Code, workset: &mut Workset, block: BlockId);
    fn validate(&self, _code: &Code, _actions: &StackSlotActions) {}
}

pub(crate) struct StackSlotLiveness {
    liveness: Liveness,
    words: usize,
}

impl StackSlotLiveness {
    pub(crate) fn new(code: &Code) -> Self {
        StackSlotLiveness { liveness: Liveness::stack_slot(code), words: code.stack_slots().len().div_ceil(64) }
    }
}

impl SlotLiveness for StackSlotLiveness {
    fn did_give_up(&self) -> bool {
        false
    }

    fn make_workset(&self) -> Workset {
        Workset::new(self.words)
    }

    fn copy_live_at_tail_into(&self, code: &Code, workset: &mut Workset, block: BlockId) {
        for w in workset.mutable_words().iter_mut() {
            *w = 0;
        }
        for &index in self.liveness.live_at_tail(code, block) {
            workset.add(index);
        }
    }
}

impl<'a> SlotLiveness for BitMatrixLiveness<StackSlotRows<'a>> {
    fn did_give_up(&self) -> bool {
        self.status() == BitMatrixLivenessStatus::GaveUp
    }

    fn make_workset(&self) -> Workset {
        BitMatrixLiveness::make_workset(self)
    }

    fn copy_live_at_tail_into(&self, code: &Code, workset: &mut Workset, block: BlockId) {
        BitMatrixLiveness::copy_live_at_tail_into(self, code, workset, block)
    }

    fn validate(&self, code: &Code, actions: &StackSlotActions) {
        let reference = StackSlotLiveness::new(code);
        let mut workset = SlotLiveness::make_workset(self);
        let mut reference_workset = reference.make_workset();
        for b in code.blocks() {
            if !self.adapter.needs_live_at_tail(code, b) {
                continue;
            }
            SlotLiveness::copy_live_at_tail_into(self, code, &mut workset, b);
            reference.copy_live_at_tail_into(code, &mut reference_workset, b);
            for index in 0..actions.num_indices() {
                assert_eq!(workset.contains(index), reference_workset.contains(index));
            }
        }
    }
}

fn stack_slot_liveness_in_words<'a>(code: &Code, actions: &'a StackSlotActions) -> BitMatrixLiveness<StackSlotRows<'a>> {
    let mut liveness = BitMatrixLiveness::new(StackSlotRows::new(actions));
    liveness.compute(code);
    liveness
}

pub(crate) trait InterferenceGraph {
    const MAX_INDEX: usize;
    fn with_max_index(n: usize) -> Self;
    fn add(&mut self, u: u32, v: u32);
    fn add_all_but(&mut self, u: u32, workset: &Workset);
    fn add_all_but_except(&mut self, u: u32, except: u32, workset: &Workset);
    fn mirror_edges(&mut self);
    fn contains(&self, u: u32, v: u32) -> bool;
    fn neighbors(&self, u: u32) -> Vec<u32>;
    fn may_clear(&mut self, u: u32);
    fn count_interfering_in(&self, u: u32, mask: &[u64]) -> usize;
    fn for_each_interfering_in(&self, u: u32, mask: &[u64], f: impl FnMut(u32));
    fn for_each_non_interfering_in(&self, u: u32, mask: &[u64], f: impl FnMut(u32));
    fn memory_use(&self) -> usize;
}

pub(crate) struct DenseIterableInterferenceGraph {
    words_per_row: usize,
    rows: Vec<u64>,
}

impl DenseIterableInterferenceGraph {
    fn row(&self, u: u32) -> &[u64] {
        let start = u as usize * self.words_per_row;
        &self.rows[start..start + self.words_per_row]
    }

    fn row_mut(&mut self, u: u32) -> &mut [u64] {
        let start = u as usize * self.words_per_row;
        &mut self.rows[start..start + self.words_per_row]
    }

    fn set(&mut self, u: u32, v: u32) {
        let w = self.words_per_row;
        self.rows[u as usize * w + v as usize / 64] |= 1u64 << (v % 64);
    }

    fn for_each_bit(words: impl Iterator<Item = u64>, mut f: impl FnMut(u32)) {
        for (word_index, w) in words.enumerate() {
            let mut word = w;
            while word != 0 {
                f((word_index * 64 + word.trailing_zeros() as usize) as u32);
                word &= word - 1;
            }
        }
    }
}

impl InterferenceGraph for DenseIterableInterferenceGraph {
    const MAX_INDEX: usize = u16::MAX as usize;

    fn with_max_index(n: usize) -> Self {
        let words_per_row = n.div_ceil(64);
        DenseIterableInterferenceGraph { words_per_row, rows: vec![0; words_per_row * n] }
    }

    fn add(&mut self, u: u32, v: u32) {
        self.set(u, v);
        self.set(v, u);
    }

    fn add_all_but(&mut self, u: u32, workset: &Workset) {
        let words = workset.words();
        let row = self.row_mut(u);
        for (r, &w) in row.iter_mut().zip(words) {
            *r |= w;
        }
        row[u as usize / 64] &= !(1u64 << (u % 64));
    }

    fn add_all_but_except(&mut self, u: u32, except: u32, workset: &Workset) {
        let words = workset.words();
        let row = self.row_mut(u);
        let had_except = (row[except as usize / 64] >> (except % 64)) & 1;
        for (r, &w) in row.iter_mut().zip(words) {
            *r |= w;
        }
        row[u as usize / 64] &= !(1u64 << (u % 64));
        row[except as usize / 64] = (row[except as usize / 64] & !(1u64 << (except % 64))) | (had_except << (except % 64));
    }

    fn mirror_edges(&mut self) {
        let n = if self.words_per_row == 0 { 0 } else { self.rows.len() / self.words_per_row };
        let mut edges = Vec::new();
        for u in 0..n as u32 {
            Self::for_each_bit(self.row(u).iter().copied(), |v| edges.push((u, v)));
        }
        for (u, v) in edges {
            self.set(v, u);
        }
    }

    fn contains(&self, u: u32, v: u32) -> bool {
        (self.row(u)[v as usize / 64] >> (v % 64)) & 1 != 0
    }

    fn neighbors(&self, u: u32) -> Vec<u32> {
        let mut result = Vec::new();
        Self::for_each_bit(self.row(u).iter().copied(), |v| result.push(v));
        result
    }

    fn may_clear(&mut self, u: u32) {
        for w in self.row_mut(u) {
            *w = 0;
        }
    }

    fn count_interfering_in(&self, u: u32, mask: &[u64]) -> usize {
        self.row(u).iter().zip(mask).map(|(&r, &m)| (r & m).count_ones() as usize).sum()
    }

    fn for_each_interfering_in(&self, u: u32, mask: &[u64], f: impl FnMut(u32)) {
        Self::for_each_bit(self.row(u).iter().zip(mask).map(|(&r, &m)| r & m), f);
    }

    fn for_each_non_interfering_in(&self, u: u32, mask: &[u64], mut f: impl FnMut(u32)) {
        Self::for_each_bit(self.row(u).iter().zip(mask).map(|(&r, &m)| !r & m), |v| {
            if v != u {
                f(v)
            }
        });
    }

    fn memory_use(&self) -> usize {
        self.rows.len() * 8
    }
}

pub(crate) struct LargeIterableInterferenceGraph {
    adjacency: Vec<HashSet<u32>>,
}

impl InterferenceGraph for LargeIterableInterferenceGraph {
    const MAX_INDEX: usize = u16::MAX as usize;

    fn with_max_index(n: usize) -> Self {
        LargeIterableInterferenceGraph { adjacency: vec![HashSet::default(); n] }
    }

    fn add(&mut self, u: u32, v: u32) {
        self.adjacency[u as usize].insert(v);
        self.adjacency[v as usize].insert(u);
    }

    fn add_all_but(&mut self, u: u32, workset: &Workset) {
        let set = &mut self.adjacency[u as usize];
        workset.for_each_set_bit(|v| {
            if v != u {
                set.insert(v);
            }
        });
    }

    fn add_all_but_except(&mut self, u: u32, except: u32, workset: &Workset) {
        let set = &mut self.adjacency[u as usize];
        workset.for_each_set_bit(|v| {
            if v != u && v != except {
                set.insert(v);
            }
        });
    }

    fn mirror_edges(&mut self) {
        let mut edges = Vec::new();
        for (u, set) in self.adjacency.iter().enumerate() {
            for &v in set {
                edges.push((u as u32, v));
            }
        }
        for (u, v) in edges {
            self.adjacency[v as usize].insert(u);
        }
    }

    fn contains(&self, u: u32, v: u32) -> bool {
        self.adjacency[u as usize].contains(&v)
    }

    fn neighbors(&self, u: u32) -> Vec<u32> {
        self.adjacency[u as usize].iter().copied().collect()
    }

    fn may_clear(&mut self, u: u32) {
        self.adjacency[u as usize] = HashSet::default();
    }

    fn count_interfering_in(&self, u: u32, mask: &[u64]) -> usize {
        self.adjacency[u as usize].iter().filter(|&&v| (mask[v as usize / 64] >> (v % 64)) & 1 != 0).count()
    }

    fn for_each_interfering_in(&self, u: u32, mask: &[u64], mut f: impl FnMut(u32)) {
        for &v in &self.adjacency[u as usize] {
            if (mask[v as usize / 64] >> (v % 64)) & 1 != 0 {
                f(v);
            }
        }
    }

    fn for_each_non_interfering_in(&self, u: u32, mask: &[u64], mut f: impl FnMut(u32)) {
        let set = &self.adjacency[u as usize];
        DenseIterableInterferenceGraph::for_each_bit(mask.iter().copied(), |v| {
            if v != u && !set.contains(&v) {
                f(v);
            }
        });
    }

    fn memory_use(&self) -> usize {
        self.adjacency.iter().map(|s| s.capacity() * 4).sum::<usize>() + self.adjacency.len() * std::mem::size_of::<HashSet<u32>>()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotPlacement {
    AssignsOffsets,
    OnlyColors,
}

fn should_order_slots_by_use(code: &Code) -> bool {
    cfg!(target_arch = "x86_64") && code.policy().frame.orders_slots_by_use
}

fn use_counts_of_slots(code: &Code) -> Vec<u32> {
    let mut use_counts = vec![0u32; code.stack_slots().len()];
    for b in code.blocks() {
        for inst in &code.block(b).insts {
            for arg in &inst.args {
                if arg.is_stack() {
                    use_counts[arg.stack_slot().0 as usize] += 1;
                }
            }
        }
    }
    use_counts
}

fn number_of_words_in_slots(code: &Code) -> usize {
    code.stack_slots().iter().map(|slot| slot.byte_size().div_ceil(StackColoring::BYTES_PER_WORD) as usize).sum()
}

fn is_suspension(code: &Code, inst: &Inst) -> bool {
    inst.kind.opcode == Opcode::Patch && inst.origin.is_set() && code.proc().is_suspension(inst.origin)
}

fn record_spill_slots_live_across_suspensions(
    code: &Code,
    coloring: &mut StackColoring,
    actions: &StackSlotActions,
    liveness: &dyn SlotLiveness,
    suspending_blocks: &[BlockId],
) {
    let num_slots = code.stack_slots().len();
    let mut workset = liveness.make_workset();
    coloring.spill_slots_live_across_suspensions.resize(num_slots, false);
    for &b in suspending_blocks {
        liveness.copy_live_at_tail_into(code, &mut workset, b);
        let block = code.block(b);
        let mut block_actions = actions.actions_for(block.index());
        for inst_index in (0..block.size()).rev() {
            if !is_suspension(code, block.at(inst_index)) {
                continue;
            }
            let boundary_behind = inst_index as u32 + 1;
            let mut group_behind: &[Action] = &[];
            while let Some(last) = block_actions.last() {
                if last.boundary < boundary_behind {
                    break;
                }
                let group = StackSlotActions::consume_last_group(&mut block_actions);
                for_each_use_in_group(group, |s| workset.add(s));
                if group[0].boundary == boundary_behind {
                    group_behind = group;
                    break;
                }
                for_each_def_in_group(group, |s| workset.remove(s));
            }
            let live_slots = coloring.spill_slots_live_across_each_suspension.entry(block.at(inst_index).origin).or_default();
            if live_slots.len() < num_slots {
                live_slots.resize(num_slots, false);
            }
            let across = &mut coloring.spill_slots_live_across_suspensions;
            workset.for_each_set_bit(|slot_index| {
                across[slot_index as usize] = true;
                live_slots[slot_index as usize] = true;
            });
            for_each_def_in_group(group_behind, |s| workset.remove(s));
        }
    }
}

fn find_spill_slots_live_across_suspensions(code: &Code, coloring: &mut StackColoring, has_too_many_slots_for_liveness: bool) {
    if code.callee_saves_clobbered_at_suspensions().is_empty() {
        return;
    }
    let mut suspending_blocks: Vec<BlockId> = Vec::new();
    let mut is_suspending_block = vec![false; code.size()];
    for b in code.blocks() {
        let block = code.block(b);
        if block.insts.iter().any(|inst| is_suspension(code, inst)) {
            suspending_blocks.push(b);
            is_suspending_block[block.index() as usize] = true;
        }
    }
    if suspending_blocks.is_empty() {
        return;
    }
    coloring.has_suspensions = true;
    let num_slots = code.stack_slots().len();
    if has_too_many_slots_for_liveness {
        coloring.spill_slots_live_across_suspensions = vec![true; num_slots];
        return;
    }
    let actions = StackSlotActions::new(code, false);
    let mut liveness_in_words = BitMatrixLiveness::new(StackSlotRows::of_suspending_blocks(&actions, &is_suspending_block));
    liveness_in_words.compute(code);
    if liveness_in_words.status() == BitMatrixLivenessStatus::Solved {
        record_spill_slots_live_across_suspensions(code, coloring, &actions, &liveness_in_words, &suspending_blocks);
        return;
    }
    let liveness = StackSlotLiveness::new(code);
    record_spill_slots_live_across_suspensions(code, coloring, &actions, &liveness, &suspending_blocks);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Allocated,
    GaveUp,
}

#[derive(Clone, Copy)]
struct CoalescableMove {
    src: u32,
    dst: u32,
    frequency: f32,
}

#[derive(Clone, Copy, Default)]
struct NonInterferingSlotsAtUnit {
    query_slot: Option<u32>,
    count: u32,
}

#[derive(Default)]
struct FirstFitState {
    units_of_slot: Vec<UnitRange>,
    has_units: Vec<u64>,
    reserved_units: Vec<u64>,
    units_of_assigned_slots: Vec<u64>,
    occupied_units: Vec<u64>,
    number_of_slots_at_unit: Vec<u32>,
    non_interfering_slots_at_unit: Vec<NonInterferingSlotsAtUnit>,
    number_of_slots_with_units: usize,
}

fn mark_occupied(occupied_units: &mut Vec<u64>, units: UnitRange) {
    while occupied_units.len() <= units.last as usize / 64 {
        occupied_units.push(0);
    }
    for unit in units.first..=units.last {
        occupied_units[unit as usize / 64] |= 1u64 << (unit % 64);
    }
}

fn compute_units_from_offset(offset_from_fp: isize, byte_size: u32) -> UnitRange {
    assert!(offset_from_fp < 0);
    let end = (-offset_from_fp) as usize;
    let begin = end - end.min(byte_size as usize);
    UnitRange { first: (begin / StackColoring::BYTES_PER_UNIT as usize) as u32, last: ((end - 1) / StackColoring::BYTES_PER_UNIT as usize) as u32 }
}

fn round_up_to_multiple_of(divisor: usize, x: usize) -> usize {
    x.div_ceil(divisor) * divisor
}

fn find_first_fit(occupied_units: &[u64], units_needed: u32, units_per_alignment: u32) -> u32 {
    if units_needed == 2 && units_per_alignment == 2 {
        for (word_index, &occupied) in occupied_units.iter().enumerate() {
            let free_units = !occupied;
            let free_pairs = free_units & (free_units >> 1) & 0x5555555555555555;
            if free_pairs != 0 {
                return (64 * word_index + free_pairs.trailing_zeros() as usize + 2) as u32;
            }
        }
        return (64 * occupied_units.len() + 2) as u32;
    }
    if units_needed == 1 && units_per_alignment == 1 {
        let mut word_index = 0;
        while word_index < occupied_units.len() && !occupied_units[word_index] == 0 {
            word_index += 1;
        }
        let ones = if word_index < occupied_units.len() { occupied_units[word_index].trailing_ones() as usize } else { 0 };
        return (word_index * 64 + ones + 1) as u32;
    }
    let is_occupied = |unit: usize| unit / 64 < occupied_units.len() && (occupied_units[unit / 64] >> (unit % 64)) & 1 != 0;
    let units_needed = units_needed as usize;
    let mut end = round_up_to_multiple_of(units_per_alignment as usize, units_needed);
    loop {
        let mut unit = end;
        while unit > end - units_needed && !is_occupied(unit - 1) {
            unit -= 1;
        }
        if unit == end - units_needed {
            break;
        }
        end = round_up_to_multiple_of(units_per_alignment as usize, unit + units_needed);
    }
    end as u32
}

struct GraphColoringStackAllocator<G: InterferenceGraph> {
    remapped_stack_slot_indices: Vec<u32>,
    interference: G,
    coalescable_moves: Vec<CoalescableMove>,
    use_counts: Vec<u32>,
    placement: SlotPlacement,
    orders_slots_by_use: bool,
    stats: AirStackAllocatorStats,
}

impl<G: InterferenceGraph> GraphColoringStackAllocator<G> {
    fn new(code: &Code, placement: SlotPlacement) -> Self {
        GraphColoringStackAllocator {
            remapped_stack_slot_indices: (0..code.stack_slots().len() as u32).collect(),
            interference: G::with_max_index(0),
            coalescable_moves: Vec::new(),
            use_counts: Vec::new(),
            placement,
            orders_slots_by_use: should_order_slots_by_use(code),
            stats: AirStackAllocatorStats::new(&code.proc().name()),
        }
    }

    fn remap(&self, mut slot_index: u32) -> u32 {
        loop {
            let remapped = self.remapped_stack_slot_indices[slot_index as usize];
            if remapped == slot_index {
                return slot_index;
            }
            slot_index = remapped;
        }
    }

    fn is_remapped_slot_index(&self, slot_index: u32) -> bool {
        self.remapped_stack_slot_indices[slot_index as usize] != slot_index
    }

    fn run(
        &mut self,
        code: &mut Code,
        assigned_escaped_stack_slots: &[StackSlotId],
        coloring: &mut StackColoring,
        actions: &StackSlotActions,
        liveness: &dyn SlotLiveness,
    ) -> Outcome {
        let coalesce_spill_slots = code.policy().frame.coalesces_spill_slots;
        if liveness.did_give_up() {
            return Outcome::GaveUp;
        }
        if code.proc().should_validate_ir_at_each_phase() {
            liveness.validate(code, actions);
        }
        self.interference = G::with_max_index(code.stack_slots().len());
        self.build_interference_graph(code, actions, liveness);
        self.coalesce_slots(code, coalesce_spill_slots, actions.saw_useless_move());
        if self.placement == SlotPlacement::OnlyColors {
            find_spill_slots_live_across_suspensions(code, coloring, false);
        }
        self.assign_stack_locations(code, assigned_escaped_stack_slots, coloring);
        self.stats.frame_size = code.frame_size() as u64;
        Outcome::Allocated
    }

    fn build_interference_graph(&mut self, code: &mut Code, actions: &StackSlotActions, liveness: &dyn SlotLiveness) {
        let mut workset = liveness.make_workset();
        for b in code.blocks() {
            let block_index = code.block(b).index();
            let frequency = code.block(b).frequency();
            let mut block_actions = actions.actions_for(block_index);
            let mut kill_candidates = actions.kill_candidates_for(block_index);
            let mut move_sites = actions.move_sites_for(block_index);
            let mut killed: Vec<usize> = Vec::new();

            if !block_actions.is_empty() || !kill_candidates.is_empty() || !move_sites.is_empty() {
                liveness.copy_live_at_tail_into(code, &mut workset, b);
                loop {
                    let action_boundary = block_actions.last().map_or(-1, |a| a.boundary as i64);
                    let kill_boundary = kill_candidates.last().map_or(-1, |&k| k as i64 + 1);
                    let move_boundary = move_sites.last().map_or(-1, |m| m.inst_index as i64 + 1);
                    let boundary = action_boundary.max(kill_boundary).max(move_boundary);
                    if boundary < 0 {
                        break;
                    }

                    let mut group: &[Action] = &[];
                    if action_boundary == boundary {
                        group = StackSlotActions::consume_last_group(&mut block_actions);
                        for action in group {
                            if action.kind == ActionKind::Use {
                                workset.add(action.slot_index);
                            }
                        }
                    }

                    let mut killed_previous_inst = false;
                    if kill_boundary == boundary {
                        let candidate_inst_index = kill_candidates[kill_candidates.len() - 1];
                        kill_candidates = &kill_candidates[..kill_candidates.len() - 1];
                        let is_dead_store =
                            !group.iter().any(|action| action.kind == ActionKind::LateDef && workset.contains(action.slot_index));
                        if is_dead_store {
                            killed.push(candidate_inst_index as usize);
                            killed_previous_inst = true;
                        }
                    }

                    let mut previous_inst_is_coalescable_move = false;
                    if move_boundary == boundary {
                        let site = move_sites[move_sites.len() - 1];
                        move_sites = &move_sites[..move_sites.len() - 1];
                        if !killed_previous_inst {
                            previous_inst_is_coalescable_move = true;
                            self.coalescable_moves.push(CoalescableMove { src: site.src, dst: site.dst, frequency: frequency as f32 });
                            self.interference.add_all_but_except(site.dst, site.src, &workset);
                        }
                    }

                    for action in group {
                        if action.kind == ActionKind::Use || !action.is_spill {
                            continue;
                        }
                        if action.kind == ActionKind::LateDef && (killed_previous_inst || previous_inst_is_coalescable_move) {
                            continue;
                        }
                        self.interference.add_all_but(action.slot_index, &workset);
                    }

                    for action in group {
                        if action.kind != ActionKind::Use {
                            workset.remove(action.slot_index);
                        }
                    }
                }
                debug_assert!(block_actions.is_empty() && kill_candidates.is_empty() && move_sites.is_empty());
            }

            if !killed.is_empty() {
                let block = code.block_mut(b);
                for index in killed {
                    block.insts[index] = Inst::default();
                }
                block.insts.retain(|inst| inst.is_set());
            }
        }
        self.interference.mirror_edges();
    }

    fn coalesce_slots(&mut self, code: &mut Code, coalesce_spill_slots: bool, saw_useless_move: bool) {
        self.stats.num_blocks = code.size() as u64;
        self.stats.num_stack_slots = code.stack_slots().len() as u64;
        self.stats.stack_slot_interference_size_bytes = self.interference.memory_use() as u64;
        self.stats.num_stack_slots_coalesceable_moves = self.coalescable_moves.len() as u64;

        if self.coalescable_moves.is_empty() && !saw_useless_move {
            return;
        }

        self.coalescable_moves.sort_by(|a, b| b.frequency.partial_cmp(&a.frequency).unwrap_or(std::cmp::Ordering::Equal));

        let mut any_remap_happened = false;
        for index in 0..self.coalescable_moves.len() {
            let mv = self.coalescable_moves[index];
            let slot_to_kill = self.remap(mv.src);
            let slot_to_keep = self.remap(mv.dst);
            if slot_to_kill == slot_to_keep {
                continue;
            }
            if self.interference.contains(slot_to_kill, slot_to_keep) {
                continue;
            }
            self.stats.num_stack_slots_coalesced += 1;
            self.remapped_stack_slot_indices[slot_to_kill as usize] = slot_to_keep;
            any_remap_happened = true;
            for interfering_slot in self.interference.neighbors(slot_to_kill) {
                if interfering_slot != slot_to_keep {
                    self.interference.add(interfering_slot, slot_to_keep);
                }
            }
            self.interference.may_clear(slot_to_kill);
        }

        if !any_remap_happened && !saw_useless_move {
            return;
        }

        for b in code.blocks() {
            let mut removed_any = false;
            for index in 0..code.block(b).size() {
                let mut inst = std::mem::take(&mut code.block_mut(b).insts[index]);
                for arg in inst.args.iter_mut() {
                    if arg.is_stack() {
                        let remapped = self.remap(arg.stack_slot().0);
                        *arg = Arg::stack(code.stack_slot(StackSlotId(remapped)), arg.offset());
                    }
                }
                if is_useless_move(code, &inst, coalesce_spill_slots) {
                    inst = Inst::default();
                    removed_any = true;
                }
                code.block_mut(b).insts[index] = inst;
            }
            if removed_any {
                code.block_mut(b).insts.retain(|inst| inst.is_set());
            }
        }
    }

    fn count_slot_uses(&mut self, code: &Code) {
        if self.use_counts.is_empty() {
            self.use_counts = use_counts_of_slots(code);
        }
    }

    fn slots_in_assignment_order(&mut self, code: &Code) -> Vec<u32> {
        let mut slots_in_order: Vec<u32> = (0..code.stack_slots().len() as u32).collect();
        if self.orders_slots_by_use && slots_in_order.len() >= MIN_SLOTS_TO_ORDER_BY_USE {
            self.count_slot_uses(code);
            let use_counts = &self.use_counts;
            slots_in_order.sort_by(|&a, &b| use_counts[b as usize].cmp(&use_counts[a as usize]));
        }
        slots_in_order
    }

    fn record_units(state: &mut FirstFitState, slot_index: u32, units: UnitRange) {
        state.units_of_slot[slot_index as usize] = units;
        state.has_units[slot_index as usize / 64] |= 1u64 << (slot_index % 64);
        state.number_of_slots_with_units += 1;
        mark_occupied(&mut state.units_of_assigned_slots, units);
        while state.number_of_slots_at_unit.len() <= units.last as usize {
            state.number_of_slots_at_unit.push(0);
            state.non_interfering_slots_at_unit.push(NonInterferingSlotsAtUnit::default());
        }
        for unit in units.first..=units.last {
            state.number_of_slots_at_unit[unit as usize] += 1;
        }
    }

    fn prepare_first_fit(&self, code: &Code, state: &mut FirstFitState, assigned_escaped_stack_slots: &[StackSlotId]) {
        let num_slots = code.stack_slots().len();
        state.units_of_slot = vec![UnitRange::default(); num_slots];
        state.has_units = vec![0; num_slots.div_ceil(64)];
        if self.placement == SlotPlacement::OnlyColors {
            return;
        }
        for slot in code.stack_slots() {
            if slot.offset_from_fp() != 0 {
                Self::record_units(state, slot.index(), compute_units_from_offset(slot.offset_from_fp(), slot.byte_size()));
            }
        }
        for slot in assigned_escaped_stack_slots {
            let units = state.units_of_slot[slot.0 as usize];
            mark_occupied(&mut state.reserved_units, units);
        }
    }

    fn reserve_words_of_assigned_slots(state: &mut FirstFitState) {
        const FIRST_UNIT_OF_EACH_WORD: u64 = 0x5555555555555555;
        assert!(state.reserved_units.is_empty());
        for &units in &state.units_of_assigned_slots {
            state.reserved_units.push(units | (units & FIRST_UNIT_OF_EACH_WORD) << 1 | ((units >> 1) & FIRST_UNIT_OF_EACH_WORD));
        }
    }

    fn fill_occupied_units(&self, state: &mut FirstFitState, slot_index: u32) {
        state.occupied_units.clear();
        if state.number_of_slots_with_units >= MIN_ASSIGNED_SLOTS_TO_WALK_COMPLEMENT
            && MIN_RATIO_OF_ASSIGNED_TO_NON_INTERFERING
                * (state.number_of_slots_with_units - self.interference.count_interfering_in(slot_index, &state.has_units))
                < state.number_of_slots_with_units
        {
            state.occupied_units.extend_from_slice(&state.units_of_assigned_slots);
            let query_slot = slot_index;
            let FirstFitState { units_of_slot, has_units, occupied_units, number_of_slots_at_unit, non_interfering_slots_at_unit, .. } = state;
            self.interference.for_each_non_interfering_in(slot_index, has_units, |other_slot_index| {
                let units = units_of_slot[other_slot_index as usize];
                for unit in units.first..=units.last {
                    let non_interfering = &mut non_interfering_slots_at_unit[unit as usize];
                    if non_interfering.query_slot != Some(query_slot) {
                        *non_interfering = NonInterferingSlotsAtUnit { query_slot: Some(query_slot), count: 0 };
                    }
                    non_interfering.count += 1;
                    if non_interfering.count == number_of_slots_at_unit[unit as usize] {
                        occupied_units[unit as usize / 64] &= !(1u64 << (unit % 64));
                    }
                }
            });
            for word in 0..state.reserved_units.len() {
                if word >= state.occupied_units.len() {
                    state.occupied_units.push(0);
                }
                state.occupied_units[word] |= state.reserved_units[word];
            }
            return;
        }
        state.occupied_units.extend_from_slice(&state.reserved_units);
        let FirstFitState { units_of_slot, has_units, occupied_units, .. } = state;
        self.interference.for_each_interfering_in(slot_index, has_units, |other_slot_index| {
            mark_occupied(occupied_units, units_of_slot[other_slot_index as usize]);
        });
    }

    fn assign_stack_locations(&mut self, code: &mut Code, assigned_escaped_stack_slots: &[StackSlotId], coloring: &mut StackColoring) {
        let mut state = FirstFitState::default();
        self.prepare_first_fit(code, &mut state, assigned_escaped_stack_slots);
        let slots_in_order = self.slots_in_assignment_order(code);
        let assign_units = |this: &Self, code: &mut Code, state: &mut FirstFitState, slot_index: u32| {
            let slot = code.stack_slot(StackSlotId(slot_index));
            if !slot.is_spill() || this.is_remapped_slot_index(slot_index) {
                return;
            }
            if (state.has_units[slot_index as usize / 64] >> (slot_index % 64)) & 1 != 0 {
                return;
            }
            let units_needed = slot.byte_size().div_ceil(StackColoring::BYTES_PER_UNIT);
            let units_per_alignment = 1u32.max(slot.alignment() / StackColoring::BYTES_PER_UNIT);
            this.fill_occupied_units(state, slot_index);
            let end = find_first_fit(&state.occupied_units, units_needed, units_per_alignment);
            Self::record_units(state, slot_index, UnitRange { first: end - units_needed, last: end - 1 });
            if this.placement == SlotPlacement::AssignsOffsets {
                code.stack_slot_mut(StackSlotId(slot_index)).set_offset_from_fp(-(end as isize) * StackColoring::BYTES_PER_UNIT as isize);
            }
        };
        if coloring.has_suspensions {
            for &slot_index in &slots_in_order {
                if coloring.spill_slots_live_across_suspensions.get(slot_index as usize).copied().unwrap_or(false) {
                    assign_units(self, code, &mut state, slot_index);
                }
            }
            Self::reserve_words_of_assigned_slots(&mut state);
        }
        for &slot_index in &slots_in_order {
            assign_units(self, code, &mut state, slot_index);
        }

        match self.placement {
            SlotPlacement::AssignsOffsets => update_frame_size_based_on_stack_slots(code),
            SlotPlacement::OnlyColors => {
                let num_slots = code.stack_slots().len();
                coloring.units_of_slot = vec![None; num_slots];
                for slot_index in 0..num_slots {
                    if (state.has_units[slot_index / 64] >> (slot_index % 64)) & 1 != 0 {
                        coloring.units_of_slot[slot_index] = Some(state.units_of_slot[slot_index]);
                    }
                }
                coloring.number_of_units = state.number_of_slots_at_unit.len() as u32;
                coloring.use_count_of_slot = std::mem::take(&mut self.use_counts);
            }
        }
    }
}

const SPILL_ROW_GEN: u8 = 1;
const SPILL_ROW_KILL: u8 = 2;
const SPILL_ROW_TAIL: u8 = 4;
const SPILL_ROW_IS_NAMED: u8 = 8;

#[derive(Clone, Copy, Default)]
struct Fact {
    block_index: u32,
    slot_index: u32,
    rows: u8,
}

struct SpillSlotBoundaryRows {
    number_of_slots: u32,
    facts: Vec<Fact>,
    next_fact: usize,
}

impl SpillSlotBoundaryRows {
    fn new(code: &Code, actions: &StackSlotActions) -> Self {
        let number_of_slots = actions.num_indices();
        let mut rows_of_slot = vec![0u8; number_of_slots as usize];
        let mut named_slots: Vec<u32> = Vec::new();
        let mut facts = Vec::new();
        for b in code.blocks() {
            let block = code.block(b);
            let mut block_actions = actions.actions_for(block.index());
            let block_size = block.size() as u32;
            named_slots.clear();
            while !block_actions.is_empty() {
                let group = StackSlotActions::consume_last_group(&mut block_actions);
                let row_of_uses = if group[0].boundary == block_size { SPILL_ROW_TAIL } else { SPILL_ROW_GEN };
                for action in group {
                    if !action.is_spill {
                        continue;
                    }
                    let rows = &mut rows_of_slot[action.slot_index as usize];
                    if *rows == 0 {
                        named_slots.push(action.slot_index);
                    }
                    *rows |= if action.kind == ActionKind::Use { row_of_uses | SPILL_ROW_IS_NAMED } else { SPILL_ROW_IS_NAMED };
                }
                for action in group {
                    if action.is_spill && action.kind != ActionKind::Use {
                        let rows = &mut rows_of_slot[action.slot_index as usize];
                        *rows = (*rows & !SPILL_ROW_GEN) | SPILL_ROW_KILL;
                    }
                }
            }
            for &slot_index in &named_slots {
                facts.push(Fact { block_index: block.index(), slot_index, rows: std::mem::take(&mut rows_of_slot[slot_index as usize]) });
            }
        }
        SpillSlotBoundaryRows { number_of_slots, facts, next_fact: 0 }
    }
}

impl BitMatrixAdapter for SpillSlotBoundaryRows {
    const RECORDS_LAYOUT_BOUNDARIES: bool = true;

    fn num_indices(&self) -> u32 {
        self.number_of_slots
    }

    fn needs_live_at_tail(&self, _code: &Code, _block: BlockId) -> bool {
        false
    }

    fn will_compute_in_slices(&mut self, words_per_slice: usize) {
        let slots_per_slice = words_per_slice * 64;
        let mut end_of_slice = vec![0usize; self.number_of_slots as usize / slots_per_slice + 1];
        for fact in &self.facts {
            end_of_slice[fact.slot_index as usize / slots_per_slice] += 1;
        }
        let mut number_of_facts = 0;
        for end in end_of_slice.iter_mut() {
            number_of_facts += std::mem::replace(end, number_of_facts);
        }
        let mut facts_by_slice = vec![Fact::default(); self.facts.len()];
        for fact in &self.facts {
            let slot = &mut end_of_slice[fact.slot_index as usize / slots_per_slice];
            facts_by_slice[*slot] = *fact;
            *slot += 1;
        }
        self.facts = facts_by_slice;
    }

    fn supports_next_block_in_slice(&self) -> bool {
        true
    }

    fn next_block_in_slice(&self, first_word: usize, number_of_words: usize) -> Option<u32> {
        if self.next_fact == self.facts.len() || (self.facts[self.next_fact].slot_index as usize / 64).wrapping_sub(first_word) >= number_of_words {
            return None;
        }
        Some(self.facts[self.next_fact].block_index)
    }

    fn fill_rows(&mut self, code: &Code, block: BlockId, first_word: usize, number_of_words: usize, gen: &mut [u64], kill: &mut [u64], tail: &mut [u64]) -> bool {
        let block_index = code.block(block).index();
        let mut is_named_here = false;
        while self.next_fact < self.facts.len() {
            let fact = self.facts[self.next_fact];
            let word = (fact.slot_index as usize / 64).wrapping_sub(first_word);
            if fact.block_index != block_index || word >= number_of_words {
                break;
            }
            let bit = 1u64 << (fact.slot_index % 64);
            if fact.rows & SPILL_ROW_GEN != 0 {
                gen[word] |= bit;
            }
            if fact.rows & SPILL_ROW_KILL != 0 {
                kill[word] |= bit;
            }
            if fact.rows & SPILL_ROW_TAIL != 0 {
                tail[word] |= bit;
            }
            is_named_here = true;
            self.next_fact += 1;
        }
        is_named_here
    }
}

const NO_POSITION: u32 = u32::MAX;
const NO_SLOT: u32 = u32::MAX;
const NO_CELL: u32 = u32::MAX;
const NO_RANGE: u32 = u32::MAX;
const UNITS_PER_WIDE_ALIGNMENT: u32 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PoolKind {
    OneUnit = 0,
    TwoUnits = 1,
    Wide = 2,
    NoPool = 3,
}

const NUMBER_OF_POOLS: usize = 3;

#[derive(Clone, Copy)]
struct Range {
    slot_index: u32,
    start: u32,
    end: u32,
    next_range_of_slot: u32,
}

#[derive(Default)]
struct CellPool {
    number_of_leaves: usize,
    free_until: Vec<u32>,
    ranges_to_come: BTreeSet<(u32, u32, u32)>,
    number_of_cells: u32,
    units_per_cell: u32,
    first_unit: u32,
}

impl CellPool {
    fn reserve(&mut self, max_number_of_cells: usize) {
        self.number_of_leaves = max_number_of_cells.max(1).next_power_of_two();
        self.free_until = vec![NO_POSITION; 2 * self.number_of_leaves];
    }

    fn find_lowest_cell_free_beyond(&self, position: u32, first_cell: u32) -> u32 {
        let mut node = self.number_of_leaves + first_cell as usize;
        while self.free_until[node] <= position {
            while node & 1 != 0 {
                node /= 2;
            }
            assert!(node != 0);
            node += 1;
        }
        while node < self.number_of_leaves {
            node *= 2;
            if self.free_until[node] <= position {
                node += 1;
            }
        }
        (node - self.number_of_leaves) as u32
    }

    fn set_free_until(&mut self, cell: u32, position: u32) {
        let mut node = self.number_of_leaves + cell as usize;
        self.free_until[node] = position;
        node /= 2;
        while node != 0 {
            self.free_until[node] = self.free_until[2 * node].max(self.free_until[2 * node + 1]);
            node /= 2;
        }
    }

    fn add_range_to_come(&mut self, cell: u32, start: u32, end: u32) {
        self.ranges_to_come.insert((cell, start, end));
    }

    fn remove_range_to_come(&mut self, cell: u32, start: u32, end: u32) {
        self.ranges_to_come.remove(&(cell, start, end));
    }

    fn start_of_next_range_in(&self, cell: u32) -> u32 {
        match self.ranges_to_come.range((cell, 0, 0)..).next() {
            Some(&(c, start, _)) if c == cell => start,
            _ => NO_POSITION,
        }
    }

    fn meets_range_to_come(&self, cell: u32, ranges: &[(u32, u32)], ranges_read: &mut u64) -> bool {
        let mut ranges = ranges;
        while let Some(&(start, end)) = ranges.first() {
            *ranges_read += 1;
            let key = (cell, end, NO_POSITION);
            if let Some(&(cell_of_last, _, end_of_last)) = self.ranges_to_come.range(..=key).next_back() {
                if cell_of_last == cell && end_of_last >= start {
                    return true;
                }
            }
            let start_of_next = match self.ranges_to_come.range((Bound::Excluded(key), Bound::Unbounded)).next() {
                Some(&(c, s, _)) if c == cell => s,
                _ => return false,
            };
            let skip = ranges.partition_point(|range| range.1 < start_of_next);
            ranges = &ranges[skip..];
        }
        false
    }

    fn did_use(&mut self, cell: u32) {
        self.number_of_cells = self.number_of_cells.max(cell + 1);
    }
}

fn units_needed_by(byte_size: u32) -> u32 {
    byte_size.div_ceil(StackColoring::BYTES_PER_UNIT)
}

struct LiveRangeStackAllocator {
    placement: SlotPlacement,
    first_free_unit: usize,
    pools: [CellPool; NUMBER_OF_POOLS],
    pool_of_slot: Vec<PoolKind>,
    ranges: Vec<Range>,
    ranges_by_end: Vec<u32>,
    cell_of_slot: Vec<u32>,
}

impl LiveRangeStackAllocator {
    fn new(placement: SlotPlacement) -> Self {
        LiveRangeStackAllocator {
            placement,
            first_free_unit: 0,
            pools: Default::default(),
            pool_of_slot: Vec::new(),
            ranges: Vec::new(),
            ranges_by_end: Vec::new(),
            cell_of_slot: Vec::new(),
        }
    }

    fn run(&mut self, code: &mut Code, coloring: &mut StackColoring) {
        self.remove_useless_moves(code);
        self.choose_pools(code);
        self.collect_ranges(code);
        self.link_ranges(code);
        self.assign_cells(code);
        self.place_slots(code, coloring);
    }

    fn remove_useless_moves(&mut self, code: &mut Code) {
        let coalesce_spill_slots = code.policy().frame.coalesces_spill_slots;
        if !coalesce_spill_slots {
            return;
        }
        for b in code.blocks() {
            let useless: Vec<bool> = code.block(b).insts.iter().map(|inst| is_useless_move(code, inst, coalesce_spill_slots)).collect();
            if useless.iter().any(|&u| u) {
                let mut index = 0;
                code.block_mut(b).insts.retain(|_| {
                    let keep = !useless[index];
                    index += 1;
                    keep
                });
            }
        }
    }

    fn choose_pools(&mut self, code: &Code) {
        let mut number_of_slots_in_pool = [0usize; NUMBER_OF_POOLS];
        self.pools[PoolKind::OneUnit as usize].units_per_cell = 1;
        self.pools[PoolKind::TwoUnits as usize].units_per_cell = 2;
        self.pools[PoolKind::Wide as usize].units_per_cell = UNITS_PER_WIDE_ALIGNMENT;
        self.pool_of_slot = vec![PoolKind::NoPool; code.stack_slots().len()];
        for slot in code.stack_slots() {
            if self.placement == SlotPlacement::AssignsOffsets && slot.offset_from_fp() != 0 {
                assert!(slot.offset_from_fp() < 0);
                self.first_free_unit =
                    self.first_free_unit.max(((-slot.offset_from_fp()) as usize).div_ceil(StackColoring::BYTES_PER_UNIT as usize));
                continue;
            }
            if !slot.is_spill() {
                continue;
            }
            let units_needed = units_needed_by(slot.byte_size());
            let pool = if units_needed <= 1 {
                PoolKind::OneUnit
            } else if units_needed == 2 {
                PoolKind::TwoUnits
            } else {
                PoolKind::Wide
            };
            if pool == PoolKind::Wide {
                let wide = &mut self.pools[PoolKind::Wide as usize];
                wide.units_per_cell = wide.units_per_cell.max(units_needed.div_ceil(UNITS_PER_WIDE_ALIGNMENT) * UNITS_PER_WIDE_ALIGNMENT);
            }
            self.pool_of_slot[slot.index() as usize] = pool;
            number_of_slots_in_pool[pool as usize] += 1;
        }
        for pool in 0..NUMBER_OF_POOLS {
            self.pools[pool].reserve(number_of_slots_in_pool[pool]);
        }
    }

    fn collect_ranges(&mut self, code: &mut Code) {
        let actions = StackSlotActions::new(code, false);
        let blocks = code.blocks();
        let mut first_positions: Vec<u32> = Vec::with_capacity(blocks.len());
        let mut number_of_positions: usize = 0;
        for &b in &blocks {
            first_positions.push(number_of_positions as u32);
            number_of_positions += code.block(b).size() + 1;
            assert!(number_of_positions < NO_POSITION as usize);
        }

        let mut liveness = BitMatrixLiveness::new(SpillSlotBoundaryRows::new(code, &actions));
        let max_boundary_indices = code.proc().limit_or("MaxBoundaryIndicesPerInst", MAX_BOUNDARY_INDICES_PER_INST as u64) as usize;
        liveness.count_gaps_as_live_past(number_of_positions.saturating_mul(max_boundary_indices));
        liveness.compute(code);
        assert!(liveness.status() == BitMatrixLivenessStatus::Solved);
        if liveness.has_counted_gaps_as_live() {
            code.proc_mut().note_reached_limit("MaxBoundaryIndicesPerInst");
        }

        let mut end_of_open_range = vec![NO_POSITION; code.stack_slots().len()];
        let ranges = &mut self.ranges;
        let open_range = |end_of_open_range: &mut Vec<u32>, slot_index: u32, position: u32| {
            if end_of_open_range[slot_index as usize] == NO_POSITION {
                end_of_open_range[slot_index as usize] = position;
            }
        };
        let close_range = |end_of_open_range: &mut Vec<u32>, ranges: &mut Vec<Range>, slot_index: u32, position: u32| {
            assert!(end_of_open_range[slot_index as usize] != NO_POSITION);
            let end = std::mem::replace(&mut end_of_open_range[slot_index as usize], NO_POSITION);
            ranges.push(Range { slot_index, start: position, end, next_range_of_slot: NO_RANGE });
        };

        for order in (0..blocks.len()).rev() {
            let b = blocks[order];
            let first_position = first_positions[order];
            if order + 1 < blocks.len() {
                let next_first = first_positions[order + 1];
                liveness.for_each_live_only_at_head_of_next_block(code, b, |slot_index| {
                    close_range(&mut end_of_open_range, ranges, slot_index, next_first);
                });
            }
            let block_size = code.block(b).size() as u32;
            liveness.for_each_live_only_at_tail(code, b, |slot_index| {
                open_range(&mut end_of_open_range, slot_index, first_position + block_size);
            });

            let block_index = code.block(b).index();
            let mut block_actions = actions.actions_for(block_index);
            let mut kill_candidates = actions.kill_candidates_for(block_index);
            let mut killed: Vec<usize> = Vec::new();
            loop {
                let action_boundary = block_actions.last().map_or(-1, |a| a.boundary as i64);
                let kill_boundary = kill_candidates.last().map_or(-1, |&k| k as i64 + 1);
                let boundary = action_boundary.max(kill_boundary);
                if boundary < 0 {
                    break;
                }
                let position = first_position + boundary as u32;
                let mut group: &[Action] = &[];
                if action_boundary == boundary {
                    group = StackSlotActions::consume_last_group(&mut block_actions);
                }
                for action in group {
                    if action.is_spill && action.kind == ActionKind::Use {
                        open_range(&mut end_of_open_range, action.slot_index, position);
                    }
                }

                let mut killed_previous_inst = false;
                if kill_boundary == boundary {
                    let candidate_inst_index = kill_candidates[kill_candidates.len() - 1];
                    kill_candidates = &kill_candidates[..kill_candidates.len() - 1];
                    killed_previous_inst = !group
                        .iter()
                        .any(|action| action.kind == ActionKind::LateDef && end_of_open_range[action.slot_index as usize] != NO_POSITION);
                    if killed_previous_inst {
                        killed.push(candidate_inst_index as usize);
                    }
                }

                for action in group {
                    if !action.is_spill || action.kind == ActionKind::Use {
                        continue;
                    }
                    if action.kind == ActionKind::LateDef && killed_previous_inst {
                        continue;
                    }
                    open_range(&mut end_of_open_range, action.slot_index, position);
                    close_range(&mut end_of_open_range, ranges, action.slot_index, position);
                }
            }

            if !killed.is_empty() {
                let block = code.block_mut(b);
                for index in killed {
                    block.insts[index] = Inst::default();
                }
                block.insts.retain(|inst| inst.is_set());
            }
        }
        liveness.for_each_live_at_head_of_first_block(code, |slot_index| {
            close_range(&mut end_of_open_range, ranges, slot_index, 0);
        });
    }

    fn link_ranges(&mut self, code: &Code) {
        let pool_of_slot = &self.pool_of_slot;
        self.ranges.retain(|range| pool_of_slot[range.slot_index as usize] != PoolKind::NoPool);
        self.ranges.sort_by(|a, b| a.start.cmp(&b.start).then(a.slot_index.cmp(&b.slot_index)));

        let mut last_range_of_slot = vec![usize::MAX; code.stack_slots().len()];
        for index in 0..self.ranges.len() {
            let range = self.ranges[index];
            let last = last_range_of_slot[range.slot_index as usize];
            if last != usize::MAX && self.ranges[last].end as u64 + 1 >= range.start as u64 {
                self.ranges[last].end = self.ranges[last].end.max(range.end);
                self.ranges[index].slot_index = NO_SLOT;
                continue;
            }
            last_range_of_slot[range.slot_index as usize] = index;
        }
        self.ranges.retain(|range| range.slot_index != NO_SLOT);

        assert!(self.ranges.len() < NO_RANGE as usize);
        let mut next_range_of_slot = vec![NO_RANGE; code.stack_slots().len()];
        for index in (0..self.ranges.len()).rev() {
            let slot = self.ranges[index].slot_index as usize;
            self.ranges[index].next_range_of_slot = std::mem::replace(&mut next_range_of_slot[slot], index as u32);
        }
    }

    fn for_each_range_boundary_in_order(ranges: &[Range], ranges_by_end: &[u32], mut start: impl FnMut(&Range), mut end: impl FnMut(&Range)) {
        let mut next_to_start = 0;
        for &range_to_end in ranges_by_end {
            while next_to_start < ranges.len() && ranges[next_to_start].start <= ranges[range_to_end as usize].end {
                start(&ranges[next_to_start]);
                next_to_start += 1;
            }
            end(&ranges[range_to_end as usize]);
        }
    }

    fn assign_cells(&mut self, code: &mut Code) {
        self.ranges_by_end = (0..self.ranges.len() as u32).collect();
        let ranges = &self.ranges;
        self.ranges_by_end.sort_by(|&a, &b| ranges[a as usize].end.cmp(&ranges[b as usize].end).then(a.cmp(&b)));
        self.cell_of_slot = vec![NO_CELL; code.stack_slots().len()];

        let mut ranges_held_against_cells: u64 = 0;
        let mut later_ranges: Vec<(u32, u32)> = Vec::new();
        let ranges = &self.ranges;
        let pools = &mut self.pools;
        let cell_of_slot = &mut self.cell_of_slot;
        let pool_of_slot = &self.pool_of_slot;
        let pools_cell = std::cell::RefCell::new(pools);
        let cell_of_slot_cell = std::cell::RefCell::new(cell_of_slot);
        Self::for_each_range_boundary_in_order(
            ranges,
            &self.ranges_by_end,
            |range| {
                let mut pools = pools_cell.borrow_mut();
                let mut cell_of_slot = cell_of_slot_cell.borrow_mut();
                let pool = &mut pools[pool_of_slot[range.slot_index as usize] as usize];
                let cell = &mut cell_of_slot[range.slot_index as usize];
                if *cell == NO_CELL {
                    later_ranges.clear();
                    let mut next = range.next_range_of_slot;
                    while next != NO_RANGE {
                        later_ranges.push((ranges[next as usize].start, ranges[next as usize].end));
                        next = ranges[next as usize].next_range_of_slot;
                    }
                    let mut candidate = pool.find_lowest_cell_free_beyond(range.end, 0);
                    while pool.meets_range_to_come(candidate, &later_ranges, &mut ranges_held_against_cells) {
                        candidate = pool.find_lowest_cell_free_beyond(range.end, candidate + 1);
                    }
                    *cell = candidate;
                    pool.did_use(candidate);
                    let mut next = range.next_range_of_slot;
                    while next != NO_RANGE {
                        pool.add_range_to_come(candidate, ranges[next as usize].start, ranges[next as usize].end);
                        next = ranges[next as usize].next_range_of_slot;
                    }
                } else {
                    pool.remove_range_to_come(*cell, range.start, range.end);
                }
                pool.set_free_until(*cell, 0);
            },
            |range| {
                let mut pools = pools_cell.borrow_mut();
                let cell_of_slot = cell_of_slot_cell.borrow();
                let pool = &mut pools[pool_of_slot[range.slot_index as usize] as usize];
                let cell = cell_of_slot[range.slot_index as usize];
                let next_start = pool.start_of_next_range_in(cell);
                pool.set_free_until(cell, next_start);
            },
        );
        code.proc_mut().count_by("RangesComparedWithStackCells", ranges_held_against_cells.min(u32::MAX as u64) as u32);
    }

    fn units_of(&self, slot_index: u32, byte_size: u32) -> UnitRange {
        let pool = &self.pools[self.pool_of_slot[slot_index as usize] as usize];
        let end = pool.first_unit + (self.cell_of_slot[slot_index as usize] + 1) * pool.units_per_cell;
        UnitRange { first: end - units_needed_by(byte_size), last: end - 1 }
    }

    fn place_slots(&mut self, code: &mut Code, coloring: &mut StackColoring) {
        let num_slots = code.stack_slots().len();
        for slot_index in 0..num_slots {
            if self.pool_of_slot[slot_index] != PoolKind::NoPool && self.cell_of_slot[slot_index] == NO_CELL {
                self.cell_of_slot[slot_index] = 0;
                self.pools[self.pool_of_slot[slot_index] as usize].did_use(0);
            }
        }

        let mut number_of_units = round_up_to_multiple_of(UNITS_PER_WIDE_ALIGNMENT as usize, self.first_free_unit);
        for kind in [PoolKind::Wide, PoolKind::TwoUnits, PoolKind::OneUnit] {
            let pool = &mut self.pools[kind as usize];
            assert!(number_of_units <= i32::MAX as usize / StackColoring::BYTES_PER_UNIT as usize);
            pool.first_unit = number_of_units as u32;
            number_of_units += pool.number_of_cells as usize * pool.units_per_cell as usize;
        }
        assert!(number_of_units <= i32::MAX as usize / StackColoring::BYTES_PER_UNIT as usize);

        if code.proc().should_validate_ir_at_each_phase() {
            self.validate(code, number_of_units);
        }

        match self.placement {
            SlotPlacement::AssignsOffsets => {
                for slot_index in 0..num_slots {
                    if self.pool_of_slot[slot_index] != PoolKind::NoPool {
                        let units = self.units_of(slot_index as u32, code.stack_slots()[slot_index].byte_size());
                        code.stack_slot_mut(StackSlotId(slot_index as u32))
                            .set_offset_from_fp(-((units.last + 1) as isize) * StackColoring::BYTES_PER_UNIT as isize);
                    }
                }
                update_frame_size_based_on_stack_slots(code);
            }
            SlotPlacement::OnlyColors => {
                coloring.units_of_slot = vec![None; num_slots];
                for slot_index in 0..num_slots {
                    if self.pool_of_slot[slot_index] != PoolKind::NoPool {
                        coloring.units_of_slot[slot_index] = Some(self.units_of(slot_index as u32, code.stack_slots()[slot_index].byte_size()));
                    }
                }
                coloring.number_of_units = number_of_units as u32;
            }
        }
    }

    fn validate(&self, code: &Code, number_of_units: usize) {
        let slot_at_unit = std::cell::RefCell::new(vec![NO_SLOT; number_of_units]);
        let units_of_range = |range: &Range| self.units_of(range.slot_index, code.stack_slots()[range.slot_index as usize].byte_size());
        Self::for_each_range_boundary_in_order(
            &self.ranges,
            &self.ranges_by_end,
            |range| {
                let units = units_of_range(range);
                let mut slot_at_unit = slot_at_unit.borrow_mut();
                for unit in units.first..=units.last {
                    assert_eq!(std::mem::replace(&mut slot_at_unit[unit as usize], range.slot_index), NO_SLOT);
                }
            },
            |range| {
                let units = units_of_range(range);
                let mut slot_at_unit = slot_at_unit.borrow_mut();
                for unit in units.first..=units.last {
                    assert_eq!(std::mem::replace(&mut slot_at_unit[unit as usize], NO_SLOT), range.slot_index);
                }
            },
        );
    }
}

fn do_trivial_stack_allocation(code: &mut Code, placement: SlotPlacement, coloring: &mut StackColoring) -> bool {
    match placement {
        SlotPlacement::AssignsOffsets => {
            if code.stack_slots().iter().any(|slot| slot.offset_from_fp() == 0) {
                return false;
            }
            update_frame_size_based_on_stack_slots(code);
            true
        }
        SlotPlacement::OnlyColors => {
            if code.stack_slots().iter().any(|slot| slot.is_spill()) {
                return false;
            }
            coloring.units_of_slot = vec![None; code.stack_slots().len()];
            true
        }
    }
}

fn compute_interference_edge_bound(code: &Code, actions: &StackSlotActions, liveness: &BitMatrixLiveness<StackSlotRows<'_>>) -> Option<usize> {
    if SlotLiveness::did_give_up(liveness) {
        return None;
    }
    let mut live_slots = SlotLiveness::make_workset(liveness);
    let number_of_slots = code.stack_slots().len();
    let mut live_slots_at_definitions = vec![0usize; number_of_slots];
    for b in code.blocks() {
        let mut block_actions = actions.actions_for(code.block(b).index());
        if block_actions.is_empty() {
            continue;
        }
        SlotLiveness::copy_live_at_tail_into(liveness, code, &mut live_slots, b);
        let mut number_of_live_slots: usize = live_slots.words().iter().map(|w| w.count_ones() as usize).sum();
        while !block_actions.is_empty() {
            let group = StackSlotActions::consume_last_group(&mut block_actions);
            for action in group {
                if action.kind == ActionKind::Use && !live_slots.contains(action.slot_index) {
                    live_slots.add(action.slot_index);
                    number_of_live_slots += 1;
                }
            }
            for action in group {
                if action.kind != ActionKind::Use && action.is_spill {
                    live_slots_at_definitions[action.slot_index as usize] += number_of_live_slots;
                }
            }
            for action in group {
                if action.kind != ActionKind::Use && live_slots.contains(action.slot_index) {
                    live_slots.remove(action.slot_index);
                    number_of_live_slots -= 1;
                }
            }
        }
    }
    Some(live_slots_at_definitions.iter().map(|&count| count.min(number_of_slots - 1)).sum())
}

fn estimate_interference_edges(code: &Code) -> usize {
    let mut last_mention_of_slot = vec![NO_POSITION; code.stack_slots().len()];
    let mut first_mentions: Vec<u32> = Vec::new();
    let mut position: u32 = 0;
    for b in code.blocks() {
        for inst in &code.block(b).insts {
            inst.for_each_stack_slot_ref(|slot, _, _, _| {
                if !code.stack_slot(slot).is_spill() {
                    return;
                }
                if last_mention_of_slot[slot.0 as usize] == NO_POSITION {
                    first_mentions.push(position);
                }
                last_mention_of_slot[slot.0 as usize] = position;
            });
            position += 1;
        }
    }
    last_mention_of_slot.retain(|&p| p != NO_POSITION);
    last_mention_of_slot.sort_unstable();

    let mut number_of_edges = 0;
    let mut number_of_slots_behind_last_mention = 0;
    for (index, &first) in first_mentions.iter().enumerate() {
        while last_mention_of_slot[number_of_slots_behind_last_mention] < first {
            number_of_slots_behind_last_mention += 1;
        }
        number_of_edges += index - number_of_slots_behind_last_mention;
    }
    number_of_edges
}

fn run_dense(
    code: &mut Code,
    placement: SlotPlacement,
    assigned_escaped_stack_slots: &[StackSlotId],
    coloring: &mut StackColoring,
    has_too_many_live_slots: &mut bool,
) -> bool {
    let number_of_slots = code.stack_slots().len();
    if number_of_slots >= DenseIterableInterferenceGraph::MAX_INDEX {
        return false;
    }
    let max_dense = code.proc().limit_or("MaxSlotsForDenseInterference", MAX_SLOTS_FOR_DENSE_INTERFERENCE as u64) as usize;
    let actions;
    let liveness;
    if number_of_slots <= max_dense {
        actions = StackSlotActions::new(code, code.policy().frame.coalesces_spill_slots);
        liveness = stack_slot_liveness_in_words(code, &actions);
    } else {
        *has_too_many_live_slots = estimate_interference_edges(code) > MAX_INTERFERENCE_EDGES_ABOVE_DENSE_LIMIT;
        if *has_too_many_live_slots {
            return false;
        }
        actions = StackSlotActions::new(code, code.policy().frame.coalesces_spill_slots);
        liveness = stack_slot_liveness_in_words(code, &actions);
        let number_of_edges = compute_interference_edge_bound(code, &actions, &liveness);
        *has_too_many_live_slots = number_of_edges.is_none_or(|edges| edges > MAX_INTERFERENCE_EDGES_ABOVE_DENSE_LIMIT);
        if *has_too_many_live_slots {
            return false;
        }
        let edges = number_of_edges.unwrap();
        if 2 * edges * BYTES_PER_NEIGHBOR_IN_SPARSE_INTERFERENCE < number_of_slots * number_of_slots / 8 {
            return false;
        }
    }
    let mut allocator = GraphColoringStackAllocator::<DenseIterableInterferenceGraph>::new(code, placement);
    let outcome = allocator.run(code, assigned_escaped_stack_slots, coloring, &actions, &liveness);
    let is_allocated = outcome == Outcome::Allocated;
    *has_too_many_live_slots = !is_allocated;
    is_allocated
}

pub fn allocate_stack_by_graph_coloring(code: &mut Code) -> StackColoring {
    code.set_last_phase_name("allocateStackByGraphColoring");

    handle_callee_saves(code);

    let placement = if code.policy().frame.emits_frame { SlotPlacement::OnlyColors } else { SlotPlacement::AssignsOffsets };

    let mut assigned_escaped_stack_slots: Vec<StackSlotId> = Vec::new();
    if placement == SlotPlacement::AssignsOffsets {
        code.set_frame_size(stack_adjustment_for_alignment());
        assigned_escaped_stack_slots = allocate_and_get_escaped_stack_slots_without_changing_frame_size(code);
    }

    let mut coloring = StackColoring::default();
    let mut has_too_many_slots_for_liveness = false;
    if !do_trivial_stack_allocation(code, placement, &mut coloring) {
        let mut has_too_many_live_slots = false;
        let is_allocated = run_dense(code, placement, &assigned_escaped_stack_slots, &mut coloring, &mut has_too_many_live_slots);
        if !is_allocated {
            code.proc_mut().note_reached_limit("MaxSlotsForDenseInterference");
            if !has_too_many_live_slots && code.stack_slots().len() < u16::MAX as usize {
                let actions = StackSlotActions::new(code, code.policy().frame.coalesces_spill_slots);
                let liveness = StackSlotLiveness::new(code);
                let mut allocator = GraphColoringStackAllocator::<LargeIterableInterferenceGraph>::new(code, placement);
                allocator.run(code, &assigned_escaped_stack_slots, &mut coloring, &actions, &liveness);
            } else {
                let mut allocator = LiveRangeStackAllocator::new(placement);
                allocator.run(code, &mut coloring);
                has_too_many_slots_for_liveness = true;
            }
        }
    }

    if placement == SlotPlacement::AssignsOffsets {
        code.set_stack_is_allocated(true);
    } else if coloring.use_count_of_slot.is_empty() && should_order_slots_by_use(code) && number_of_words_in_slots(code) >= MIN_SLOTS_TO_ORDER_BY_USE {
        coloring.use_count_of_slot = use_counts_of_slots(code);
    }
    if placement == SlotPlacement::OnlyColors && !coloring.has_suspensions {
        find_spill_slots_live_across_suspensions(code, &mut coloring, has_too_many_slots_for_liveness);
    }
    coloring
}
