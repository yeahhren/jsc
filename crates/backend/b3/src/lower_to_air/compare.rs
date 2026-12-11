// Ported from JavaScriptCore b3/B3LowerToAir.cpp, BSD-2-Clause, Copyright Apple Inc. and the V8 project authors

use super::{air_width, relaxed_move_for_type, AddrRequestMode, ArgPromise, LowerToAir, MoveConditionallyConfig};
use crate::opcode::*;
use crate::types::Type;
use crate::value::ValueId;
use overture_air::arg::{Arg, ArgKind, Signedness};
use overture_air::inst::Inst;
use overture_air::masm::{DoubleCondition as D, RelationalCondition as R, ResultCondition};
use overture_air::opcode::Opcode as A;
use overture_air::width::Width;

#[derive(Clone, Copy)]
pub(crate) enum CompareMode {
    Branch,
    Compare,
    Select(MoveConditionallyConfig),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FusionResult {
    CannotFuse,
    FuseAndCommit,
    Fuse,
}

#[derive(Clone, Copy)]
enum Form {
    Rel(Width),
    Test(Width),
    Double,
    Float,
}

#[derive(Clone, Copy)]
struct State {
    mode: CompareMode,
    inverted: bool,
    can_commit_internal: bool,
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
    fn promise_kinds(cond: Arg, promises: &[ArgPromise]) -> Option<Vec<ArgKind>> {
        let mut kinds = vec![cond.kind()];
        for p in promises {
            if !p.is_set() {
                return None;
            }
            kinds.push(p.kind());
        }
        Some(kinds)
    }

    fn consume_into(&mut self, opcode: A, cond: Arg, promises: &[ArgPromise], tail: &[Arg]) -> Inst {
        let mut args = vec![cond];
        for p in promises {
            let a = p.consume(self);
            args.push(a);
        }
        args.extend_from_slice(tail);
        let mut inst = Inst::with_vec(opcode, self.origin(), args);
        for p in promises.iter().rev() {
            inst = p.wrap(inst);
        }
        inst
    }

    fn branch_inst(&mut self, opcode: A, cond: Arg, promises: &[ArgPromise]) -> Option<Inst> {
        let kinds = Self::promise_kinds(cond, promises)?;
        if !self.is_valid_form(opcode, &kinds) {
            return None;
        }
        Some(self.consume_into(opcode, cond, promises, &[]))
    }

    fn compare_inst(&mut self, opcode: A, cond: Arg, promises: &[ArgPromise]) -> Option<Inst> {
        let mut kinds = Self::promise_kinds(cond, promises)?;
        kinds.push(ArgKind::Tmp);
        if !self.is_valid_form(opcode, &kinds) {
            return None;
        }
        let me = self.value;
        let result = self.ta(me);
        Some(self.consume_into(opcode, cond, promises, &[result]))
    }

    fn select_inst(&mut self, opcode: A, cond: Arg, promises: &[ArgPromise], allow_zero_reg: bool) -> Option<Inst> {
        let kinds = Self::promise_kinds(cond, promises)?;
        let me = self.value;
        let (then_case, else_case) = (self.ch(me, 1), self.ch(me, 2));
        let with = |tail: &[ArgKind]| {
            let mut k = kinds.clone();
            k.extend_from_slice(tail);
            k
        };
        if allow_zero_reg && self.is_int(else_case, 0) && self.is_valid_form(opcode, &with(&[ArgKind::Tmp, ArgKind::ZeroReg, ArgKind::Tmp])) {
            let result = self.ta(me);
            let t = self.ta(then_case);
            let z = self.zero_reg();
            return Some(self.consume_into(opcode, cond, promises, &[t, z, result]));
        }
        if self.is_valid_form(opcode, &with(&[ArgKind::Tmp, ArgKind::Tmp, ArgKind::Tmp])) {
            let result = self.ta(me);
            let t = self.ta(then_case);
            let e = self.ta(else_case);
            return Some(self.consume_into(opcode, cond, promises, &[t, e, result]));
        }
        if self.is_valid_form(opcode, &with(&[ArgKind::Tmp, ArgKind::Tmp])) {
            let result = self.ta(me);
            let source = self.ta(then_case);
            let e = self.ta(else_case);
            self.append(relaxed_move_for_type(self.ty(me)), &[e, result]);
            return Some(self.consume_into(opcode, cond, promises, &[source, result]));
        }
        None
    }

    fn emit_form(&mut self, mode: CompareMode, form: Form, cond: Arg, left: ArgPromise, right: ArgPromise) -> Option<Inst> {
        let promises = [left, right];
        match mode {
            CompareMode::Branch => {
                let opcode = match form {
                    Form::Rel(Width::W8) => A::Branch8,
                    Form::Rel(Width::W32) => A::Branch32,
                    Form::Rel(Width::W64) => A::Branch64,
                    Form::Test(Width::W8) => A::BranchTest8,
                    Form::Test(Width::W32) => A::BranchTest32,
                    Form::Test(Width::W64) => A::BranchTest64,
                    Form::Rel(Width::W16) | Form::Test(Width::W16) => return None,
                    Form::Rel(_) | Form::Test(_) => unreachable!(),
                    Form::Double => A::BranchDouble,
                    Form::Float => A::BranchFloat,
                };
                self.branch_inst(opcode, cond, &promises)
            }
            CompareMode::Compare => {
                let opcode = match form {
                    Form::Rel(Width::W32) => A::Compare32,
                    Form::Rel(Width::W64) => A::Compare64,
                    Form::Test(Width::W32) => A::Test32,
                    Form::Test(Width::W64) => A::Test64,
                    Form::Rel(Width::W8 | Width::W16) | Form::Test(Width::W8 | Width::W16) => return None,
                    Form::Rel(_) | Form::Test(_) => unreachable!(),
                    Form::Double => A::CompareDouble,
                    Form::Float => A::CompareFloat,
                };
                self.compare_inst(opcode, cond, &promises)
            }
            CompareMode::Select(config) => {
                let opcode = match form {
                    Form::Rel(Width::W32) => config.move_conditionally32,
                    Form::Rel(Width::W64) => config.move_conditionally64,
                    Form::Test(Width::W32) => config.move_conditionally_test32,
                    Form::Test(Width::W64) => config.move_conditionally_test64,
                    Form::Rel(Width::W8 | Width::W16) | Form::Test(Width::W8 | Width::W16) => return None,
                    Form::Rel(_) | Form::Test(_) => unreachable!(),
                    Form::Double => config.move_conditionally_double,
                    Form::Float => config.move_conditionally_float,
                };
                self.select_inst(opcode, cond, &promises, true)
            }
        }
    }

    fn emit_with_zero(&mut self, mode: CompareMode, is_float: bool, cond: Arg, left: ArgPromise) -> Option<Inst> {
        let promises = [left];
        match mode {
            CompareMode::Branch => {
                let opcode = if is_float { A::BranchFloatWithZero } else { A::BranchDoubleWithZero };
                self.branch_inst(opcode, cond, &promises)
            }
            CompareMode::Compare => {
                let opcode = if is_float { A::CompareFloatWithZero } else { A::CompareDoubleWithZero };
                self.compare_inst(opcode, cond, &promises)
            }
            CompareMode::Select(config) => {
                let opcode = if is_float { config.move_conditionally_float_with_zero } else { config.move_conditionally_double_with_zero };
                self.select_inst(opcode, cond, &promises, false)
            }
        }
    }

    fn prepare_to_fuse(&mut self, st: &mut State, value: ValueId) -> FusionResult {
        if value == self.value {
            return FusionResult::Fuse;
        }
        if st.can_commit_internal && self.can_be_internal(value) {
            return FusionResult::FuseAndCommit;
        }
        for i in 0..self.num_children(value) {
            if self.is_locked(self.ch(value, i)) {
                return FusionResult::CannotFuse;
            }
        }
        st.can_commit_internal = false;
        FusionResult::Fuse
    }

    fn commit_fusion(&mut self, value: ValueId, result: FusionResult) {
        if result == FusionResult::FuseAndCommit {
            self.commit_internal(Some(value));
        }
    }

    fn try_compare(&mut self, st: &State, width: Width, rel_cond: Arg, left: ArgPromise, right: ArgPromise) -> Option<Inst> {
        if let Some(inst) = self.emit_form(st.mode, Form::Rel(width), rel_cond, left, right) {
            return Some(inst);
        }
        self.emit_form(st.mode, Form::Rel(width), rel_cond.flipped(true), right, left)
    }

    fn try_test(&mut self, st: &State, width: Width, left: ArgPromise, right: ArgPromise) -> Option<Inst> {
        let res_cond = Arg::res_cond(ResultCondition::NonZero).inverted(st.inverted);
        if let Some(inst) = self.emit_form(st.mode, Form::Test(width), res_cond, left, right) {
            return Some(inst);
        }
        self.emit_form(st.mode, Form::Test(width), res_cond, right, left)
    }

    fn load_promise_of(&mut self, value: ValueId, opcode: Opcode) -> ArgPromise {
        self.load_promise_op(value, opcode, AddrRequestMode::NoRestriction)
    }

    fn create_rel_cond(&mut self, st: &State, value: ValueId, relational: R, double: D) -> Option<Inst> {
        let rel_cond = Arg::rel_cond(relational).inverted(st.inverted);
        let double_cond = Arg::double_cond(double).inverted(st.inverted);
        let left = self.ch(value, 0);
        let right = self.ch(value, 1);

        if self.ty(left).is_int() {
            let right_imm = self.imm(right);
            let width = air_width(self.result_width(left));

            let try_compare_load_imm = |s: &mut Self, width: Width, load_opcode: Opcode, signedness: Signedness| -> Option<Inst> {
                if right_imm.is_set() && right_imm.is_representable_as(width, signedness) {
                    let l = s.load_promise_of(left, load_opcode);
                    if let Some(inst) = s.try_compare(st, width, rel_cond, l, ArgPromise::arg(right_imm)) {
                        s.commit_internal(Some(left));
                        return Some(inst);
                    }
                }
                None
            };

            if st.can_commit_internal {
                if rel_cond.is_signed_cond() {
                    if let Some(inst) = try_compare_load_imm(self, Width::W8, Load8S, Signedness::Signed) {
                        return Some(inst);
                    }
                }
                if rel_cond.is_unsigned_cond() {
                    if let Some(inst) = try_compare_load_imm(self, Width::W8, Load8Z, Signedness::Unsigned) {
                        return Some(inst);
                    }
                }
                if rel_cond.is_signed_cond() {
                    if let Some(inst) = try_compare_load_imm(self, Width::W16, Load16S, Signedness::Signed) {
                        return Some(inst);
                    }
                }
                if rel_cond.is_unsigned_cond() {
                    if let Some(inst) = try_compare_load_imm(self, Width::W16, Load16Z, Signedness::Unsigned) {
                        return Some(inst);
                    }
                }
                if let Some(inst) = try_compare_load_imm(self, width, Load, Signedness::Signed) {
                    return Some(inst);
                }
                let l = self.load_promise(left);
                if let Some(inst) = self.try_compare(st, width, rel_cond, l, ArgPromise::tmp(right)) {
                    self.commit_internal(Some(left));
                    return Some(inst);
                }
                let r = self.load_promise(right);
                if let Some(inst) = self.try_compare(st, width, rel_cond, ArgPromise::tmp(left), r) {
                    self.commit_internal(Some(right));
                    return Some(inst);
                }
            }

            if right_imm.is_set() && right_imm.is_representable_as(Width::W32, Signedness::Signed) {
                if let Some(inst) = self.try_compare(st, width, rel_cond, ArgPromise::tmp(left), ArgPromise::arg(right_imm)) {
                    return Some(inst);
                }
            }

            return self.emit_form(st.mode, Form::Rel(width), rel_cond, ArgPromise::tmp(left), ArgPromise::tmp(right));
        }

        let right_value = self.proc.value(right);
        let is_float = self.ty(left) == Type::Float;
        let right_is_zero = if is_float {
            right_value.has_float() && right_value.as_float().to_bits() == 0
        } else {
            self.ty(left) == Type::Double && right_value.has_double() && right_value.as_double().to_bits() == 0
        };
        if right_is_zero {
            if let Some(inst) = self.emit_with_zero(st.mode, is_float, double_cond, ArgPromise::tmp(left)) {
                if self.can_be_internal(right) {
                    self.commit_internal(Some(right));
                }
                return Some(inst);
            }
        }
        let form = if is_float { Form::Float } else { Form::Double };
        self.emit_form(st.mode, form, double_cond, ArgPromise::tmp(left), ArgPromise::tmp(right))
    }

    fn try_test_load_imm(&mut self, st: &State, left: ValueId, right_const: Option<(i64, Arg, Arg)>, width: Width, signedness: Signedness, load_opcode: Opcode) -> Option<Inst> {
        let (right_const, right_imm, right_imm64) = right_const?;
        if signedness == Signedness::Signed && !Arg::is_representable_as_width(width, Signedness::Unsigned, right_const) {
            return None;
        }
        for imm in [right_imm, right_imm64] {
            if imm.is_set() {
                let l = self.load_promise_of(left, load_opcode);
                if let Some(inst) = self.try_test(st, width, l, ArgPromise::arg(imm)) {
                    self.commit_internal(Some(left));
                    return Some(inst);
                }
            }
        }
        None
    }

    fn attempt_fused_bit_and(&mut self, st: &State, value: ValueId, width: Width) -> Option<Inst> {
        let left = self.ch(value, 0);
        let right = self.ch(value, 1);
        let right_const = if self.has_int(right) { Some((self.as_int(right), self.bit_imm(right), self.bit_imm64(right))) } else { None };

        if st.can_commit_internal {
            let attempts = [
                (Width::W8, Signedness::Unsigned, Load8Z),
                (Width::W8, Signedness::Signed, Load8S),
                (Width::W16, Signedness::Unsigned, Load16Z),
                (Width::W16, Signedness::Signed, Load16S),
                (Width::W32, Signedness::Signed, Load),
                (width, Signedness::Unsigned, Load),
            ];
            for (w, signedness, load_opcode) in attempts {
                if let Some(inst) = self.try_test_load_imm(st, left, right_const, w, signedness, load_opcode) {
                    return Some(inst);
                }
            }
            let child_width = air_width(self.result_width(left));
            let l = self.load_promise(left);
            if let Some(inst) = self.try_test(st, child_width, l, ArgPromise::tmp(right)) {
                self.commit_internal(Some(left));
                return Some(inst);
            }
            let r = self.load_promise(right);
            if let Some(inst) = self.try_test(st, child_width, ArgPromise::tmp(left), r) {
                self.commit_internal(Some(right));
                return Some(inst);
            }
        }

        if let Some((c, right_imm, right_imm64)) = right_const {
            if (width == Width::W32 && c == 0xffffffff) || (width == Width::W64 && c == -1) {
                if let Some(inst) = self.try_test(st, width, ArgPromise::tmp(left), ArgPromise::tmp(left)) {
                    return Some(inst);
                }
            }
            if Arg::is_representable_as_width(Width::W32, Signedness::Unsigned, c) {
                if let Some(inst) = self.try_test(st, Width::W32, ArgPromise::tmp(left), ArgPromise::arg(right_imm)) {
                    return Some(inst);
                }
                if let Some(inst) = self.try_test(st, Width::W32, ArgPromise::tmp(left), ArgPromise::arg(right_imm64)) {
                    return Some(inst);
                }
            }
            if let Some(inst) = self.try_test(st, width, ArgPromise::tmp(left), ArgPromise::arg(right_imm)) {
                return Some(inst);
            }
            if let Some(inst) = self.try_test(st, width, ArgPromise::tmp(left), ArgPromise::arg(right_imm64)) {
                return Some(inst);
            }
        }

        self.try_test(st, width, ArgPromise::tmp(left), ArgPromise::tmp(right))
    }

    fn attempt_fused(&mut self, st: &State, value: ValueId, width: Width) -> Option<Inst> {
        let (relational, double) = match self.op(value) {
            NotEqual => (R::NotEqual, D::DoubleNotEqualOrUnordered),
            Equal => (R::Equal, D::DoubleEqualAndOrdered),
            LessThan => (R::LessThan, D::DoubleLessThanAndOrdered),
            GreaterThan => (R::GreaterThan, D::DoubleGreaterThanAndOrdered),
            LessEqual => (R::LessThanOrEqual, D::DoubleLessThanOrEqualAndOrdered),
            GreaterEqual => (R::GreaterThanOrEqual, D::DoubleGreaterThanOrEqualAndOrdered),
            EqualOrUnordered => (R::Equal, D::DoubleEqualOrUnordered),
            Above => (R::Above, D::DoubleEqualAndOrdered),
            Below => (R::Below, D::DoubleEqualAndOrdered),
            AboveEqual => (R::AboveOrEqual, D::DoubleEqualAndOrdered),
            BelowEqual => (R::BelowOrEqual, D::DoubleEqualAndOrdered),
            BitAnd => return self.attempt_fused_bit_and(st, value, width),
            _ => return None,
        };
        self.create_rel_cond(st, value, relational, double)
    }

    pub(crate) fn create_generic_compare(&mut self, mut value: ValueId, mode: CompareMode, inverted: bool) -> Inst {
        let mut st = State { mode, inverted, can_commit_internal: true };

        loop {
            let op = self.op(value);
            let should_invert = (op == BitXor && self.has_int(self.ch(value, 1)) && self.as_int(self.ch(value, 1)) == 1 && self.returns_bool(self.ch(value, 0)))
                || (op == Equal && self.is_int(self.ch(value, 1), 0));
            if !should_invert {
                break;
            }
            let fusion = self.prepare_to_fuse(&mut st, value);
            if fusion == FusionResult::CannotFuse {
                break;
            }
            self.commit_fusion(value, fusion);
            value = self.ch(value, 0);
            st.inverted = !st.inverted;
        }

        let width = air_width(self.result_width(value));

        let fusion = self.prepare_to_fuse(&mut st, value);
        if fusion != FusionResult::CannotFuse {
            if let Some(inst) = self.attempt_fused(&st, value, width) {
                self.commit_fusion(value, fusion);
                return inst;
            }
        }

        if Arg::is_valid_bit_imm_form(-1) {
            let all_ones = ArgPromise::arg(Arg::bit_imm(-1));
            if st.can_commit_internal && self.is_memory(value) {
                let attempts = [(Width::W8, Load8Z), (Width::W8, Load8S), (Width::W16, Load16Z), (Width::W16, Load16S), (width, Load)];
                for (w, load_opcode) in attempts {
                    let l = self.load_promise_of(value, load_opcode);
                    if let Some(inst) = self.try_test(&st, w, l, all_ones) {
                        self.commit_internal(Some(value));
                        return inst;
                    }
                }
            }
            let res_cond = Arg::res_cond(ResultCondition::NonZero).inverted(st.inverted);
            if let Some(inst) = self.emit_form(st.mode, Form::Test(width), res_cond, ArgPromise::tmp(value), all_ones) {
                return inst;
            }
        }

        let res_cond = Arg::res_cond(ResultCondition::NonZero).inverted(st.inverted);
        self.emit_form(st.mode, Form::Test(width), res_cond, ArgPromise::tmp(value), ArgPromise::tmp(value)).expect("no test form for compare")
    }

    pub(crate) fn create_branch(&mut self, value: ValueId) -> Inst {
        self.create_generic_compare(value, CompareMode::Branch, false)
    }

    pub(crate) fn create_compare(&mut self, value: ValueId) -> Inst {
        self.create_generic_compare(value, CompareMode::Compare, false)
    }

    pub(crate) fn create_select(&mut self, config: MoveConditionallyConfig) -> Inst {
        let condition = self.ch(self.value, 0);
        self.create_generic_compare(condition, CompareMode::Select(config), false)
    }
}
