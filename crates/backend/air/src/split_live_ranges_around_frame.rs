// Ported from JavaScriptCore b3/air/AirSplitLiveRangesAroundFrame.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_any_def, is_any_use};
use crate::basic_block::{BlockId, FrequentedBlock};
use crate::bit_matrix_liveness::{BitMatrixLiveness, BitMatrixLivenessStatus};
use crate::cfg::BitVector;
use crate::code::Code;
use crate::emit_shuffle::{create_shuffle, ShufflePair};
use crate::inst::Inst;
use crate::insertion_set::{BlockInsertionSet, InsertionSet};
use crate::opcode::Opcode;
use crate::reg::{RegisterSet, IGNORE_VECTORS};
use crate::shrink_wrap_frame::{find_frame_region_before_allocation, grow_frame_region_before_allocation};
use crate::tmp::Tmp;
use crate::tmp_boundary_rows::{for_each_block_backwards, TmpBoundaryRows, UsesAndDefsByBlock};
use crate::tmp_map::TmpMap;
use crate::width::{pointer_width, Bank, Width, FP, GP};
use std::cell::RefCell;

type CountByBank = [u32; 2];

const RARE_EDGE_SHARE: f64 = 1.0 / 64.0;

fn count_registers_usable_without_frame(code: &Code) -> CountByBank {
    let mut callee_saves = RegisterSet::callee_save_registers();
    callee_saves.exclude(code.unsaved_callee_saves());
    callee_saves.merge(&code.policy().registers.saved_by_callee);
    let mut result = [0u32; 2];
    for bank in [GP, FP] {
        for &reg in code.regs_in_priority_order(bank) {
            result[bank as usize] += !callee_saves.contains(reg, IGNORE_VECTORS) as u32;
        }
    }
    result
}

fn has_more_tmps_than(code: &Code, number_of_registers: &CountByBank) -> bool {
    code.num_tmps(GP) > number_of_registers[GP as usize] || code.num_tmps(FP) > number_of_registers[FP as usize]
}

struct LiveState {
    is_live: Vec<bool>,
    live: Vec<u32>,
    position_among_live: Vec<u32>,
    number_live: CountByBank,
    first_index_of_fp: u32,
}

impl LiveState {
    fn bank_of(&self, index: u32) -> Bank {
        if index < self.first_index_of_fp {
            GP
        } else {
            FP
        }
    }

    fn set_is_live(&mut self, index: u32, is_live: bool) {
        let i = index as usize;
        if self.is_live[i] == is_live {
            return;
        }
        self.is_live[i] = is_live;
        let bank = self.bank_of(index) as usize;
        if is_live {
            self.number_live[bank] += 1;
            self.position_among_live[i] = self.live.len() as u32;
            self.live.push(index);
            return;
        }
        self.number_live[bank] -= 1;
        let last = self.live.pop().unwrap();
        if last != index {
            let position = self.position_among_live[i];
            self.live[position as usize] = last;
            self.position_among_live[last as usize] = position;
        }
    }
}

struct LiveRangeSplitter {
    is_in_region: BitVector,
    uses_and_defs: UsesAndDefsByBlock,
    liveness: BitMatrixLiveness<TmpBoundaryRows>,
    state: RefCell<LiveState>,
    tmps_live_at_head: Vec<Vec<Tmp>>,
    tmp_in_region: TmpMap<Option<Tmp>>,
    block_insertion_set: BlockInsertionSet,
    has_shuffle_at_head: BitVector,
    has_split_tmp: bool,
}

impl LiveRangeSplitter {
    fn new(code: &Code) -> Self {
        let uses_and_defs = UsesAndDefsByBlock::new(code, |tmp: Tmp| !tmp.is_reg());
        let mut liveness = BitMatrixLiveness::new(TmpBoundaryRows::new(uses_and_defs.facts()));
        liveness.compute(code);
        assert!(liveness.status() == BitMatrixLivenessStatus::Solved);
        LiveRangeSplitter {
            is_in_region: BitVector::default(),
            uses_and_defs,
            liveness,
            state: RefCell::new(LiveState {
                is_live: Vec::new(),
                live: Vec::new(),
                position_among_live: Vec::new(),
                number_live: [0; 2],
                first_index_of_fp: code.absolute_index_end(GP),
            }),
            tmps_live_at_head: Vec::new(),
            tmp_in_region: TmpMap::new(code, None),
            block_insertion_set: BlockInsertionSet::new(),
            has_shuffle_at_head: BitVector::new(code.size()),
            has_split_tmp: false,
        }
    }

    fn run(&mut self, code: &mut Code, region_for_calls: BitVector, number_of_registers: &CountByBank) -> bool {
        self.is_in_region = region_for_calls;
        self.is_in_region.ensure_size(code.size());
        let crowded_blocks = self.find_crowded_blocks(code, number_of_registers);
        if !crowded_blocks.is_empty() {
            let Some(region) = grow_frame_region_before_allocation(code, &self.is_in_region, &crowded_blocks) else {
                return false;
            };
            self.is_in_region = region;
            self.is_in_region.ensure_size(code.size());
        }
        if self.is_in_region.is_empty() || !self.is_entered_on_likely_path(code) || !self.can_place_shuffles_on_border(code) {
            return false;
        }
        self.find_tmps_live_across_border(code);
        if self.holds_likely_cycle(code) && !self.saves_more_than_it_costs(code, number_of_registers) {
            return false;
        }
        self.make_tmps_of_region(code);
        if !self.has_split_tmp {
            return false;
        }

        let region: Vec<usize> = self.is_in_region.iter().collect();
        for block_index in region {
            let block = code.at(block_index).unwrap();
            self.rename_in(code, block);
        }
        for block in code.blocks() {
            self.insert_shuffles_on_outgoing_edges(code, block);
        }
        if self.block_insertion_set.execute(code) {
            code.reset_reachability();
        }
        code.proc_mut().set_uses_shuffle(true);
        true
    }

    fn is_in_region(&self, code: &Code, block: BlockId) -> bool {
        self.is_in_region.quick_get(code.block(block).index() as usize)
    }

    fn border_edges(&self, code: &Code) -> Vec<(BlockId, usize)> {
        let mut result = Vec::new();
        for from in code.blocks() {
            for (edge_index, edge) in code.block(from).successors.iter().enumerate() {
                if self.is_in_region(code, from) != self.is_in_region(code, edge.block()) {
                    result.push((from, edge_index));
                }
            }
        }
        result
    }

    fn for_each_block_backwards(&self, code: &Code, mut at_tail: impl FnMut(&RefCell<LiveState>, BlockId), mut at_head: impl FnMut(&RefCell<LiveState>, BlockId)) {
        {
            let mut state = self.state.borrow_mut();
            let size = self.uses_and_defs.crosses_boundary.len();
            state.is_live = vec![false; size];
            state.live.clear();
            state.position_among_live = vec![0; size];
            state.number_live = [0; 2];
        }
        let state = &self.state;
        for_each_block_backwards(
            code,
            &self.liveness,
            &self.uses_and_defs,
            |index, is_live| state.borrow_mut().set_is_live(index, is_live),
            |block| at_tail(state, block),
            |block| at_head(state, block),
        );
    }

    fn find_crowded_blocks(&self, code: &Code, number_of_registers: &CountByBank) -> BitVector {
        let mut result = BitVector::new(code.size());
        if !has_more_tmps_than(code, number_of_registers) {
            return result;
        }
        let mut changed: Vec<u32> = Vec::new();
        self.for_each_block_backwards(
            code,
            |state, block| {
                let mut state = state.borrow_mut();
                let exceeds_registers = |state: &LiveState| {
                    state.number_live[GP as usize] > number_of_registers[GP as usize] || state.number_live[FP as usize] > number_of_registers[FP as usize]
                };
                let mut change = |state: &mut LiveState, tmp: Tmp, is_live: bool| {
                    if tmp.is_reg() {
                        return;
                    }
                    let index = tmp.linear_index(code);
                    if state.is_live[index as usize] == is_live {
                        return;
                    }
                    state.set_is_live(index, is_live);
                    changed.push(index);
                };
                let b = code.block(block);
                let mut index = b.size();
                while index > 0 && !exceeds_registers(&state) {
                    index -= 1;
                    let inst = b.at(index);
                    inst.for_each_tmp_ref(|tmp, role, _, _| {
                        if is_any_def(role) {
                            change(&mut state, tmp, false);
                        }
                    });
                    inst.for_each_tmp_ref(|tmp, role, _, _| {
                        if is_any_use(role) {
                            change(&mut state, tmp, true);
                        }
                    });
                }
                if exceeds_registers(&state) {
                    result.quick_set(b.index() as usize);
                }
                for &index in &changed {
                    let is_live = state.is_live[index as usize];
                    state.set_is_live(index, !is_live);
                }
                changed.clear();
            },
            |_, _| {},
        );
        result
    }

    fn is_entered_on_likely_path(&self, code: &Code) -> bool {
        self.border_edges(code).iter().any(|&(from, edge_index)| !self.is_in_region(code, from) && !code.block(from).successors[edge_index].is_rare())
    }

    fn can_place_shuffles_on_border(&self, code: &Code) -> bool {
        self.border_edges(code).iter().all(|&(from, edge_index)| {
            let edge = code.block(from).successors[edge_index];
            code.block(from).last().kind.opcode != Opcode::Patch && !code.block(edge.block()).at(0).clobbers_at_block_entry()
        })
    }

    fn find_tmps_live_across_border(&mut self, code: &Code) {
        let mut tmps_live_at_head: Vec<Vec<Tmp>> = vec![Vec::new(); code.size()];
        let mut is_target = BitVector::new(code.size());
        for (from, edge_index) in self.border_edges(code) {
            let to = code.block(from).successors[edge_index].block();
            is_target.quick_set(code.block(to).index() as usize);
        }
        self.for_each_block_backwards(
            code,
            |_, _| {},
            |state, block| {
                let block_index = code.block(block).index() as usize;
                if !is_target.quick_get(block_index) {
                    return;
                }
                let mut live = state.borrow().live.clone();
                live.sort_unstable();
                for index in live {
                    tmps_live_at_head[block_index].push(Tmp::tmp_for_linear_index(code, index));
                }
            },
        );
        self.tmps_live_at_head = tmps_live_at_head;
    }

    fn holds_likely_cycle(&self, code: &Code) -> bool {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum State {
            Unseen,
            Open,
            Done,
        }
        let mut states = vec![State::Unseen; code.size()];
        let mut path: Vec<(BlockId, usize)> = Vec::new();
        for block_index in self.is_in_region.iter() {
            let root = code.at(block_index).unwrap();
            if states[block_index] != State::Unseen {
                continue;
            }
            states[block_index] = State::Open;
            path.push((root, 0));
            while let Some(&(block, next)) = path.last() {
                let b = code.block(block);
                if next == b.num_successors() {
                    states[b.index() as usize] = State::Done;
                    path.pop();
                    continue;
                }
                path.last_mut().unwrap().1 += 1;
                let edge = b.successor(next);
                if Self::share_of(&edge) < 1.0 || !self.is_in_region(code, edge.block()) {
                    continue;
                }
                let ti = code.block(edge.block()).index() as usize;
                if states[ti] == State::Open {
                    return true;
                }
                if states[ti] == State::Unseen {
                    states[ti] = State::Open;
                    path.push((edge.block(), 0));
                }
            }
        }
        false
    }

    fn share_of(edge: &FrequentedBlock) -> f64 {
        if edge.is_rare() {
            return RARE_EDGE_SHARE;
        }
        1.0
    }

    fn frequency_of(code: &Code, from: BlockId, edge: &FrequentedBlock) -> f64 {
        let shares: f64 = code.block(from).successors.iter().map(Self::share_of).sum();
        (code.block(from).frequency() * Self::share_of(edge) / shares).min(code.block(edge.block()).frequency())
    }

    fn saves_more_than_it_costs(&self, code: &Code, number_of_registers_without_frame: &CountByBank) -> bool {
        const INSTRUCTIONS_TO_ENTER_AND_LEAVE_FRAME: f64 = 5.0;
        let instructions_to_save_and_restore_register: f64 = if cfg!(target_arch = "aarch64") { 1.0 } else { 2.0 };
        let mut frequency_of_entering = 0.0;
        let mut moves = 0.0;
        let mut live_into_region: CountByBank = [0; 2];
        for (from, edge_index) in self.border_edges(code) {
            let edge = code.block(from).successors[edge_index];
            let frequency = Self::frequency_of(code, from, &edge);
            let live = &self.tmps_live_at_head[code.block(edge.block()).index() as usize];
            moves += frequency * live.len() as f64;
            if self.is_in_region(code, from) {
                continue;
            }
            frequency_of_entering += frequency;
            let mut count: CountByBank = [0; 2];
            for tmp in live {
                count[tmp.bank() as usize] += 1;
            }
            for bank in 0..2 {
                live_into_region[bank] = live_into_region[bank].max(count[bank]);
            }
        }
        let mut instructions_of_frame = INSTRUCTIONS_TO_ENTER_AND_LEAVE_FRAME;
        for bank in [GP, FP] {
            let callee_saves = code.regs_in_priority_order(bank).len() as u32 - number_of_registers_without_frame[bank as usize];
            instructions_of_frame += instructions_to_save_and_restore_register * live_into_region[bank as usize].min(callee_saves) as f64;
        }
        let entry_frequency = code.block(code.at(0).unwrap()).frequency();
        (entry_frequency - frequency_of_entering) * instructions_of_frame > moves
    }

    fn make_tmps_of_region(&mut self, code: &mut Code) {
        for block in code.blocks() {
            let block_index = code.block(block).index() as usize;
            for i in 0..self.tmps_live_at_head[block_index].len() {
                let tmp = self.tmps_live_at_head[block_index][i];
                if self.tmp_in_region.get(tmp).is_some() {
                    continue;
                }
                let new_tmp = code.new_tmp(tmp.bank());
                *self.tmp_in_region.get_mut(tmp) = Some(new_tmp);
                self.has_split_tmp = true;
            }
        }
    }

    fn create_shuffle_for(&self, code: &Code, from: BlockId, to: BlockId) -> Option<Inst> {
        let enters_region = self.is_in_region(code, to);
        let mut pairs: Vec<ShufflePair> = Vec::new();
        for &tmp in &self.tmps_live_at_head[code.block(to).index() as usize] {
            let in_region = self.tmp_in_region.get(tmp).expect("no tmp of the region");
            let width = if tmp.is_gp() {
                pointer_width()
            } else if code.uses_simd() {
                Width::W128
            } else {
                Width::W64
            };
            pairs.push(if enters_region {
                ShufflePair::new(tmp.into(), in_region.into(), width)
            } else {
                ShufflePair::new(in_region.into(), tmp.into(), width)
            });
        }
        if pairs.is_empty() {
            return None;
        }
        Some(create_shuffle(code.block(from).last().origin, &pairs))
    }

    fn is_only_entered_across_border(&self, code: &Code, block: BlockId) -> bool {
        if Some(block) == code.at(0) || code.block(block).at(0).clobbers_at_block_entry() {
            return false;
        }
        let in_region = self.is_in_region(code, block);
        !code.block(block).predecessors.iter().any(|&p| self.is_in_region(code, p) == in_region)
    }

    fn insert_shuffles_on_outgoing_edges(&mut self, code: &mut Code, from: BlockId) {
        let mut split_edges: Vec<(BlockId, BlockId)> = Vec::new();
        for edge_index in 0..code.block(from).num_successors() {
            let to = code.block(from).successors[edge_index].block();
            if self.is_in_region(code, from) == self.is_in_region(code, to) {
                continue;
            }
            if let Some(&(_, block)) = split_edges.iter().find(|(target, _)| *target == to) {
                code.block_mut(from).successors[edge_index].block = block;
                continue;
            }

            let places_at_head = self.is_in_region(code, to) && self.is_only_entered_across_border(code, to);
            if places_at_head && self.has_shuffle_at_head.quick_set(code.block(to).index() as usize) {
                continue;
            }
            let Some(shuffle) = self.create_shuffle_for(code, from, to) else {
                continue;
            };

            if places_at_head {
                let mut insertion_set = InsertionSet::new();
                insertion_set.insert_inst(0, shuffle);
                insertion_set.execute(code, to);
                continue;
            }
            if self.is_in_region(code, from) && code.block(from).last().kind.opcode == Opcode::Jump {
                let mut insertion_set = InsertionSet::new();
                insertion_set.insert_inst(code.block(from).size() - 1, shuffle);
                insertion_set.execute(code, from);
                continue;
            }

            let frequency = code.block(from).frequency().min(code.block(to).frequency());
            let block = if Some(to) == code.at(0) {
                self.block_insertion_set.insert_after(code, from, frequency)
            } else {
                self.block_insertion_set.insert_before(code, to, frequency)
            };
            let origin = shuffle.origin;
            let b = code.block_mut(block);
            b.append(shuffle);
            b.append(Inst::new(Opcode::Jump, origin, &[]));
            b.set_successors(&[FrequentedBlock::new(to)]);
            code.block_mut(from).successors[edge_index].block = block;
            split_edges.push((to, block));
        }
    }

    fn rename_in(&self, code: &mut Code, block: BlockId) {
        for inst in code.block_mut(block).insts.iter_mut() {
            inst.for_each_tmp_fast(|tmp| {
                if tmp.is_reg() {
                    return;
                }
                if let Some(in_region) = *self.tmp_in_region.get(*tmp) {
                    *tmp = in_region;
                }
            });
        }
    }
}

pub fn split_live_ranges_around_frame(code: &mut Code) -> bool {
    code.set_last_phase_name("splitLiveRangesAroundFrame");
    const MIN_BLOCKS_FOR_PATH_WITHOUT_FRAME: usize = 3;
    if code.size() < MIN_BLOCKS_FOR_PATH_WITHOUT_FRAME {
        return false;
    }
    let Some(region_for_calls) = find_frame_region_before_allocation(code) else {
        return false;
    };
    let number_of_registers = count_registers_usable_without_frame(code);
    if region_for_calls.is_empty() && !has_more_tmps_than(code, &number_of_registers) {
        return false;
    }
    let mut splitter = LiveRangeSplitter::new(code);
    splitter.run(code, region_for_calls, &number_of_registers)
}
