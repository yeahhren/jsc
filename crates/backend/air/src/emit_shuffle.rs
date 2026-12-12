// Ported from JavaScriptCore b3/air/AirEmitShuffle.h and AirEmitShuffle.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{Arg, ArgKind};
use crate::code::Code;
use crate::inst::{Inst, Origin};
use crate::opcode::{is_valid_form_static, Opcode};
use crate::tmp::Tmp;
use crate::width::{conservative_width, conservative_width_without_vectors, pointer_width, Bank, Width, FP, GP};
use crate::fx::HashMap;

pub fn move_for(bank: Bank, width: Width) -> Opcode {
    match width {
        Width::W32 => {
            if bank == GP {
                Opcode::Move32
            } else {
                Opcode::MoveFloat
            }
        }
        Width::W64 => {
            if bank == GP {
                Opcode::Move
            } else {
                Opcode::MoveDouble
            }
        }
        Width::W128 => {
            debug_assert!(bank == FP);
            Opcode::MoveVector
        }
        _ => unreachable!("no move for {width:?}"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ShufflePair {
    src: Arg,
    dst: Arg,
    width: Width,
}

impl ShufflePair {
    pub fn new(src: Arg, dst: Arg, width: Width) -> Self {
        ShufflePair { src, dst, width }
    }

    pub fn src(&self) -> Arg {
        self.src
    }

    pub fn dst(&self) -> Arg {
        self.dst
    }

    pub fn width(&self) -> Width {
        self.width
    }

    pub fn bank(&self) -> Bank {
        if self.src.is_memory() && self.dst.is_memory() && self.width > pointer_width() {
            return FP;
        }
        if self.src.is_gp() && self.dst.is_gp() {
            return GP;
        }
        FP
    }

    pub fn insts(&self, code: &mut Code, origin: Origin) -> Vec<Inst> {
        let features = code.target_features();
        let mv = move_for(self.bank(), self.width());
        if self.src.is_memory() && self.dst.is_memory() {
            let tmp = code.new_tmp(self.bank());
            return vec![Inst::new(mv, origin, &[self.src, self.dst, Arg::from(tmp)])];
        }
        if is_valid_form_static(features, mv, &[self.src.kind(), self.dst.kind()]) {
            return vec![Inst::new(mv, origin, &[self.src, self.dst])];
        }
        debug_assert!(self.src.is_some_imm());
        let tmp = code.new_tmp(self.bank());
        vec![
            Inst::new(Opcode::Move, origin, &[Arg::big_imm(self.src.value()), Arg::from(tmp)]),
            Inst::new(mv, origin, &[Arg::from(tmp), self.dst]),
        ]
    }
}

impl std::fmt::Display for ShufflePair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}:{:?}=>{:?}", self.width, self.src, self.dst)
    }
}

pub fn create_shuffle(origin: Origin, pairs: &[ShufflePair]) -> Inst {
    let mut args = Vec::with_capacity(pairs.len() * 3);
    for pair in pairs {
        args.push(pair.src());
        args.push(pair.dst());
        args.push(Arg::width_arg(pair.width()));
    }
    Inst::with_vec(Opcode::Shuffle, origin, args)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScratchMode {
    FreezeScratch,
    UpdateScratch,
}

fn find_possible_scratch_with(code: &Code, bank: Bank, functor: impl Fn(Tmp) -> bool) -> Tmp {
    for &reg in code.regs_in_priority_order(bank) {
        let tmp = Tmp::from(reg);
        if functor(tmp) {
            return tmp;
        }
    }
    Tmp::none()
}

fn find_possible_scratch(code: &Code, bank: Bank, arg1: &Arg, arg2: &Arg) -> Tmp {
    find_possible_scratch_with(code, bank, |tmp| !arg1.uses_tmp(tmp) && !arg2.uses_tmp(tmp))
}

#[derive(Default)]
struct Rotate {
    loop_: Vec<ShufflePair>,
    fringe: Vec<ShufflePair>,
}

struct OrderedArgMap<V> {
    keys: Vec<Arg>,
    map: HashMap<Arg, V>,
}

impl<V> OrderedArgMap<V> {
    fn new() -> Self {
        OrderedArgMap { keys: Vec::new(), map: HashMap::default() }
    }

    fn entry_or_insert(&mut self, key: Arg, value: impl FnOnce() -> V) -> &mut V {
        if !self.map.contains_key(&key) {
            self.keys.push(key);
            self.map.insert(key, value());
        }
        self.map.get_mut(&key).unwrap()
    }

    fn take(&mut self, key: &Arg) -> Option<V> {
        let v = self.map.remove(key)?;
        self.keys.retain(|k| k != key);
        Some(v)
    }

    fn contains(&self, key: &Arg) -> bool {
        self.map.contains_key(key)
    }

    fn first_key(&self) -> Option<Arg> {
        self.keys.first().copied()
    }

    fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

struct Emitter<'a> {
    code: &'a mut Code,
    bank: Bank,
    origin: Origin,
    scratches: [Arg; 2],
    result: Vec<Inst>,
    conservative_move: Opcode,
}

impl Emitter<'_> {
    fn move_for_width(&self, width: Width) -> Opcode {
        move_for(self.bank, width)
    }

    fn get_scratch(&mut self, index: usize, possible_scratch: Tmp) -> Tmp {
        if self.scratches[index].is_tmp() {
            return self.scratches[index].tmp();
        }
        if !possible_scratch.is_set() {
            return Tmp::none();
        }
        self.result.push(Inst::new(self.conservative_move, self.origin, &[Arg::from(possible_scratch), self.scratches[index]]));
        possible_scratch
    }

    fn return_scratch(&mut self, index: usize, tmp: Tmp) {
        if Arg::from(tmp) != self.scratches[index] {
            self.result.push(Inst::new(self.conservative_move, self.origin, &[self.scratches[index], Arg::from(tmp)]));
        }
    }

    fn handle_shift_pair(&mut self, pair: &ShufflePair, scratch_index: usize) {
        let features = self.code.target_features();
        let mv = self.move_for_width(pair.width());
        if !is_valid_form_static(features, mv, &[pair.src().kind(), pair.dst().kind()]) {
            let possible = find_possible_scratch(self.code, self.bank, &pair.src(), &pair.dst());
            let scratch = self.get_scratch(scratch_index, possible);
            assert!(scratch.is_set());
            if is_valid_form_static(features, mv, &[pair.src().kind(), ArgKind::Tmp]) {
                self.result.push(Inst::new(mv, self.origin, &[pair.src(), Arg::from(scratch)]));
            } else {
                debug_assert!(pair.src().is_some_imm());
                debug_assert!(mv == Opcode::Move32);
                self.result.push(Inst::new(Opcode::Move, self.origin, &[Arg::big_imm(pair.src().value()), Arg::from(scratch)]));
            }
            self.result.push(Inst::new(mv, self.origin, &[Arg::from(scratch), pair.dst()]));
            self.return_scratch(scratch_index, scratch);
            return;
        }
        self.result.push(Inst::new(mv, self.origin, &[pair.src(), pair.dst()]));
    }

    fn handle_shift(&mut self, shift: &[ShufflePair], scratch_mode: ScratchMode) {
        for i in (0..shift.len()).rev() {
            self.handle_shift_pair(&shift[i], 0);
        }
        let last_dst = shift.last().unwrap().dst();
        if scratch_mode == ScratchMode::UpdateScratch && last_dst.is_tmp() {
            for scratch in self.scratches.iter_mut() {
                debug_assert!(*scratch != last_dst);
                if !scratch.is_tmp() {
                    *scratch = last_dst;
                    break;
                }
            }
        }
    }
}

pub fn emit_shuffle(code: &mut Code, mut pairs: Vec<ShufflePair>, scratches: [Arg; 2], bank: Bank, origin: Origin) -> Vec<Inst> {
    pairs.retain(|pair| pair.src() != pair.dst());

    for pair in &pairs {
        debug_assert!(pair.src().is_bank(bank));
        debug_assert!(pair.dst().is_bank(bank));
        debug_assert!(pair.dst().is_tmp() || pair.dst().is_memory());
    }

    let mut shifts: OrderedArgMap<Vec<ShufflePair>> = OrderedArgMap::new();
    let emits_in_pair_order = code.policy().peepholes.emits_shuffles_in_pair_order;
    let mut shift_sources: Vec<Arg> = Vec::new();
    let mut rotates: Vec<Rotate> = Vec::new();
    {
        let mut mapping: OrderedArgMap<Vec<ShufflePair>> = OrderedArgMap::new();
        for pair in &pairs {
            mapping.entry_or_insert(pair.src(), Vec::new).push(*pair);
        }

        let mut current_pairs: Vec<ShufflePair> = Vec::new();
        let mut next_pair = 0usize;

        loop {
            let original_src = if !emits_in_pair_order {
                mapping.first_key()
            } else {
                let mut found = None;
                while next_pair < pairs.len() {
                    if mapping.contains(&pairs[next_pair].src()) {
                        found = Some(pairs[next_pair].src());
                        break;
                    }
                    next_pair += 1;
                }
                found
            };
            let Some(original_src) = original_src else {
                break;
            };
            debug_assert!(current_pairs.is_empty());
            debug_assert!(!shifts.contains(&original_src));

            let mut worklist: Vec<Arg> = vec![original_src];
            let mut seen: std::collections::HashSet<Arg> = std::collections::HashSet::default();
            seen.insert(original_src);
            while let Some(src) = worklist.pop() {
                match mapping.take(&src) {
                    None => {
                        if let Some(shift) = shifts.take(&src) {
                            current_pairs.extend(shift);
                        }
                        continue;
                    }
                    Some(src_pairs) => {
                        for pair in &src_pairs {
                            current_pairs.push(*pair);
                            debug_assert!(pair.src() == src);
                            if seen.insert(pair.dst()) {
                                worklist.push(pair.dst());
                            }
                        }
                    }
                }
            }

            debug_assert!(!current_pairs.is_empty());
            debug_assert!(current_pairs[0].src() == original_src);

            let is_rotate = current_pairs.iter().any(|pair| pair.dst() == original_src);

            if is_rotate {
                let mut rotate = Rotate::default();
                let ok = if current_pairs.last().unwrap().dst() == original_src {
                    let mut ok = true;
                    for i in (0..current_pairs.len() - 1).rev() {
                        ok &= current_pairs[i].dst() == current_pairs[i + 1].src();
                    }
                    ok
                } else {
                    false
                };

                if ok {
                    rotate.loop_ = std::mem::take(&mut current_pairs);
                } else {
                    let mut dst_mapping: HashMap<Arg, ShufflePair> = HashMap::default();
                    for pair in &current_pairs {
                        dst_mapping.entry(pair.dst()).or_insert(*pair);
                    }
                    let mut pair = dst_mapping.remove(&original_src).unwrap();
                    loop {
                        rotate.loop_.push(pair);
                        match dst_mapping.remove(&pair.src()) {
                            None => break,
                            Some(p) => pair = p,
                        }
                    }
                    rotate.loop_.reverse();
                    for pair in &current_pairs {
                        if dst_mapping.contains_key(&pair.dst()) {
                            rotate.fringe.push(*pair);
                        }
                    }
                }

                for i in (0..rotate.loop_.len() - 1).rev() {
                    debug_assert!(rotate.loop_[i].dst() == rotate.loop_[i + 1].src());
                }
                rotates.push(rotate);
                current_pairs.clear();
            } else {
                *shifts.entry_or_insert(original_src, Vec::new) = std::mem::take(&mut current_pairs);
                shift_sources.push(original_src);
            }
        }
        debug_assert!(mapping.is_empty());
    }

    let shift_order: Vec<Arg> = if !emits_in_pair_order { shifts.keys.clone() } else { shift_sources.clone() };

    let conservative_move = move_for(
        bank,
        if code.uses_simd() { conservative_width(bank) } else { conservative_width_without_vectors(bank) },
    );

    let mut result_packs: Vec<Vec<Inst>> = Vec::new();
    let mut e = Emitter { code, bank, origin, scratches, result: Vec::new(), conservative_move };

    for source in &shift_order {
        if let Some(shift) = shifts.map.get(source) {
            if shift.last().unwrap().dst().is_tmp() {
                let shift = shift.clone();
                e.handle_shift(&shift, ScratchMode::UpdateScratch);
            }
        }
        result_packs.push(std::mem::take(&mut e.result));
    }

    for source in &shift_order {
        if let Some(shift) = shifts.map.get(source) {
            if !shift.last().unwrap().dst().is_tmp() {
                let shift = shift.clone();
                e.handle_shift(&shift, ScratchMode::UpdateScratch);
            }
        }
        result_packs.push(std::mem::take(&mut e.result));
    }

    for rotate in &rotates {
        if !rotate.fringe.is_empty() {
            e.handle_shift(&rotate.fringe, ScratchMode::FreezeScratch);
        }

        let features = e.code.target_features();
        let mut can_swap = false;
        let mut swap = Opcode::Oops;
        let mut swap_width = Width::W8;

        if bank == GP {
            swap = Opcode::Swap32;
            swap_width = Width::W32;
            let mut has_memory = false;
            let mut has_index = false;
            for pair in &rotate.loop_ {
                match pair.width() {
                    Width::W32 => {}
                    Width::W64 => {
                        swap = Opcode::Swap64;
                        swap_width = Width::W64;
                    }
                    _ => unreachable!(),
                }
                has_memory |= pair.src().is_memory() || pair.dst().is_memory();
                has_index |= pair.src().is_index() || pair.dst().is_index();
            }

            can_swap = is_valid_form_static(features, swap, &[ArgKind::Tmp, ArgKind::Tmp]);

            if has_memory {
                can_swap &= is_valid_form_static(features, swap, &[ArgKind::Tmp, ArgKind::Addr]);
                for pair in &rotate.loop_ {
                    can_swap &= pair.width() == swap_width;
                }
            }

            if has_index {
                can_swap &= is_valid_form_static(features, swap, &[ArgKind::Tmp, ArgKind::Index]);
            }
        }

        if can_swap {
            for i in (0..rotate.loop_.len() - 1).rev() {
                let mut left = rotate.loop_[i].src();
                let mut right = rotate.loop_[i + 1].src();

                if left.is_memory() && right.is_memory() {
                    let possible = find_possible_scratch(e.code, bank, &left, &right);
                    let scratch = e.get_scratch(0, possible);
                    assert!(scratch.is_set());
                    let mv = e.move_for_width(swap_width);
                    e.result.push(Inst::new(mv, origin, &[left, Arg::from(scratch)]));
                    e.result.push(Inst::new(swap, origin, &[Arg::from(scratch), right]));
                    e.result.push(Inst::new(mv, origin, &[Arg::from(scratch), left]));
                    e.return_scratch(0, scratch);
                    continue;
                }

                if left.is_memory() {
                    std::mem::swap(&mut left, &mut right);
                }

                e.result.push(Inst::new(swap, origin, &[left, right]));
            }

            for pair in &rotate.loop_ {
                if pair.width() == swap_width {
                    continue;
                }
                assert!(pair.width() == Width::W32);
                assert!(swap_width == Width::W64);
                assert!(pair.dst().is_tmp());
                e.result.push(Inst::new(Opcode::Move32, origin, &[pair.dst(), pair.dst()]));
            }
        } else {
            let loop_ = &rotate.loop_;
            let mut scratch = find_possible_scratch_with(e.code, bank, |tmp| {
                for pair in loop_ {
                    if pair.src().uses_tmp(tmp) {
                        return false;
                    }
                    if pair.dst().uses_tmp(tmp) {
                        return false;
                    }
                }
                true
            });

            scratch = e.get_scratch(0, scratch);
            let rotate_save = if scratch.is_set() { Arg::from(scratch) } else { e.scratches[0] };
            e.handle_shift_pair(&ShufflePair::new(rotate.loop_.last().unwrap().dst(), rotate_save, rotate.loop_[0].width()), 1);

            for i in (1..rotate.loop_.len()).rev() {
                e.handle_shift_pair(&rotate.loop_[i], 1);
            }

            e.handle_shift_pair(&ShufflePair::new(rotate_save, rotate.loop_[0].dst(), rotate.loop_[0].width()), 1);

            if scratch.is_set() {
                e.return_scratch(0, scratch);
            }
        }

        result_packs.push(std::mem::take(&mut e.result));
    }

    debug_assert!(e.result.is_empty());

    let mut result = Vec::new();
    for pack in result_packs.into_iter().rev() {
        result.extend(pack);
    }
    result
}

pub fn emit_shuffle_banks(
    code: &mut Code,
    pairs: &[ShufflePair],
    gp_scratch: [Arg; 2],
    fp_scratch: [Arg; 2],
    origin: Origin,
) -> Vec<Inst> {
    let mut gp_pairs = Vec::new();
    let mut fp_pairs = Vec::new();
    for pair in pairs {
        match pair.bank() {
            GP => gp_pairs.push(*pair),
            FP => fp_pairs.push(*pair),
        }
    }
    let mut result = Vec::new();
    result.extend(emit_shuffle(code, gp_pairs, gp_scratch, GP, origin));
    result.extend(emit_shuffle(code, fp_pairs, fp_scratch, FP, origin));
    result
}
