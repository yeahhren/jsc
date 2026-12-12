// Ported from JavaScriptCore b3/B3LowerToAir.cpp, b3/B3ImmediateForms.h and b3/air/AirExtendedForms.h, BSD-2-Clause, Copyright Apple Inc., the V8 project authors and Oven, Inc.

mod atomics;
mod compare;
mod lower;
pub mod specials;
#[cfg(test)]
mod tests;

use crate::dominators::Dominators;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::types::{Type, Width as B3Width};
use crate::value::{BlockId, StackSlotId as B3StackSlotId, ValueId};
use crate::value_rep::{ValueRep, ValueRepKind};
use crate::{PhiChildren, UseCounts};
use overture_air::arg::{Arg, ArgKind};
use overture_air::basic_block::{BlockId as AirBlockId, FrequencyClass as AirFrequencyClass, FrequentedBlock as AirFrequentedBlock};
use overture_air::code::Code;
use overture_air::inst::{Inst, Origin as AirOrigin};
use overture_air::insertion_set::{BlockInsertionSet as AirBlockInsertionSet, InsertionSet as AirInsertionSet};
use overture_air::masm::Extend;
use overture_air::opcode::{is_valid_form_static, Kind as AirKind, Opcode as A};
use overture_air::reg::{x86, GPRInfo};
use overture_air::stack_slot::{StackSlotId as AirStackSlotId, StackSlotKind};
use overture_air::tmp::Tmp;
use overture_air::width::{Bank as AirBank, Width as AirWidth};
use specials::{air_bank, BlockEntryClobberSpecial};
use overture_air::fx::{HashMap, HashSet};
use std::sync::Arc;

pub(crate) const IS_X86: bool = cfg!(target_arch = "x86_64");
pub(crate) const IS_ARM64: bool = cfg!(target_arch = "aarch64");

pub(crate) fn air_procedure_type(ty: crate::types::Type) -> overture_air::procedure::Type {
    crate::air_procedure::air_type(ty)
}

pub fn air_origin(value: ValueId) -> AirOrigin {
    AirOrigin(value.0 as usize + 1)
}

pub fn value_for_origin(origin: AirOrigin) -> Option<ValueId> {
    if origin.0 == 0 { None } else { Some(ValueId((origin.0 - 1) as u32)) }
}

pub fn air_width(width: B3Width) -> AirWidth {
    match width {
        B3Width::W8 => AirWidth::W8,
        B3Width::W16 => AirWidth::W16,
        B3Width::W32 => AirWidth::W32,
        B3Width::W64 => AirWidth::W64,
        B3Width::W128 => AirWidth::W128,
    }
}

pub fn move_for_type(ty: Type) -> A {
    match ty {
        Type::Int32 => A::Move32,
        Type::Int64 => A::Move,
        Type::Float => A::MoveFloat,
        Type::Double => A::MoveDouble,
        Type::V128 => A::MoveVector,
        _ => panic!("no move for {ty}"),
    }
}

pub fn relaxed_move_for_type(ty: Type) -> A {
    match ty {
        Type::Int32 | Type::Int64 => A::Move,
        Type::Float | Type::Double => A::MoveDouble,
        Type::V128 => A::MoveVector,
        _ => panic!("no move for {ty}"),
    }
}

pub(crate) fn op_for_width(width: B3Width, ops: [A; 4]) -> A {
    match width {
        B3Width::W8 => ops[0],
        B3Width::W16 => ops[1],
        B3Width::W32 => ops[2],
        _ => ops[3],
    }
}

pub(crate) fn op_for_canonical_width(width: B3Width, op32: A, op64: A) -> A {
    if width == B3Width::W64 { op64 } else { op32 }
}

pub fn is_extended_form(opcode: A, kinds: &[ArgKind]) -> bool {
    let size = kinds.len();
    let kind = |i: usize| kinds.get(i).copied().unwrap_or(ArgKind::Invalid);
    match opcode {
        A::Mul64 => size == 3 && kind(0) == ArgKind::Imm,
        A::SignExtend32To64 => size == 2 && kind(0) != ArgKind::Tmp,
        A::Move => size == 2 && kind(0) == ArgKind::Imm && kind(1) == ArgKind::Index,
        A::Test64 | A::MoveConditionallyTest64 => kind(1) == ArgKind::Addr,
        A::Branch32 => kind(2) == ArgKind::Index || (kind(1) == ArgKind::Index && kind(2) == ArgKind::Tmp),
        A::Branch64 => kind(2) == ArgKind::Index || (kind(1) == ArgKind::Index && kind(2) == ArgKind::Imm),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImmediateForm {
    None,
    Imm,
    BitImm,
    BitImm64,
}

fn immediate_form_for(proc: &Procedure, user: ValueId, child: ValueId) -> ImmediateForm {
    let u = proc.value(user);
    if u.num_children() != 2 || child != u.child(1) {
        return ImmediateForm::None;
    }
    match u.opcode() {
        Add | Sub | Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual | Shl | SShr
        | ZShr | RotR | RotL => ImmediateForm::Imm,
        BitAnd | BitOr | BitXor => {
            if u.ty() == Type::Int64 {
                ImmediateForm::BitImm64
            } else {
                ImmediateForm::BitImm
            }
        }
        _ => ImmediateForm::None,
    }
}

pub(crate) fn is_selected_as_immediate(proc: &Procedure, user: ValueId, child: ValueId) -> bool {
    let c = proc.value(child);
    let u = proc.value(user);
    if !c.has_int() || u.num_children() != 2 || (proc.value(u.child(0)).has_int() && proc.value(u.child(1)).has_int()) {
        return false;
    }
    let value = c.as_int();
    match immediate_form_for(proc, user, child) {
        ImmediateForm::None => false,
        ImmediateForm::Imm => Arg::is_valid_imm_form(value),
        ImmediateForm::BitImm => Arg::is_valid_bit_imm_form(value),
        ImmediateForm::BitImm64 => Arg::is_valid_bit_imm64_form(value),
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ArgPromise {
    arg: Arg,
    value: Option<ValueId>,
    traps: bool,
    trap_origin: Option<ValueId>,
}

impl ArgPromise {
    pub(crate) fn none() -> ArgPromise {
        ArgPromise::default()
    }
    pub(crate) fn arg(arg: Arg) -> ArgPromise {
        ArgPromise { arg, ..ArgPromise::default() }
    }
    pub(crate) fn locking(arg: Arg, value: ValueId) -> ArgPromise {
        ArgPromise { arg, value: Some(value), ..ArgPromise::default() }
    }
    pub(crate) fn tmp(value: ValueId) -> ArgPromise {
        ArgPromise { value: Some(value), ..ArgPromise::default() }
    }
    pub(crate) fn is_set(&self) -> bool {
        self.arg.is_set() || self.value.is_some()
    }
    pub(crate) fn kind(&self) -> ArgKind {
        if !self.arg.is_set() && self.value.is_some() {
            return ArgKind::Tmp;
        }
        self.arg.kind()
    }
    pub(crate) fn peek(&self) -> Arg {
        self.arg
    }
    pub(crate) fn consume(&self, lower: &mut LowerToAir<'_>) -> Arg {
        if !self.arg.is_set() {
            if let Some(value) = self.value {
                return Arg::from(lower.tmp(value));
            }
        }
        if let Some(value) = self.value {
            lower.commit_internal(Some(value));
        }
        self.arg
    }
    pub(crate) fn wrap(&self, mut inst: Inst) -> Inst {
        inst.kind.effects |= self.traps;
        if let Some(origin) = self.trap_origin {
            inst.origin = air_origin(origin);
        }
        inst
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AddrRequestMode {
    NoRestriction,
    PreferSimpleAddr,
}

pub struct LowerToAir<'a> {
    pub(crate) proc: &'a mut Procedure,
    pub(crate) code: &'a mut Code,
    value_to_tmp: Vec<Tmp>,
    phi_to_tmp: Vec<Tmp>,
    block_to_block: Vec<AirBlockId>,
    stack_slots: Vec<Option<AirStackSlotId>>,
    tuple_value_to_tmps: HashMap<ValueId, Vec<Tmp>>,
    tuple_phi_to_tmps: HashMap<ValueId, Vec<Tmp>>,
    use_counts: UseCounts,
    dominators: Arc<Dominators>,
    locked: Vec<bool>,
    phis_kept_zero_extended: HashSet<ValueId>,
    phi_children: Option<PhiChildren>,
    insts: Vec<Inst>,
    starts: Vec<usize>,
    prologue: Vec<Inst>,
    block: BlockId,
    index: usize,
    value: ValueId,
    is_rare: bool,
    block_insertion_set: AirBlockInsertionSet,
    eax: Tmp,
    ecx: Tmp,
    edx: Tmp,
}

#[derive(Clone, Copy)]
pub(crate) struct MoveConditionallyConfig {
    pub move_conditionally32: A,
    pub move_conditionally64: A,
    pub move_conditionally_test32: A,
    pub move_conditionally_test64: A,
    pub move_conditionally_double: A,
    pub move_conditionally_float: A,
    pub move_conditionally_double_with_zero: A,
    pub move_conditionally_float_with_zero: A,
}

pub(crate) struct MoveToRegister {
    value: ValueId,
    reg: crate::value_rep::Reg,
}

pub fn lower_to_air(proc: &mut Procedure, code: &mut Code) {
    proc.set_last_phase_name("lowerToAir");
    if proc.needs_used_registers() {
        code.set_needs_used_registers(true);
    }
    let mut lower = LowerToAir::new(proc, code);
    lower.run();
}

impl<'a> LowerToAir<'a> {
    pub fn new(proc: &'a mut Procedure, code: &'a mut Code) -> LowerToAir<'a> {
        let num_values = proc.num_value_slots();
        let use_counts = UseCounts::new(proc);
        let dominators = proc.dominators();
        LowerToAir {
            value_to_tmp: vec![Tmp::none(); num_values],
            phi_to_tmp: vec![Tmp::none(); num_values],
            block_to_block: Vec::new(),
            stack_slots: Vec::new(),
            tuple_value_to_tmps: HashMap::default(),
            tuple_phi_to_tmps: HashMap::default(),
            use_counts,
            dominators,
            locked: vec![false; num_values],
            phis_kept_zero_extended: HashSet::default(),
            phi_children: None,
            insts: Vec::new(),
            starts: Vec::new(),
            prologue: Vec::new(),
            block: BlockId(0),
            index: 0,
            value: ValueId(0),
            is_rare: false,
            block_insertion_set: AirBlockInsertionSet::new(),
            eax: Tmp::from(x86::EAX),
            ecx: Tmp::from(x86::ECX),
            edx: Tmp::from(x86::EDX),
            proc,
            code,
        }
    }

    pub(crate) fn op(&self, v: ValueId) -> Opcode {
        self.proc.opcode(v)
    }
    pub(crate) fn ty(&self, v: ValueId) -> Type {
        self.proc.ty(v)
    }
    pub(crate) fn ch(&self, v: ValueId, i: usize) -> ValueId {
        self.proc.child(v, i)
    }
    pub(crate) fn has_int(&self, v: ValueId) -> bool {
        self.proc.value(v).has_int()
    }
    pub(crate) fn as_int(&self, v: ValueId) -> i64 {
        self.proc.value(v).as_int()
    }
    pub(crate) fn is_int(&self, v: ValueId, value: i64) -> bool {
        self.proc.value(v).is_int(value)
    }
    pub(crate) fn num_children(&self, v: ValueId) -> usize {
        self.proc.value(v).num_children()
    }
    pub(crate) fn owner(&self, v: ValueId) -> Option<BlockId> {
        self.proc.value(v).owner
    }
    pub(crate) fn last_child(&self, v: ValueId) -> ValueId {
        self.proc.value(v).last_child()
    }
    pub(crate) fn traps(&self, v: ValueId) -> bool {
        let value = self.proc.value(v);
        value.kind().has_traps() && value.traps()
    }
    pub(crate) fn has_fence(&self, v: ValueId) -> bool {
        self.proc.value(v).memory().is_some_and(|m| m.has_fence())
    }
    pub(crate) fn mem_offset(&self, v: ValueId) -> i32 {
        self.proc.value(v).memory().map_or(0, |m| m.offset)
    }
    pub(crate) fn access_width(&self, v: ValueId) -> B3Width {
        self.proc.value(v).memory().expect("not a memory value").access_width
    }
    pub(crate) fn access_type(&self, v: ValueId) -> Type {
        let value = self.proc.value(v);
        match value.opcode() {
            Store8 | Store16 | Store => self.proc.ty(value.child(0)),
            _ if is_atom(value.opcode()) => crate::types::best_type(crate::types::Bank::GP, self.access_width(v)),
            _ => value.ty(),
        }
    }
    pub(crate) fn access_bank(&self, v: ValueId) -> AirBank {
        air_bank(self.access_type(v))
    }
    pub(crate) fn result_width(&self, v: ValueId) -> B3Width {
        crate::types::width_for_type(self.ty(v))
    }
    pub(crate) fn is_memory(&self, v: ValueId) -> bool {
        is_memory_access(self.op(v))
    }
    pub(crate) fn returns_bool(&self, v: ValueId) -> bool {
        let value = self.proc.value(v);
        if value.ty() != Type::Int32 {
            return false;
        }
        match value.opcode() {
            Const32 => value.as_int32() == 0 || value.as_int32() == 1,
            BitAnd => self.returns_bool(value.child(0)) || self.returns_bool(value.child(1)),
            BitOr | BitXor => self.returns_bool(value.child(0)) && self.returns_bool(value.child(1)),
            Select => self.returns_bool(value.child(1)) && self.returns_bool(value.child(2)),
            Identity => self.returns_bool(value.child(0)),
            Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual | EqualOrUnordered
            | AtomicWeakCAS => true,
            Phi => false,
            _ => false,
        }
    }
    pub(crate) fn origin(&self) -> AirOrigin {
        air_origin(self.value)
    }
    pub(crate) fn is_locked(&self, v: ValueId) -> bool {
        self.locked[v.index()]
    }
    pub(crate) fn has_tmp(&self, v: ValueId) -> bool {
        self.value_to_tmp[v.index()].is_set()
    }

    pub(crate) fn air_block(&self, block: BlockId) -> AirBlockId {
        self.block_to_block[block.index()]
    }

    fn air_slot(&mut self, slot: B3StackSlotId) -> AirStackSlotId {
        if let Some(Some(s)) = self.stack_slots.get(slot.index()) {
            return *s;
        }
        let byte_size = self.proc.stack_slot(slot).byte_size;
        let air = self.code.add_stack_slot(byte_size, StackSlotKind::Locked);
        if self.stack_slots.len() <= slot.index() {
            self.stack_slots.resize(slot.index() + 1, None);
        }
        self.stack_slots[slot.index()] = Some(air);
        air
    }

    pub fn run(&mut self) {
        for b in self.proc.block_ids() {
            let frequency = self.proc.block(b).frequency;
            if self.block_to_block.len() <= b.index() {
                self.block_to_block.resize(b.index() + 1, AirBlockId(u32::MAX));
            }
            self.block_to_block[b.index()] = self.code.add_block(frequency);
        }

        for v in self.proc.value_ids() {
            match self.op(v) {
                Phi => {
                    let ty = self.ty(v);
                    if ty.is_tuple() {
                        let tmps = self.tmps_for_types(ty);
                        self.tuple_phi_to_tmps.entry(v).or_insert(tmps);
                        let tmps = self.tmps_for_types(ty);
                        self.tuple_value_to_tmps.entry(v).or_insert(tmps);
                        continue;
                    }
                    self.phi_to_tmp[v.index()] = self.code.new_tmp(air_bank(ty));
                }
                Patchpoint | CCall | BottomTuple => {
                    let ty = self.ty(v);
                    if ty.is_tuple() {
                        let tmps = self.tmps_for_types(ty);
                        self.tuple_value_to_tmps.entry(v).or_insert(tmps);
                    }
                }
                ArgumentReg => {
                    let reg = self.proc.value(v).argument_reg().to_air();
                    if self.proc.policy().addressing.names_pinned_registers_directly
                        && reg.is_gpr()
                        && self.code.is_pinned(reg)
                        && reg != overture_air::reg::Reg::from(overture_air::reg::FRAME_POINTER_REGISTER)
                    {
                        self.value_to_tmp[v.index()] = Tmp::from(reg);
                    }
                }
                _ => {}
            }
        }

        assert_eq!(self.proc.variables().count(), 0);

        if self.proc.policy().selection.extends_instruction_selection {
            self.find_phis_kept_zero_extended();
        }

        let mut fast = vec![false; self.proc.num_block_slots()];
        let mut worklist = vec![self.proc.root()];
        while let Some(block) = worklist.pop() {
            if fast[block.index()] {
                continue;
            }
            fast[block.index()] = true;
            for successor in self.proc.block(block).successors.clone() {
                if !successor.is_rare() && !fast[successor.block.index()] {
                    worklist.push(successor.block);
                }
            }
        }

        self.proc.reset_value_owners();

        for block in self.proc.blocks_in_pre_order() {
            self.block = block;
            self.is_rare = !fast[block.index()];
            let air_block = self.air_block(block);
            for successor in self.proc.block(block).successors.clone() {
                let frequency = if successor.is_rare() { AirFrequencyClass::Rare } else { AirFrequencyClass::Normal };
                let target = self.air_block(successor.block);
                self.code.block_mut(air_block).successors.push(AirFrequentedBlock::with_frequency(target, frequency));
            }
            let size = self.proc.block(block).size();
            for i in (0..size).rev() {
                self.index = i;
                self.value = self.proc.block(block).at(i);
                if self.locked[self.value.index()] {
                    continue;
                }
                self.starts.push(self.insts.len());
                self.lower();
            }
            self.finish_appending_instructions(air_block);
        }

        self.insert_block_entry_clobbers();

        self.block_insertion_set.execute(self.code);

        let root = self.air_block(self.proc.root());
        let mut insertion_set = AirInsertionSet::new();
        for inst in std::mem::take(&mut self.prologue) {
            insertion_set.insert_inst(0, inst);
        }
        insertion_set.execute(self.code, root);
    }

    fn tmps_for_types(&mut self, ty: Type) -> Vec<Tmp> {
        let tuple = self.proc.tuple_for_type(ty).to_vec();
        tuple.into_iter().map(|t| self.code.new_tmp(air_bank(t))).collect()
    }

    fn insert_block_entry_clobbers(&mut self) {
        if !self.proc.has_ever_added(Patchpoint) {
            return;
        }
        let mut clobbers_at_entry: Vec<overture_air::reg::RegisterSet> = vec![Default::default(); self.proc.num_block_slots()];
        let mut has_clobbers = false;
        for block in self.proc.block_ids() {
            let Some(&last) = self.proc.block(block).values.last() else { continue };
            let Some(patchpoint) = self.proc.value(last).stackmap().and_then(|s| s.patchpoint.as_ref()) else { continue };
            if patchpoint.late_clobbered_on_successor.is_empty() {
                continue;
            }
            for i in 0..self.proc.block(block).num_successors() {
                let Some(clobbers) = patchpoint.late_clobbered_on_successor.get(i) else { continue };
                if clobbers.is_empty() {
                    continue;
                }
                clobbers_at_entry[self.proc.block(block).successor_block(i).index()].merge(&clobbers.to_air());
                has_clobbers = true;
            }
        }
        if !has_clobbers {
            return;
        }
        let mut specials: Vec<(overture_air::reg::RegisterSet, *const Box<dyn overture_air::special::Special>)> = Vec::new();
        for block in self.proc.block_ids() {
            let clobbers = clobbers_at_entry[block.index()];
            if clobbers.is_empty() {
                continue;
            }
            let special = match specials.iter().find(|(r, _)| *r == clobbers) {
                Some((_, s)) => *s,
                None => {
                    let s = self.code.add_special(Box::new(BlockEntryClobberSpecial { clobbered_registers: clobbers }));
                    specials.push((clobbers, s));
                    s
                }
            };
            let first = self.proc.block(block).at(0);
            let inst = Inst::new(A::Patch, air_origin(first), &[Arg::special(special)]);
            let mut insertion_set = AirInsertionSet::new();
            insertion_set.insert_inst(0, inst);
            let air_block = self.air_block(block);
            insertion_set.execute(self.code, air_block);
        }
    }

    pub(crate) fn should_copy_propagate(&self, v: ValueId) -> bool {
        matches!(self.op(v), Trunc | Identity | Opaque)
    }

    pub(crate) fn is_valid_form(&self, opcode: A, kinds: &[ArgKind]) -> bool {
        if opcode == A::Oops {
            return false;
        }
        if !self.proc.policy().selection.extends_instruction_selection && is_extended_form(opcode, kinds) {
            return false;
        }
        is_valid_form_static(self.code.target_features(), opcode, kinds)
    }

    pub(crate) fn tmp(&mut self, value: ValueId) -> Tmp {
        let existing = self.value_to_tmp[value.index()];
        if existing.is_set() {
            return existing;
        }
        let mut v = value;
        while self.should_copy_propagate(v) {
            v = self.ch(v, 0);
        }
        if self.op(v) == FramePointer {
            return Tmp::from(GPRInfo::CALL_FRAME_REGISTER);
        }
        let mut real = self.value_to_tmp[v.index()];
        if !real.is_set() {
            real = self.code.new_tmp(air_bank(self.ty(v)));
            if let Some(key) = self.proc.value(v).key() {
                if self.proc.is_fast_constant(&key) {
                    self.code.add_fast_tmp(real);
                }
            }
            self.value_to_tmp[v.index()] = real;
        }
        self.value_to_tmp[value.index()] = real;
        real
    }

    pub(crate) fn ta(&mut self, value: ValueId) -> Arg {
        Arg::from(self.tmp(value))
    }

    pub(crate) fn tmp_for_type(&mut self, ty: Type) -> Tmp {
        self.code.new_tmp(air_bank(ty))
    }

    pub(crate) fn tmps_for_tuple(&self, tuple_value: ValueId) -> Vec<Tmp> {
        match self.op(tuple_value) {
            Phi | Patchpoint | CCall | BottomTuple => self.tuple_value_to_tmps[&tuple_value].clone(),
            _ => unreachable!("not a tuple-producing value"),
        }
    }

    pub(crate) fn can_be_internal(&self, value: ValueId) -> bool {
        if self.value_to_tmp[value.index()].is_set() {
            return false;
        }
        self.use_counts.num_uses(value) == 1
    }

    pub(crate) fn commit_internal(&mut self, value: Option<ValueId>) {
        if let Some(v) = value {
            self.locked[v.index()] = true;
        }
    }

    pub(crate) fn commit(&mut self, value: ValueId) {
        self.locked[value.index()] = true;
    }

    pub(crate) fn tmp_for_low_word(&mut self, extension: ValueId) -> Tmp {
        let operand = self.ch(extension, 0);
        let extension_folds_operand = self.op(operand) == Load && self.can_be_internal(operand);
        if self.proc.policy().selection.extends_instruction_selection && extension_folds_operand && !self.can_be_internal(extension) {
            return self.tmp(extension);
        }
        self.tmp(operand)
    }

    fn block_uses_besides(&self, low: ValueId, extended: ValueId) -> bool {
        for &v in &self.proc.block(self.block).values {
            if v == extended {
                continue;
            }
            if self.proc.value(v).children.iter().any(|&c| c == low) {
                return true;
            }
        }
        false
    }

    pub(crate) fn try_append_branch_on_int32_overflow(&mut self) -> bool {
        if !self.proc.policy().selection.extends_instruction_selection {
            return false;
        }
        let comparison = self.ch(self.value, 0);
        if self.op(comparison) != Equal && self.op(comparison) != NotEqual {
            return false;
        }
        for i in 0..2 {
            let extended = self.ch(comparison, i);
            let exact = self.ch(comparison, 1 - i);
            if self.op(extended) != SExt32 || self.op(self.ch(extended, 0)) != Trunc || self.ch(self.ch(extended, 0), 0) != exact {
                continue;
            }
            if !matches!(self.op(exact), Add | Sub | Mul) || self.ty(exact) != Type::Int64 {
                continue;
            }
            let low = self.ch(extended, 0);
            let left = self.ch(exact, 0);
            let right = self.ch(exact, 1);
            let right_is_constant = self.proc.value(right).has_int64()
                && self.proc.value(right).as_int64() == self.proc.value(right).as_int64() as i32 as i64
                && is_selected_as_immediate(self.proc, exact, right);
            if self.op(left) != SExt32 || (self.op(right) != SExt32 && !right_is_constant) {
                continue;
            }
            let block = Some(self.block);
            if self.owner(extended) != block || self.owner(low) != block || self.owner(exact) != block {
                continue;
            }
            if !self.can_be_internal(extended)
                || self.use_counts.num_uses(exact) != 2
                || self.has_tmp(exact)
                || self.is_locked(exact)
                || self.is_locked(low)
                || self.is_locked(extended)
            {
                continue;
            }
            if self.block_uses_besides(low, extended) {
                continue;
            }
            let result = self.tmp(low);
            if self.can_be_internal(left) {
                self.commit(left);
            }
            let left_word = self.tmp_for_low_word(left);
            let right_word = if right_is_constant {
                Arg::imm(self.proc.value(right).as_int64())
            } else {
                if self.can_be_internal(right) {
                    self.commit(right);
                }
                Arg::from(self.tmp_for_low_word(right))
            };
            let overflow = Arg::res_cond(overture_air::masm::ResultCondition::Overflow);
            let opcode = match self.op(exact) {
                Add => A::BranchAdd32,
                Sub => A::BranchSub32,
                _ => A::BranchMul32,
            };
            if !right_is_constant && self.is_valid_form(opcode, &[ArgKind::ResCond, ArgKind::Tmp, ArgKind::Tmp, ArgKind::Tmp]) {
                self.append(opcode, &[overflow, left_word.into(), right_word, result.into()]);
            } else {
                self.append(A::Move32, &[left_word.into(), result.into()]);
                self.append(opcode, &[overflow, right_word, result.into()]);
            }
            self.commit(comparison);
            self.commit(extended);
            self.commit(low);
            self.commit(exact);
            if self.op(comparison) == Equal {
                let air_block = self.air_block(self.block);
                self.code.block_mut(air_block).successors.swap(0, 1);
            }
            return true;
        }
        false
    }

    pub(crate) fn try_append_branch_on_int32_overflow_in_memory(&mut self) -> bool {
        if !IS_X86 || !self.proc.policy().selection.extends_instruction_selection {
            return false;
        }
        let comparison = self.ch(self.value, 0);
        if self.op(comparison) != Equal && self.op(comparison) != NotEqual {
            return false;
        }
        for i in 0..2 {
            let extended = self.ch(comparison, i);
            let exact = self.ch(comparison, 1 - i);
            if self.op(extended) != SExt32 || self.op(self.ch(extended, 0)) != Trunc || self.ch(self.ch(extended, 0), 0) != exact {
                continue;
            }
            if !matches!(self.op(exact), Add | Sub) || self.ty(exact) != Type::Int64 {
                continue;
            }
            let low = self.ch(extended, 0);
            let left = self.ch(exact, 0);
            let right = self.ch(exact, 1);
            let right_is_constant = self.proc.value(right).has_int64()
                && self.proc.value(right).as_int64() == self.proc.value(right).as_int64() as i32 as i64
                && is_selected_as_immediate(self.proc, exact, right);
            if self.op(left) != SExt32 || (self.op(right) != SExt32 && !right_is_constant) {
                continue;
            }
            let load = self.ch(left, 0);
            if self.op(load) != Load || self.has_fence(load) || self.traps(load) || self.owner(load) != Some(self.block) {
                continue;
            }
            let mut store = None;
            let mut can_move_accesses = false;
            let load_range = self.proc.value(load).memory().unwrap().range;
            for index in (0..self.index).rev() {
                let v = self.proc.block(self.block).at(index);
                if v == load {
                    can_move_accesses = true;
                    break;
                }
                if store.is_none() && self.op(v) == Store && self.ch(v, 0) == low {
                    store = Some(v);
                    continue;
                }
                let effects = self.proc.value(v).effects();
                if effects.writes.is_set() || effects.fence || effects.exits_sideways || effects.reads.overlaps_range(&load_range) {
                    break;
                }
            }
            let Some(store) = store else { continue };
            if !can_move_accesses
                || self.has_fence(store)
                || self.traps(store)
                || self.last_child(store) != self.last_child(load)
                || self.mem_offset(store) != self.mem_offset(load)
            {
                continue;
            }
            if !self.can_be_internal(extended) || !self.can_be_internal(left) || !self.can_be_internal(load) || self.is_locked(store) {
                continue;
            }
            if self.use_counts.num_uses(exact) != 2
                || self.has_tmp(exact)
                || self.is_locked(exact)
                || self.use_counts.num_uses(low) != 2
                || self.has_tmp(low)
                || self.is_locked(low)
            {
                continue;
            }
            let block = Some(self.block);
            if self.owner(extended) != block || self.owner(low) != block || self.owner(exact) != block || self.owner(left) != block {
                continue;
            }
            let opcode = if self.op(exact) == Add { A::BranchAdd32 } else { A::BranchSub32 };
            let address = self.addr(store, AddrRequestMode::NoRestriction);
            let right_kind = if right_is_constant { ArgKind::Imm } else { ArgKind::Tmp };
            if !self.is_valid_form(opcode, &[ArgKind::ResCond, right_kind, address.kind()]) {
                continue;
            }
            let right_word = if right_is_constant {
                Arg::imm(self.proc.value(right).as_int64())
            } else {
                if self.can_be_internal(right) {
                    self.commit(right);
                }
                Arg::from(self.tmp_for_low_word(right))
            };
            self.append(opcode, &[Arg::res_cond(overture_air::masm::ResultCondition::Overflow), right_word, address]);
            for v in [comparison, extended, low, exact, left, load, store] {
                self.commit(v);
            }
            if self.op(comparison) == Equal {
                let air_block = self.air_block(self.block);
                self.code.block_mut(air_block).successors.swap(0, 1);
            }
            return true;
        }
        false
    }

    pub(crate) fn crosses_interference(&self, value: ValueId) -> bool {
        if self.owner(value) != self.owner(self.value) {
            return true;
        }
        self.finds_interference_before(value)
    }

    fn finds_interference_before(&self, value: ValueId) -> bool {
        let effects = self.proc.value(value).effects();
        let heap = self.proc.heap_that_loads_stay_in_front_of();
        let stays_in_front = heap.is_set() && effects.reads.is_set();
        for i in (0..self.index).rev() {
            let other = self.proc.block(self.block).at(i);
            if other == value {
                return false;
            }
            let other_effects = self.proc.value(other).effects();
            if effects.interferes(&other_effects) || (stays_in_front && other_effects.writes.overlaps_range(&heap)) {
                return true;
            }
        }
        true
    }

    pub(crate) fn is_mergeable_value(&self, v: ValueId, opcode: Opcode) -> bool {
        if self.op(v) != opcode {
            return false;
        }
        !self.is_locked(self.ch(v, 0))
    }

    pub(crate) fn index_arg(&mut self, base: Tmp, index: ValueId, scale: u32, offset: i32) -> Arg {
        if IS_ARM64 {
            if self.is_mergeable_value(index, ZExt32) {
                let t = self.tmp_for_low_word(index);
                return Arg::index_with_extend(base, t, scale, offset, Extend::ZExt32);
            }
            if self.is_mergeable_value(index, SExt32) {
                let t = self.tmp_for_low_word(index);
                return Arg::index_with_extend(base, t, scale, offset, Extend::SExt32);
            }
        }
        let t = self.tmp(index);
        Arg::index(base, t, scale, offset)
    }

    pub(crate) fn scale_for_shl(&self, shl: ValueId, offset: i64, width: Option<AirWidth>) -> Option<u32> {
        if self.op(shl) != Shl {
            return None;
        }
        let amount = self.ch(shl, 1);
        if !self.proc.value(amount).has_int32() {
            return None;
        }
        let mut log_scale = self.proc.value(amount).as_int32() as u32;
        if self.ty(shl) == Type::Int32 {
            log_scale &= 31;
        } else {
            log_scale &= 63;
        }
        let big_scale = 1u64 << log_scale;
        if big_scale as i64 != big_scale as i64 as i32 as i64 {
            return None;
        }
        let scale = big_scale as i32 as u32;
        if !Arg::is_valid_index_form(scale, offset, width) {
            return None;
        }
        Some(scale)
    }

    pub(crate) fn effective_addr(&mut self, address: ValueId, offset: i32, width: B3Width) -> Arg {
        let width = Some(air_width(width));
        let extends = self.proc.policy().selection.extends_instruction_selection;
        if self.op(address) == SlotBase && extends {
            let slot = self.air_slot(self.proc.value(address).slot());
            return Arg::stack_id(slot, false, offset);
        }
        if self.op(address) == WasmAddress && extends && self.proc.value(self.ch(address, 0)).has_int64() {
            let displacement = offset as i64 + self.proc.value(self.ch(address, 0)).as_int64();
            if displacement == displacement as i32 as i64 && Arg::is_valid_addr_form(A::Move, displacement, width) {
                return Arg::addr(Tmp::from(self.wasm_pinned(address)), displacement as i32);
            }
        }
        const LOTS_OF_USES: u32 = 10;
        if self.use_counts.num_uses(address) > LOTS_OF_USES {
            let t = self.tmp(address);
            return Arg::addr(t, offset);
        }
        match self.op(address) {
            Add => {
                let left = self.ch(address, 0);
                let right = self.ch(address, 1);
                for (index, base) in [(left, right), (right, left)] {
                    if let Some(scale) = self.scale_for_shl(index, offset as i64, width) {
                        let index_child = self.ch(index, 0);
                        if !self.is_locked(index_child) && !self.is_locked(base) {
                            let b = self.tmp(base);
                            return self.index_arg(b, index_child, scale, offset);
                        }
                    }
                }
                if self.is_locked(left) || self.is_locked(right) || !Arg::is_valid_index_form(1, offset as i64, width) {
                    let t = self.tmp(address);
                    return Arg::addr(t, offset);
                }
                if self.is_mergeable_value(left, ZExt32) || self.is_mergeable_value(left, SExt32) {
                    let b = self.tmp(right);
                    return self.index_arg(b, left, 1, offset);
                }
                let b = self.tmp(left);
                self.index_arg(b, right, 1, offset)
            }
            Shl => {
                let left = self.ch(address, 0);
                if self.is_locked(left) || !self.proc.value(self.ch(address, 1)).is_int32(1) || !Arg::is_valid_index_form(1, offset as i64, width) {
                    let t = self.tmp(address);
                    return Arg::addr(t, offset);
                }
                let b = self.tmp(left);
                self.index_arg(b, left, 1, offset)
            }
            FramePointer => Arg::addr(Tmp::from(GPRInfo::CALL_FRAME_REGISTER), offset),
            SlotBase => {
                let slot = self.air_slot(self.proc.value(address).slot());
                Arg::stack_id(slot, false, offset)
            }
            WasmAddress => {
                let pointer = self.ch(address, 0);
                let base = Tmp::from(self.wasm_pinned(address));
                if self.proc.value(pointer).has_int64() {
                    if let Some(constant_offset) = self.proc.value(pointer).as_int64().checked_add(offset as i64) {
                        if constant_offset == constant_offset as i32 as i64 && Arg::is_valid_addr_form(A::Move, constant_offset, width) {
                            return Arg::addr(base, constant_offset as i32);
                        }
                    }
                }
                if !Arg::is_valid_index_form(1, offset as i64, width) {
                    let t = self.tmp(address);
                    return Arg::addr(t, offset);
                }
                if let Some(scale) = self.scale_for_shl(pointer, offset as i64, width) {
                    let inner = self.ch(pointer, 0);
                    if !self.is_locked(inner) {
                        return self.index_arg(base, inner, scale, offset);
                    }
                }
                self.index_arg(base, pointer, 1, offset)
            }
            _ => {
                let t = self.tmp(address);
                Arg::addr(t, offset)
            }
        }
    }

    fn wasm_pinned(&self, address: ValueId) -> overture_air::reg::Reg {
        match self.proc.value(address).data {
            crate::value::ValueData::WasmAddress(reg) => reg.to_air(),
            _ => unreachable!("not a WasmAddress"),
        }
    }

    pub(crate) fn addr(&mut self, memory_value: ValueId, mode: AddrRequestMode) -> Arg {
        if !self.is_memory(memory_value) {
            return Arg::default();
        }
        let last = self.last_child(memory_value);
        let requires_simple_addr = is_atom(self.op(memory_value)) && IS_ARM64;
        if requires_simple_addr {
            let t = self.tmp(last);
            return Arg::simple_addr(t);
        }
        let offset = self.mem_offset(memory_value);
        let width = self.access_width(memory_value);
        if mode == AddrRequestMode::PreferSimpleAddr && offset == 0 {
            let t = self.tmp(last);
            return Arg::simple_addr(t);
        }
        let mut result = self.effective_addr(last, offset, width);
        let names_dereferenced_value = !result.is_index() || (result.base().is_reg() && self.code.is_pinned(result.base().reg()));
        if self.traps(memory_value) && self.proc.policy().selection.attributes_traps_to_accesses && !names_dereferenced_value {
            let t = self.tmp(last);
            result = Arg::addr(t, offset);
        }
        result
    }

    pub(crate) fn trapping_inst(&self, traps: bool, mut inst: Inst) -> Inst {
        inst.kind.effects |= traps;
        inst
    }

    pub(crate) fn trapping_inst_for(&self, value: ValueId, inst: Inst) -> Inst {
        self.trapping_inst(self.traps(value), inst)
    }

    pub(crate) fn load_promise_any_opcode(&mut self, load_value: ValueId, mode: AddrRequestMode) -> ArgPromise {
        assert!(self.is_memory(load_value));
        if !self.can_be_internal(load_value) {
            return ArgPromise::none();
        }
        if self.crosses_interference(load_value) {
            return ArgPromise::none();
        }
        if !IS_X86 && self.has_fence(load_value) {
            return ArgPromise::none();
        }
        let attributes_trap = self.traps(load_value) && self.proc.policy().selection.attributes_traps_to_accesses;
        let patch_keeps_check_as_origin = self.op(self.value) == Check;
        if attributes_trap && patch_keeps_check_as_origin {
            return ArgPromise::none();
        }
        let load_addr = self.addr(load_value, mode);
        assert!(load_addr.is_set());
        let mut result = ArgPromise::locking(load_addr, load_value);
        if self.traps(load_value) {
            result.traps = true;
        }
        if attributes_trap {
            result.trap_origin = Some(load_value);
        }
        result
    }

    pub(crate) fn load_promise_op(&mut self, load_value: ValueId, load_opcode: Opcode, mode: AddrRequestMode) -> ArgPromise {
        if self.op(load_value) != load_opcode {
            return ArgPromise::none();
        }
        self.load_promise_any_opcode(load_value, mode)
    }

    pub(crate) fn load_promise(&mut self, load_value: ValueId) -> ArgPromise {
        self.load_promise_op(load_value, Load, AddrRequestMode::NoRestriction)
    }

    pub(crate) fn can_read_in_place(&self, value: ValueId, width: B3Width) -> bool {
        if !self.traps(value) {
            return true;
        }
        !self.is_memory(value) || self.access_width(value) <= width
    }

    pub(crate) fn is_within_one_byte(mask: u32) -> bool {
        (mask & !0xff) == 0 || (mask & !0xff00) == 0 || (mask & !0xff0000) == 0 || (mask & !0xff000000) == 0
    }

    pub(crate) fn max_width_read(opcode: A) -> B3Width {
        match opcode {
            A::ZeroExtend8To32 | A::SignExtend8To32 => B3Width::W8,
            A::ZeroExtend16To32 | A::SignExtend16To32 => B3Width::W16,
            _ => B3Width::W128,
        }
    }

    pub(crate) fn imm_value(&self, value: i64) -> Arg {
        if Arg::is_valid_imm_form(value) { Arg::imm(value) } else { Arg::default() }
    }

    pub(crate) fn imm(&self, v: ValueId) -> Arg {
        if self.has_int(v) { self.imm_value(self.as_int(v)) } else { Arg::default() }
    }

    pub(crate) fn bit_imm(&self, v: ValueId) -> Arg {
        if self.has_int(v) {
            let value = self.as_int(v);
            if Arg::is_valid_bit_imm_form(value) {
                return Arg::bit_imm(value);
            }
        }
        Arg::default()
    }

    pub(crate) fn bit_imm64(&self, v: ValueId) -> Arg {
        if self.has_int(v) {
            let value = self.as_int(v);
            if Arg::is_valid_bit_imm64_form(value) {
                return Arg::bit_imm64(value);
            }
        }
        Arg::default()
    }

    pub(crate) fn zero_reg(&self) -> Arg {
        Arg::zero_reg()
    }

    pub(crate) fn imm_or_tmp_or_zero_reg(&mut self, v: ValueId) -> Arg {
        let result = self.imm(v);
        if result.is_set() {
            if IS_ARM64 && result.value() == 0 {
                return self.zero_reg();
            }
            return result;
        }
        self.ta(v)
    }

    pub(crate) fn imm_or_tmp(&mut self, v: ValueId) -> Arg {
        let result = self.imm(v);
        if result.is_set() {
            return result;
        }
        self.ta(v)
    }

    pub(crate) fn for_each_imm_or_tmp(&mut self, value: ValueId, mut f: impl FnMut(&mut Self, Arg, Type, usize)) {
        let ty = self.ty(value);
        assert!(ty != Type::Void);
        if !ty.is_tuple() {
            let arg = self.imm_or_tmp(value);
            f(self, arg, ty, 0);
            return;
        }
        let tuple = self.proc.tuple_for_type(ty).to_vec();
        let tmps = self.tmps_for_tuple(value);
        for (i, t) in tuple.into_iter().enumerate() {
            f(self, Arg::from(tmps[i]), t, i);
        }
    }

    fn may_have_upper_half(&self, value: ValueId) -> bool {
        match self.op(value) {
            Phi => !self.phis_kept_zero_extended.contains(&value),
            Identity | Opaque => self.may_have_upper_half(self.ch(value, 0)),
            Trunc | ArgumentReg | Patchpoint | CCall | Extract | Select => true,
            _ => false,
        }
    }

    fn find_phis_kept_zero_extended(&mut self) {
        let mut candidates: Vec<(ValueId, f64)> = Vec::new();
        let mut candidate_of_phi: HashMap<ValueId, usize> = HashMap::default();
        for block in self.proc.block_ids() {
            let frequency = self.proc.block(block).frequency;
            for &v in &self.proc.block(block).values {
                if self.op(v) != ZExt32 || self.op(self.ch(v, 0)) != Phi {
                    continue;
                }
                let phi = self.ch(v, 0);
                let index = *candidate_of_phi.entry(phi).or_insert_with(|| {
                    candidates.push((phi, 0.0));
                    candidates.len()
                });
                candidates[index - 1].1 += frequency;
            }
        }
        if candidates.is_empty() {
            return;
        }
        let mut upsilons: Vec<(ValueId, f64)> = Vec::new();
        for block in self.proc.block_ids() {
            let frequency = self.proc.block(block).frequency;
            for &v in &self.proc.block(block).values {
                if self.op(v) == Upsilon {
                    if let Some(phi) = self.proc.value(v).phi() {
                        if candidate_of_phi.contains_key(&phi) {
                            upsilons.push((v, frequency));
                        }
                    }
                }
            }
        }
        upsilons.sort_by_key(|(u, _)| candidate_of_phi[&self.proc.value(*u).phi().unwrap()]);
        let mut changed = true;
        while changed {
            changed = false;
            let mut rest = &upsilons[..];
            for &(phi, frequency_of_extensions) in &candidates {
                let count = rest.iter().take_while(|(u, _)| self.proc.value(*u).phi() == Some(phi)).count();
                let of_candidate = &rest[..count];
                rest = &rest[count..];
                if self.phis_kept_zero_extended.contains(&phi) {
                    continue;
                }
                let mut frequency_of_moves = 0.0;
                for &(upsilon, frequency) in of_candidate {
                    let child = self.ch(upsilon, 0);
                    if child != phi && self.may_have_upper_half(child) {
                        frequency_of_moves += frequency;
                    }
                }
                if frequency_of_extensions > 2.0 * frequency_of_moves {
                    self.phis_kept_zero_extended.insert(phi);
                    changed = true;
                }
            }
        }
    }

    pub(crate) fn move_to_tmp(&mut self, opcode: A, source: Arg, dest: Tmp) {
        match opcode {
            A::Move => {}
            A::MoveFloat if source.is_zero_reg() => {
                self.append(A::MoveFloat, &[Arg::fp_imm32(0), dest.into()]);
                return;
            }
            A::MoveDouble if source.is_zero_reg() => {
                self.append(A::MoveDouble, &[Arg::fp_imm64(0), dest.into()]);
                return;
            }
            A::MoveFloat | A::MoveDouble | A::MoveVector => {}
            _ => unreachable!("bad move opcode"),
        }
        self.append(opcode, &[source, dest.into()]);
    }

    pub(crate) fn try_opcode_for_type(&self, op32: A, op64: A, op_double: A, op_float: A, ty: Type) -> A {
        match ty {
            Type::Int32 => op32,
            Type::Int64 => op64,
            Type::Float => op_float,
            Type::Double => op_double,
            _ => A::Oops,
        }
    }

    pub(crate) fn try_opcode_for_int_type(&self, op32: A, op64: A, ty: Type) -> A {
        self.try_opcode_for_type(op32, op64, A::Oops, A::Oops, ty)
    }

    pub(crate) fn opcode_for_type(&self, op32: A, op64: A, op_double: A, op_float: A, ty: Type) -> A {
        let opcode = self.try_opcode_for_type(op32, op64, op_double, op_float, ty);
        assert!(opcode != A::Oops);
        opcode
    }

    pub(crate) fn append_un_op(&mut self, op32: A, op64: A, op_double: A, op_float: A, value: ValueId) {
        let opcode = self.opcode_for_type(op32, op64, op_double, op_float, self.ty(value));
        let result = self.tmp(self.value);
        let addr = self.load_promise(value);
        if self.is_valid_form(opcode, &[addr.kind(), ArgKind::Tmp]) && self.can_read_in_place(value, Self::max_width_read(opcode)) {
            let a = addr.consume(self);
            let inst = Inst::new(opcode, self.origin(), &[a, result.into()]);
            self.push(addr.wrap(inst));
            return;
        }
        if self.is_valid_form(opcode, &[ArgKind::Tmp, ArgKind::Tmp]) {
            let t = self.ta(value);
            self.append(opcode, &[t, result.into()]);
            return;
        }
        let t = self.ta(value);
        self.append(relaxed_move_for_type(self.ty(self.value)), &[t, result.into()]);
        self.append(opcode, &[result.into()]);
    }

    pub(crate) fn append_un_op_int(&mut self, op32: A, op64: A, value: ValueId) {
        self.append_un_op(op32, op64, A::Oops, A::Oops, value);
    }

    pub(crate) fn opcode_based_on_shift_kind(&self, opcode: Opcode, shl32: A, shl64: A, sshr32: A, sshr64: A, zshr32: A, zshr64: A) -> A {
        let ty = self.ty(self.value);
        match opcode {
            Shl => self.try_opcode_for_int_type(shl32, shl64, ty),
            SShr => self.try_opcode_for_int_type(sshr32, sshr64, ty),
            ZShr => self.try_opcode_for_int_type(zshr32, zshr64, ty),
            _ => A::Oops,
        }
    }

    fn transitively_uses(&mut self, phi: ValueId, target: ValueId) -> bool {
        if self.phi_children.is_none() {
            self.phi_children = Some(PhiChildren::new(self.proc));
        }
        let children = self.phi_children.as_ref().unwrap();
        let mut worklist = vec![phi];
        let mut seen = HashSet::default();
        while let Some(p) = worklist.pop() {
            if !seen.insert(p) {
                continue;
            }
            for &upsilon in children.upsilons(p) {
                let child = self.proc.child(upsilon, 0);
                if child == target {
                    return true;
                }
                if self.proc.opcode(child) == Phi {
                    worklist.push(child);
                }
            }
        }
        false
    }

    pub(crate) fn prefer_right_for_result(&mut self, left: ValueId, right: ValueId) -> bool {
        let me = self.value;
        let left_is_phi_with_this = self.op(left) == Phi && self.transitively_uses(left, me);
        let right_is_phi_with_this = self.op(right) == Phi && self.transitively_uses(right, me);
        if left_is_phi_with_this != right_is_phi_with_this {
            return right_is_phi_with_this;
        }
        if self.use_counts.num_using_instructions(right) != 1 {
            return false;
        }
        if self.use_counts.num_using_instructions(left) != 1 {
            return true;
        }
        if let (Some(r), Some(l)) = (self.owner(right), self.owner(left)) {
            if self.dominators.strictly_dominates(r, l) {
                return false;
            }
        }
        true
    }

    pub(crate) fn append_bin_op(&mut self, op32: A, op64: A, op_double: A, op_float: A, commutative: bool, left: ValueId, right: ValueId) {
        let opcode = self.opcode_for_type(op32, op64, op_double, op_float, self.ty(left));
        let result = self.tmp(self.value);
        let ty = self.ty(self.value);
        use ArgKind::Tmp as T;

        if self.is_valid_form(opcode, &[ArgKind::Imm, T, T]) {
            if commutative {
                if self.imm(right).is_set() {
                    let (i, l) = (self.imm(right), self.ta(left));
                    self.append(opcode, &[i, l, result.into()]);
                    return;
                }
            } else if self.imm(left).is_set() {
                let (i, r) = (self.imm(left), self.ta(right));
                self.append(opcode, &[i, r, result.into()]);
                return;
            }
        }
        if self.is_valid_form(opcode, &[ArgKind::BitImm, T, T]) {
            if commutative {
                let a = self.bit_imm(right);
                if a.is_set() {
                    let l = self.ta(left);
                    self.append(opcode, &[a, l, result.into()]);
                    return;
                }
            } else {
                let a = self.bit_imm(left);
                if a.is_set() {
                    let r = self.ta(right);
                    self.append(opcode, &[a, r, result.into()]);
                    return;
                }
            }
        }
        if self.is_valid_form(opcode, &[ArgKind::BitImm64, T, T]) {
            if commutative {
                let a = self.bit_imm64(right);
                if a.is_set() {
                    let l = self.ta(left);
                    self.append(opcode, &[a, l, result.into()]);
                    return;
                }
            } else {
                let a = self.bit_imm64(left);
                if a.is_set() {
                    let r = self.ta(right);
                    self.append(opcode, &[a, r, result.into()]);
                    return;
                }
            }
        }
        if self.imm(right).is_set() && self.is_valid_form(opcode, &[T, ArgKind::Imm, T]) {
            let (l, i) = (self.ta(left), self.imm(right));
            self.append(opcode, &[l, i, result.into()]);
            return;
        }

        if left != right {
            let left_addr = self.load_promise(left);
            if self.is_valid_form(opcode, &[left_addr.kind(), T, T]) {
                let a = left_addr.consume(self);
                let r = self.ta(right);
                let inst = Inst::new(opcode, self.origin(), &[a, r, result.into()]);
                self.push(left_addr.wrap(inst));
                return;
            }
            if commutative && self.is_valid_form(opcode, &[left_addr.kind(), T]) {
                let r = self.ta(right);
                self.append(relaxed_move_for_type(ty), &[r, result.into()]);
                let a = left_addr.consume(self);
                let inst = Inst::new(opcode, self.origin(), &[a, result.into()]);
                self.push(left_addr.wrap(inst));
                return;
            }
            let right_addr = self.load_promise(right);
            if self.is_valid_form(opcode, &[T, right_addr.kind(), T]) {
                let l = self.ta(left);
                let a = right_addr.consume(self);
                let inst = Inst::new(opcode, self.origin(), &[l, a, result.into()]);
                self.push(right_addr.wrap(inst));
                return;
            }
            if commutative && self.is_valid_form(opcode, &[right_addr.kind(), T, T]) {
                let a = right_addr.consume(self);
                let l = self.ta(left);
                let inst = Inst::new(opcode, self.origin(), &[a, l, result.into()]);
                self.push(right_addr.wrap(inst));
                return;
            }
            if self.is_valid_form(opcode, &[right_addr.kind(), T]) {
                let l = self.ta(left);
                self.append(relaxed_move_for_type(ty), &[l, result.into()]);
                let a = right_addr.consume(self);
                let inst = Inst::new(opcode, self.origin(), &[a, result.into()]);
                self.push(right_addr.wrap(inst));
                return;
            }
        }

        if self.imm(right).is_set() && self.is_valid_form(opcode, &[ArgKind::Imm, T]) {
            let l = self.ta(left);
            self.append(relaxed_move_for_type(ty), &[l, result.into()]);
            let i = self.imm(right);
            self.append(opcode, &[i, result.into()]);
            return;
        }
        if self.is_valid_form(opcode, &[T, T, T]) {
            let (l, r) = (self.ta(left), self.ta(right));
            self.append(opcode, &[l, r, result.into()]);
            return;
        }
        if commutative && self.prefer_right_for_result(left, right) {
            let r = self.ta(right);
            self.append(relaxed_move_for_type(ty), &[r, result.into()]);
            let l = self.ta(left);
            self.append(opcode, &[l, result.into()]);
            return;
        }
        let l = self.ta(left);
        self.append(relaxed_move_for_type(ty), &[l, result.into()]);
        let r = self.ta(right);
        self.append(opcode, &[r, result.into()]);
    }

    pub(crate) fn append_shift(&mut self, op32: A, op64: A, value: ValueId, amount: ValueId) {
        let opcode = self.opcode_for_type(op32, op64, A::Oops, A::Oops, self.ty(value));
        let me = self.value;
        if self.imm(amount).is_set() {
            if self.is_valid_form(opcode, &[ArgKind::Tmp, ArgKind::Imm, ArgKind::Tmp]) {
                let (v, i, r) = (self.ta(value), self.imm(amount), self.ta(me));
                self.append(opcode, &[v, i, r]);
                return;
            }
            if self.is_valid_form(opcode, &[ArgKind::Imm, ArgKind::Tmp]) {
                let (v, r) = (self.ta(value), self.ta(me));
                self.append(A::Move, &[v, r]);
                let i = self.imm(amount);
                self.append(opcode, &[i, r]);
                return;
            }
        }
        if self.is_valid_form(opcode, &[ArgKind::Tmp, ArgKind::Tmp, ArgKind::Tmp]) {
            let (v, a, r) = (self.ta(value), self.ta(amount), self.ta(me));
            self.append(opcode, &[v, a, r]);
            return;
        }
        let (v, r) = (self.ta(value), self.ta(me));
        self.append(A::Move, &[v, r]);
        let a = self.ta(amount);
        let ecx = Arg::from(self.ecx);
        self.append(A::Move, &[a, ecx]);
        self.append(opcode, &[ecx, r]);
    }

    pub(crate) fn try_append_store_un_op(&mut self, op32: A, op64: A, value: ValueId) -> bool {
        let opcode = self.try_opcode_for_int_type(op32, op64, self.ty(value));
        if opcode == A::Oops {
            return false;
        }
        let store_addr = self.addr(self.value, AddrRequestMode::NoRestriction);
        let load_promise = self.load_promise(value);
        if load_promise.peek() != store_addr {
            return false;
        }
        if !self.is_valid_form(opcode, &[store_addr.kind()]) {
            return false;
        }
        load_promise.consume(self);
        let inst = load_promise.wrap(Inst::new(opcode, self.origin(), &[store_addr]));
        let inst = self.trapping_inst_for(self.value, inst);
        self.push(inst);
        true
    }

    pub(crate) fn try_append_store_bin_op(&mut self, op32: A, op64: A, commutative: bool, left: ValueId, right: ValueId) -> bool {
        let opcode = self.try_opcode_for_int_type(op32, op64, self.ty(left));
        if opcode == A::Oops {
            return false;
        }
        if self.has_fence(self.value) {
            return false;
        }
        let store_addr = self.addr(self.value, AddrRequestMode::NoRestriction);
        let store_opcode = self.op(self.value);
        let get_load_promise = |this: &mut Self, load: ValueId| -> ArgPromise {
            let ok = match store_opcode {
                Store => this.op(load) == Load,
                Store8 => matches!(this.op(load), Load8Z | Load8S),
                Store16 => matches!(this.op(load), Load16Z | Load16S),
                _ => false,
            };
            if !ok {
                return ArgPromise::none();
            }
            this.load_promise_any_opcode(load, AddrRequestMode::NoRestriction)
        };
        let mut load_promise = get_load_promise(self, left);
        let mut other_value = None;
        if load_promise.peek() == store_addr {
            other_value = Some(right);
        } else if commutative {
            load_promise = get_load_promise(self, right);
            if load_promise.peek() == store_addr {
                other_value = Some(left);
            }
        }
        let Some(other_value) = other_value else { return false };
        if self.is_valid_form(opcode, &[ArgKind::Imm, store_addr.kind()]) && self.imm(other_value).is_set() {
            load_promise.consume(self);
            let i = self.imm(other_value);
            let inst = load_promise.wrap(Inst::new(opcode, self.origin(), &[i, store_addr]));
            let inst = self.trapping_inst_for(self.value, inst);
            self.push(inst);
            return true;
        }
        if !self.is_valid_form(opcode, &[ArgKind::Tmp, store_addr.kind()]) {
            return false;
        }
        load_promise.consume(self);
        let t = self.ta(other_value);
        let inst = load_promise.wrap(Inst::new(opcode, self.origin(), &[t, store_addr]));
        let inst = self.trapping_inst_for(self.value, inst);
        self.push(inst);
        true
    }

    pub(crate) fn create_store(&mut self, kind: AirKind, value: ValueId, dest: Arg) -> Inst {
        let imm_value = self.imm(value);
        if imm_value.is_set() {
            if imm_value.value() == 0 {
                let zero_ok = match kind.opcode {
                    A::Store8 => dest.is_valid_form(A::Move, Some(AirWidth::W8)),
                    A::Store16 => dest.is_valid_form(A::Move, Some(AirWidth::W16)),
                    A::Move32 => dest.is_valid_form(kind.opcode, Some(AirWidth::W32)),
                    A::Move => dest.is_valid_form(kind.opcode, Some(AirWidth::W64)),
                    _ => false,
                };
                if zero_ok && self.is_valid_form(kind.opcode, &[ArgKind::ZeroReg, dest.kind()]) {
                    return Inst::new(kind, self.origin(), &[self.zero_reg(), dest]);
                }
            }
            if self.is_valid_form(kind.opcode, &[ArgKind::Imm, dest.kind()]) {
                return Inst::new(kind, self.origin(), &[imm_value, dest]);
            }
        }
        let t = self.ta(value);
        Inst::new(kind, self.origin(), &[t, dest])
    }

    pub(crate) fn store_opcode(&self, width: B3Width, bank: AirBank) -> A {
        match width {
            B3Width::W8 => A::Store8,
            B3Width::W16 => A::Store16,
            B3Width::W32 => {
                if bank == AirBank::GP {
                    A::Move32
                } else {
                    A::MoveFloat
                }
            }
            B3Width::W64 => {
                if bank == AirBank::GP {
                    A::Move
                } else {
                    A::MoveDouble
                }
            }
            B3Width::W128 => {
                assert!(self.proc.policy().allows_simd);
                A::MoveVector
            }
        }
    }

    pub(crate) fn append_store(&mut self, value: ValueId, dest: Arg) {
        let width = self.access_width(value);
        let mut kind: AirKind;
        if self.has_fence(value) {
            if IS_X86 {
                let mut kind = AirKind::new(op_for_width(width, [A::Xchg8, A::Xchg16, A::Xchg32, A::Xchg64]));
                kind.effects = true;
                let swap_tmp = self.code.new_tmp(AirBank::GP);
                let child = self.ch(value, 0);
                let c = self.ta(child);
                self.append(relaxed_move_for_type(self.access_type(value)), &[c, swap_tmp.into()]);
                self.append(kind, &[swap_tmp.into(), dest]);
                return;
            }
            kind = AirKind::new(op_for_width(width, [A::StoreRel8, A::StoreRel16, A::StoreRel32, A::StoreRel64]));
        } else {
            kind = AirKind::new(self.store_opcode(width, self.access_bank(value)));
        }
        kind.effects |= self.traps(value);
        let child = self.ch(value, 0);
        let inst = self.create_store(kind, child, dest);
        self.push(inst);
    }

    pub(crate) fn append(&mut self, kind: impl Into<AirKind>, args: &[Arg]) {
        let inst = Inst::new(kind, self.origin(), args);
        self.insts.push(inst);
    }

    pub(crate) fn append_trapping(&mut self, kind: impl Into<AirKind>, args: &[Arg]) {
        let inst = Inst::new(kind, self.origin(), args);
        let inst = self.trapping_inst_for(self.value, inst);
        self.insts.push(inst);
    }

    pub(crate) fn push(&mut self, inst: Inst) {
        self.insts.push(inst);
    }

    fn finish_appending_instructions(&mut self, target: AirBlockId) {
        let insts = std::mem::take(&mut self.insts);
        let starts = std::mem::take(&mut self.starts);
        let mut slots: Vec<Option<Inst>> = insts.into_iter().map(Some).collect();
        let list = &mut self.code.block_mut(target).insts;
        let mut end = slots.len();
        for &start in starts.iter().rev() {
            for slot in &mut slots[start..end] {
                list.push(slot.take().unwrap());
            }
            end = start;
        }
    }

    pub(crate) fn new_block(&mut self) -> AirBlockId {
        let after = self.air_block(self.block);
        self.block_insertion_set.insert_after(self.code, after, self.code.block(after).frequency())
    }

    pub(crate) fn split_block(&mut self) -> (AirBlockId, AirBlockId) {
        let block = self.air_block(self.block);
        let next = self.block_insertion_set.insert_after(self.code, block, self.code.block(block).frequency());
        self.finish_appending_instructions(next);
        let successors = std::mem::take(&mut self.code.block_mut(block).successors);
        self.code.block_mut(next).successors = successors;
        self.starts.push(self.insts.len());
        (block, next)
    }

    pub(crate) fn block_append(&mut self, block: AirBlockId, kind: impl Into<AirKind>, args: &[Arg]) {
        let inst = Inst::new(kind, self.origin(), args);
        self.code.block_mut(block).insts.push(inst);
    }

    pub(crate) fn block_append_inst(&mut self, block: AirBlockId, inst: Inst) {
        self.code.block_mut(block).insts.push(inst);
    }

    pub(crate) fn set_successors(&mut self, block: AirBlockId, successors: &[AirFrequentedBlock]) {
        self.code.block_mut(block).successors = successors.to_vec();
    }

    fn register_of_parameter(&self, mut value: ValueId) -> Option<crate::value_rep::Reg> {
        while matches!(self.op(value), Identity | Trunc) {
            value = self.ch(value, 0);
        }
        if self.op(value) == ArgumentReg { Some(self.proc.value(value).argument_reg()) } else { None }
    }

    pub(crate) fn append_moves_to_registers(&mut self, moves: &mut Vec<MoveToRegister>) {
        let root_frequency = self.proc.block(self.proc.root()).frequency;
        let is_reached_by_few_runs = 2.0 * self.proc.block(self.block).frequency <= root_frequency;
        while !moves.is_empty() {
            let mut next = 0;
            if is_reached_by_few_runs {
                next = (0..moves.len())
                    .find(|&i| !(0..moves.len()).any(|j| j != i && self.register_of_parameter(moves[j].value) == Some(moves[i].reg)))
                    .unwrap_or(0);
            }
            let value = moves[next].value;
            let reg = moves[next].reg;
            let source = self.imm_or_tmp_or_zero_reg(value);
            self.move_to_tmp(relaxed_move_for_type(self.ty(value)), source, Tmp::from(reg.to_air()));
            moves.remove(next);
        }
    }

    pub(crate) fn fill_stackmap(&mut self, args: &mut Vec<Arg>, stackmap: ValueId, num_skipped: usize) {
        let mut moves_to_registers = Vec::new();
        let extends = self.proc.policy().selection.extends_instruction_selection;
        for i in num_skipped..self.num_children(stackmap) {
            let child = self.ch(stackmap, i);
            let rep = self.proc.value(stackmap).stackmap().unwrap().rep(i);
            let arg;
            match rep.kind() {
                ValueRepKind::WarmAny | ValueRepKind::ColdAny | ValueRepKind::LateColdAny => {
                    let cv = self.proc.value(child);
                    if self.imm(child).is_set() {
                        arg = self.imm(child);
                    } else if cv.has_int64() {
                        arg = Arg::big_imm(cv.as_int64());
                    } else if cv.has_double() && self.can_be_internal(child) {
                        let bits = cv.as_double().to_bits() as i64;
                        self.commit(child);
                        arg = Arg::big_imm(bits);
                    } else if cv.has_float() && self.can_be_internal(child) {
                        let bits = cv.as_float().to_bits() as u64 as i64;
                        self.commit(child);
                        arg = Arg::big_imm(bits);
                    } else {
                        arg = self.ta(child);
                    }
                }
                ValueRepKind::SomeRegister | ValueRepKind::SomeLateRegister => arg = self.ta(child),
                ValueRepKind::SomeRegisterWithClobber => {
                    let dst = self.code.new_tmp(air_bank(self.ty(child)));
                    let source = self.imm_or_tmp_or_zero_reg(child);
                    self.move_to_tmp(relaxed_move_for_type(self.ty(child)), source, dst);
                    arg = dst.into();
                }
                ValueRepKind::LateRegister | ValueRepKind::Register => {
                    let reg = rep.get_reg();
                    {
                        let s = self.proc.value_mut(stackmap).stackmap_mut().unwrap();
                        if rep.kind() == ValueRepKind::LateRegister {
                            s.late_clobbered.remove(reg);
                        }
                        s.early_clobbered.remove(reg);
                    }
                    let dst = Tmp::from(reg.to_air());
                    if extends {
                        moves_to_registers.push(MoveToRegister { value: child, reg });
                    } else {
                        let source = self.imm_or_tmp_or_zero_reg(child);
                        self.move_to_tmp(relaxed_move_for_type(self.ty(child)), source, dst);
                    }
                    arg = dst.into();
                }
                ValueRepKind::StackArgument => {
                    arg = Arg::call_arg(rep.offset_from_sp() as i32);
                    let inst = self.create_store(AirKind::new(move_for_type(self.ty(child))), child, arg);
                    let inst = self.trapping_inst_for(self.value, inst);
                    self.push(inst);
                }
                _ => unreachable!("bad stackmap rep"),
            }
            args.push(arg);
        }
        self.append_moves_to_registers(&mut moves_to_registers);
    }

    pub(crate) fn stackmap_info(&self, stackmap: ValueId, is_terminal: bool) -> specials::StackmapInfo {
        let value = self.proc.value(stackmap);
        let data = value.stackmap().unwrap();
        specials::StackmapInfo {
            value: stackmap,
            origin: value.origin,
            child_types: value.children.iter().map(|&c| self.proc.ty(c)).collect(),
            reps: data.reps.clone(),
            early_clobbered: data.early_clobbered.to_air(),
            late_clobbered: data.late_clobbered.to_air(),
            runs_without_frame: data.runs_without_frame,
            generator: data.generator.clone(),
            used_registers: std::cell::RefCell::new(data.used_registers.to_air()),
            is_terminal,
        }
    }

    pub(crate) fn append_patch(&mut self, stackmap: ValueId, args: Vec<Arg>) {
        self.proc.value_mut(stackmap).stackmap_mut().unwrap().constraints_frozen = true;
        let inst = Inst::with_vec(A::Patch, air_origin(stackmap), args);
        self.push(inst);
    }

    pub(crate) fn add_special(&mut self, special: Box<dyn overture_air::special::Special>) -> Arg {
        Arg::special(self.code.add_special(special))
    }

    pub(crate) fn unused_rep(&self) -> ValueRep {
        ValueRep::default()
    }
}
