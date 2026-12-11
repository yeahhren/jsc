// Ported from JavaScriptCore b3/air/AirCheckSpillSlots.h and AirCheckSpillSlots.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_any_def, is_any_use};
use crate::code::Code;
use crate::dominators::Dominators;
use crate::inst::Inst;
use crate::reg::Reg;
use crate::stack_slot::{StackSlotId, StackSlotKind};
use crate::tmp::Tmp;
use crate::width::bytes_for_width;

const BYTES_PER_WORD: i64 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Words {
    OfSlots,
    OfFrame,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Read,
    Write,
}

type Holder = u32;
const VALUE_OF_SLOT: Holder = 0;
const SOMETHING_ELSE: Holder = u32::MAX;

#[derive(Clone, Copy)]
struct Event {
    place: u32,
    inst_index: u32,
    holder: Holder,
    kind: Kind,
}

#[derive(Clone, Copy, Default)]
struct Write {
    block_index: u32,
    inst_index: u32,
    holder: Holder,
}

#[derive(Clone, Copy)]
struct ReadFromOutside {
    place: u32,
    holder: Holder,
    block_index: u32,
    inst_index: u32,
}

pub struct PlacesOfValues {
    words: Words,
    lowest_byte_of_frame: i64,
    number_of_words: u32,
    first_word_of_slot: Vec<u32>,
    events: Vec<Event>,
    first_event_of_block: Vec<u32>,
}

impl PlacesOfValues {
    pub fn new(code: &Code, words: Words) -> Self {
        let mut result = PlacesOfValues {
            words,
            lowest_byte_of_frame: 0,
            number_of_words: 0,
            first_word_of_slot: vec![0; code.stack_slots().len()],
            events: Vec::new(),
            first_event_of_block: Vec::with_capacity(code.size() + 1),
        };
        if words == Words::OfSlots {
            for slot in code.stack_slots() {
                result.first_word_of_slot[slot.index() as usize] = result.number_of_words;
                if slot.kind() == StackSlotKind::Spill {
                    result.number_of_words += (slot.byte_size() as i64 + BYTES_PER_WORD - 1) as u32 / BYTES_PER_WORD as u32;
                }
            }
        } else {
            let mut highest: i64 = 0;
            for slot in code.stack_slots() {
                if slot.kind() != StackSlotKind::Spill {
                    continue;
                }
                result.lowest_byte_of_frame = result.lowest_byte_of_frame.min(slot.offset_from_fp() as i64);
                highest = highest.max(slot.offset_from_fp() as i64 + slot.byte_size() as i64);
            }
            result.lowest_byte_of_frame &= !(BYTES_PER_WORD - 1);
            result.number_of_words = ((highest - result.lowest_byte_of_frame + BYTES_PER_WORD - 1) / BYTES_PER_WORD) as u32;
        }
        result
    }

    pub fn begin_block(&mut self, block_index: u32) {
        while self.first_event_of_block.len() as u32 <= block_index {
            self.first_event_of_block.push(self.events.len() as u32);
        }
    }

    pub fn add_reads_of_slots(&mut self, code: &Code, inst: &Inst, inst_index: u32) {
        self.add_stack_args(code, inst, inst_index, Kind::Read);
    }

    pub fn add_writes_of_slots(&mut self, code: &Code, inst: &Inst, inst_index: u32) {
        self.add_stack_args(code, inst, inst_index, Kind::Write);
    }

    pub fn add_change_of_value(&mut self, code: &Code, slot: StackSlotId, inst_index: u32) {
        let byte_size = code.stack_slot(slot).byte_size();
        self.add_words(code, slot, 0, byte_size, inst_index, Kind::Write, SOMETHING_ELSE);
    }

    pub fn add_read(&mut self, reg: Reg, tmp: Tmp, inst_index: u32) {
        let place = self.place_of(reg);
        self.events.push(Event { place, inst_index, holder: tmp.internal_value(), kind: Kind::Read });
    }

    pub fn add_write(&mut self, reg: Reg, tmp: Tmp, inst_index: u32) {
        let place = self.place_of(reg);
        self.events.push(Event { place, inst_index, holder: tmp.internal_value(), kind: Kind::Write });
    }

    pub fn add_clobber(&mut self, reg: Reg, inst_index: u32) {
        let place = self.place_of(reg);
        self.events.push(Event { place, inst_index, holder: SOMETHING_ELSE, kind: Kind::Write });
    }

    fn place_of(&self, reg: Reg) -> u32 {
        self.number_of_words + reg.index()
    }

    fn add_words(&mut self, code: &Code, slot: StackSlotId, first_byte: i64, number_of_bytes: u32, inst_index: u32, kind: Kind, holder: Holder) {
        let slot_ref = code.stack_slot(slot);
        if slot_ref.kind() != StackSlotKind::Spill || number_of_bytes == 0 {
            return;
        }
        let base = if self.words == Words::OfSlots {
            self.first_word_of_slot[slot_ref.index() as usize] as i64 * BYTES_PER_WORD
        } else {
            slot_ref.offset_from_fp() as i64 - self.lowest_byte_of_frame
        };
        let first = (base + first_byte) / BYTES_PER_WORD;
        let last = (base + first_byte + number_of_bytes as i64 - 1) / BYTES_PER_WORD;
        assert!(first >= 0 && last < self.number_of_words as i64);
        for word in first..=last {
            self.events.push(Event { place: word as u32, inst_index, holder, kind });
        }
    }

    fn add_stack_args(&mut self, code: &Code, inst: &Inst, inst_index: u32, kind: Kind) {
        if !inst.args.iter().any(|arg| arg.is_stack()) {
            return;
        }
        let mut pending: Vec<(StackSlotId, i64, u32)> = Vec::new();
        inst.for_each_arg_ref(|arg, role, _, width| {
            if !arg.is_stack() {
                return;
            }
            let slot_size = code.stack_slot(arg.stack_slot()).byte_size() as i64;
            if kind == Kind::Read && is_any_use(role) {
                let bytes = (bytes_for_width(width) as i64).min(slot_size - arg.offset() as i64);
                pending.push((arg.stack_slot(), arg.offset() as i64, bytes.max(0) as u32));
            }
            if kind == Kind::Write && is_any_def(role) {
                pending.push((arg.stack_slot(), 0, slot_size as u32));
            }
        });
        for (slot, first, bytes) in pending {
            self.add_words(code, slot, first, bytes, inst_index, kind, VALUE_OF_SLOT);
        }
    }

    fn fail(&self, code: &mut Code, where_: &str, read: ReadFromOutside, other_write: Option<Write>, path: &[u32]) {
        let is_register = read.place >= self.number_of_words;
        let mut out = format!("{where_}: ");
        if is_register {
            out += &format!(
                "{:?} is read for {:?}",
                Reg::from_index(read.place - self.number_of_words),
                Tmp::tmp_for_internal_value(read.holder)
            );
        } else if self.words == Words::OfSlots {
            for slot in code.stack_slots() {
                let first = self.first_word_of_slot[slot.index() as usize];
                let words_of_slot = (slot.byte_size() as i64 + BYTES_PER_WORD - 1) as u32 / BYTES_PER_WORD as u32;
                if slot.kind() == StackSlotKind::Spill && first <= read.place && read.place < first + words_of_slot {
                    let b = (read.place - first) as i64 * BYTES_PER_WORD;
                    out += &format!("{slot}, bytes {} to {}, is read", b, b + BYTES_PER_WORD - 1);
                }
            }
        } else {
            let byte = self.lowest_byte_of_frame + read.place as i64 * BYTES_PER_WORD;
            out += &format!("the bytes {} to {} from the frame pointer, are read", byte, byte + BYTES_PER_WORD - 1);
        }
        let reader = code.block(code.at(read.block_index as usize).unwrap()).at(read.inst_index as usize);
        out += &format!(" by `{:?}` (#{}, instruction {}), ", reader, read.block_index, read.inst_index);
        if let Some(other) = other_write {
            let writer = code.block(code.at(other.block_index as usize).unwrap()).at(other.inst_index as usize);
            out += &format!("but `{:?}` (#{}, instruction {}) ", writer, other.block_index, other.inst_index);
            out += if is_register {
                "has written the register, and nothing brings the value back on the path "
            } else {
                "has changed the value it stands for, and nothing stores it on the path "
            };
        } else {
            out += "and nothing writes it on the path ";
        }
        for (i, p) in path.iter().enumerate() {
            out += &format!("{}{}", if i != 0 { " > #" } else { "#" }, p);
        }
        code.proc_mut().fail(out);
    }

    pub fn check(&mut self, code: &mut Code, where_: &str) -> bool {
        while self.first_event_of_block.len() <= code.size() {
            self.first_event_of_block.push(self.events.len() as u32);
        }

        let number_of_places = (self.number_of_words + Reg::max_index() + 1) as usize;
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Local {
            Nothing,
            ReadFromOutside,
            Written,
        }
        let mut local = vec![Local::Nothing; number_of_places];
        let mut holder_of_local = vec![VALUE_OF_SLOT; number_of_places];
        let mut inst_of_local = vec![0u32; number_of_places];
        let mut touched: Vec<u32> = Vec::new();
        let mut reads_from_outside: Vec<ReadFromOutside> = Vec::new();
        let mut last_writes: Vec<(u32, Write)> = Vec::new();

        for b in code.blocks() {
            let block_index = code.block(b).index();
            for i in self.first_event_of_block[block_index as usize]..self.first_event_of_block[block_index as usize + 1] {
                let event = self.events[i as usize];
                let place = event.place as usize;
                if local[place] == Local::Nothing {
                    touched.push(event.place);
                }
                if event.kind == Kind::Write {
                    local[place] = Local::Written;
                    holder_of_local[place] = event.holder;
                    inst_of_local[place] = event.inst_index;
                    continue;
                }
                if local[place] == Local::Written {
                    if holder_of_local[place] == event.holder {
                        continue;
                    }
                    self.fail(
                        code,
                        where_,
                        ReadFromOutside { place: event.place, holder: event.holder, block_index, inst_index: event.inst_index },
                        Some(Write { block_index, inst_index: inst_of_local[place], holder: holder_of_local[place] }),
                        &[block_index],
                    );
                    return false;
                }
                if local[place] == Local::ReadFromOutside && holder_of_local[place] == event.holder {
                    continue;
                }
                reads_from_outside.push(ReadFromOutside { place: event.place, holder: event.holder, block_index, inst_index: event.inst_index });
                local[place] = Local::ReadFromOutside;
                holder_of_local[place] = event.holder;
            }
            for &place in &touched {
                if local[place as usize] == Local::Written {
                    last_writes.push((place, Write { block_index, inst_index: inst_of_local[place as usize], holder: holder_of_local[place as usize] }));
                }
                local[place as usize] = Local::Nothing;
            }
            touched.clear();
        }

        if reads_from_outside.is_empty() {
            return true;
        }

        reads_from_outside.sort_by(|a, b| if a.place != b.place { a.place.cmp(&b.place) } else { a.holder.cmp(&b.holder) });
        last_writes.sort_by_key(|entry| entry.0);

        let n = code.size();
        let mut stamp_of_last_write = vec![0u32; n];
        let mut last_write_of = vec![Write::default(); n];
        let mut stamp_of_visit = vec![0u32; n];
        let mut follower = vec![0u32; n];
        let mut inst_of_read = vec![0u32; n];
        let mut worklist: Vec<u32> = Vec::new();
        let mut stamp_of_place = 0u32;
        let mut stamp = 0u32;
        let mut next_last_write = 0usize;
        let mut place_of_stamp: Option<u32> = None;
        let mut first_last_write_of_place = 0usize;
        let is_entered_at_one_place = code.num_entrypoints() <= 1 && code.at(0).map(|b| code.is_entrypoint(b)).unwrap_or(false);
        let mut dominators: Option<Dominators> = None;

        let mut first = 0usize;
        while first < reads_from_outside.len() {
            let place = reads_from_outside[first].place;
            let holder = reads_from_outside[first].holder;
            if place_of_stamp != Some(place) {
                place_of_stamp = Some(place);
                stamp_of_place += 1;
                while next_last_write < last_writes.len() && last_writes[next_last_write].0 < place {
                    next_last_write += 1;
                }
                first_last_write_of_place = next_last_write;
                while next_last_write < last_writes.len() && last_writes[next_last_write].0 == place {
                    let w = last_writes[next_last_write].1;
                    stamp_of_last_write[w.block_index as usize] = stamp_of_place;
                    last_write_of[w.block_index as usize] = w;
                    next_last_write += 1;
                }
            }

            if next_last_write - first_last_write_of_place == 1 && is_entered_at_one_place && last_writes[first_last_write_of_place].1.holder == holder {
                if dominators.is_none() {
                    dominators = Some(Dominators::new(code));
                }
                let doms = dominators.as_ref().unwrap();
                let block_of_write = code.at(last_writes[first_last_write_of_place].1.block_index as usize).unwrap();
                let mut end = first;
                while end < reads_from_outside.len()
                    && reads_from_outside[end].place == place
                    && reads_from_outside[end].holder == holder
                    && doms.strictly_dominates(block_of_write, code.at(reads_from_outside[end].block_index as usize).unwrap())
                {
                    end += 1;
                }
                if end == reads_from_outside.len() || reads_from_outside[end].place != place || reads_from_outside[end].holder != holder {
                    first = end;
                    continue;
                }
            }

            stamp += 1;
            worklist.clear();
            while first < reads_from_outside.len() && reads_from_outside[first].place == place && reads_from_outside[first].holder == holder {
                let block_index = reads_from_outside[first].block_index as usize;
                stamp_of_visit[block_index] = stamp;
                follower[block_index] = block_index as u32;
                inst_of_read[block_index] = reads_from_outside[first].inst_index;
                worklist.push(block_index as u32);
                first += 1;
            }

            let path_from = |follower: &[u32], mut block_index: u32| -> Vec<u32> {
                let mut path = vec![block_index];
                while follower[block_index as usize] != block_index {
                    block_index = follower[block_index as usize];
                    path.push(block_index);
                }
                path
            };

            while let Some(block_index) = worklist.pop() {
                let block = code.at(block_index as usize).unwrap();
                if Some(block) == code.at(0) || code.is_entrypoint(block) {
                    let path = path_from(&follower, block_index);
                    let last = *path.last().unwrap();
                    self.fail(code, where_, ReadFromOutside { place, holder, block_index: last, inst_index: inst_of_read[last as usize] }, None, &path);
                    return false;
                }
                let predecessors = code.block(block).predecessors.clone();
                for predecessor in predecessors {
                    let predecessor_index = code.block(predecessor).index();
                    if stamp_of_last_write[predecessor_index as usize] == stamp_of_place {
                        if last_write_of[predecessor_index as usize].holder == holder {
                            continue;
                        }
                        let mut path = path_from(&follower, block_index);
                        let block_of_read = *path.last().unwrap();
                        path.insert(0, predecessor_index);
                        self.fail(
                            code,
                            where_,
                            ReadFromOutside { place, holder, block_index: block_of_read, inst_index: inst_of_read[block_of_read as usize] },
                            Some(last_write_of[predecessor_index as usize]),
                            &path,
                        );
                        return false;
                    }
                    if stamp_of_visit[predecessor_index as usize] == stamp {
                        continue;
                    }
                    stamp_of_visit[predecessor_index as usize] = stamp;
                    follower[predecessor_index as usize] = block_index;
                    worklist.push(predecessor_index);
                }
            }
        }
        true
    }
}

pub fn check_spill_slots_are_written(code: &mut Code, words: Words, where_: &str) -> bool {
    let mut places = PlacesOfValues::new(code, words);
    for b in code.blocks() {
        places.begin_block(code.block(b).index());
        for inst_index in 0..code.block(b).size() {
            let inst = code.block(b).at(inst_index);
            places.add_reads_of_slots(code, inst, inst_index as u32);
            places.add_writes_of_slots(code, inst, inst_index as u32);
        }
    }
    places.check(code, where_)
}
