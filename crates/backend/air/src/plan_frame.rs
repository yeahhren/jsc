// Ported from JavaScriptCore b3/air/AirPlanFrame.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_any_def, is_zdef, Arg, Role};
use crate::basic_block::BlockId;
use crate::bit_matrix_liveness::LowestFirstWorklist;
use crate::cfg::{append_node_indices_in_order, BitVector, GraphOrder};
use crate::code::{round_up_to_multiple_of, Code, CALLER_FRAME_AND_PC_SIZE, STACK_ALIGNMENT_BYTES};
use crate::custom::EnterFrameCustom;
use crate::frame_emission::register_dead_behind_frame_teardown;
use crate::frame_layout::{CalleeSaveForm, FrameCoverage, FrameLayout, SlotArea};
use crate::inst::{Inst, Origin};
use crate::insertion_set::InsertionSet;
use crate::limits::*;
use crate::opcode::Opcode;
use crate::reg::{GPRInfo, Reg, STACK_POINTER_REGISTER, FRAME_POINTER_REGISTER, NUMBER_OF_FPRS, NUMBER_OF_GPRS};
use crate::shrink_wrap_frame::FramePlacement;
use crate::stack_coloring::StackColoring;
use crate::stack_slot::StackSlotId;
use crate::tmp::Tmp;
use crate::width::{bytes_for_width, pointer_width};

const WORD_SIZE: u32 = 8;
const _: () = assert!(WORD_SIZE == StackColoring::BYTES_PER_WORD);
const _: () = assert!(MAX_BYTES_ABOVE_FRAME_RECORD + CALLER_FRAME_AND_PC_SIZE <= PAIR_PRE_INDEX_REACH);
const _: () = assert!(MAX_BYTES_ABOVE_FRAME_RECORD % STACK_ALIGNMENT_BYTES == 0 && MAX_BYTES_BELOW_FRAME_RECORD % STACK_ALIGNMENT_BYTES == 0);

const ONE_BYTE_DISPLACEMENT_REACH: u32 = 128;

#[derive(Clone, Copy, Default)]
struct FrameItem {
    locked_slot: Option<StackSlotId>,
    first_spill_word: u32,
    number_of_words: u32,
    alignment: u32,
    use_count: u32,
    bytes_below_area_top: u32,
    is_dead_at_suspensions: bool,
}

#[derive(Clone, Copy)]
struct MoveAtFrameSite {
    item_index: u32,
    reg: Reg,
    inst_index: u32,
}

#[derive(Clone)]
struct FrameSite {
    block: BlockId,
    inst_index: u32,
    is_setup: bool,
    dead_register: Option<Reg>,
    moves: Vec<MoveAtFrameSite>,
}

#[derive(Clone, Copy, Default)]
struct WordsAtFrameSite {
    words: u64,
    bytes: i32,
}

fn is_x86_64() -> bool {
    cfg!(target_arch = "x86_64")
}

fn is_arm64() -> bool {
    cfg!(target_arch = "aarch64")
}

fn round_up_to_stack_alignment(bytes: u32) -> u32 {
    round_up_to_multiple_of(STACK_ALIGNMENT_BYTES as u64, bytes as u64) as u32
}

fn words_within_reach(bytes_taken: u32) -> u32 {
    if bytes_taken < ONE_BYTE_DISPLACEMENT_REACH {
        (ONE_BYTE_DISPLACEMENT_REACH - bytes_taken) / WORD_SIZE
    } else {
        0
    }
}

fn ranges_overlap(left_min: u32, left_max: u32, right_min: u32, right_max: u32) -> bool {
    left_min < right_max && right_min < left_max
}

fn is_short(offset: isize) -> bool {
    offset >= i8::MIN as isize && offset <= i8::MAX as isize
}

struct StoredHalves {
    halves: [BitVector; 2],
}

impl Clone for StoredHalves {
    fn clone(&self) -> Self {
        StoredHalves { halves: [self.halves[0].clone(), self.halves[1].clone()] }
    }
}

impl StoredHalves {
    fn set(&mut self, unit: u32) {
        self.halves[(unit % 2) as usize].set((unit / 2 + 1) as usize);
    }

    fn merge_words(&mut self, words: &BitVector) {
        self.halves[0].merge(words);
        self.halves[1].merge(words);
    }

    fn merge(&mut self, other: &StoredHalves) {
        self.halves[0].merge(&other.halves[0]);
        self.halves[1].merge(&other.halves[1]);
    }

    fn clear_all(&mut self) {
        self.halves[0].clear_all();
        self.halves[1].clear_all();
    }
}

#[derive(Clone, Copy)]
struct BytesBelowFramePointer {
    begin: u32,
    end: u32,
}

fn bytes_of(offset_from_frame_pointer: isize, number_of_bytes: u32) -> BytesBelowFramePointer {
    if offset_from_frame_pointer >= 0 {
        return BytesBelowFramePointer { begin: 0, end: 0 };
    }
    let top = offset_from_frame_pointer + number_of_bytes as isize;
    BytesBelowFramePointer { begin: if top < 0 { (-top) as u32 } else { 0 }, end: (-offset_from_frame_pointer) as u32 }
}

struct FramePlanner<'a> {
    code: &'a mut Code,
    coloring: &'a StackColoring,
    placement: &'a FramePlacement,
    layout: FrameLayout,
    items: Vec<FrameItem>,
    item_of_spill_word: Vec<u32>,
    frame_sites: Vec<FrameSite>,
    number_of_frame_sites_moving: Vec<u32>,
    has_moves_at_frame_sites: bool,
    slots_with_fixed_offsets: Vec<StackSlotId>,
    bytes_of_saves: u32,
    cursor: u32,
    bytes_of_area_above_frame_pointer: u32,
    bytes_kept_at_suspensions: u32,
}

impl<'a> FramePlanner<'a> {
    fn new(code: &'a mut Code, coloring: &'a StackColoring, placement: &'a FramePlacement) -> Self {
        FramePlanner {
            code,
            coloring,
            placement,
            layout: FrameLayout::default(),
            items: Vec::new(),
            item_of_spill_word: Vec::new(),
            frame_sites: Vec::new(),
            number_of_frame_sites_moving: Vec::new(),
            has_moves_at_frame_sites: false,
            slots_with_fixed_offsets: Vec::new(),
            bytes_of_saves: 0,
            cursor: 0,
            bytes_of_area_above_frame_pointer: 0,
            bytes_kept_at_suspensions: 0,
        }
    }

    fn bytes_below_frame_pointer(&self, slot: StackSlotId) -> u32 {
        (-self.code.stack_slot(slot).offset_from_fp()) as u32
    }

    fn run(mut self) {
        self.layout.is_planned = true;
        self.layout.coverage = self.placement.coverage;
        self.layout.has_frame = !self.placement.setups.is_empty();
        self.layout.number_of_frame_setups = self.placement.setups.len() as u32;
        self.layout.number_of_frame_teardowns = self.placement.number_of_teardowns;
        if !self.layout.has_frame {
            self.plan_without_frame();
            return;
        }

        if let Some(save_slot) = self.code.callee_save_stack_slot() {
            self.bytes_of_saves = self.code.stack_slot(save_slot).byte_size();
        }
        let clobbered = *self.code.callee_saves_clobbered_at_suspensions();
        for entry in self.code.callee_save_register_at_offset_list().iter() {
            self.layout.number_of_saves_clobbered_at_suspensions += clobbered.contains(entry.reg(), crate::reg::IGNORE_VECTORS) as u32;
        }

        self.create_items();
        self.choose_callee_save_form();
        self.find_moves_at_frame_sites();
        self.place_frame(true);
        if self.can_omit_frame_record() {
            let bytes_with_frame_record = self.count_bytes_that_depend_on_frame_record();
            self.place_frame(false);
            if self.count_bytes_that_depend_on_frame_record() - bytes_with_frame_record > self.max_bytes_added_without_frame_record() {
                self.place_frame(true);
            }
        }
        self.rewrite_frame_sites();
        self.report_words_dead_across_suspensions();
        self.clear_words_not_stored_to_before_suspensions();
        let layout = std::mem::take(&mut self.layout);
        self.code.set_frame_layout(layout);
        self.code.set_stack_is_allocated(true);
    }

    fn slots_live_at(liveness: &[bool]) -> impl Iterator<Item = usize> + '_ {
        liveness.iter().enumerate().filter(|(_, &live)| live).map(|(index, _)| index)
    }

    fn report_words_dead_across_suspensions(&mut self) {
        if self.coloring.spill_slots_live_across_each_suspension.is_empty()
            || !self.layout.has_frame_record
            || self.layout.slot_area != SlotArea::BelowFrameRecord
        {
            return;
        }

        let code = &*self.code;
        let remove_words_of = |words: &mut BitVector, slot: StackSlotId| {
            let slot = code.stack_slot(slot);
            let end = (-slot.offset_from_fp()) as u32;
            assert!(slot.offset_from_fp() < 0 && slot.byte_size() <= end);
            let mut word = (end - slot.byte_size()) / WORD_SIZE + 1;
            while word <= (end + WORD_SIZE - 1) / WORD_SIZE {
                words.clear(word as usize);
                word += 1;
            }
        };

        let number_of_words = code.frame_size() / WORD_SIZE;
        let mut words_outside_locked_slots = BitVector::new(number_of_words as usize + 1);
        for word in 1..=number_of_words {
            words_outside_locked_slots.quick_set(word as usize);
        }
        for slot in code.stack_slots() {
            if slot.is_locked() && !slot.is_dead_at_suspensions() {
                remove_words_of(&mut words_outside_locked_slots, slot.id());
            }
        }

        let mut reports: Vec<(Origin, BitVector)> = Vec::new();
        for (&suspension, live_slots) in &self.coloring.spill_slots_live_across_each_suspension {
            let mut dead_words = words_outside_locked_slots.clone();
            for slot_index in Self::slots_live_at(live_slots) {
                let slot = &code.stack_slots()[slot_index];
                if slot.is_spill() {
                    remove_words_of(&mut dead_words, slot.id());
                }
            }
            reports.push((suspension, dead_words));
        }
        for (suspension, dead_words) in reports {
            self.code.proc_mut().set_frame_words_dead_across_suspension(suspension, dead_words);
        }
    }

    fn clear_words_not_stored_to_before_suspensions(&mut self) {
        if self.coloring.spill_slots_live_across_each_suspension.is_empty()
            || !self.layout.has_frame_record
            || self.layout.slot_area != SlotArea::BelowFrameRecord
        {
            return;
        }

        const BYTES_PER_UNIT: u32 = StackColoring::BYTES_PER_UNIT;
        const _: () = assert!(StackColoring::UNITS_PER_WORD == 2);
        let number_of_words_kept =
            (self.code.frame_size() - self.layout.bytes_dead_at_suspensions / STACK_ALIGNMENT_BYTES * STACK_ALIGNMENT_BYTES) / WORD_SIZE;
        let number_of_units = number_of_words_kept * StackColoring::UNITS_PER_WORD;
        if number_of_units == 0 {
            return;
        }

        let remove_words_of = |code: &Code, words: &mut BitVector, slot: StackSlotId| {
            let slot = code.stack_slot(slot);
            let bytes = bytes_of(slot.offset_from_fp(), slot.byte_size());
            let mut word = bytes.begin / WORD_SIZE + 1;
            while word <= ((bytes.end + WORD_SIZE - 1) / WORD_SIZE).min(number_of_words_kept) {
                words.clear(word as usize);
                word += 1;
            }
        };

        let mut every_word_kept = BitVector::new(number_of_words_kept as usize + 1);
        for word in 1..=number_of_words_kept {
            every_word_kept.quick_set(word as usize);
        }
        let mut words_kept_outside_saves = every_word_kept.clone();
        if let Some(save_slot) = self.code.callee_save_stack_slot() {
            remove_words_of(self.code, &mut words_kept_outside_saves, save_slot);
        }

        struct Suspension {
            block: BlockId,
            inst_index: usize,
            first_word_left_to_suspension: u32,
            words_left_to_stores: BitVector,
            stored_in_block: StoredHalves,
            is_behind_frame_setup_in_block: bool,
        }
        struct StoresOfBlock {
            stored: StoredHalves,
            sets_up_frame: bool,
        }

        let empty_halves = || StoredHalves { halves: [BitVector::new(number_of_words_kept as usize + 1), BitVector::new(number_of_words_kept as usize + 1)] };
        let mut suspensions: Vec<Suspension> = Vec::new();
        let mut stores_of_block: Vec<StoresOfBlock> = (0..self.code.size()).map(|_| StoresOfBlock { stored: empty_halves(), sets_up_frame: false }).collect();
        let code = &*self.code;
        for b in code.blocks() {
            let block = code.block(b);
            let stores = &mut stores_of_block[block.index() as usize];
            for inst_index in 0..block.size() {
                let inst = block.at(inst_index);
                if inst.kind.opcode == Opcode::EnterFrame {
                    stores.sets_up_frame = true;
                    stores.stored.clear_all();
                    for i in 1..inst.args.len() {
                        if !inst.args[i].is_imm() {
                            continue;
                        }
                        let first_unit = inst.args[i].value() as u32 * StackColoring::UNITS_PER_WORD;
                        for unit in first_unit..(first_unit + StackColoring::UNITS_PER_WORD).min(number_of_units) {
                            stores.stored.set(unit);
                        }
                    }
                    continue;
                }
                if inst.kind.opcode == Opcode::Patch && inst.origin.is_set() && code.proc().is_suspension(inst.origin) {
                    if let Some(dead_words) = code.proc().frame_words_dead_across_suspension(inst.origin) {
                        let mut suspension = Suspension {
                            block: b,
                            inst_index,
                            first_word_left_to_suspension: number_of_words_kept + 1,
                            words_left_to_stores: dead_words,
                            stored_in_block: stores.stored.clone(),
                            is_behind_frame_setup_in_block: stores.sets_up_frame,
                        };
                        let words = &mut suspension.words_left_to_stores;
                        words.filter(&words_kept_outside_saves);
                        for arg in &inst.args {
                            if arg.is_stack() {
                                remove_words_of(code, words, arg.stack_slot());
                            }
                        }
                        let first = &mut suspension.first_word_left_to_suspension;
                        while *first > 1 && number_of_words_kept + 1 - *first < MAX_WORDS_CLEARED_AT_FIRST_SUSPENSION && words.get(*first as usize - 1) {
                            *first -= 1;
                            words.clear(*first as usize);
                        }
                        stores.stored.merge_words(words);
                        suspensions.push(suspension);
                        continue;
                    }
                }
                if !inst.args.iter().any(|arg| arg.is_stack()) {
                    continue;
                }
                inst.for_each_arg_ref(|arg, role, _, width| {
                    if !arg.is_stack() || !is_any_def(role) || role == Role::Scratch {
                        return;
                    }
                    let slot = code.stack_slot(arg.stack_slot());
                    let mut number_of_bytes = bytes_for_width(width);
                    if is_zdef(role) && slot.is_spill() && arg.offset() >= 0 && (arg.offset() as u32) < slot.byte_size() {
                        number_of_bytes = number_of_bytes.max(slot.byte_size() - arg.offset() as u32);
                    }
                    let bytes = bytes_of(slot.offset_from_fp() + arg.offset() as isize, number_of_bytes);
                    let mut unit = bytes.begin.div_ceil(BYTES_PER_UNIT);
                    while unit < (bytes.end / BYTES_PER_UNIT).min(number_of_units) {
                        stores.stored.set(unit);
                        unit += 1;
                    }
                });
            }
        }
        if suspensions.is_empty() {
            return;
        }

        let mut stored_at_head: Vec<StoredHalves> =
            (0..code.size()).map(|_| StoredHalves { halves: [every_word_kept.clone(), every_word_kept.clone()] }).collect();
        stored_at_head[code.block(code.at(0).unwrap()).index() as usize].clear_all();
        for i in 0..code.num_entrypoints() {
            stored_at_head[code.block(code.entrypoint(i).block()).index() as usize].clear_all();
        }
        let mut blocks_in_post_order: Vec<u32> = Vec::new();
        let mut is_in_order = BitVector::new(code.size());
        append_node_indices_in_order(&code.cfg(), GraphOrder::PostOrder, &mut is_in_order, &mut blocks_in_post_order);
        let number_of_blocks_in_order = blocks_in_post_order.len();
        let mut position_of_block = vec![0u32; code.size()];
        let mut blocks_to_visit = LowestFirstWorklist::new(number_of_blocks_in_order);
        for position in 0..number_of_blocks_in_order {
            position_of_block[blocks_in_post_order[number_of_blocks_in_order - 1 - position] as usize] = position as u32;
            blocks_to_visit.add(position as u32);
        }
        while let Some(position) = blocks_to_visit.take_lowest() {
            if position as usize >= number_of_blocks_in_order {
                break;
            }
            let b = code.at(blocks_in_post_order[number_of_blocks_in_order - 1 - position as usize] as usize).unwrap();
            let block = code.block(b);
            let stores = &stores_of_block[block.index() as usize];
            let mut stored_at_tail = stores.stored.clone();
            if !stores.sets_up_frame {
                let at_head = stored_at_head[block.index() as usize].clone();
                stored_at_tail.merge(&at_head);
            }
            for successor in block.successor_blocks() {
                let successor_index = code.block(successor).index() as usize;
                let mut did_change = false;
                for half in 0..2 {
                    let at_head = &mut stored_at_head[successor_index].halves[half];
                    let number_before = at_head.bit_count();
                    at_head.filter(&stored_at_tail.halves[half]);
                    did_change |= at_head.bit_count() != number_before;
                }
                if did_change {
                    blocks_to_visit.add(position_of_block[successor_index]);
                }
            }
        }

        let frame_size = code.frame_size();
        let address_of = |word: u32| -> Option<Arg> {
            let offset_from_frame_pointer = -((word * WORD_SIZE) as i32);
            let address = Arg::addr(Tmp::from(GPRInfo::CALL_FRAME_REGISTER), offset_from_frame_pointer);
            if address.is_valid_form(Opcode::Move, Some(pointer_width())) {
                return Some(address);
            }
            let address = Arg::addr(Tmp::from(STACK_POINTER_REGISTER), offset_from_frame_pointer + frame_size as i32);
            if address.is_valid_form(Opcode::Move, Some(pointer_width())) {
                return Some(address);
            }
            None
        };
        let moves_into_register = |inst: &Inst| {
            (inst.kind.opcode == Opcode::Move || inst.kind.opcode == Opcode::MoveDouble)
                && inst.args.len() == 2
                && inst.args[1].is_reg()
                && (inst.args[0].is_reg() || inst.args[0].is_some_imm() || inst.args[0].is_zero_reg())
        };

        let zero = if is_x86_64() { Arg::imm(0) } else { Arg::zero_reg() };
        let mut insertion_set = InsertionSet::new();
        let mut clear_counts: Vec<(Origin, u32)> = Vec::new();
        let mut pending: Vec<(BlockId, InsertionSet)> = Vec::new();
        for index in 0..suspensions.len() {
            let block_id = suspensions[index].block;
            let block = code.block(block_id);
            if !suspensions[index].is_behind_frame_setup_in_block {
                let at_head = stored_at_head[block.index() as usize].clone();
                suspensions[index].stored_in_block.merge(&at_head);
            }
            let suspension = &mut suspensions[index];
            let other_half = suspension.stored_in_block.halves[1].clone();
            let stored_words = &mut suspension.stored_in_block.halves[0];
            stored_words.filter(&other_half);

            let mut first_word_to_clear = suspension.first_word_left_to_suspension;
            while first_word_to_clear <= number_of_words_kept && stored_words.get(first_word_to_clear as usize) {
                first_word_to_clear += 1;
            }
            let origin = block.at(suspension.inst_index).origin;
            clear_counts.push((origin, number_of_words_kept + 1 - first_word_to_clear));

            let stored_words = stored_words.clone();
            suspension.words_left_to_stores.exclude(&stored_words);
            if !suspension.words_left_to_stores.is_empty() {
                let mut insertion_index = suspension.inst_index;
                while insertion_index != 0 && moves_into_register(block.at(insertion_index - 1)) {
                    insertion_index -= 1;
                }
                for word in suspension.words_left_to_stores.iter() {
                    if let Some(address) = address_of(word as u32) {
                        insertion_set.insert(insertion_index, Inst::new(Opcode::Move, origin, &[zero, address]));
                    }
                }
            }
            if index + 1 == suspensions.len() || suspensions[index + 1].block != block_id {
                pending.push((block_id, std::mem::replace(&mut insertion_set, InsertionSet::new())));
            }
        }
        for (origin, count) in clear_counts {
            let proc = self.code.proc_mut();
            let number = proc.number_of_frame_words_to_clear_at_first_suspension(origin).max(count);
            proc.set_number_of_frame_words_to_clear_at_first_suspension(origin, number);
        }
        for (block, mut set) in pending {
            set.execute(self.code, block);
        }
    }

    fn plan_without_frame(mut self) {
        assert!(self.code.callee_save_stack_slot().is_none());
        self.code.set_frame_size(0);
        let layout = std::mem::take(&mut self.layout);
        self.code.set_frame_layout(layout);
        self.code.set_stack_is_allocated(true);
    }

    fn needs_frame_pointer(&self) -> bool {
        let frame_pointer = Tmp::from(FRAME_POINTER_REGISTER);
        let code = &*self.code;
        for b in code.blocks() {
            for inst in &code.block(b).insts {
                let is_move_of_frame_pointer = inst.kind.opcode == Opcode::Move
                    && inst.args.len() == 2
                    && inst.args[0] == Arg::from(frame_pointer)
                    && inst.args[1].is_gpr()
                    && inst.args[1] != Arg::from(frame_pointer);
                let is_sum_with_frame_pointer = inst.kind.opcode == Opcode::Add64
                    && inst.args.len() == 3
                    && inst.args[0].is_imm()
                    && inst.args[1] == Arg::from(frame_pointer)
                    && inst.args[2].is_gpr()
                    && inst.args[2] != Arg::from(frame_pointer);
                if is_move_of_frame_pointer || is_sum_with_frame_pointer {
                    continue;
                }
                if inst.kind.opcode == Opcode::Patch && inst.origin.is_set() && code.proc().needs_frame_record(inst.origin) {
                    return true;
                }
                for arg in &inst.args {
                    let is_base_of_address = arg.is_addr() || (arg.is_index() && arg.index_tmp() != frame_pointer);
                    if arg.uses_tmp(frame_pointer) && !is_base_of_address {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn can_omit_frame_record(&self) -> bool {
        is_x86_64() && self.code.policy().frame.may_omit_frame_record && self.slots_with_fixed_offsets.is_empty() && !self.needs_frame_pointer()
    }

    fn max_bytes_added_without_frame_record(&self) -> i32 {
        let mut frequency_of_setups = 0.0;
        for setup in &self.placement.setups {
            frequency_of_setups += self.code.block(setup.block).frequency();
        }
        let is_set_up_at_most_entries = 2.0 * frequency_of_setups >= self.code.block(self.code.at(0).unwrap()).frequency();
        if is_set_up_at_most_entries {
            self.code.policy().frame.max_bytes_added_without_frame_record as i32
        } else {
            0
        }
    }

    fn place_frame(&mut self, has_frame_record: bool) {
        self.layout.has_frame_record = has_frame_record;
        self.bytes_of_area_above_frame_pointer = if has_frame_record { 0 } else { WORD_SIZE };
        self.place_items();
        self.assign_offsets();
    }

    fn bytes_of_address_in_frame(&self, offset_from_frame_pointer: isize) -> i32 {
        let offset_from_stack_pointer = offset_from_frame_pointer + self.code.frame_size() as isize;
        let bytes_off_stack_pointer = 1 + if offset_from_stack_pointer == 0 {
            0
        } else if is_short(offset_from_stack_pointer) {
            1
        } else {
            4
        };
        if !self.layout.has_frame_record {
            return bytes_off_stack_pointer;
        }
        if self.code.policy().frame.prefers_stack_pointer_addresses
            && !is_short(offset_from_frame_pointer)
            && offset_from_frame_pointer < 0
            && offset_from_stack_pointer >= 0
            && is_short(offset_from_stack_pointer)
        {
            return bytes_off_stack_pointer;
        }
        if is_short(offset_from_frame_pointer) {
            1
        } else {
            4
        }
    }

    fn count_bytes_that_depend_on_frame_record(&self) -> i32 {
        let mut bytes = 0;
        for site in &self.frame_sites {
            bytes += self.choose_words(site).bytes;
        }

        let frame_pointer = Tmp::from(FRAME_POINTER_REGISTER);
        let code = &*self.code;
        for b in code.blocks() {
            for inst in &code.block(b).insts {
                for arg in &inst.args {
                    if arg.is_stack() {
                        bytes += self.bytes_of_address_in_frame(code.stack_slot(arg.stack_slot()).offset_from_fp() + arg.offset() as isize);
                    } else if arg.is_memory() && arg.uses_tmp(frame_pointer) {
                        bytes += self.bytes_of_address_in_frame(arg.offset() as isize);
                    }
                }
            }
        }
        if self.layout.callee_save_form == CalleeSaveForm::Stored {
            for entry in code.callee_save_register_at_offset_list().iter() {
                bytes += self.frame_sites.len() as i32 * self.bytes_of_address_in_frame(entry.offset());
            }
        }
        bytes
    }

    fn bytes_below_frame_pointer_of(&self, bytes_of_area: u32) -> u32 {
        if bytes_of_area <= self.bytes_of_area_above_frame_pointer {
            0
        } else {
            round_up_to_stack_alignment(bytes_of_area - self.bytes_of_area_above_frame_pointer)
        }
    }

    fn create_items(&mut self) {
        assert!(self.coloring.units_of_slot.len() == self.code.stack_slots().len());
        let has_use_counts = !self.coloring.use_count_of_slot.is_empty();
        let callee_save_slot = self.code.callee_save_stack_slot();

        for slot in self.code.stack_slots() {
            if !slot.is_locked() || Some(slot.id()) == callee_save_slot {
                continue;
            }
            if slot.offset_from_fp() != 0 {
                assert!(slot.offset_from_fp() + slot.byte_size() as isize <= -(self.bytes_of_saves as isize));
                self.slots_with_fixed_offsets.push(slot.id());
                continue;
            }
            let mut item = FrameItem {
                locked_slot: Some(slot.id()),
                number_of_words: slot.byte_size() / WORD_SIZE + (slot.byte_size() % WORD_SIZE != 0) as u32,
                alignment: WORD_SIZE.max(slot.alignment()),
                is_dead_at_suspensions: self.coloring.has_suspensions && slot.is_dead_at_suspensions(),
                ..Default::default()
            };
            if has_use_counts {
                item.use_count = self.coloring.use_count_of_slot[slot.index() as usize];
            }
            self.items.push(item);
        }

        self.create_spill_items();

        if has_use_counts {
            for slot_index in 0..self.coloring.units_of_slot.len() {
                if let Some(units) = self.coloring.units_of_slot[slot_index] {
                    let item_index = self.item_of_spill_word[(units.first / StackColoring::UNITS_PER_WORD) as usize] as usize;
                    self.items[item_index].use_count += self.coloring.use_count_of_slot[slot_index];
                }
            }
        }

        for slot_index in Self::slots_live_at(&self.coloring.spill_slots_live_across_suspensions) {
            if let Some(units) = self.coloring.units_of_slot[slot_index] {
                let item_index = self.item_of_spill_word[(units.first / StackColoring::UNITS_PER_WORD) as usize] as usize;
                self.items[item_index].is_dead_at_suspensions = false;
            }
        }

        let code = &*self.code;
        self.slots_with_fixed_offsets.sort_by(|a, b| code.stack_slot(*b).offset_from_fp().cmp(&code.stack_slot(*a).offset_from_fp()));
        self.check_offsets_are_representable();
    }

    fn create_spill_items(&mut self) {
        let number_of_spill_words = self.coloring.number_of_words();
        let mut joins_next_word = BitVector::new(number_of_spill_words as usize);
        for units in self.coloring.units_of_slot.iter().flatten() {
            assert!(units.first <= units.last && units.last < self.coloring.number_of_units);
            for word in units.first / StackColoring::UNITS_PER_WORD..units.last / StackColoring::UNITS_PER_WORD {
                joins_next_word.quick_set(word as usize);
            }
        }

        self.item_of_spill_word = vec![0; number_of_spill_words as usize];
        let mut word = 0u32;
        while word < number_of_spill_words {
            let mut last_word = word;
            while joins_next_word.quick_get(last_word as usize) {
                last_word += 1;
            }
            let number_of_words = last_word - word + 1;
            let item = FrameItem {
                first_spill_word: word,
                number_of_words,
                alignment: if number_of_words > 1 { STACK_ALIGNMENT_BYTES } else { WORD_SIZE },
                is_dead_at_suspensions: self.coloring.has_suspensions,
                ..Default::default()
            };
            assert!(number_of_words == 1 || word % 2 == 0);
            while word <= last_word {
                self.item_of_spill_word[word as usize] = self.items.len() as u32;
                word += 1;
            }
            self.items.push(item);
        }
    }

    fn check_offsets_are_representable(&self) {
        let mut bytes = self.bytes_of_saves as u64 + self.code.call_arg_area_size_in_bytes() as u64 + STACK_ALIGNMENT_BYTES as u64;
        if let Some(&last) = self.slots_with_fixed_offsets.last() {
            bytes += (-self.code.stack_slot(last).offset_from_fp()) as u64;
        }
        for item in &self.items {
            bytes += WORD_SIZE as u64 * item.number_of_words as u64 + WORD_SIZE as u64;
        }
        assert!(bytes <= i32::MAX as u64);
    }

    fn compute_item_bytes_bound(&self) -> u32 {
        let mut bytes = 0;
        for item in &self.items {
            bytes += WORD_SIZE * item.number_of_words + if item.alignment > WORD_SIZE { WORD_SIZE } else { 0 };
        }
        bytes
    }

    fn compute_frame_size_bound(&self) -> u32 {
        let mut bytes = round_up_to_stack_alignment(self.bytes_of_saves) + self.compute_item_bytes_bound() + self.code.call_arg_area_size_in_bytes();
        if let Some(&last) = self.slots_with_fixed_offsets.last() {
            bytes += round_up_to_stack_alignment(self.bytes_below_frame_pointer(last));
        }
        round_up_to_stack_alignment(bytes)
    }

    fn can_place_slots_above_frame_record(&self) -> bool {
        is_arm64()
            && self.code.policy().frame.may_place_slots_above_frame_record
            && self.code.call_arg_area_size_in_bytes() == 0
            && !self.placement.addresses_incoming_arguments_in_frame
            && self.slots_with_fixed_offsets.is_empty()
            && round_up_to_stack_alignment(self.compute_item_bytes_bound()) <= MAX_BYTES_ABOVE_FRAME_RECORD
            && round_up_to_stack_alignment(self.bytes_of_saves) <= MAX_BYTES_BELOW_FRAME_RECORD
    }

    fn are_all_saves_gprs(&self) -> bool {
        self.code.callee_save_registers().number_of_set_fprs() == 0
    }

    fn are_saves_on_top(&self) -> bool {
        self.layout.slot_area == SlotArea::BelowFrameRecord && self.layout.callee_save_form != CalleeSaveForm::PushedAtFrameBottom
    }

    fn choose_callee_save_form(&mut self) {
        if self.can_place_slots_above_frame_record() {
            self.layout.slot_area = SlotArea::AboveFrameRecord;
            if self.bytes_of_saves != 0 {
                self.layout.callee_save_form = CalleeSaveForm::PushedBelowFrameRecord;
            }
            return;
        }

        if !is_x86_64()
            || self.bytes_of_saves == 0
            || !self.are_all_saves_gprs()
            || self.bytes_of_saves != self.code.callee_save_register_at_offset_list().register_count() as u32 * WORD_SIZE
        {
            return;
        }

        let can_push_at_frame_bottom = self.code.policy().frame.may_push_callee_saves
            && self.code.call_arg_area_size_in_bytes() == 0
            && self.slots_with_fixed_offsets.is_empty()
            && self.compute_frame_size_bound() <= MAX_FRAME_SIZE_WITH_PUSHED_REGISTERS;
        self.layout.callee_save_form =
            if can_push_at_frame_bottom { CalleeSaveForm::PushedAtFrameBottom } else { CalleeSaveForm::PushedBelowFrameRecord };
    }

    fn is_moved_at_frame_sites(&self, item_index: usize) -> bool {
        self.number_of_frame_sites_moving[item_index] != 0
    }

    fn find_word_item(&self, stack_arg: &Arg) -> Option<u32> {
        let slot = self.code.stack_slot(stack_arg.stack_slot());
        if !slot.is_spill() || slot.byte_size() != WORD_SIZE || stack_arg.offset() != 0 {
            return None;
        }
        let units = self.coloring.units_of_slot[slot.index() as usize]?;
        let item_index = self.item_of_spill_word[(units.first / StackColoring::UNITS_PER_WORD) as usize];
        if self.items[item_index as usize].number_of_words != 1 {
            return None;
        }
        Some(item_index)
    }

    fn may_push_and_pop(&self) -> bool {
        is_x86_64()
            && self.code.policy().frame.may_push_spills_at_frame_setup
            && self.code.call_arg_area_size_in_bytes() == 0
            && self.slots_with_fixed_offsets.is_empty()
            && self.compute_frame_size_bound() <= MAX_FRAME_SIZE_WITH_PUSHED_REGISTERS
    }

    fn find_moves_at_frame_sites(&mut self) {
        self.number_of_frame_sites_moving = vec![0; self.items.len()];
        if !is_x86_64() {
            return;
        }

        let may_push_and_pop = self.may_push_and_pop();
        let mut sites = Vec::new();
        for setup in &self.placement.setups {
            let mut site = FrameSite { block: setup.block, inst_index: setup.inst_index, is_setup: true, dead_register: None, moves: Vec::new() };
            if may_push_and_pop {
                self.find_stores_behind_setup(&mut site);
            }
            sites.push(site);
        }
        for b in self.code.blocks() {
            for inst_index in 0..self.code.block(b).size() {
                if self.code.block(b).at(inst_index).kind.opcode != Opcode::LeaveFrame {
                    continue;
                }
                let mut site = FrameSite { block: b, inst_index: inst_index as u32, is_setup: false, dead_register: None, moves: Vec::new() };
                if let Some(dead_register) = register_dead_behind_frame_teardown(self.code, b, inst_index) {
                    site.dead_register = Some(dead_register.into());
                }
                if may_push_and_pop {
                    self.find_reloads_in_front_of_teardown(&mut site);
                }
                sites.push(site);
            }
        }
        for site in &sites {
            self.has_moves_at_frame_sites |= !site.moves.is_empty();
            for mv in &site.moves {
                self.number_of_frame_sites_moving[mv.item_index as usize] += 1;
            }
        }
        self.frame_sites = sites;
    }

    fn find_stores_behind_setup(&self, site: &mut FrameSite) {
        let block = self.code.block(site.block);
        let enter_frame = block.at(site.inst_index as usize);
        assert!(enter_frame.kind.opcode == Opcode::EnterFrame);

        let number_of_registers = (NUMBER_OF_GPRS + NUMBER_OF_FPRS) as usize;
        let mut value_at_setup_in: Vec<Reg> = (0..number_of_registers).map(|i| Reg::from_index(i as u32)).collect();
        value_at_setup_in[Reg::from(STACK_POINTER_REGISTER).index() as usize] = Reg::default();
        value_at_setup_in[Reg::from(FRAME_POINTER_REGISTER).index() as usize] = Reg::default();
        for i in 1..=EnterFrameCustom::number_of_scratch_registers(enter_frame) {
            if enter_frame.args[i].is_gpr() {
                value_at_setup_in[enter_frame.args[i].reg().index() as usize] = Reg::default();
            }
        }

        let end_index = block.size().min(site.inst_index as usize + 1 + MAX_INSTS_SCANNED_FOR_SPILLS_AT_FRAME_SETUP as usize);
        let mut index = site.inst_index as usize + 1;
        while index < end_index && (site.moves.len() as u32) < MAX_REGISTERS_PUSHED_AT_FRAME_SETUP {
            let inst = block.at(index);
            let is_move = inst.kind.opcode == Opcode::Move && inst.args.len() == 2 && inst.args[0].is_gpr();
            if is_move && inst.args[1].is_gpr() {
                value_at_setup_in[inst.args[1].reg().index() as usize] = value_at_setup_in[inst.args[0].reg().index() as usize];
                index += 1;
                continue;
            }
            if is_move && inst.args[1].is_stack() {
                let source = value_at_setup_in[inst.args[0].reg().index() as usize];
                let item_index = self.find_word_item(&inst.args[1]);
                let is_stored_twice = item_index.is_some_and(|item_index| site.moves.iter().any(|mv| mv.item_index == item_index));
                let Some(item_index) = item_index else {
                    return;
                };
                if !source.is_set() || is_stored_twice {
                    return;
                }
                site.moves.push(MoveAtFrameSite { item_index, reg: source, inst_index: index as u32 });
                index += 1;
                continue;
            }
            if inst.kind.opcode == Opcode::Patch || inst.kind.opcode == Opcode::LeaveFrame || inst.is_terminal() {
                return;
            }
            if inst.args.iter().any(|arg| arg.is_stack() || arg.is_call_arg()) {
                return;
            }
            inst.for_each_tmp_ref(|tmp, role, _, _| {
                if is_any_def(role) && tmp.is_gpr() {
                    value_at_setup_in[tmp.reg().index() as usize] = Reg::default();
                }
            });
            index += 1;
        }
    }

    fn find_reloads_in_front_of_teardown(&self, site: &mut FrameSite) {
        let block = self.code.block(site.block);
        let mut named_registers = 0u64;
        block.at(site.inst_index as usize).for_each_tmp_fast_ref(|tmp| {
            named_registers |= 1u64 << tmp.reg().index();
        });
        let first_index = if site.inst_index > MAX_INSTS_SCANNED_FOR_SPILLS_AT_FRAME_SETUP {
            site.inst_index - MAX_INSTS_SCANNED_FOR_SPILLS_AT_FRAME_SETUP
        } else {
            0
        };
        let mut index = site.inst_index;
        while index > first_index && (site.moves.len() as u32) < MAX_REGISTERS_PUSHED_AT_FRAME_SETUP {
            index -= 1;
            let inst = block.at(index as usize);
            if inst.kind.opcode == Opcode::Patch || inst.kind.opcode == Opcode::EnterFrame || inst.kind.opcode == Opcode::LeaveFrame {
                return;
            }
            let is_reload = inst.kind.opcode == Opcode::Move && inst.args.len() == 2 && inst.args[0].is_stack() && inst.args[1].is_gpr();
            if is_reload {
                let destination = inst.args[1].reg();
                let item_index = self.find_word_item(&inst.args[0]);
                let is_reloaded_twice = item_index.is_some_and(|item_index| site.moves.iter().any(|mv| mv.item_index == item_index));
                if let Some(item_index) = item_index {
                    if !is_reloaded_twice && named_registers & (1u64 << destination.index()) == 0 {
                        site.moves.push(MoveAtFrameSite { item_index, reg: destination, inst_index: index });
                        named_registers |= 1u64 << destination.index();
                        continue;
                    }
                }
            }
            let mut writes_frame = false;
            inst.for_each_arg_ref(|arg, role, _, _| {
                writes_frame |= (arg.is_stack() || arg.is_call_arg()) && (is_any_def(role) || role == Role::UseAddr);
            });
            if writes_frame {
                return;
            }
            inst.for_each_tmp_fast_ref(|tmp| {
                named_registers |= 1u64 << tmp.reg().index();
            });
        }
    }

    fn compute_item_order(&self) -> Vec<u32> {
        let mut order: Vec<u32> = Vec::with_capacity(self.items.len());
        let mut number_of_words = 0u32;
        for item_index in 0..self.items.len() {
            if self.is_moved_at_frame_sites(item_index) {
                continue;
            }
            order.push(item_index as u32);
            number_of_words += self.items[item_index].number_of_words;
        }

        let policy = &self.code.policy().frame;
        let words_near_frame_pointer = if self.layout.has_frame_record { words_within_reach(self.cursor) } else { 0 };
        if !is_x86_64() || !policy.orders_slots_by_use || self.coloring.use_count_of_slot.is_empty() || number_of_words <= words_near_frame_pointer {
            return order;
        }

        let items = &self.items;
        order.sort_by(|&a, &b| {
            let left = items[a as usize].use_count as u64 * items[b as usize].number_of_words as u64;
            let right = items[b as usize].use_count as u64 * items[a as usize].number_of_words as u64;
            right.cmp(&left)
        });

        let mut words_near_stack_pointer = 0;
        if policy.prefers_stack_pointer_addresses || !self.layout.has_frame_record {
            let mut bytes_below_items = self.code.call_arg_area_size_in_bytes();
            if self.layout.callee_save_form == CalleeSaveForm::PushedAtFrameBottom {
                bytes_below_items += self.bytes_of_saves;
            }
            words_near_stack_pointer = words_within_reach(bytes_below_items);
        }

        let find_end_of_group = |begin: usize, mut capacity_in_words: u32| {
            let mut end = begin;
            while end < order.len() && items[order[end] as usize].number_of_words <= capacity_in_words {
                capacity_in_words -= items[order[end] as usize].number_of_words;
                end += 1;
            }
            end
        };
        let end_of_top_group = find_end_of_group(0, words_near_frame_pointer);
        let end_of_bottom_group = find_end_of_group(end_of_top_group, words_near_stack_pointer);

        let mut order_in_frame = Vec::with_capacity(order.len());
        order_in_frame.extend_from_slice(&order[..end_of_top_group]);
        order_in_frame.extend_from_slice(&order[end_of_bottom_group..]);
        order_in_frame.extend_from_slice(&order[end_of_top_group..end_of_bottom_group]);
        order_in_frame
    }

    fn place(&mut self, item_index: usize) {
        let item = self.items[item_index];
        let size = WORD_SIZE * item.number_of_words;
        self.cursor = round_up_to_multiple_of(item.alignment as u64, (self.cursor + size - self.bytes_of_area_above_frame_pointer) as u64) as u32
            + self.bytes_of_area_above_frame_pointer;
        for &slot in &self.slots_with_fixed_offsets {
            let slot_end = self.bytes_below_frame_pointer(slot);
            let slot_begin = slot_end - self.code.stack_slot(slot).byte_size();
            if ranges_overlap(slot_begin, slot_end, self.cursor - size, self.cursor) {
                self.cursor = round_up_to_multiple_of(item.alignment as u64, (slot_end + size) as u64) as u32;
            }
        }
        self.items[item_index].bytes_below_area_top = self.cursor;
    }

    fn place_items(&mut self) {
        self.cursor = if self.are_saves_on_top() { self.bytes_of_saves } else { 0 };
        let mut items_moved_at_frame_sites: Vec<u32> = Vec::new();
        for site in &self.frame_sites {
            for mv in &site.moves {
                if !items_moved_at_frame_sites.contains(&mv.item_index) {
                    items_moved_at_frame_sites.push(mv.item_index);
                }
            }
        }
        let moving = &self.number_of_frame_sites_moving;
        items_moved_at_frame_sites.sort_by(|&a, &b| moving[b as usize].cmp(&moving[a as usize]));
        for item_index in items_moved_at_frame_sites {
            self.place(item_index as usize);
        }
        let mut order = self.compute_item_order();
        let (mut kept, dead): (Vec<u32>, Vec<u32>) = order.drain(..).partition(|&item_index| !self.items[item_index as usize].is_dead_at_suspensions);
        self.order_by_first_suspension_that_keeps(&mut kept);
        for &item_index in &kept {
            self.place(item_index as usize);
        }
        if !dead.is_empty() {
            self.cursor = round_up_to_stack_alignment(self.cursor);
        }
        self.bytes_kept_at_suspensions = self.cursor;
        for &item_index in &dead {
            self.place(item_index as usize);
        }
    }

    fn order_by_first_suspension_that_keeps(&self, item_indexes: &mut [u32]) {
        if self.coloring.spill_slots_live_across_each_suspension.is_empty() || item_indexes.len() < 2 {
            return;
        }

        const KEPT_BY_NONE: u32 = u32::MAX;
        let mut first_suspension_of_item = vec![KEPT_BY_NONE; self.items.len()];
        for &item_index in item_indexes.iter() {
            if self.items[item_index as usize].locked_slot.is_some() {
                first_suspension_of_item[item_index as usize] = 0;
            }
        }
        let mut number_of_suspensions = 0u32;
        let mut slots_kept_earlier = BitVector::new(self.code.stack_slots().len());
        let code = &*self.code;
        for b in code.blocks() {
            for inst in &code.block(b).insts {
                if inst.kind.opcode != Opcode::Patch || !inst.origin.is_set() || !code.proc().is_suspension(inst.origin) {
                    continue;
                }
                let Some(live_slots) = self.coloring.spill_slots_live_across_each_suspension.get(&inst.origin) else {
                    continue;
                };
                number_of_suspensions += 1;
                let mut slots_kept_first_here = BitVector::new(code.stack_slots().len());
                for slot_index in Self::slots_live_at(live_slots) {
                    slots_kept_first_here.set(slot_index);
                }
                slots_kept_first_here.exclude(&slots_kept_earlier);
                if slots_kept_first_here.is_empty() {
                    continue;
                }
                slots_kept_earlier.merge(&slots_kept_first_here);
                for slot_index in slots_kept_first_here.iter() {
                    if let Some(units) = self.coloring.units_of_slot[slot_index] {
                        let item_index = self.item_of_spill_word[(units.first / StackColoring::UNITS_PER_WORD) as usize] as usize;
                        let first = &mut first_suspension_of_item[item_index];
                        *first = (*first).min(number_of_suspensions);
                    }
                }
            }
        }

        let mut words_left_within_reach = if is_x86_64() && self.layout.has_frame_record { words_within_reach(self.cursor) } else { u32::MAX };
        let mut number_of_items_within_reach = 0usize;
        while number_of_items_within_reach < item_indexes.len()
            && self.items[item_indexes[number_of_items_within_reach] as usize].number_of_words <= words_left_within_reach
        {
            words_left_within_reach -= self.items[item_indexes[number_of_items_within_reach] as usize].number_of_words;
            number_of_items_within_reach += 1;
        }
        let key = |item_index: &u32| first_suspension_of_item[*item_index as usize];
        item_indexes[..number_of_items_within_reach].sort_by_key(key);
        item_indexes[number_of_items_within_reach..].sort_by_key(key);
    }

    fn assign_offsets(&mut self) {
        let call_arg_area_size = self.code.call_arg_area_size_in_bytes();
        let places_slots_above = self.layout.slot_area == SlotArea::AboveFrameRecord;
        let pushes_before_stack_check = self.layout.callee_save_form == CalleeSaveForm::PushedAtFrameBottom || self.has_moves_at_frame_sites;

        let frame_size;
        let mut area_top = self.bytes_of_area_above_frame_pointer as isize;
        let save_slot_offset;
        if places_slots_above {
            let above = round_up_to_stack_alignment(self.cursor);
            let below = round_up_to_stack_alignment(self.bytes_of_saves);
            assert!(above <= MAX_BYTES_ABOVE_FRAME_RECORD && below <= MAX_BYTES_BELOW_FRAME_RECORD);
            self.layout.bytes_above_frame_record = above;
            frame_size = above + below;
            area_top = (CALLER_FRAME_AND_PC_SIZE + above) as isize;
            save_slot_offset = -(below as isize);
        } else if self.layout.callee_save_form == CalleeSaveForm::PushedAtFrameBottom {
            frame_size = self.bytes_below_frame_pointer_of(self.cursor + self.bytes_of_saves);
            save_slot_offset = -(frame_size as isize);
        } else {
            let mut bytes_of_slots = self.cursor;
            if let Some(&last) = self.slots_with_fixed_offsets.last() {
                bytes_of_slots = bytes_of_slots.max(self.bytes_below_frame_pointer(last));
            }
            frame_size = self.bytes_below_frame_pointer_of(bytes_of_slots + call_arg_area_size);
            save_slot_offset = area_top - self.bytes_of_saves as isize;
            if self.layout.has_frame_record {
                self.layout.bytes_dead_at_suspensions =
                    frame_size - if self.slots_with_fixed_offsets.is_empty() { self.bytes_kept_at_suspensions } else { bytes_of_slots };
            }
        }

        let set_offset = |code: &mut Code, slot: StackSlotId, bytes_below_area_top: u32| {
            let offset = area_top - bytes_below_area_top as isize;
            assert!(offset % code.stack_slot(slot).alignment() as isize == 0);
            code.stack_slot_mut(slot).set_offset_from_fp(offset);
        };

        for item in &self.items {
            if let Some(slot) = item.locked_slot {
                set_offset(self.code, slot, item.bytes_below_area_top);
            }
        }
        for slot_index in 0..self.code.stack_slots().len() {
            let Some(units) = self.coloring.units_of_slot[slot_index] else {
                continue;
            };
            let item = self.items[self.item_of_spill_word[(units.first / StackColoring::UNITS_PER_WORD) as usize] as usize];
            let item_end = WORD_SIZE * (item.first_spill_word + item.number_of_words);
            let slot_end = StackColoring::BYTES_PER_UNIT * (units.last + 1);
            let slot = self.code.stack_slots()[slot_index].id();
            set_offset(self.code, slot, item.bytes_below_area_top - (item_end - slot_end));
        }
        if let Some(save_slot) = self.code.callee_save_stack_slot() {
            assert!(save_slot_offset % WORD_SIZE as isize == 0);
            assert!(!self.are_saves_on_top() || save_slot_offset == area_top - self.code.stack_slot(save_slot).byte_size() as isize);
            self.code.stack_slot_mut(save_slot).set_offset_from_fp(save_slot_offset);
        }
        self.code.set_frame_size(frame_size);

        assert!(call_arg_area_size == 0 || (!pushes_before_stack_check && !places_slots_above));
        assert!(!pushes_before_stack_check || frame_size <= MAX_FRAME_SIZE_WITH_PUSHED_REGISTERS);
        assert!(
            frame_size <= self.code.policy().frame.max_bytes_allocated_before_stack_check
                || (self.layout.coverage != FrameCoverage::SomePaths && self.layout.coverage != FrameCoverage::EveryPathNeedsFrame)
        );
    }

    fn number_of_words_allocated(&self) -> u32 {
        self.code.frame_size() / WORD_SIZE + !self.layout.has_frame_record as u32
    }

    fn word_of(&self, site: &FrameSite, mv: &MoveAtFrameSite) -> u32 {
        let number_of_words = self.number_of_words_allocated();
        let word_from_top = self.items[mv.item_index as usize].bytes_below_area_top / WORD_SIZE - 1;
        assert!(word_from_top < number_of_words);
        if site.is_setup {
            word_from_top
        } else {
            number_of_words - 1 - word_from_top
        }
    }

    fn choose_words(&self, site: &FrameSite) -> WordsAtFrameSite {
        let has_frame_record = self.layout.has_frame_record;
        let number_of_words = self.number_of_words_allocated();
        let number_of_saves = self.bytes_of_saves / WORD_SIZE;
        let words_of_saves_on_top = if self.layout.callee_save_form == CalleeSaveForm::PushedBelowFrameRecord { number_of_saves } else { 0 };
        let words_of_saves_at_bottom = if self.layout.callee_save_form == CalleeSaveForm::PushedAtFrameBottom { number_of_saves } else { 0 };
        let first_word = if site.is_setup { words_of_saves_on_top } else { words_of_saves_at_bottom };
        let end_word = number_of_words - if site.is_setup { words_of_saves_at_bottom } else { words_of_saves_on_top };

        let bytes_of_push_or_pop = |reg: Option<Reg>| -> i32 {
            if !is_x86_64() {
                return 0;
            }
            match reg {
                Some(reg) if reg.gpr() >= crate::reg::x86::R8 => 2,
                _ => 1,
            }
        };
        let bytes_of_stretch = |words: u32| -> i32 {
            if words == 0 {
                return 0;
            }
            if words == 1 && site.is_setup {
                return 1;
            }
            if words == 1 && site.dead_register.is_some() {
                return bytes_of_push_or_pop(site.dead_register);
            }
            if words * WORD_SIZE <= i8::MAX as u32 {
                4
            } else {
                7
            }
        };
        let bytes_of_move = |word: u32| -> i32 {
            const BYTES_WITHOUT_ADDRESS: i32 = 3;
            let word_from_top = if site.is_setup { word } else { number_of_words - 1 - word };
            BYTES_WITHOUT_ADDRESS + self.bytes_of_address_in_frame(-((WORD_SIZE * (word_from_top + has_frame_record as u32)) as isize))
        };
        const BYTES_OF_RECORD_SETUP: i32 = 4;
        const BYTES_OF_RECORD_TEARDOWN: i32 = 1;
        let bytes_for_record = if !has_frame_record {
            0
        } else if site.is_setup {
            BYTES_OF_RECORD_SETUP
        } else {
            BYTES_OF_RECORD_TEARDOWN
        };
        let releases_for_nothing = has_frame_record && !site.is_setup;

        let mut best = WordsAtFrameSite {
            words: 0,
            bytes: bytes_for_record + if releases_for_nothing { 0 } else { bytes_of_stretch(end_word - first_word) },
        };
        if site.moves.is_empty() {
            return best;
        }

        assert!(number_of_words < 64);
        let mut candidates = 0u64;
        let mut register_of_word = [None; 64];
        for mv in &site.moves {
            let word = self.word_of(site, mv);
            assert!(word >= first_word && word < end_word);
            candidates |= 1u64 << word;
            register_of_word[word as usize] = Some(mv.reg);
        }
        let mut words_at_the_ends = 0u64;
        let mut word = first_word;
        while word < end_word && (candidates >> word) & 1 != 0 {
            words_at_the_ends |= 1u64 << word;
            word += 1;
        }
        let mut word = end_word;
        while word > first_word && (candidates >> (word - 1)) & 1 != 0 {
            word -= 1;
            words_at_the_ends |= 1u64 << word;
        }

        let stretches_with_moves_alone = (!releases_for_nothing && end_word > first_word) as u32;
        for words in [candidates, words_at_the_ends] {
            if words == 0 {
                continue;
            }
            let mut bytes = bytes_for_record;
            let mut number_of_stretches = 0u32;
            let mut words_in_stretch = 0u32;
            for word in first_word..end_word {
                if (words >> word) & 1 == 0 {
                    if words_in_stretch == 0 {
                        number_of_stretches += 1;
                    }
                    words_in_stretch += 1;
                    continue;
                }
                bytes += bytes_of_stretch(words_in_stretch) + bytes_of_push_or_pop(register_of_word[word as usize]) - bytes_of_move(word);
                words_in_stretch = 0;
            }
            bytes += bytes_of_stretch(words_in_stretch);
            if bytes < best.bytes && number_of_stretches <= stretches_with_moves_alone {
                best = WordsAtFrameSite { words, bytes };
            }
        }
        best
    }

    fn rewrite_frame_sites(&mut self) {
        if !self.has_moves_at_frame_sites {
            return;
        }

        let mut changed_blocks: Vec<BlockId> = Vec::new();
        let sites = std::mem::take(&mut self.frame_sites);
        for site in &sites {
            let words = self.choose_words(site).words;
            if words == 0 {
                continue;
            }

            let inst = self.code.block(site.block).at(site.inst_index as usize).clone();
            let mut operands = inst.args.clone();
            for mv in &site.moves {
                let word = self.word_of(site, mv);
                if (words >> word) & 1 == 0 {
                    continue;
                }
                operands.push(Arg::from(Tmp::from(mv.reg)));
                operands.push(Arg::imm(word as i64));
                *self.code.block_mut(site.block).at_mut(mv.inst_index as usize) = Inst::default();
                if site.is_setup {
                    self.layout.number_of_spills_pushed_at_frame_setup += 1;
                } else {
                    self.layout.number_of_reloads_popped_at_frame_teardown += 1;
                }
            }
            *self.code.block_mut(site.block).at_mut(site.inst_index as usize) = Inst::with_vec(inst.kind.opcode, inst.origin, operands);
            if !changed_blocks.contains(&site.block) {
                changed_blocks.push(site.block);
            }
        }
        self.frame_sites = sites;
        for block in changed_blocks {
            self.code.block_mut(block).insts.retain(|inst| inst.is_set());
        }
    }
}

pub fn plan_frame(code: &mut Code, coloring: &StackColoring, placement: &FramePlacement) {
    code.set_last_phase_name("planFrame");
    debug_assert!(code.policy().frame.emits_frame && !code.stack_is_allocated());
    FramePlanner::new(code, coloring, placement).run();
}
