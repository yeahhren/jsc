// Ported from JavaScriptCore b3/B3LowerToAir.cpp, BSD-2-Clause, Copyright Apple Inc. and the V8 project authors

use super::{ArgPromise, LowerToAir, MoveConditionallyConfig, IS_X86};
use crate::opcode::*;
use crate::types::Type;
use crate::value::ValueId;
use overture_air::arg::{Arg, ArgKind};
use overture_air::inst::Inst;
use overture_air::masm::{DoubleCondition as D, RelationalCondition as R, ResultCondition};
use overture_air::opcode::Opcode as A;

#[derive(Clone, Copy)]
pub(crate) enum CompareMode {
    Branch,
    Compare,
    Select { then_case: ValueId, else_case: ValueId, double_result: bool },
}

fn relational_for(opcode: Opcode) -> Option<R> {
    Some(match opcode {
        Equal => R::Equal,
        NotEqual => R::NotEqual,
        LessThan => R::LessThan,
        GreaterThan => R::GreaterThan,
        LessEqual => R::LessThanOrEqual,
        GreaterEqual => R::GreaterThanOrEqual,
        Above => R::Above,
        Below => R::Below,
        AboveEqual => R::AboveOrEqual,
        BelowEqual => R::BelowOrEqual,
        _ => return None,
    })
}

fn double_for(opcode: Opcode) -> Option<D> {
    Some(match opcode {
        Equal => D::DoubleEqualAndOrdered,
        NotEqual => D::DoubleNotEqualOrUnordered,
        LessThan => D::DoubleLessThanAndOrdered,
        GreaterThan => D::DoubleGreaterThanAndOrdered,
        LessEqual => D::DoubleLessThanOrEqualAndOrdered,
        GreaterEqual => D::DoubleGreaterThanOrEqualAndOrdered,
        EqualOrUnordered => D::DoubleEqualOrUnordered,
        _ => return None,
    })
}

pub(crate) fn select_config() -> MoveConditionallyConfig {
    MoveConditionallyConfig {
        move_conditionally32: A::MoveConditionally32,
        move_conditionally64: A::MoveConditionally64,
        move_conditionally_test32: A::MoveConditionallyTest32,
        move_conditionally_test64: A::MoveConditionallyTest64,
        move_conditionally_double: A::MoveConditionallyDouble,
        move_conditionally_float: A::MoveConditionallyFloat,
        move_conditionally_double_with_zero: A::MoveConditionallyDoubleWithZero,
        move_conditionally_float_with_zero: A::MoveConditionallyFloatWithZero,
    }
}

pub(crate) fn double_select_config() -> MoveConditionallyConfig {
    MoveConditionallyConfig {
        move_conditionally32: A::MoveDoubleConditionally32,
        move_conditionally64: A::MoveDoubleConditionally64,
        move_conditionally_test32: A::MoveDoubleConditionallyTest32,
        move_conditionally_test64: A::MoveDoubleConditionallyTest64,
        move_conditionally_double: A::MoveDoubleConditionallyDouble,
        move_conditionally_float: A::MoveDoubleConditionallyFloat,
        move_conditionally_double_with_zero: A::MoveDoubleConditionallyDoubleWithZero,
        move_conditionally_float_with_zero: A::MoveDoubleConditionallyFloatWithZero,
    }
}

impl<'a> LowerToAir<'a> {
    fn finish_compare(&mut self, mode: CompareMode, family: usize, opcode_by_mode: [A; 3], args: &mut Vec<Arg>, promise: Option<ArgPromise>) -> bool {
        let opcode = match mode {
            CompareMode::Branch => opcode_by_mode[0],
            CompareMode::Compare => opcode_by_mode[1],
            CompareMode::Select { double_result, .. } => {
                let config = if double_result { double_select_config() } else { select_config() };
                [
                    config.move_conditionally32,
                    config.move_conditionally64,
                    config.move_conditionally_test32,
                    config.move_conditionally_test64,
                    config.move_conditionally_double,
                    config.move_conditionally_float,
                ][family]
            }
        };
        let _ = opcode_by_mode[2];
        let mut kinds: Vec<ArgKind> = args.iter().map(|a| a.kind()).collect();
        if let Some(p) = &promise {
            kinds.push(p.kind());
        }
        match mode {
            CompareMode::Branch => {}
            CompareMode::Compare => kinds.push(ArgKind::Tmp),
            CompareMode::Select { .. } => {
                kinds.extend([ArgKind::Tmp, ArgKind::Tmp, ArgKind::Tmp]);
            }
        }
        if !self.is_valid_form(opcode, &kinds) {
            let mut fallback = kinds.clone();
            if let CompareMode::Select { .. } = mode {
                fallback.pop();
                fallback.pop();
                fallback.pop();
                fallback.extend([ArgKind::Tmp, ArgKind::Tmp]);
                if !self.is_valid_form(opcode, &fallback) {
                    return false;
                }
            } else {
                return false;
            }
        }
        if let Some(p) = &promise {
            let a = p.consume(self);
            args.push(a);
        }
        let me = self.value;
        match mode {
            CompareMode::Branch => {}
            CompareMode::Compare => args.push(self.ta(me)),
            CompareMode::Select { then_case, else_case, .. } => {
                let result = self.tmp(me);
                let mut kinds3: Vec<ArgKind> = args.iter().map(|a| a.kind()).collect();
                kinds3.extend([ArgKind::Tmp, ArgKind::Tmp, ArgKind::Tmp]);
                if self.is_valid_form(opcode, &kinds3) {
                    let t = self.ta(then_case);
                    let e = self.ta(else_case);
                    args.extend([t, e, result.into()]);
                } else {
                    let e = self.ta(else_case);
                    self.append(super::relaxed_move_for_type(self.ty(me)), &[e, result.into()]);
                    let t = self.ta(then_case);
                    args.extend([t, result.into()]);
                }
            }
        }
        let mut inst = Inst::with_vec(opcode, self.origin(), std::mem::take(args));
        if let Some(p) = promise {
            inst = p.wrap(inst);
        }
        self.push(inst);
        true
    }

    fn try_compare_int(&mut self, mode: CompareMode, cond: R, left: ValueId, right: ValueId, inverted: bool) -> bool {
        let is64 = self.ty(left) == Type::Int64;
        let family = if is64 { 1 } else { 0 };
        let ops = if is64 { [A::Branch64, A::Compare64, A::Oops] } else { [A::Branch32, A::Compare32, A::Oops] };
        let cond_arg = Arg::rel_cond(cond).inverted(inverted);
        let right_imm = self.imm(right);
        if right_imm.is_set() {
            let l = self.ta(left);
            let mut args = vec![cond_arg, l, right_imm];
            if self.try_finish(mode, family, ops, &mut args) {
                return true;
            }
        }
        let left_imm = self.imm(left);
        if left_imm.is_set() {
            let r = self.ta(right);
            let mut args = vec![cond_arg.flipped(true), r, left_imm];
            if self.try_finish(mode, family, ops, &mut args) {
                return true;
            }
        }
        let l = self.ta(left);
        let r = self.ta(right);
        let mut args = vec![cond_arg, l, r];
        self.try_finish(mode, family, ops, &mut args)
    }

    fn try_finish(&mut self, mode: CompareMode, family: usize, ops: [A; 3], args: &mut Vec<Arg>) -> bool {
        let saved = args.clone();
        if self.finish_compare(mode, family, ops, args, None) {
            return true;
        }
        *args = saved;
        false
    }

    fn try_test(&mut self, mode: CompareMode, cond: ResultCondition, value: ValueId, mask: Option<ValueId>, inverted: bool) -> bool {
        let is64 = self.ty(value) == Type::Int64;
        let family = if is64 { 3 } else { 2 };
        let ops = if is64 { [A::BranchTest64, A::Test64, A::Oops] } else { [A::BranchTest32, A::Test32, A::Oops] };
        let cond_arg = Arg::res_cond(cond).inverted(inverted);
        if let Some(mask) = mask {
            let m = self.bit_imm(mask);
            let m = if m.is_set() { m } else { self.imm(mask) };
            if m.is_set() {
                let v = self.ta(value);
                let mut args = vec![cond_arg, v, m];
                if self.try_finish(mode, family, ops, &mut args) {
                    return true;
                }
            }
            let v = self.ta(value);
            let m = self.ta(mask);
            let mut args = vec![cond_arg, v, m];
            return self.try_finish(mode, family, ops, &mut args);
        }
        let v = self.ta(value);
        let mut args = vec![cond_arg, v, v];
        self.try_finish(mode, family, ops, &mut args)
    }

    fn try_compare_fp(&mut self, mode: CompareMode, cond: D, left: ValueId, right: ValueId, inverted: bool) -> bool {
        let is_float = self.ty(left) == Type::Float;
        let family = if is_float { 5 } else { 4 };
        let ops = if is_float { [A::BranchFloat, A::CompareFloat, A::Oops] } else { [A::BranchDouble, A::CompareDouble, A::Oops] };
        let cond_arg = Arg::double_cond(cond).inverted(inverted);
        let l = self.ta(left);
        let r = self.ta(right);
        let mut args = vec![cond_arg, l, r];
        self.try_finish(mode, family, ops, &mut args)
    }

    pub(crate) fn create_generic_compare(&mut self, mut value: ValueId, mode: CompareMode) {
        let mut inverted = false;
        loop {
            let op = self.op(value);
            let child_is_int = |s: &Self, v: ValueId| s.ty(v).is_int();
            if op == Equal && self.num_children(value) == 2 && self.is_int(self.ch(value, 1), 0) && child_is_int(self, self.ch(value, 0)) && self.can_be_internal(value) {
                if self.ty(self.ch(value, 0)) == Type::Int32 || self.returns_bool(self.ch(value, 0)) {
                    self.commit(value);
                    value = self.ch(value, 0);
                    inverted = !inverted;
                    continue;
                }
            }
            if op == NotEqual && self.is_int(self.ch(value, 1), 0) && child_is_int(self, self.ch(value, 0)) && self.can_be_internal(value) {
                self.commit(value);
                value = self.ch(value, 0);
                continue;
            }
            if op == BitXor && self.is_int(self.ch(value, 1), 1) && self.returns_bool(self.ch(value, 0)) && self.can_be_internal(value) {
                self.commit(value);
                value = self.ch(value, 0);
                inverted = !inverted;
                continue;
            }
            break;
        }

        let op = self.op(value);
        let root = value == self.value;
        if root || self.can_be_internal(value) || self.owner(value).is_none() {
            if self.num_children(value) == 2 {
                let left = self.ch(value, 0);
                let right = self.ch(value, 1);
                if self.ty(left).is_int() {
                    if let Some(cond) = relational_for(op) {
                        if self.try_compare_int(mode, cond, left, right, inverted) {
                            if !root {
                                self.commit(value);
                            }
                            return;
                        }
                    }
                    if op == BitAnd && (IS_X86 || !matches!(mode, CompareMode::Compare)) {
                        if self.try_test(mode, ResultCondition::NonZero, left, Some(right), inverted) {
                            if !root {
                                self.commit(value);
                            }
                            return;
                        }
                    }
                } else if self.ty(left).is_float() {
                    if let Some(cond) = double_for(op) {
                        if self.try_compare_fp(mode, cond, left, right, inverted) {
                            if !root {
                                self.commit(value);
                            }
                            return;
                        }
                    }
                }
            }
        }

        if self.try_test(mode, ResultCondition::NonZero, value, None, inverted) {
            return;
        }
        let zero = Arg::imm(0);
        let v = self.ta(value);
        let is64 = self.ty(value) == Type::Int64;
        let ops = if is64 { [A::Branch64, A::Compare64, A::Oops] } else { [A::Branch32, A::Compare32, A::Oops] };
        let mut args = vec![Arg::rel_cond(R::NotEqual).inverted(inverted), v, zero];
        let ok = self.try_finish(mode, if is64 { 1 } else { 0 }, ops, &mut args);
        assert!(ok, "no compare form");
    }

    pub(crate) fn create_branch(&mut self, value: ValueId) {
        self.create_generic_compare(value, CompareMode::Branch);
    }

    pub(crate) fn create_compare(&mut self, value: ValueId) {
        self.create_generic_compare(value, CompareMode::Compare);
    }

    pub(crate) fn create_select(&mut self, value: ValueId, then_case: ValueId, else_case: ValueId) {
        let double_result = self.ty(self.value).is_float();
        self.create_generic_compare(value, CompareMode::Select { then_case, else_case, double_result });
    }
}
