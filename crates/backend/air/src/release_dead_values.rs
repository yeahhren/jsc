// Ported from JavaScriptCore b3/air/AirReleaseDeadValues.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_any_def, is_any_use, Arg, Role};
use crate::basic_block::BlockId;
use crate::cfg::{blocks_in_post_order, BitVector};
use crate::code::Code;
use crate::dominators::{DominatorTreeChildOrder, Dominators};
use crate::inst::Inst;
use crate::insertion_set::InsertionSet;
use crate::opcode::Opcode;
use crate::reg::{Reg, RegisterSet, FRAME_POINTER_REGISTER, IGNORE_VECTORS, STACK_POINTER_REGISTER};
use crate::stack_coloring::{StackColoring, UnitRange};
use crate::stack_slot::StackSlotId;
use crate::tmp::Tmp;
use crate::width::Width;

const NO_PLACE: u32 = u32::MAX;
const NOT_WATCHED: u32 = u32::MAX;
const WORD_BYTES: i64 = 8;

struct Hint {
    block_index: u32,
    inst_index: u32,
    places: BitVector,
    is_call: bool,
    named: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Write {
    inst_index: u32,
    place: u32,
    source: u32,
}

#[derive(Clone, Copy)]
struct Join {
    block: u32,
    place: u32,
}

#[derive(Default)]
struct Lists {
    first: Vec<u32>,
    members: Vec<u32>,
}

impl Lists {
    fn of(&self, key: u32) -> &[u32] {
        &self.members[self.first[key as usize] as usize..self.first[key as usize + 1] as usize]
    }

    fn fill<T>(&mut self, count: u32, pairs: &[T], key_of: impl Fn(&T) -> u32, member_of: impl Fn(&T) -> u32) {
        self.first = vec![0; count as usize + 1];
        for pair in pairs {
            self.first[key_of(pair) as usize + 1] += 1;
        }
        for key in 0..count as usize {
            self.first[key + 1] += self.first[key];
        }
        self.members = vec![0; pairs.len()];
        let mut next = self.first.clone();
        for pair in pairs {
            let key = key_of(pair) as usize;
            self.members[next[key] as usize] = member_of(pair);
            next[key] += 1;
        }
    }
}

#[derive(Clone)]
struct Backward {
    live: BitVector,
    meets_collection: BitVector,
}

struct DeadValueReleaser<'a> {
    coloring: &'a StackColoring,
    registers: RegisterSet,
    slot_of_word: Vec<Option<StackSlotId>>,
    first_slot: u32,
    first_call_arg: u32,
    number_of_places: u32,
    never_cleared: BitVector,
    hints: Vec<Hint>,
    first_hint_of_block: Vec<u32>,
    writes: Vec<Write>,
    first_write_of_block: Vec<u32>,
    joins: Vec<Join>,
    joins_of_block: Lists,
    copy_sources: Lists,
    copy_destinations: Lists,
    name_in: Vec<u32>,
    former_names: Vec<(u32, u32)>,
    places_with_other_names: Vec<u32>,
    joins_are_being_filled: bool,
    hint_that_came_back_to: Vec<u32>,
    hint_that_went_on_to: Vec<u32>,
    number_of_questions: u32,
    steps: u64,
    watched_places: Vec<u32>,
    watched_index_of_place: Vec<u32>,
    every_watched_place: BitVector,
    at_tail: Vec<Option<Backward>>,
}

fn hint_of(code: &Code, inst: &Inst) -> bool {
    inst.kind.opcode == Opcode::Patch && inst.origin.is_set() && code.proc().is_stackmap(inst.origin) && code.proc().stackmap_releases_dead_values(inst.origin)
}

fn call_whose_callee_lets_go(code: &Code, inst: &Inst) -> bool {
    inst.kind.opcode == Opcode::Patch && inst.origin.is_set() && code.proc().is_patchpoint(inst.origin) && !code.proc().children_let_go_by_callee(inst.origin).is_empty()
}

fn may_collect(code: &Code, inst: &Inst) -> bool {
    if inst.kind.opcode == Opcode::ColdCCall {
        return true;
    }
    if inst.kind.opcode != Opcode::Patch || hint_of(code, inst) {
        return false;
    }
    if call_whose_callee_lets_go(code, inst) {
        return true;
    }
    !inst.origin.is_set() || !code.proc().is_stackmap(inst.origin) || !code.proc().runs_without_frame(inst.origin)
}

impl<'a> DeadValueReleaser<'a> {
    fn new(coloring: &'a StackColoring) -> Self {
        DeadValueReleaser {
            coloring,
            registers: RegisterSet::default(),
            slot_of_word: Vec::new(),
            first_slot: 0,
            first_call_arg: 0,
            number_of_places: 0,
            never_cleared: BitVector::default(),
            hints: Vec::new(),
            first_hint_of_block: Vec::new(),
            writes: Vec::new(),
            first_write_of_block: Vec::new(),
            joins: Vec::new(),
            joins_of_block: Lists::default(),
            copy_sources: Lists::default(),
            copy_destinations: Lists::default(),
            name_in: Vec::new(),
            former_names: Vec::new(),
            places_with_other_names: Vec::new(),
            joins_are_being_filled: true,
            hint_that_came_back_to: Vec::new(),
            hint_that_went_on_to: Vec::new(),
            number_of_questions: 0,
            steps: 0,
            watched_places: Vec::new(),
            watched_index_of_place: Vec::new(),
            every_watched_place: BitVector::default(),
            at_tail: Vec::new(),
        }
    }

    fn run(&mut self, code: &mut Code) {
        self.number_places(code);
        self.find_places_of_values(code);
        if !self.watched_places.is_empty() {
            self.solve_backward(code);
        }
        self.rewrite(code);
        code.proc_mut().count_by("DeadValueReleaseSteps", self.steps.min(u32::MAX as u64) as u32);
    }

    fn number_places(&mut self, code: &Code) {
        self.registers = RegisterSet::all_gprs();
        self.registers.exclude(&code.pinned_registers());
        self.registers.remove(Reg::from(FRAME_POINTER_REGISTER));
        self.registers.remove(Reg::from(STACK_POINTER_REGISTER));
        self.first_slot = Reg::max_index() + 1;
        self.first_call_arg = self.first_slot + self.coloring.number_of_words();
        self.slot_of_word = vec![None; self.coloring.number_of_words() as usize];
        self.number_of_places = self.first_call_arg + code.call_arg_area_size_in_bytes() / WORD_BYTES as u32;
        self.never_cleared = BitVector::new(self.number_of_places as usize);
        let callee_saves = RegisterSet::callee_save_registers();
        let mut never: Vec<u32> = Vec::new();
        self.registers.for_each(|reg| {
            if !callee_saves.contains(reg, IGNORE_VECTORS) {
                never.push(reg.index());
            }
        });
        for index in never {
            self.never_cleared.quick_set(index as usize);
        }
        for slot in code.stack_slots() {
            if slot.index() as usize >= self.coloring.units_of_slot.len() {
                continue;
            }
            let Some(units) = self.coloring.units_of_slot[slot.index() as usize] else {
                continue;
            };
            if let Some(place) = self.place_of(code, &Arg::stack(slot, 0)) {
                self.slot_of_word[(place - self.first_slot) as usize] = Some(slot.id());
                continue;
            }
            if slot.is_spill() {
                continue;
            }
            for word in units.first / StackColoring::UNITS_PER_WORD..=units.last / StackColoring::UNITS_PER_WORD {
                self.never_cleared.quick_set((self.first_slot + word) as usize);
            }
        }
    }

    fn units_of(&self, arg: &Arg) -> Option<UnitRange> {
        let index = arg.stack_slot().0 as usize;
        if index < self.coloring.units_of_slot.len() {
            self.coloring.units_of_slot[index]
        } else {
            None
        }
    }

    fn place_of(&self, code: &Code, arg: &Arg) -> Option<u32> {
        if arg.is_tmp() {
            let tmp = arg.tmp();
            if !tmp.is_reg() || !tmp.is_gp() || !self.registers.contains(tmp.reg(), IGNORE_VECTORS) {
                return None;
            }
            return Some(tmp.reg().index());
        }
        if arg.is_stack() {
            let units = self.units_of(arg)?;
            if !code.stack_slot(arg.stack_slot()).is_spill()
                || units.first % StackColoring::UNITS_PER_WORD != 0
                || units.last != units.first + 1
                || arg.offset() != 0
            {
                return None;
            }
            return Some(self.first_slot + units.first / StackColoring::UNITS_PER_WORD);
        }
        if arg.is_call_arg() {
            let offset = arg.offset() as i64;
            if offset < 0 || offset % WORD_BYTES != 0 || offset as u64 >= code.call_arg_area_size_in_bytes() as u64 {
                return None;
            }
            return Some(self.first_call_arg + (offset / WORD_BYTES) as u32);
        }
        None
    }

    fn for_each_word_touched_in_part(&self, code: &Code, arg: &Arg, mut func: impl FnMut(u32)) {
        if self.place_of(code, arg).is_some() {
            return;
        }
        if arg.is_call_arg() && arg.offset() >= 0 && (arg.offset() as u64) < code.call_arg_area_size_in_bytes() as u64 {
            func(self.first_call_arg + (arg.offset() as i64 / WORD_BYTES) as u32);
        }
        if !arg.is_stack() {
            return;
        }
        if let Some(units) = self.units_of(arg) {
            for word in units.first / StackColoring::UNITS_PER_WORD..=units.last / StackColoring::UNITS_PER_WORD {
                func(self.first_slot + word);
            }
        }
    }

    fn for_each_clobbered_place(&self, inst: &Inst, mut func: impl FnMut(u32)) {
        if inst.kind.opcode != Opcode::Patch {
            return;
        }
        let mut visit = |reg: Reg| {
            if self.registers.contains(reg, IGNORE_VECTORS) {
                func(reg.index());
            }
        };
        inst.extra_early_clobbered_regs().for_each(&mut visit);
        inst.extra_clobbered_regs().for_each(&mut visit);
    }

    fn for_each_write(&self, code: &Code, inst: &Inst, mut func: impl FnMut(u32, u32)) {
        if inst.kind.opcode == Opcode::Move && inst.args.len() >= 2 {
            if let Some(destination) = self.place_of(code, &inst.args[1]) {
                func(destination, self.place_of(code, &inst.args[0]).unwrap_or(NO_PLACE));
                if inst.args.len() == 3 {
                    if let Some(scratch) = self.place_of(code, &inst.args[2]) {
                        func(scratch, NO_PLACE);
                    }
                }
                return;
            }
        }
        self.for_each_clobbered_place(inst, |place| func(place, NO_PLACE));
        inst.for_each_arg_ref(|arg, role, _, _| {
            if !is_any_def(role) {
                return;
            }
            if let Some(place) = self.place_of(code, arg) {
                func(place, NO_PLACE);
            }
            self.for_each_word_touched_in_part(code, arg, |place| func(place, NO_PLACE));
        });
    }

    fn name_of_write(&self, index: usize) -> u32 {
        self.number_of_places + index as u32
    }

    fn name_of_join(&self, index: usize) -> u32 {
        self.number_of_places + self.writes.len() as u32 + index as u32
    }

    fn number_of_names(&self) -> u32 {
        self.name_of_join(self.joins.len())
    }

    fn place_of_name(&self, name: u32) -> u32 {
        if name < self.number_of_places {
            return name;
        }
        let name = (name - self.number_of_places) as usize;
        if name < self.writes.len() {
            self.writes[name].place
        } else {
            self.joins[name - self.writes.len()].place
        }
    }

    fn list_writes(&mut self, code: &Code) {
        self.first_write_of_block = vec![0; code.size() + 1];
        for block_index in 0..code.size() {
            self.first_write_of_block[block_index] = self.writes.len() as u32;
            let Some(block) = code.at(block_index) else {
                continue;
            };
            let mut writes = Vec::new();
            for (inst_index, inst) in code.block(block).insts.iter().enumerate() {
                self.for_each_write(code, inst, |place, source| writes.push(Write { inst_index: inst_index as u32, place, source }));
            }
            self.writes.extend(writes);
        }
        self.first_write_of_block[code.size()] = self.writes.len() as u32;
    }

    fn place_joins(&mut self, code: &Code, dominators: &Dominators) {
        let mut frontier_of: Vec<Vec<u32>> = vec![Vec::new(); code.size()];
        let entry = code.at(0);
        for block in code.blocks() {
            let b = code.block(block);
            if b.num_predecessors() < if Some(block) == entry { 1 } else { 2 } {
                continue;
            }
            let above = dominators.idom(block);
            for &predecessor in &b.predecessors {
                let mut runner = Some(predecessor);
                while let Some(r) = runner {
                    if Some(r) == above {
                        break;
                    }
                    let frontier = &mut frontier_of[code.block(r).index() as usize];
                    if frontier.last() == Some(&b.index()) {
                        break;
                    }
                    frontier.push(b.index());
                    runner = dominators.idom(r);
                }
            }
        }

        let mut places_and_blocks: Vec<(u32, u32)> = Vec::new();
        let mut last_block_writing = vec![u32::MAX; self.number_of_places as usize];
        for block_index in 0..code.size() {
            for write in self.first_write_of_block[block_index]..self.first_write_of_block[block_index + 1] {
                let place = self.writes[write as usize].place as usize;
                if std::mem::replace(&mut last_block_writing[place], block_index as u32) != block_index as u32 {
                    places_and_blocks.push((place as u32, block_index as u32));
                }
            }
        }
        let mut blocks_writing = Lists::default();
        blocks_writing.fill(self.number_of_places, &places_and_blocks, |pair| pair.0, |pair| pair.1);

        let mut givers: Vec<u32> = Vec::new();
        let mut place_written_in = vec![NO_PLACE; code.size()];
        let mut place_joined_at = vec![NO_PLACE; code.size()];
        for place in 0..self.number_of_places {
            for &block in blocks_writing.of(place) {
                place_written_in[block as usize] = place;
                givers.push(block);
            }
            while let Some(giver) = givers.pop() {
                for &block in &frontier_of[giver as usize] {
                    if std::mem::replace(&mut place_joined_at[block as usize], place) == place {
                        continue;
                    }
                    self.joins.push(Join { block, place });
                    if place_written_in[block as usize] != place {
                        givers.push(block);
                    }
                }
            }
        }
        let joins: Vec<u32> = (0..self.joins.len() as u32).collect();
        let all_joins = &self.joins;
        self.joins_of_block.fill(code.size() as u32, &joins, |&index| all_joins[index as usize].block, |&index| index);
    }

    fn give(&mut self, place: u32, name: u32) {
        self.former_names.push((place, self.name_in[place as usize]));
        self.name_in[place as usize] = name;
        if self.joins_are_being_filled {
            self.places_with_other_names.push(place);
        }
    }

    fn dominator_walk(code: &Code, dominators: &Dominators) -> Vec<(BlockId, bool)> {
        let events = std::cell::RefCell::new(Vec::new());
        let _ = code;
        dominators.for_all_blocks_in_dominator_tree_pre_order(
            DominatorTreeChildOrder::ReversePostOrder,
            |block| events.borrow_mut().push((block, true)),
            |block| events.borrow_mut().push((block, false)),
        );
        events.into_inner()
    }

    fn walk_with_names(&mut self, code: &Code, events: &[(BlockId, bool)], mut at_block: impl FnMut(&mut Self, &Code, BlockId)) {
        self.name_in = (0..self.number_of_places).collect();
        let mut marks: Vec<usize> = Vec::new();
        for &(block, is_pre) in events {
            if is_pre {
                marks.push(self.former_names.len());
                let block_index = code.block(block).index();
                let joins: Vec<u32> = self.joins_of_block.of(block_index).to_vec();
                for join in joins {
                    let place = self.joins[join as usize].place;
                    let name = self.name_of_join(join as usize);
                    self.give(place, name);
                }
                at_block(self, code, block);
            } else {
                let mark = marks.pop().unwrap();
                while self.former_names.len() > mark {
                    let (place, name) = self.former_names.pop().unwrap();
                    self.name_in[place as usize] = name;
                    if self.joins_are_being_filled {
                        self.places_with_other_names.push(place);
                    }
                }
            }
        }
    }

    fn name_what_places_hold(&mut self, code: &Code) {
        let dominators = Dominators::new(code);
        let events = Self::dominator_walk(code, &dominators);
        let mut copy_edges: Vec<(u32, u32)> = Vec::new();
        self.list_writes(code);
        self.place_joins(code, &dominators);
        let mut number_seen_for = vec![u32::MAX; code.size()];
        self.walk_with_names(code, &events, |this, code, block| {
            let block_index = code.block(block).index() as usize;
            for write in this.first_write_of_block[block_index]..this.first_write_of_block[block_index + 1] {
                let w = this.writes[write as usize];
                if w.source != NO_PLACE {
                    copy_edges.push((this.name_in[w.source as usize], this.name_of_write(write as usize)));
                }
                let name = this.name_of_write(write as usize);
                this.give(w.place, name);
            }
            for successor in code.block(block).successor_blocks() {
                let si = code.block(successor).index();
                let joins = this.joins_of_block.of(si);
                if joins.is_empty() {
                    continue;
                }
                let mut number_seen = std::mem::replace(&mut number_seen_for[si as usize], this.places_with_other_names.len() as u32);
                if number_seen != u32::MAX && this.places_with_other_names.len() as u32 - number_seen >= joins.len() as u32 {
                    number_seen = u32::MAX;
                }
                if number_seen == u32::MAX {
                    this.steps += joins.len() as u64;
                    for &join in joins {
                        copy_edges.push((this.name_in[this.joins[join as usize].place as usize], this.name_of_join(join as usize)));
                    }
                    continue;
                }
                this.steps += (this.places_with_other_names.len() as u32 - number_seen) as u64;
                for &place in &this.places_with_other_names[number_seen as usize..] {
                    let position = joins.partition_point(|&join| this.joins[join as usize].place < place);
                    if position < joins.len() && this.joins[joins[position] as usize].place == place {
                        copy_edges.push((this.name_in[place as usize], this.name_of_join(joins[position] as usize)));
                    }
                }
            }
        });
        self.joins_are_being_filled = false;
        self.places_with_other_names.clear();
        let number_of_names = self.number_of_names();
        self.copy_sources.fill(number_of_names, &copy_edges, |pair| pair.1, |pair| pair.0);
        self.copy_destinations.fill(number_of_names, &copy_edges, |pair| pair.0, |pair| pair.1);
        self.steps += (self.writes.len() + self.joins.len() + copy_edges.len()) as u64;

        self.hint_that_came_back_to = vec![0; number_of_names as usize];
        self.hint_that_went_on_to = vec![0; number_of_names as usize];
        self.walk_with_names(code, &events, |this, code, block| {
            let block_index = code.block(block).index() as usize;
            let mut write = this.first_write_of_block[block_index];
            let end_of_writes = this.first_write_of_block[block_index + 1];
            let mut give_names_up_to = |this: &mut Self, inst_index: u32| {
                while write < end_of_writes && this.writes[write as usize].inst_index < inst_index {
                    let place = this.writes[write as usize].place;
                    let name = this.name_of_write(write as usize);
                    this.give(place, name);
                    write += 1;
                }
            };
            for hint in this.first_hint_of_block[block_index]..this.first_hint_of_block[block_index + 1] {
                let inst_index = this.hints[hint as usize].inst_index;
                give_names_up_to(this, inst_index);
                let named = this.hints[hint as usize].named.clone();
                let mut places = std::mem::take(&mut this.hints[hint as usize].places);
                for place in named {
                    this.add_places_holding_value_of(place, &mut places);
                }
                this.hints[hint as usize].places = places;
            }
            give_names_up_to(this, u32::MAX);
        });
    }

    fn add_places_holding_value_of(&mut self, named: u32, places: &mut BitVector) {
        self.number_of_questions += 1;
        let question = self.number_of_questions;
        let mut to_go_back_from: Vec<u32> = Vec::new();
        let mut to_go_on_from: Vec<u32> = Vec::new();
        let go_back_from = |this: &mut Self, to_go_back_from: &mut Vec<u32>, name: u32| {
            if std::mem::replace(&mut this.hint_that_came_back_to[name as usize], question) != question {
                to_go_back_from.push(name);
            }
        };
        places.quick_set(named as usize);
        let start = self.name_in[named as usize];
        go_back_from(self, &mut to_go_back_from, start);
        while !to_go_back_from.is_empty() || !to_go_on_from.is_empty() {
            self.steps += 1;
            let mut go_on_from = |this: &mut Self, to_go_back_from: &mut Vec<u32>, to_go_on_from: &mut Vec<u32>, name: u32| {
                if std::mem::replace(&mut this.hint_that_went_on_to[name as usize], question) == question {
                    return;
                }
                to_go_on_from.push(name);
                let place = this.place_of_name(name);
                if this.name_in[place as usize] == name && !places.quick_set(place as usize) {
                    go_back_from(this, to_go_back_from, name);
                }
            };
            if let Some(name) = to_go_back_from.pop() {
                go_on_from(self, &mut to_go_back_from, &mut to_go_on_from, name);
                let givers: Vec<u32> = self.copy_sources.of(name).to_vec();
                for giver in givers {
                    go_back_from(self, &mut to_go_back_from, giver);
                }
                continue;
            }
            let name = to_go_on_from.pop().unwrap();
            let takers: Vec<u32> = self.copy_destinations.of(name).to_vec();
            for taker in takers {
                go_on_from(self, &mut to_go_back_from, &mut to_go_on_from, taker);
            }
        }
    }

    fn find_places_of_values(&mut self, code: &Code) {
        self.watched_index_of_place = vec![NOT_WATCHED; self.number_of_places as usize];
        self.first_hint_of_block = vec![0; code.size() + 1];
        for block_index in 0..code.size() {
            self.first_hint_of_block[block_index] = self.hints.len() as u32;
            let Some(block) = code.at(block_index) else {
                continue;
            };
            for (inst_index, inst) in code.block(block).insts.iter().enumerate() {
                let mut hint = Hint {
                    block_index: block_index as u32,
                    inst_index: inst_index as u32,
                    places: BitVector::new(self.number_of_places as usize),
                    is_call: false,
                    named: Vec::new(),
                };
                if call_whose_callee_lets_go(code, inst) {
                    hint.is_call = true;
                    let first_child = 1 + code.proc().result_count(code.proc().value_type(inst.origin));
                    for child in code.proc().children_let_go_by_callee(inst.origin) {
                        let index = first_child + child as usize;
                        if index < inst.args.len() {
                            if let Some(place) = self.place_of(code, &inst.args[index]) {
                                hint.named.push(place);
                            }
                        }
                    }
                } else if !hint_of(code, inst) {
                    continue;
                } else if inst.args.len() == 2 {
                    if let Some(place) = self.place_of(code, &inst.args[1]) {
                        hint.named.push(place);
                    }
                }
                self.hints.push(hint);
            }
        }
        self.first_hint_of_block[code.size()] = self.hints.len() as u32;
        if self.hints.is_empty() {
            return;
        }

        self.name_what_places_hold(code);
        for hint in self.hints.iter_mut() {
            hint.places.exclude(&self.never_cleared);
            for place in hint.places.iter() {
                if self.watched_index_of_place[place] != NOT_WATCHED {
                    continue;
                }
                self.watched_index_of_place[place] = self.watched_places.len() as u32;
                self.watched_places.push(place as u32);
            }
        }
    }

    fn watched_index_of(&self, code: &Code, arg: &Arg) -> Option<u32> {
        let place = self.place_of(code, arg)?;
        let index = self.watched_index_of_place[place as usize];
        if index == NOT_WATCHED {
            None
        } else {
            Some(index)
        }
    }

    fn for_each_access_of_watched_place(&self, code: &Code, inst: &Inst, mut write: impl FnMut(u32), mut read: impl FnMut(u32)) {
        self.for_each_clobbered_place(inst, |place| {
            if self.watched_index_of_place[place as usize] != NOT_WATCHED {
                write(self.watched_index_of_place[place as usize]);
            }
        });
        inst.for_each_arg_ref(|arg, role, _, width| {
            if let Some(index) = self.watched_index_of(code, arg) {
                if is_any_def(role) && (arg.is_tmp() || width == Width::W64) {
                    write(index);
                }
            }
        });
        inst.for_each_arg_ref(|arg, role, _, _| {
            if let Some(index) = self.watched_index_of(code, arg) {
                if !arg.is_tmp() && (is_any_use(role) || role == Role::UseAddr) {
                    read(index);
                }
            }
            self.for_each_word_touched_in_part(code, arg, |place| {
                if self.watched_index_of_place[place as usize] != NOT_WATCHED {
                    read(self.watched_index_of_place[place as usize]);
                }
            });
        });
        inst.for_each_tmp_ref(|tmp: Tmp, role, _, _| {
            if let Some(index) = self.watched_index_of(code, &Arg::from(tmp)) {
                if is_any_use(role) {
                    read(index);
                }
            }
        });
    }

    fn step_backward(&self, code: &Code, inst: &Inst, state: &mut Backward) {
        let mut writes: Vec<u32> = Vec::new();
        let mut reads: Vec<u32> = Vec::new();
        self.for_each_access_of_watched_place(code, inst, |index| writes.push(index), |index| reads.push(index));
        for index in writes {
            state.live.quick_clear(index as usize);
            state.meets_collection.quick_clear(index as usize);
        }
        for index in reads {
            state.live.quick_set(index as usize);
        }
        if may_collect(code, inst) {
            state.meets_collection = self.every_watched_place.clone();
        }
    }

    fn empty_state(&self) -> Backward {
        let size = self.watched_places.len();
        Backward { live: BitVector::new(size), meets_collection: BitVector::new(size) }
    }

    fn blocks_with_hints(&self) -> Vec<u32> {
        let mut result: Vec<u32> = Vec::new();
        for hint in &self.hints {
            if result.last() != Some(&hint.block_index) {
                result.push(hint.block_index);
            }
        }
        result
    }

    fn solve_backward(&mut self, code: &Code) {
        let number_of_watched = self.watched_places.len();
        self.every_watched_place = BitVector::new(number_of_watched);
        for index in 0..number_of_watched {
            self.every_watched_place.quick_set(index);
        }

        #[derive(Clone, Copy)]
        struct Effect {
            block: u32,
            index: u32,
            is_live: bool,
            is_written: bool,
            meets_collection: bool,
        }
        let mut effects: Vec<Effect> = Vec::new();
        let mut effect_of_index = vec![u32::MAX; number_of_watched];
        let mut blocks_that_may_collect = BitVector::new(code.size());
        for block in code.blocks() {
            let block_index = code.block(block).index();
            let first_effect = effects.len() as u32;
            let mut effect_of = |effects: &mut Vec<Effect>, index: u32| -> usize {
                let e = &mut effect_of_index[index as usize];
                if *e == u32::MAX || *e < first_effect {
                    *e = effects.len() as u32;
                    effects.push(Effect { block: block_index, index, is_live: false, is_written: false, meets_collection: false });
                }
                *e as usize
            };
            for inst in &code.block(block).insts {
                if may_collect(code, inst) {
                    blocks_that_may_collect.quick_set(block_index as usize);
                }
                let mut written: Vec<u32> = Vec::new();
                let mut read: Vec<u32> = Vec::new();
                self.for_each_access_of_watched_place(code, inst, |index| written.push(index), |index| read.push(index));
                for index in read {
                    let e = effect_of(&mut effects, index);
                    effects[e].is_live |= !effects[e].is_written;
                }
                for index in written {
                    let e = effect_of(&mut effects, index);
                    if !std::mem::replace(&mut effects[e].is_written, true) {
                        effects[e].meets_collection = blocks_that_may_collect.quick_get(block_index as usize);
                    }
                }
            }
        }

        self.at_tail = vec![None; code.size()];
        for block_index in self.blocks_with_hints() {
            self.at_tail[block_index as usize] = Some(self.empty_state());
        }

        let blocks_in_post_order: Vec<u32> = blocks_in_post_order(code).iter().map(|&b| code.block(b).index()).collect();

        const UNNUMBERED: u32 = u32::MAX;
        let mut least_number_from = vec![UNNUMBERED; code.size()];
        let mut number_of = vec![UNNUMBERED; code.size()];
        for (turn, &block_index) in blocks_in_post_order.iter().enumerate() {
            let number = (blocks_in_post_order.len() - turn) as u32;
            number_of[block_index as usize] = number;
            least_number_from[block_index as usize] = number;
        }
        let mut leads_to_collection = blocks_that_may_collect.clone();
        let mut changed = true;
        while changed {
            changed = false;
            self.steps += blocks_in_post_order.len() as u64;
            for &block_index in &blocks_in_post_order {
                let block = code.at(block_index as usize).unwrap();
                for successor in code.block(block).successor_blocks() {
                    let si = code.block(successor).index() as usize;
                    if least_number_from[si] < least_number_from[block_index as usize] {
                        least_number_from[block_index as usize] = least_number_from[si];
                        changed = true;
                    }
                    if leads_to_collection.quick_get(si) {
                        changed |= !leads_to_collection.quick_set(block_index as usize);
                    }
                }
            }
        }
        let mut greatest_number_touching = vec![0u32; number_of_watched];
        for effect in &effects {
            if number_of[effect.block as usize] != UNNUMBERED {
                let g = &mut greatest_number_touching[effect.index as usize];
                *g = (*g).max(number_of[effect.block as usize]);
            }
        }
        const IS_SETTLED: u32 = u32::MAX;
        let mut position_in_rounds = vec![IS_SETTLED; number_of_watched];
        let mut places_in_rounds: Vec<u32> = Vec::new();
        for hint in &self.hints {
            let mut least_number_behind = UNNUMBERED;
            let mut collection_is_behind = false;
            let block = code.at(hint.block_index as usize).unwrap();
            for successor in code.block(block).successor_blocks() {
                let si = code.block(successor).index() as usize;
                least_number_behind = least_number_behind.min(least_number_from[si]);
                collection_is_behind |= leads_to_collection.quick_get(si);
            }
            for place in hint.places.iter() {
                let index = self.watched_index_of_place[place];
                if greatest_number_touching[index as usize] < least_number_behind {
                    if collection_is_behind {
                        self.at_tail[hint.block_index as usize].as_mut().unwrap().meets_collection.quick_set(index as usize);
                    }
                    continue;
                }
                if position_in_rounds[index as usize] == IS_SETTLED {
                    position_in_rounds[index as usize] = places_in_rounds.len() as u32;
                    places_in_rounds.push(index);
                }
            }
        }

        const PLACES_AT_ONCE: u32 = 64;
        let number_of_rounds = (places_in_rounds.len() as u32).div_ceil(PLACES_AT_ONCE);
        let mut effects_of_round = Lists::default();
        let indices: Vec<u32> = (0..effects.len() as u32).filter(|&e| position_in_rounds[effects[e as usize].index as usize] != IS_SETTLED).collect();
        effects_of_round.fill(number_of_rounds, &indices, |&e| position_in_rounds[effects[e as usize].index as usize] / PLACES_AT_ONCE, |&e| e);

        #[derive(Clone, Copy, Default)]
        struct Words {
            is_live: u64,
            is_written: u64,
            meets_collection: u64,
            live_at_tail: u64,
            meets_collection_at_tail: u64,
        }
        let blocks_with_hints = self.blocks_with_hints();
        for round in 0..number_of_rounds {
            let mut words = vec![Words::default(); code.size()];
            for &index in effects_of_round.of(round) {
                let effect = effects[index as usize];
                let bit = 1u64 << (position_in_rounds[effect.index as usize] % PLACES_AT_ONCE);
                let of_block = &mut words[effect.block as usize];
                if effect.is_live {
                    of_block.is_live |= bit;
                }
                if effect.is_written {
                    of_block.is_written |= bit;
                }
                if effect.meets_collection {
                    of_block.meets_collection |= bit;
                }
            }
            let mut changed = true;
            while changed {
                changed = false;
                self.steps += blocks_in_post_order.len() as u64;
                for &block_index in &blocks_in_post_order {
                    let block = code.at(block_index as usize).unwrap();
                    let of_block = words[block_index as usize];
                    let live = (of_block.live_at_tail & !of_block.is_written) | of_block.is_live;
                    let behind_block = if blocks_that_may_collect.quick_get(block_index as usize) { !0u64 } else { of_block.meets_collection_at_tail };
                    let meets_collection = (behind_block & !of_block.is_written) | of_block.meets_collection;
                    for &predecessor in &code.block(block).predecessors {
                        let above = &mut words[code.block(predecessor).index() as usize];
                        changed |= (live & !above.live_at_tail) != 0 || (meets_collection & !above.meets_collection_at_tail) != 0;
                        above.live_at_tail |= live;
                        above.meets_collection_at_tail |= meets_collection;
                    }
                }
            }
            let end = PLACES_AT_ONCE.min(places_in_rounds.len() as u32 - round * PLACES_AT_ONCE);
            for &block_index in &blocks_with_hints {
                let of_block = words[block_index as usize];
                let at_tail = self.at_tail[block_index as usize].as_mut().unwrap();
                for bit in 0..end {
                    let index = places_in_rounds[(round * PLACES_AT_ONCE + bit) as usize] as usize;
                    if (of_block.live_at_tail >> bit) & 1 != 0 {
                        at_tail.live.quick_set(index);
                    }
                    if (of_block.meets_collection_at_tail >> bit) & 1 != 0 {
                        at_tail.meets_collection.quick_set(index);
                    }
                }
            }
        }
    }

    fn rewrite(&mut self, code: &mut Code) {
        let zero = if cfg!(target_arch = "x86_64") { Arg::imm(0) } else { Arg::zero_reg() };
        let mut first = 0;
        while first < self.hints.len() {
            let block_index = self.hints[first].block_index;
            let block = code.at(block_index as usize).unwrap();
            let mut end = first;
            while end < self.hints.len() && self.hints[end].block_index == block_index {
                end += 1;
            }
            let mut state =
                if self.watched_places.is_empty() { self.empty_state() } else { self.at_tail[block_index as usize].clone().unwrap_or_else(|| self.empty_state()) };
            let mut insertion_set = InsertionSet::new();
            let mut removed: Vec<usize> = Vec::new();
            let mut inst_index = code.block(block).size();
            for hint_index in (first..end).rev() {
                let hint_inst_index = self.hints[hint_index].inst_index as usize;
                loop {
                    inst_index -= 1;
                    if inst_index <= hint_inst_index {
                        break;
                    }
                    self.step_backward(code, code.block(block).at(inst_index), &mut state);
                }
                let is_call = self.hints[hint_index].is_call;
                let origin = code.block(block).at(inst_index).origin;
                if is_call {
                    self.step_backward(code, code.block(block).at(inst_index), &mut state);
                }
                let cleared_at = if is_call { inst_index } else { inst_index + 1 };
                let mut registers = RegisterSet::default();
                for place in self.hints[hint_index].places.iter() {
                    let place = place as u32;
                    let index = self.watched_index_of_place[place as usize] as usize;
                    if state.live.quick_get(index) || !state.meets_collection.quick_get(index) {
                        continue;
                    }
                    state.meets_collection.quick_clear(index);
                    if place >= self.first_call_arg {
                        let offset = ((place - self.first_call_arg) as i64 * WORD_BYTES) as i32;
                        insertion_set.insert(cleared_at, Inst::new(Opcode::Move, origin, &[zero.clone(), Arg::call_arg(offset)]));
                    } else if place >= self.first_slot {
                        let slot = self.slot_of_word[(place - self.first_slot) as usize].expect("no slot for word");
                        insertion_set.insert(cleared_at, Inst::new(Opcode::Move, origin, &[zero.clone(), Arg::stack(code.stack_slot(slot), 0)]));
                    } else {
                        registers.add(Reg::from_index(place), IGNORE_VECTORS);
                    }
                }
                code.proc_mut().set_registers_to_release(origin, registers);
                if !is_call || !code.proc().runs_without_frame(origin) {
                    code.proc_mut().clobber_late(origin, registers);
                }
                if is_call {
                    continue;
                }
                self.step_backward(code, code.block(block).at(inst_index), &mut state);
                if registers.is_empty() {
                    removed.push(inst_index);
                }
            }
            {
                let b = code.block_mut(block);
                for index in removed {
                    b.insts[index] = Inst::default();
                }
            }
            insertion_set.execute(code, block);
            code.block_mut(block).insts.retain(|inst| inst.is_set());
            first = end;
        }
    }
}

pub fn release_dead_values(code: &mut Code, coloring: &StackColoring) {
    code.set_last_phase_name("releaseDeadValues");
    DeadValueReleaser::new(coloring).run(code);
}
