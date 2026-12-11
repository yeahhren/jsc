// Ported from JavaScriptCore b3/air/AirShrinkWrapFrame.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_any_def, is_any_use, Arg, Role};
use crate::basic_block::{BlockId, FrequentedBlock};
use crate::cfg::BitVector;
use crate::code::{round_up_to_multiple_of, Code, CALLER_FRAME_AND_PC_SIZE, STACK_ALIGNMENT_BYTES};
use crate::frame_layout::FrameCoverage;
use crate::frame_states::{find_frame_state_violation, frame_needs_of, is_incoming_argument_address, saved_callee_save_bits, writes_memory_outside_frame};
use crate::inst::{Inst, Origin};
use crate::insertion_set::{BlockInsertionSet, InsertionSet};
use crate::opcode::{is_return, Opcode};
use crate::reg::{Reg, RegisterSet, STACK_POINTER_REGISTER};
use crate::reg_liveness::RegLiveness;
use crate::stack_coloring::StackColoring;
use crate::tmp::Tmp;
use crate::width::{conservative_register_bytes, conservative_register_bytes_without_vectors, FP};

#[derive(Clone, Copy, Debug)]
pub struct FrameSetupSite {
    pub block: BlockId,
    pub inst_index: u32,
}

#[derive(Clone, Debug, Default)]
pub struct FramePlacement {
    pub coverage: FrameCoverage,
    pub setups: Vec<FrameSetupSite>,
    pub number_of_teardowns: u32,
    pub addresses_incoming_arguments_in_frame: bool,
    pub did_add_blocks: bool,
}

impl FramePlacement {
    pub fn new() -> Self {
        FramePlacement { coverage: FrameCoverage::NoPath, ..Default::default() }
    }
}

fn bit_of(reg: Reg) -> u64 {
    1u64 << reg.index()
}

fn bits_of(registers: &RegisterSet) -> u64 {
    let mut result = 0;
    registers.for_each(|reg| result |= bit_of(reg));
    result
}

fn macro_clobbered_gprs() -> u64 {
    if cfg!(target_arch = "aarch64") {
        bit_of(Reg::from_index(16)) | bit_of(Reg::from_index(17))
    } else {
        bit_of(Reg::from(crate::reg::x86::R11))
    }
}

fn prologue_stack_pointer_delta() -> u32 {
    CALLER_FRAME_AND_PC_SIZE
}

fn takes_slot_address(inst: &Inst) -> bool {
    let mut result = false;
    inst.for_each_arg_ref(|arg, role, _, _| {
        result |= role == Role::UseAddr && arg.is_stack();
    });
    result
}

fn address_incoming_arguments_through_stack_pointer(inst: &mut Inst) {
    let stack_pointer = Tmp::from(STACK_POINTER_REGISTER);
    for arg in inst.args.iter_mut() {
        if !is_incoming_argument_address(arg) {
            continue;
        }
        let offset = arg.offset() - prologue_stack_pointer_delta() as i32;
        *arg = if arg.is_index() {
            Arg::index_with_extend(stack_pointer, arg.index_tmp(), arg.scale(), offset, arg.extend())
        } else {
            Arg::addr(stack_pointer, offset)
        };
    }
}

fn find_reason_outside_code_to_cover_every_path(code: &Code) -> Option<FrameCoverage> {
    if !code.policy().frame.shrink_wraps {
        return Some(FrameCoverage::EveryPathBecauseShrinkWrappingIsOff);
    }
    if code.proc().num_entrypoints() > 1 {
        return Some(FrameCoverage::EveryPathBecauseOfSeveralEntrypoints);
    }
    None
}

fn entry(code: &Code) -> BlockId {
    code.at(0).expect("no entry block")
}

#[derive(Clone, Copy, Default)]
struct SplitEdge {
    from: Option<BlockId>,
    block: Option<BlockId>,
}

struct FrameShrinkWrapper<'a> {
    code: &'a mut Code,
    coloring: &'a StackColoring,
    block_insertion_set: BlockInsertionSet,
    is_in_region: BitVector,
    has_read: BitVector,
    is_on_likely_path: BitVector,
    addresses_incoming_arguments: BitVector,
    takes_slot_address: BitVector,
    is_known_not_to_write_memory: BitVector,
    sets_up_frame_at_head: BitVector,
    sinks_frame_below_entry: bool,
    latest_split_by_target: Vec<SplitEdge>,
    saved_callee_saves: u64,
    scratch_registers: u64,
    placement: FramePlacement,
}

impl<'a> FrameShrinkWrapper<'a> {
    fn new(code: &'a mut Code, coloring: &'a StackColoring) -> Self {
        let n = code.size();
        FrameShrinkWrapper {
            code,
            coloring,
            block_insertion_set: BlockInsertionSet::new(),
            is_in_region: BitVector::new(n),
            has_read: BitVector::new(n),
            is_on_likely_path: BitVector::new(n),
            addresses_incoming_arguments: BitVector::new(n),
            takes_slot_address: BitVector::new(n),
            is_known_not_to_write_memory: BitVector::new(n),
            sets_up_frame_at_head: BitVector::new(n),
            sinks_frame_below_entry: false,
            latest_split_by_target: Vec::new(),
            saved_callee_saves: 0,
            scratch_registers: 0,
            placement: FramePlacement::new(),
        }
    }

    fn idx(&self, block: BlockId) -> usize {
        self.code.block(block).index() as usize
    }

    fn is_in_region(&self, block: BlockId) -> bool {
        self.is_in_region.quick_get(self.idx(block))
    }

    fn add_to_region(&mut self, block: BlockId) -> bool {
        let index = self.idx(block);
        !self.is_in_region.quick_set(index)
    }

    fn has_read(&self, block: BlockId) -> bool {
        self.has_read.quick_get(self.idx(block))
    }

    fn region_blocks(&self) -> Vec<BlockId> {
        self.is_in_region.iter().map(|index| self.code.at(index).unwrap()).collect()
    }

    fn run(mut self) -> FramePlacement {
        let entry_block = entry(self.code);
        self.saved_callee_saves = saved_callee_save_bits(self.code);
        self.scratch_registers = bits_of(&self.code.policy().frame.registers_clobbered_by_frame_setup);
        self.find_local_needs();

        let is_frame_large = self.compute_frame_size_bound() > self.code.policy().frame.max_bytes_allocated_before_stack_check as u64;
        let reason_to_cover_every_path = self.find_reason_to_cover_every_path(is_frame_large);
        if reason_to_cover_every_path.is_none() && self.is_in_region.is_empty() {
            self.placement.coverage = FrameCoverage::NoPath;
            self.rewrite_incoming_argument_addresses();
            return self.placement;
        }

        let mut liveness: Option<RegLiveness> = None;
        if let Some(reason) = reason_to_cover_every_path {
            self.placement.coverage = reason;
            if is_frame_large {
                self.scratch_registers |= macro_clobbered_gprs();
            }
            self.cover_every_path();
            if is_frame_large || (cfg!(debug_assertions) && self.scratch_registers != 0) {
                liveness = Some(RegLiveness::new(self.code));
            }
        } else {
            if self.saved_callee_saves != 0 || self.scratch_registers != 0 || !self.takes_slot_address.is_empty() {
                let l = RegLiveness::new(self.code);
                self.add_blocks_with_live_callee_saves(&l);
                self.add_blocks_after_address_escapes(&l);
                liveness = Some(l);
            }
            self.close_region(liveness.as_ref());
            self.placement.coverage =
                if self.is_in_region(entry_block) { FrameCoverage::EveryPathNeedsFrame } else { FrameCoverage::SomePaths };
        }

        if let Some(l) = &liveness {
            if self.is_in_region(entry_block) {
                assert!(bits_of(l.live_at_head(self.code, entry_block)) & self.scratch_registers == 0);
            }
        }

        self.rewrite_incoming_argument_addresses();
        self.insert_setups();
        self.insert_teardowns();
        if self.block_insertion_set.execute(self.code) {
            self.code.reset_reachability();
            self.placement.did_add_blocks = true;
        }
        self.placement
    }

    fn find_region_before_allocation(mut self) -> Option<BitVector> {
        if !self.find_path_without_local_needs() {
            return None;
        }
        self.find_region_from_all_local_needs(&BitVector::default())
    }

    fn find_region_from_all_local_needs(mut self, crowded_blocks: &BitVector) -> Option<BitVector> {
        self.find_local_needs();
        if !crowded_blocks.is_empty() {
            self.close_region(None);
            self.add_crowded_blocks(crowded_blocks);
        }
        self.close_region_before_allocation()
    }

    fn grow_region_before_allocation(mut self, region: &BitVector, crowded_blocks: &BitVector) -> Option<BitVector> {
        self.is_in_region.merge(region);
        self.add_crowded_blocks(crowded_blocks);
        self.close_region_before_allocation()
    }

    fn close_region_before_allocation(mut self) -> Option<BitVector> {
        if self.find_reason_to_cover_every_path(false).is_some() {
            return None;
        }
        self.close_region(None);
        if self.is_in_region(entry(self.code)) {
            return None;
        }
        Some(self.is_in_region)
    }

    fn find_path_without_local_needs(&mut self) -> bool {
        let mut worklist = vec![entry(self.code)];
        while let Some(block) = worklist.pop() {
            if self.is_in_region(block) || self.has_read(block) {
                continue;
            }
            self.find_local_needs_of(block);
            if self.is_in_region(block) {
                continue;
            }
            if self.code.block(block).num_successors() == 0 {
                return true;
            }
            worklist.extend(self.code.block(block).successor_blocks());
        }
        false
    }

    fn find_local_needs(&mut self) {
        for block in self.code.blocks() {
            if !self.has_read(block) {
                self.find_local_needs_of(block);
            }
        }
    }

    fn find_local_needs_of(&mut self, block: BlockId) {
        let block_index = self.idx(block);
        self.has_read.quick_set(block_index);
        let conservative_call_arg_bytes =
            if self.code.uses_simd() { conservative_register_bytes(FP) } else { conservative_register_bytes_without_vectors(FP) };
        let features = self.code.target_features();
        let mut add_self = false;
        let mut requested_call_arg_bytes = 0u32;
        for inst in &self.code.block(block).insts {
            let is_patch = inst.kind.opcode == Opcode::Patch;
            let mut names_locked_slot = false;
            for arg in &inst.args {
                if arg.is_call_arg() {
                    debug_assert!(arg.offset() >= 0);
                    requested_call_arg_bytes = requested_call_arg_bytes.max(arg.offset() as u32 + conservative_call_arg_bytes);
                } else if arg.is_stack() {
                    names_locked_slot |= self.code.stack_slot(arg.stack_slot()).is_locked();
                } else if is_patch && is_incoming_argument_address(arg) {
                    self.addresses_incoming_arguments.quick_set(block_index);
                }
            }
            if names_locked_slot && takes_slot_address(inst) {
                self.takes_slot_address.quick_set(block_index);
            }

            let needs = frame_needs_of(inst, self.saved_callee_saves);
            if needs.needs_frame || needs.names_stack_pointer {
                add_self = true;
            } else if is_patch && inst.origin.is_set() && self.code.proc().follows_frame_setup(inst.origin) {
                add_self = true;
            }
            if needs.addresses_incoming_arguments {
                self.addresses_incoming_arguments.quick_set(block_index);
                let mut copy = inst.clone();
                address_incoming_arguments_through_stack_pointer(&mut copy);
                if !copy.is_valid_form(features) {
                    add_self = true;
                }
            }
        }
        if requested_call_arg_bytes != 0 {
            self.code.request_call_arg_area_size_in_bytes(requested_call_arg_bytes);
        }
        if add_self {
            self.add_to_region(block);
        }

        let b = self.code.block(block);
        if b.at(0).clobbers_at_block_entry() {
            let predecessors = b.predecessors.clone();
            for predecessor in predecessors {
                self.add_to_region(predecessor);
            }
        }
        let b = self.code.block(block);
        let terminal = b.last();
        if terminal.kind.opcode == Opcode::Patch && terminal.needs_frame() {
            let successors: Vec<BlockId> = b.successor_blocks().collect();
            for successor in successors {
                self.add_to_region(successor);
            }
        }
    }

    fn compute_frame_size_bound(&self) -> u64 {
        let word_size = StackColoring::BYTES_PER_WORD as u64;
        let alignment = STACK_ALIGNMENT_BYTES as u64;
        let save_slot = self.code.callee_save_stack_slot();
        let mut bytes = save_slot.map_or(0, |s| round_up_to_multiple_of(alignment, self.code.stack_slot(s).byte_size() as u64));

        let mut fixed_slot_depth: isize = 0;
        for slot in self.code.stack_slots() {
            if !slot.is_locked() || Some(slot.id()) == save_slot {
                continue;
            }
            if slot.offset_from_fp() != 0 {
                fixed_slot_depth = fixed_slot_depth.max(-slot.offset_from_fp());
                continue;
            }
            bytes += round_up_to_multiple_of(word_size, slot.byte_size() as u64);
            if slot.alignment() as u64 > word_size {
                bytes += word_size;
            }
        }
        bytes += round_up_to_multiple_of(alignment, fixed_slot_depth as u64);

        bytes += word_size * (self.coloring.number_of_words() as u64 + 1);
        for units in self.coloring.units_of_slot.iter().flatten() {
            if units.first / StackColoring::UNITS_PER_WORD != units.last / StackColoring::UNITS_PER_WORD {
                bytes += word_size;
            }
        }

        bytes += self.code.call_arg_area_size_in_bytes() as u64;
        round_up_to_multiple_of(alignment, bytes)
    }

    fn find_reason_to_cover_every_path(&self, is_frame_large: bool) -> Option<FrameCoverage> {
        if let Some(reason) = find_reason_outside_code_to_cover_every_path(self.code) {
            return Some(reason);
        }
        if !self.is_in_region.is_empty() && is_frame_large {
            return Some(FrameCoverage::EveryPathBecauseFrameIsLarge);
        }
        if self.is_in_region(entry(self.code)) || (!self.is_in_region.is_empty() && self.code.policy().frame.sets_up_frame_at_entry) {
            return Some(FrameCoverage::EveryPathNeedsFrame);
        }
        None
    }

    fn cover_every_path(&mut self) {
        for block in self.code.blocks() {
            self.add_to_region(block);
        }
    }

    fn add_blocks_with_live_callee_saves(&mut self, liveness: &RegLiveness) {
        if self.saved_callee_saves == 0 {
            return;
        }
        for block in self.code.blocks() {
            if (bits_of(liveness.live_at_head(self.code, block)) | bits_of(liveness.live_at_tail(self.code, block))) & self.saved_callee_saves != 0 {
                self.add_to_region(block);
            }
        }
    }

    fn can_slot_address_escape(&self, block: BlockId, registers_live_at_tail: u64) -> bool {
        let mut address_registers: u64 = 0;
        for inst in &self.code.block(block).insts {
            let mut derives_address = false;
            let mut writes_memory = false;
            let mut defined_registers: u64 = 0;
            inst.for_each_arg_ref(|arg, role, bank, width| {
                derives_address |= role == Role::UseAddr && arg.is_stack();
                writes_memory |= is_any_def(role) && arg.is_memory() && !arg.is_call_arg();
                let mut copy = arg.clone();
                copy.for_each_tmp(role, bank, width, |tmp, tmp_role, _, _| {
                    if !tmp.is_reg() {
                        return;
                    }
                    derives_address |= is_any_use(tmp_role) && (address_registers & bit_of(tmp.reg())) != 0;
                    if is_any_def(tmp_role) {
                        defined_registers |= bit_of(tmp.reg());
                    }
                });
            });
            if derives_address && writes_memory {
                return true;
            }
            if inst.kind.opcode == Opcode::Patch {
                address_registers &= !(bits_of(&inst.extra_early_clobbered_regs()) | bits_of(&inst.extra_clobbered_regs()));
            }
            if derives_address {
                address_registers |= defined_registers;
            } else {
                address_registers &= !defined_registers;
            }
        }
        address_registers & registers_live_at_tail != 0
    }

    fn add_blocks_after_address_escapes(&mut self, liveness: &RegLiveness) {
        let mut worklist: Vec<BlockId> = Vec::new();
        for block_index in self.takes_slot_address.iter() {
            let block = self.code.at(block_index).unwrap();
            if self.can_slot_address_escape(block, bits_of(liveness.live_at_tail(self.code, block))) {
                worklist.push(block);
            }
        }
        if worklist.is_empty() {
            return;
        }
        let mut is_reached = BitVector::new(self.code.size());
        while let Some(block) = worklist.pop() {
            let successors: Vec<BlockId> = self.code.block(block).successor_blocks().collect();
            for successor in successors {
                if is_reached.quick_set(self.idx(successor)) {
                    continue;
                }
                self.add_to_region(successor);
                worklist.push(successor);
            }
        }
    }

    fn find_likely_paths(&mut self) {
        let mut worklist: Vec<BlockId> = Vec::new();
        let entry_block = entry(self.code);
        for block in self.code.blocks() {
            if block == entry_block || self.code.is_entrypoint(block) || self.code.block(block).num_predecessors() == 0 {
                let index = self.idx(block);
                self.is_on_likely_path.quick_set(index);
                worklist.push(block);
            }
        }
        while let Some(block) = worklist.pop() {
            let successors = self.code.block(block).successors.clone();
            for edge in successors {
                let index = self.idx(edge.block());
                if !edge.is_rare() && !self.is_on_likely_path.quick_set(index) {
                    worklist.push(edge.block());
                }
            }
        }
    }

    fn continues_likely_path(&self, from: BlockId, edge: &FrequentedBlock) -> bool {
        !edge.is_rare() && (self.is_on_likely_path.quick_get(self.idx(from)) || !self.is_on_likely_path.quick_get(self.idx(edge.block())))
    }

    fn close_over_likely_paths(&mut self) -> bool {
        let mut worklist: Vec<BlockId> = self.region_blocks();
        let mut is_reached_from_region = self.is_in_region.clone();
        while let Some(block) = worklist.pop() {
            for edge in &self.code.block(block).successors {
                if self.continues_likely_path(block, edge) && !is_reached_from_region.quick_set(self.idx(edge.block())) {
                    worklist.push(edge.block());
                }
            }
        }

        let has_edge_on_likely_path = |this: &Self, from: BlockId, to: BlockId| {
            this.code.block(from).successors.iter().any(|edge| edge.block() == to && this.continues_likely_path(from, edge))
        };

        let mut reaches_region = self.is_in_region.clone();
        worklist = self.region_blocks();
        while let Some(block) = worklist.pop() {
            for &predecessor in &self.code.block(block).predecessors {
                let pi = self.idx(predecessor);
                if reaches_region.quick_get(pi) || !has_edge_on_likely_path(self, predecessor, block) {
                    continue;
                }
                reaches_region.quick_set(pi);
                worklist.push(predecessor);
            }
        }

        is_reached_from_region.filter(&reaches_region);
        is_reached_from_region.exclude(&self.is_in_region);
        if is_reached_from_region.is_empty() {
            return false;
        }
        self.is_in_region.merge(&is_reached_from_region);
        true
    }

    fn find_cycles_without_rare_edge(&self, number_of_cycles: &mut u32) -> Vec<u32> {
        const UNSEEN: u32 = 0;
        let n = self.code.size();
        *number_of_cycles = 0;
        let mut cycle_of_block = vec![0u32; n];
        let mut order = vec![UNSEEN; n];
        let mut lowest = vec![UNSEEN; n];
        let mut is_open = BitVector::new(n);
        let mut open: Vec<BlockId> = Vec::new();
        let mut path: Vec<(BlockId, usize)> = Vec::new();
        let mut number_seen = 0u32;
        for root in self.code.blocks() {
            if order[self.idx(root)] != UNSEEN {
                continue;
            }
            let mut enter = |block: BlockId, order: &mut Vec<u32>, lowest: &mut Vec<u32>, is_open: &mut BitVector, open: &mut Vec<BlockId>, path: &mut Vec<(BlockId, usize)>| {
                let i = self.idx(block);
                number_seen += 1;
                order[i] = number_seen;
                lowest[i] = number_seen;
                is_open.quick_set(i);
                open.push(block);
                path.push((block, 0));
            };
            enter(root, &mut order, &mut lowest, &mut is_open, &mut open, &mut path);
            while let Some(&(block, next_successor)) = path.last() {
                let bi = self.idx(block);
                let b = self.code.block(block);
                if next_successor < b.num_successors() {
                    path.last_mut().unwrap().1 += 1;
                    let edge = b.successor(next_successor);
                    if edge.is_rare() {
                        continue;
                    }
                    let successor = self.idx(edge.block());
                    if order[successor] == UNSEEN {
                        enter(edge.block(), &mut order, &mut lowest, &mut is_open, &mut open, &mut path);
                    } else if is_open.quick_get(successor) {
                        lowest[bi] = lowest[bi].min(order[successor]);
                    }
                    continue;
                }
                path.pop();
                if let Some(&(parent, _)) = path.last() {
                    let pi = self.idx(parent);
                    lowest[pi] = lowest[pi].min(lowest[bi]);
                }
                if lowest[bi] != order[bi] {
                    continue;
                }
                let mut is_cycle = *open.last().unwrap() != block;
                for edge in &b.successors {
                    is_cycle |= edge.block() == block && !edge.is_rare();
                }
                if is_cycle {
                    *number_of_cycles += 1;
                }
                loop {
                    let member = open.pop().unwrap();
                    let mi = self.idx(member);
                    is_open.quick_clear(mi);
                    if is_cycle {
                        cycle_of_block[mi] = *number_of_cycles;
                    }
                    if member == block {
                        break;
                    }
                }
            }
        }
        cycle_of_block
    }

    fn add_crowded_blocks(&mut self, crowded_blocks: &BitVector) {
        let mut blocks_that_ask_for_frame = crowded_blocks.clone();
        blocks_that_ask_for_frame.resize(self.code.size());
        blocks_that_ask_for_frame.exclude(&self.is_in_region);
        if blocks_that_ask_for_frame.is_empty() {
            return;
        }
        self.is_in_region.merge(&blocks_that_ask_for_frame);
        let mut number_of_cycles = 0;
        let cycle_of_block = self.find_cycles_without_rare_edge(&mut number_of_cycles);
        if number_of_cycles == 0 {
            return;
        }
        let mut is_crowded = BitVector::new(number_of_cycles as usize + 1);
        for block_index in blocks_that_ask_for_frame.iter() {
            is_crowded.quick_set(cycle_of_block[block_index] as usize);
        }
        for block in self.code.blocks() {
            let cycle = cycle_of_block[self.idx(block)];
            if cycle != 0 && is_crowded.quick_get(cycle as usize) {
                self.add_to_region(block);
            }
        }
    }

    fn close_over_certain_paths(&mut self) -> bool {
        let n = self.code.size();
        let mut reaches_exit_without_frame = BitVector::new(n);
        let mut is_reached_without_frame = BitVector::new(n);
        let mut worklist: Vec<BlockId> = Vec::new();
        let visit = |this: &Self, visited: &mut BitVector, worklist: &mut Vec<BlockId>, block: BlockId| {
            if !this.is_in_region(block) && !visited.quick_set(this.idx(block)) {
                worklist.push(block);
            }
        };

        for block in self.code.blocks() {
            if self.code.block(block).num_successors() == 0 {
                visit(self, &mut reaches_exit_without_frame, &mut worklist, block);
            }
        }
        while let Some(block) = worklist.pop() {
            for &predecessor in &self.code.block(block).predecessors {
                visit(self, &mut reaches_exit_without_frame, &mut worklist, predecessor);
            }
        }

        let entry_block = entry(self.code);
        for block in self.code.blocks() {
            if block == entry_block || self.code.is_entrypoint(block) || self.code.block(block).num_predecessors() == 0 {
                visit(self, &mut is_reached_without_frame, &mut worklist, block);
            }
        }
        while let Some(block) = worklist.pop() {
            for successor in self.code.block(block).successor_blocks() {
                visit(self, &mut is_reached_without_frame, &mut worklist, successor);
            }
        }

        let mut changed = false;
        for block in self.code.blocks() {
            if block == entry_block && self.sinks_frame_below_entry {
                continue;
            }
            let i = self.idx(block);
            if !reaches_exit_without_frame.quick_get(i) || !is_reached_without_frame.quick_get(i) {
                changed |= self.add_to_region(block);
            }
        }
        changed
    }

    fn close_over_writes_ahead_of_frame(&mut self) -> bool {
        let smallest_frame_tested = self.code.policy().frame.smallest_frame_tested_at_setup;
        if smallest_frame_tested != 0 && self.compute_frame_size_bound() < smallest_frame_tested as u64 {
            return false;
        }
        if self.code.proc().policy().validation.sets_up_frame_after_writes {
            return false;
        }

        let mut reaches_region = self.is_in_region.clone();
        let mut worklist = self.region_blocks();
        let mut changed = false;
        while let Some(block) = worklist.pop() {
            let predecessors = self.code.block(block).predecessors.clone();
            for predecessor in predecessors {
                let pi = self.idx(predecessor);
                if reaches_region.quick_set(pi) {
                    continue;
                }
                worklist.push(predecessor);
                if self.is_known_not_to_write_memory.quick_get(pi) {
                    continue;
                }
                if self.code.block(predecessor).insts.iter().any(|inst| writes_memory_outside_frame(self.code, inst)) {
                    changed |= self.add_to_region(predecessor);
                } else {
                    self.is_known_not_to_write_memory.quick_set(pi);
                }
            }
        }
        changed
    }

    fn grow_over_live_scratch_registers(&mut self, liveness: &RegLiveness) -> bool {
        let mut worklist = self.region_blocks();
        let mut changed = false;
        while let Some(block) = worklist.pop() {
            if bits_of(liveness.live_at_head(self.code, block)) & self.scratch_registers == 0 {
                continue;
            }
            let predecessors = self.code.block(block).predecessors.clone();
            for predecessor in predecessors {
                if !self.add_to_region(predecessor) {
                    continue;
                }
                worklist.push(predecessor);
                changed = true;
            }
        }
        changed
    }

    fn add_unlikely_switches(&mut self) -> bool {
        let mut changed = false;
        for block in self.code.blocks() {
            let b = self.code.block(block);
            if b.num_successors() <= 2 || self.is_in_region(block) || self.is_on_likely_path.quick_get(self.idx(block)) {
                continue;
            }
            let number_of_edges_into_region = b.successor_blocks().filter(|&s| self.is_in_region(s)).count();
            if number_of_edges_into_region > 1 {
                changed |= self.add_to_region(block);
            }
        }
        changed
    }

    fn leaves_function(code: &Code, block: BlockId) -> bool {
        let b = code.block(block);
        is_return(b.last().kind.opcode) || (b.last().kind.opcode == Opcode::Patch && b.num_successors() == 0 && !b.last().needs_frame())
    }

    fn has_likely_frameless_path(&self) -> bool {
        let mut is_reached = BitVector::new(self.code.size());
        let mut worklist: Vec<BlockId> = Vec::new();
        let entry_block = entry(self.code);
        if !self.is_in_region(entry_block) && !is_reached.quick_set(self.idx(entry_block)) {
            worklist.push(entry_block);
        }
        while let Some(block) = worklist.pop() {
            if Self::leaves_function(self.code, block) {
                return true;
            }
            for edge in &self.code.block(block).successors {
                if !edge.is_rare() && !self.is_in_region(edge.block()) && !is_reached.quick_set(self.idx(edge.block())) {
                    worklist.push(edge.block());
                }
            }
        }
        false
    }

    fn can_sink_frame_below_entry(&self) -> bool {
        let entry_block = entry(self.code);
        let e = self.code.block(entry_block);
        if !self.code.policy().frame.sinks_frame_below_entry || self.is_in_region(entry_block) || e.num_predecessors() != 0 || e.num_successors() != 2 {
            return false;
        }
        if !e.successor(0).is_rare() && !e.successor(1).is_rare() {
            return false;
        }
        let last = e.size() - 1;
        e.insts.iter().enumerate().all(|(i, inst)| inst.kind.opcode == Opcode::Patch || inst.is_move_between_registers() || i == last)
    }

    fn close_region(&mut self, liveness: Option<&RegLiveness>) {
        let needs_likely_frameless_path = self.code.policy().frame.needs_likely_frameless_path;
        let hoists_frame_above_switches = self.code.policy().frame.hoists_frame_above_switches;
        self.sinks_frame_below_entry = self.can_sink_frame_below_entry();
        self.find_likely_paths();
        let mut may_cover_entry = needs_likely_frameless_path;
        loop {
            let mut changed = self.close_over_likely_paths();
            changed |= self.close_over_certain_paths();
            if hoists_frame_above_switches {
                changed |= self.add_unlikely_switches();
            }
            if !changed && may_cover_entry && !self.is_in_region.is_empty() {
                may_cover_entry = false;
                let entry_block = entry(self.code);
                if !self.is_in_region(entry_block) && !self.has_likely_frameless_path() {
                    if self.sinks_frame_below_entry {
                        let successors: Vec<BlockId> = self.code.block(entry_block).successor_blocks().collect();
                        for successor in successors {
                            changed |= self.add_to_region(successor);
                        }
                    } else {
                        changed |= self.add_to_region(entry_block);
                    }
                }
            }
            changed |= self.close_over_writes_ahead_of_frame();
            if let Some(l) = liveness {
                if self.scratch_registers != 0 {
                    changed |= self.grow_over_live_scratch_registers(l);
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn rewrite_incoming_argument_addresses(&mut self) {
        let indices: Vec<usize> = self.addresses_incoming_arguments.iter().collect();
        for block_index in indices {
            let block = self.code.at(block_index).unwrap();
            if self.is_in_region(block) {
                self.placement.addresses_incoming_arguments_in_frame = true;
                continue;
            }
            for inst in self.code.block_mut(block).insts.iter_mut() {
                if inst.kind.opcode != Opcode::Patch {
                    address_incoming_arguments_through_stack_pointer(inst);
                }
            }
        }
    }

    fn create_enter_frame(&self, origin: Origin) -> Inst {
        let mut operands: Vec<Arg> = Vec::new();
        operands.push(Arg::imm(self.scratch_registers.count_ones() as i64));
        let mut registers = self.scratch_registers;
        while registers != 0 {
            operands.push(Arg::from(Tmp::from(Reg::from_index(registers.trailing_zeros()))));
            registers &= registers - 1;
        }
        for entry in self.code.callee_save_register_at_offset_list().iter() {
            operands.push(Arg::from(Tmp::from(entry.reg())));
        }
        Inst::with_vec(Opcode::EnterFrame, origin, operands)
    }

    fn create_leave_frame(&self, origin: Origin) -> Inst {
        let operands: Vec<Arg> = self.code.callee_save_register_at_offset_list().iter().map(|entry| Arg::from(Tmp::from(entry.reg()))).collect();
        Inst::with_vec(Opcode::LeaveFrame, origin, operands)
    }

    fn insert_block_before(&mut self, successor: BlockId, frequency: f64, inst: Inst) -> BlockId {
        let block = self.block_insertion_set.insert_before(self.code, successor, frequency);
        let origin = inst.origin;
        let b = self.code.block_mut(block);
        b.append(inst);
        b.append(Inst::new(Opcode::Jump, origin, &[]));
        b.set_successors(&[FrequentedBlock::new(successor)]);
        block
    }

    fn split_edge(&mut self, from: BlockId, edge_index: usize, inst: Inst) -> BlockId {
        let to = self.code.block(from).successors[edge_index].block();
        let frequency = self.code.block(from).frequency().min(self.code.block(to).frequency());
        let block = self.insert_block_before(to, frequency, inst);
        self.code.block_mut(from).successors[edge_index].block = block;
        block
    }

    fn changes_frame_state(&self, has_frame: bool, to: BlockId) -> bool {
        if has_frame {
            return !self.is_in_region(to);
        }
        self.is_in_region(to) && !self.sets_up_frame_at_head.quick_get(self.idx(to))
    }

    fn create_inst_for_edge(&self, has_frame: bool, from: BlockId, to: BlockId) -> Inst {
        if has_frame {
            self.create_leave_frame(self.code.block(from).last().origin)
        } else {
            self.create_enter_frame(self.code.block(to).at(0).origin)
        }
    }

    fn record_site(&mut self, has_frame: bool, block: BlockId, inst_index: u32) {
        if has_frame {
            self.placement.number_of_teardowns += 1;
        } else {
            self.placement.setups.push(FrameSetupSite { block, inst_index });
        }
    }

    fn insert_on_outgoing_edges(&mut self, from: BlockId) {
        let has_frame = self.is_in_region(from);
        if self.code.block(from).last().kind.opcode == Opcode::Jump {
            let to = self.code.block(from).successor_block(0);
            if !self.changes_frame_state(has_frame, to) {
                return;
            }
            let inst_index = self.code.block(from).size() - 1;
            let inst = self.create_inst_for_edge(has_frame, from, to);
            let mut insertion_set = InsertionSet::new();
            insertion_set.insert_inst(inst_index, inst);
            insertion_set.execute(self.code, from);
            self.record_site(has_frame, from, inst_index as u32);
            return;
        }

        for edge_index in 0..self.code.block(from).num_successors() {
            let to = self.code.block(from).successors[edge_index].block();
            if !self.changes_frame_state(has_frame, to) {
                continue;
            }
            if self.latest_split_by_target.is_empty() {
                self.latest_split_by_target = vec![SplitEdge::default(); self.code.size()];
            }
            let ti = self.idx(to);
            let latest_split = self.latest_split_by_target[ti];
            if latest_split.from == Some(from) {
                self.code.block_mut(from).successors[edge_index].block = latest_split.block.unwrap();
                continue;
            }
            let inst = self.create_inst_for_edge(has_frame, from, to);
            let block = self.split_edge(from, edge_index, inst);
            self.latest_split_by_target[ti] = SplitEdge { from: Some(from), block: Some(block) };
            self.record_site(has_frame, block, 0);
        }
    }

    fn should_set_up_frame_at_head(&self, block: BlockId) -> bool {
        if block == entry(self.code) {
            return self.code.block(block).num_predecessors() == 0;
        }
        !self.code.block(block).predecessors.iter().any(|&p| self.is_in_region(p))
    }

    fn insert_setups(&mut self) {
        let entry_block = entry(self.code);
        for block in self.region_blocks() {
            let block_index = self.idx(block);
            let origin = self.code.block(block).at(0).origin;
            if self.should_set_up_frame_at_head(block) {
                self.sets_up_frame_at_head.quick_set(block_index);
                let inst = self.create_enter_frame(origin);
                let mut insertion_set = InsertionSet::new();
                insertion_set.insert_inst(0, inst);
                insertion_set.execute(self.code, block);
                self.placement.setups.push(FrameSetupSite { block, inst_index: 0 });
            } else if block == entry_block {
                let frequency = self.code.block(entry_block).frequency();
                let inst = self.create_enter_frame(origin);
                let new_block = self.insert_block_before(entry_block, frequency, inst);
                self.placement.setups.push(FrameSetupSite { block: new_block, inst_index: 0 });
            }
        }

        for block in self.code.blocks() {
            if !self.is_in_region(block) {
                self.insert_on_outgoing_edges(block);
            }
        }
    }

    fn insert_teardowns(&mut self) {
        for block in self.region_blocks() {
            if !Self::leaves_function(self.code, block) {
                self.insert_on_outgoing_edges(block);
                continue;
            }
            let b = self.code.block(block);
            let index = b.size() - 1;
            let inst = self.create_leave_frame(b.last().origin);
            let mut insertion_set = InsertionSet::new();
            insertion_set.insert_inst(index, inst);
            insertion_set.execute(self.code, block);
            self.placement.number_of_teardowns += 1;
        }
    }
}

fn same_region(a: &Option<BitVector>, b: &Option<BitVector>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.iter().eq(b.iter()),
        _ => false,
    }
}

pub fn find_frame_region_before_allocation(code: &mut Code) -> Option<BitVector> {
    debug_assert!(code.policy().frame.emits_frame);
    if find_reason_outside_code_to_cover_every_path(code).is_some() {
        return None;
    }
    let no_spills = StackColoring::default();
    let region = FrameShrinkWrapper::new(code, &no_spills).find_region_before_allocation();
    if code.proc().should_validate_ir_at_each_phase() {
        let reference = FrameShrinkWrapper::new(code, &no_spills).find_region_from_all_local_needs(&BitVector::default());
        assert!(same_region(&region, &reference));
    }
    region
}

pub fn grow_frame_region_before_allocation(code: &mut Code, region: &BitVector, crowded_blocks: &BitVector) -> Option<BitVector> {
    debug_assert!(code.policy().frame.emits_frame);
    let no_spills = StackColoring::default();
    let grown_region = FrameShrinkWrapper::new(code, &no_spills).grow_region_before_allocation(region, crowded_blocks);
    if code.proc().should_validate_ir_at_each_phase() {
        let reference = FrameShrinkWrapper::new(code, &no_spills).find_region_from_all_local_needs(crowded_blocks);
        assert!(same_region(&grown_region, &reference));
    }
    grown_region
}

pub fn shrink_wrap_frame(code: &mut Code, coloring: &StackColoring) -> FramePlacement {
    code.set_last_phase_name("shrinkWrapFrame");
    debug_assert!(code.policy().frame.emits_frame);
    let placement = FrameShrinkWrapper::new(code, coloring).run();
    if code.proc().should_validate_ir_at_each_phase() {
        assert!(find_frame_state_violation(code).is_none());
    }
    placement
}
