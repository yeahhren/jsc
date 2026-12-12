// Ported from JavaScriptCore b3/B3LowerMacros.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::block::{FrequencyClass, FrequentedBlock};
use crate::effects::{Effects, Mutability};
use crate::insertion_set::{BlockInsertionSet, InsertionSet};
use crate::limits::{limits, Limit};
use crate::opcode::*;
use crate::origin::Origin;
use crate::procedure::Procedure;
use crate::relocatable::{address_of, RuntimeFunction};
use crate::types::{pointer_type, Type, Width};
use crate::value::{BlockId, ValueId};
use crate::UseCounts;

fn is_x86() -> bool {
    cfg!(target_arch = "x86_64") || cfg!(target_arch = "x86")
}

fn is_arm64() -> bool {
    cfg!(target_arch = "aarch64")
}

pub(crate) fn is_canonical_width(width: Width) -> bool {
    matches!(width, Width::W32 | Width::W64)
}

fn is_lowered_by_lower_macros(opcode: Opcode) -> bool {
    match opcode {
        Mod | UMod | FMax | FMin | Div | Switch | Depend | AtomicWeakCAS | AtomicStrongCAS | AtomicXchgAdd | AtomicXchgAnd | AtomicXchgOr
        | AtomicXchgSub | AtomicXchgXor | AtomicXchg => true,
        Load8Z | Load16Z => !is_x86(),
        _ => false,
    }
}

pub(crate) fn gives_quiet_nan(proc: &Procedure, value: ValueId) -> bool {
    matches!(
        proc.opcode(proc.fold_identity(value)),
        Add | Sub | Mul | Div | Ceil | Floor | FTrunc | Sqrt | FMax | FMin | IToD | IToF | FloatToDouble | DoubleToFloat
    )
}

pub(crate) fn power_of_two_divisor_for_double_mod(constant: f64) -> Option<f64> {
    let divisor = constant.abs();
    if !divisor.is_finite() || divisor < 1.0 {
        return None;
    }
    if divisor.to_bits() & ((1u64 << 52) - 1) != 0 {
        return None;
    }
    Some(divisor)
}

#[derive(Clone, Copy)]
struct SwitchCase {
    case_value: i64,
    target: FrequentedBlock,
}

#[derive(Clone, Copy)]
struct ValueTableArm {
    ty: Type,
    phi: Option<ValueId>,
    join: Option<BlockId>,
    operation: Option<ValueId>,
    operand: Option<ValueId>,
    constant: i64,
}

impl Default for ValueTableArm {
    fn default() -> ValueTableArm {
        ValueTableArm { ty: Type::Void, phi: None, join: None, operation: None, operand: None, constant: 0 }
    }
}

const BITS_PER_BIT_TEST_WINDOW: u64 = 64;

struct LowerMacros<'a> {
    proc: &'a mut Procedure,
    block_insertion_set: BlockInsertionSet,
    insertion_set: InsertionSet,
    use_counts: Option<UseCounts>,
    block: BlockId,
    index: usize,
    value: ValueId,
    origin: Origin,
    changed: bool,
}

impl<'a> LowerMacros<'a> {
    fn run(&mut self) -> bool {
        assert!(!self.proc.has_quirks());
        let may_find_work = self.proc.has_ever_added_any(is_lowered_by_lower_macros);
        if !may_find_work && !self.proc.policy().validates_after_each_phase {
            self.proc.set_has_quirks(true);
            return false;
        }
        for block in self.proc.block_order().to_vec() {
            self.block = block;
            self.process_current_block();
        }
        self.changed |= self.block_insertion_set.execute(self.proc);
        assert!(may_find_work || !self.changed);
        if self.changed {
            self.proc.reset_reachability();
            self.proc.invalidate_cfg();
        }
        self.proc.set_has_quirks(true);
        self.changed
    }

    fn ins(&mut self, kind: impl Into<Kind>, children: &[ValueId]) -> ValueId {
        let origin = self.origin;
        self.insertion_set.insert(self.proc, self.index, kind, origin, children)
    }

    fn ins_typed(&mut self, kind: impl Into<Kind>, ty: Type, children: &[ValueId]) -> ValueId {
        let origin = self.origin;
        self.insertion_set.insert_typed(self.proc, self.index, kind, ty, origin, children)
    }

    fn ins_int(&mut self, ty: Type, value: i64) -> ValueId {
        let origin = self.origin;
        self.insertion_set.insert_int_constant(self.proc, self.index, origin, ty, value)
    }

    fn ins_value(&mut self, value: ValueId) -> ValueId {
        self.insertion_set.insert_value(self.index, value)
    }

    fn app(&mut self, block: BlockId, kind: impl Into<Kind>, children: &[ValueId]) -> ValueId {
        let origin = self.origin;
        self.proc.append_new(block, kind, origin, children)
    }

    fn app_typed(&mut self, block: BlockId, kind: impl Into<Kind>, ty: Type, children: &[ValueId]) -> ValueId {
        let origin = self.origin;
        self.proc.append_typed(block, kind, ty, origin, children)
    }

    fn app_int(&mut self, block: BlockId, ty: Type, value: i64) -> ValueId {
        let origin = self.origin;
        self.proc.append_int_constant(block, origin, ty, value)
    }

    fn app_upsilon(&mut self, block: BlockId, child: ValueId, phi: Option<ValueId>) -> ValueId {
        let origin = self.origin;
        let upsilon = self.proc.add_upsilon(origin, child, phi);
        self.proc.append(block, upsilon)
    }

    fn app_jump(&mut self, block: BlockId) {
        let origin = self.origin;
        self.proc.append_typed(block, Jump, Type::Void, origin, &[]);
    }

    fn app_branch(&mut self, block: BlockId, predicate: ValueId) {
        let origin = self.origin;
        self.proc.append_typed(block, Branch, Type::Void, origin, &[predicate]);
    }

    fn app_return(&mut self, block: BlockId, result: ValueId) {
        let origin = self.origin;
        self.proc.append_typed(block, Return, Type::Void, origin, &[result]);
    }

    fn replace_last_with_branch(&mut self, block: BlockId, predicate: ValueId) {
        let origin = self.origin;
        let branch = self.proc.new_typed_value(Branch, Type::Void, origin, &[predicate]);
        self.proc.replace_last_with_new(block, branch);
    }

    fn replace_last_with_nop(&mut self, block: BlockId) {
        let origin = self.origin;
        let nop = self.proc.new_typed_value(Nop, Type::Void, origin, &[]);
        self.proc.replace_last_with_new(block, nop);
    }

    fn split_forward(&mut self) -> BlockId {
        let block = self.block;
        let mut index = self.index;
        let before = self.block_insertion_set.split_forward(self.proc, block, &mut index, Some(&mut self.insertion_set), None);
        self.index = index;
        before
    }

    fn insert_before_block(&mut self) -> BlockId {
        let block = self.block;
        self.block_insertion_set.insert_before(self.proc, block, None)
    }

    fn insert_after_block(&mut self) -> BlockId {
        let block = self.block;
        self.block_insertion_set.insert_after(self.proc, block, None)
    }

    fn set_successors(&mut self, block: BlockId, successors: &[FrequentedBlock]) {
        self.proc.set_successors(block, successors);
    }

    fn child(&self, index: usize) -> ValueId {
        self.proc.child(self.value, index)
    }

    fn insert_phi(&mut self, ty: Type) -> ValueId {
        let origin = self.origin;
        let phi = self.proc.add_phi(ty, origin);
        self.insertion_set.insert_value(self.index, phi)
    }

    fn set_phi(&mut self, upsilon: ValueId, phi: ValueId) {
        self.proc.value_mut(upsilon).set_phi(phi);
    }

    fn use_counts(&mut self) -> &UseCounts {
        if self.use_counts.is_none() {
            self.use_counts = Some(UseCounts::new(self.proc));
        }
        self.use_counts.as_ref().unwrap()
    }

    fn process_current_block(&mut self) {
        self.index = 0;
        while self.index < self.proc.block(self.block).size() {
            self.value = self.proc.block(self.block).at(self.index);
            self.origin = self.proc.value(self.value).origin;
            match self.proc.opcode(self.value) {
                Mod => self.lower_mod(),
                UMod => {
                    if is_arm64() {
                        let (c0, c1) = (self.child(0), self.child(1));
                        let div_result = self.ins(UDiv, &[c0, c1]);
                        let multiplied_back = self.ins(Mul, &[div_result, c1]);
                        let result = self.ins(Sub, &[c0, multiplied_back]);
                        self.proc.replace_with_identity(self.value, result);
                        self.changed = true;
                    }
                }
                FMax | FMin => self.lower_fmax_fmin(),
                Div => {
                    if self.proc.value(self.value).is_chill() {
                        self.make_division_chill(Div);
                    }
                }
                Switch => self.lower_switch(),
                Depend => {
                    if is_x86() {
                        let origin = self.origin;
                        let fence = self.proc.add_fence(origin, crate::heap::HeapRange::empty(), crate::heap::HeapRange::top());
                        self.ins_value(fence);
                        let (value, index) = (self.value, self.index);
                        self.proc.replace_with_bottom(&mut self.insertion_set, index, value);
                        self.changed = true;
                    }
                }
                AtomicWeakCAS | AtomicStrongCAS => self.lower_atomic_cas(),
                AtomicXchgAdd | AtomicXchgAnd | AtomicXchgOr | AtomicXchgSub | AtomicXchgXor | AtomicXchg => self.lower_atomic_xchg(),
                Load8Z | Load16Z => self.lower_load_zext_with_fence(),
                opcode => assert!(!is_lowered_by_lower_macros(opcode)),
            }
            self.index += 1;
        }
        let block = self.block;
        self.insertion_set.execute(self.proc, block);
    }

    fn lower_mod(&mut self) {
        let ty = self.proc.ty(self.value);
        if self.proc.value(self.value).is_chill() {
            if is_arm64() {
                let (c0, c1) = (self.child(0), self.child(1));
                let before = self.split_forward();
                let zero_den_case = self.insert_before_block();
                let normal_mod_case = self.insert_before_block();
                self.replace_last_with_branch(before, c1);
                self.set_successors(
                    before,
                    &[FrequentedBlock::with(normal_mod_case, FrequencyClass::Normal), FrequentedBlock::with(zero_den_case, FrequencyClass::Rare)],
                );
                let div_result = self.app(normal_mod_case, chill(Div), &[c0, c1]);
                let multiplied_back = self.app(normal_mod_case, Mul, &[div_result, c1]);
                let result = self.app(normal_mod_case, Sub, &[c0, multiplied_back]);
                let normal_result = self.app_upsilon(normal_mod_case, result, None);
                let block = self.block;
                self.set_successors(normal_mod_case, &[FrequentedBlock::new(block)]);
                self.app_jump(normal_mod_case);
                let zero = self.proc.append_int_constant_at(zero_den_case, self.value, 0);
                let zero_result = self.app_upsilon(zero_den_case, zero, None);
                self.set_successors(zero_den_case, &[FrequentedBlock::new(block)]);
                self.app_jump(zero_den_case);
                let phi = self.insert_phi(ty);
                self.set_phi(normal_result, phi);
                self.set_phi(zero_result, phi);
                self.proc.replace_with_identity(self.value, phi);
                self.proc.update_predecessors_after(before);
                self.changed = true;
            } else {
                self.make_division_chill(Mod);
            }
            return;
        }

        if ty == Type::Double {
            if self.lower_double_mod_by_power_of_two() {
                return;
            }
            if !is_arm64() {
                let (c0, c1) = (self.child(0), self.child(1));
                let origin = self.origin;
                let function_address = address_of(self.proc, RuntimeFunction::FmodDouble, origin);
                let function_address = self.ins_value(function_address);
                let ccall = self.proc.add_ccall(Type::Double, origin, Effects::none(), &[function_address, c0, c1]);
                let result = self.ins_value(ccall);
                self.proc.replace_with_identity(self.value, result);
                self.changed = true;
                return;
            }
            self.lower_arm64_double_mod();
            return;
        }

        if ty == Type::Float {
            let (c0, c1) = (self.child(0), self.child(1));
            let numerator_as_double = self.ins(FloatToDouble, &[c0]);
            let denominator_as_double = self.ins(FloatToDouble, &[c1]);
            let origin = self.origin;
            let function_address = address_of(self.proc, RuntimeFunction::FmodDouble, origin);
            let function_address = self.ins_value(function_address);
            let ccall = self.proc.add_ccall(Type::Double, origin, Effects::none(), &[function_address, numerator_as_double, denominator_as_double]);
            let double_mod = self.ins_value(ccall);
            let result = self.ins(DoubleToFloat, &[double_mod]);
            self.proc.replace_with_identity(self.value, result);
            self.changed = true;
            return;
        }

        if is_arm64() {
            let (c0, c1) = (self.child(0), self.child(1));
            let div_result = self.ins(chill(Div), &[c0, c1]);
            let multiplied_back = self.ins(Mul, &[div_result, c1]);
            let result = self.ins(Sub, &[c0, multiplied_back]);
            self.proc.replace_with_identity(self.value, result);
            self.changed = true;
        }
    }

    fn lower_arm64_double_mod(&mut self) {
        let left = self.child(0);
        let right = self.child(1);
        let before = self.split_forward();
        let fast_case = self.insert_before_block();
        let slow_case = self.insert_before_block();
        self.replace_last_with_nop(before);
        let origin = self.origin;
        let zero = self.proc.append_const_double(before, origin, 0.0);
        let int32_bound = self.proc.append_const_double(before, origin, 2147483648.0);

        let is_ok = |this: &mut Self, input: ValueId| -> ValueId {
            let round_trip = this.app(before, FTrunc, &[input]);
            let is_int = this.app(before, Equal, &[input, round_trip]);
            let is_positive = this.app(before, GreaterThan, &[input, zero]);
            let in_range = this.app(before, LessThan, &[input, int32_bound]);
            let ok = this.app(before, BitAnd, &[is_int, is_positive]);
            this.app(before, BitAnd, &[ok, in_range])
        };
        let left_ok = is_ok(self, left);
        let right_ok = is_ok(self, right);
        let both_ok = self.app(before, BitAnd, &[left_ok, right_ok]);
        self.set_successors(before, &[FrequentedBlock::with(fast_case, FrequencyClass::Normal), FrequentedBlock::with(slow_case, FrequencyClass::Rare)]);
        self.app_branch(before, both_ok);

        let div_result = self.app(fast_case, Div, &[left, right]);
        let div_trunc = self.app(fast_case, FTrunc, &[div_result]);
        let mul_back = self.app(fast_case, Mul, &[div_trunc, right]);
        let remainder = self.app(fast_case, Sub, &[left, mul_back]);
        let fast_zero = self.proc.append_const_double(fast_case, origin, 0.0);
        let rem_non_neg = self.app(fast_case, GreaterEqual, &[remainder, fast_zero]);
        let rem_less_than_right = self.app(fast_case, LessThan, &[remainder, right]);
        let fast_valid = self.app(fast_case, BitAnd, &[rem_non_neg, rem_less_than_right]);
        let fast_result = self.app_upsilon(fast_case, remainder, None);
        let block = self.block;
        self.set_successors(fast_case, &[FrequentedBlock::with(block, FrequencyClass::Normal), FrequentedBlock::with(slow_case, FrequencyClass::Rare)]);
        self.app_branch(fast_case, fast_valid);

        let function_address = address_of(self.proc, RuntimeFunction::FmodDouble, origin);
        self.proc.append(slow_case, function_address);
        let slow_result = self.proc.add_ccall(Type::Double, origin, Effects::none(), &[function_address, left, right]);
        self.proc.append(slow_case, slow_result);
        let slow_upsilon = self.app_upsilon(slow_case, slow_result, None);
        self.set_successors(slow_case, &[FrequentedBlock::new(block)]);
        self.app_jump(slow_case);

        let phi = self.insert_phi(Type::Double);
        self.set_phi(fast_result, phi);
        self.set_phi(slow_upsilon, phi);
        self.proc.replace_with_identity(self.value, phi);
        self.proc.update_predecessors_after(before);
        self.changed = true;
    }

    fn lower_double_mod_by_power_of_two(&mut self) -> bool {
        if !self.proc.policy().supports_floating_point_rounding {
            return false;
        }
        let right = self.child(1);
        if !self.proc.value(right).has_double() {
            return false;
        }
        let divisor = match power_of_two_divisor_for_double_mod(self.proc.value(right).as_double()) {
            Some(d) => d,
            None => return false,
        };
        let left = self.child(0);
        let origin = self.origin;
        let product = if divisor == 1.0 {
            self.ins(FTrunc, &[left])
        } else {
            let inverse = self.proc.add_const_double(origin, 1.0 / divisor);
            let inverse = self.ins_value(inverse);
            let scaled = self.ins(Mul, &[left, inverse]);
            let quotient = self.ins(FTrunc, &[scaled]);
            let d = self.proc.add_const_double(origin, divisor);
            let d = self.ins_value(d);
            self.ins(Mul, &[quotient, d])
        };
        let remainder = self.ins(Sub, &[left, product]);
        let left_bits = self.ins_typed(BitwiseCast, Type::Int64, &[left]);
        let sign_mask = self.ins_int(Type::Int64, i64::MIN);
        let masked = self.ins(BitAnd, &[left_bits, sign_mask]);
        let sign_bit = self.ins_typed(BitwiseCast, Type::Double, &[masked]);
        let result = self.ins(BitOr, &[remainder, sign_bit]);
        self.proc.replace_with_identity(self.value, result);
        self.changed = true;
        true
    }

    fn lower_fmax_fmin(&mut self) {
        if !is_x86() {
            return;
        }
        let is_max = self.proc.opcode(self.value) == FMax;
        let a = self.child(0);
        let b = self.child(1);
        if self.proc.policy().selection.extends_instruction_selection {
            self.lower_min_or_max_with_selects(is_max, a, b);
            return;
        }
        let is_equal_value = self.ins(Equal, &[a, b]);
        let before = self.split_forward();
        let is_equal = self.insert_before_block();
        let not_equal = self.insert_before_block();
        let is_less_than = self.insert_before_block();
        let not_less_than = self.insert_before_block();
        let is_greater_than = self.insert_before_block();
        let is_nan = self.insert_before_block();

        self.replace_last_with_branch(before, is_equal_value);
        self.set_successors(before, &[FrequentedBlock::new(is_equal), FrequentedBlock::new(not_equal)]);

        let less_than_value = self.app(not_equal, LessThan, &[a, b]);
        self.set_successors(not_equal, &[FrequentedBlock::new(is_less_than), FrequentedBlock::new(not_less_than)]);
        self.app_branch(not_equal, less_than_value);

        let greater_than_value = self.app(not_less_than, GreaterThan, &[a, b]);
        self.set_successors(not_less_than, &[FrequentedBlock::new(is_greater_than), FrequentedBlock::new(is_nan)]);
        self.app_branch(not_less_than, greater_than_value);

        let block = self.block;
        let is_less_than_result = self.app_upsilon(is_less_than, if is_max { b } else { a }, None);
        self.set_successors(is_less_than, &[FrequentedBlock::new(block)]);
        self.app_jump(is_less_than);

        let is_greater_than_result = self.app_upsilon(is_greater_than, if is_max { a } else { b }, None);
        self.set_successors(is_greater_than, &[FrequentedBlock::new(block)]);
        self.app_jump(is_greater_than);

        let combined = self.app(is_equal, if is_max { BitAnd } else { BitOr }, &[a, b]);
        let is_equal_result = self.app_upsilon(is_equal, combined, None);
        self.set_successors(is_equal, &[FrequentedBlock::new(block)]);
        self.app_jump(is_equal);

        let sum = self.app(is_nan, Add, &[a, b]);
        let is_nan_result = self.app_upsilon(is_nan, sum, None);
        self.set_successors(is_nan, &[FrequentedBlock::new(block)]);
        self.app_jump(is_nan);

        let ty = self.proc.ty(self.value);
        let phi = self.insert_phi(ty);
        for upsilon in [is_less_than_result, is_greater_than_result, is_equal_result, is_nan_result] {
            self.set_phi(upsilon, phi);
        }
        self.proc.replace_with_identity(self.value, phi);
        self.proc.update_predecessors_after(before);
        self.changed = true;
    }

    fn lower_min_or_max_with_selects(&mut self, is_max: bool, mut a: ValueId, mut b: ValueId) {
        let comparison = if is_max { GreaterThan } else { LessThan };
        let select = |this: &mut Self, first: ValueId, second: ValueId| -> ValueId {
            let condition = this.ins(comparison, &[first, second]);
            this.ins(Select, &[condition, first, second])
        };
        let is_never_nan = |proc: &Procedure, value: ValueId| -> bool {
            let v = proc.value(value);
            (v.has_double() && !v.as_double().is_nan()) || (v.has_float() && !v.as_float().is_nan())
        };
        let is_zero_with_sign = |proc: &Procedure, value: ValueId, sign: bool| -> bool {
            let v = proc.value(value);
            (v.has_double() && v.as_double() == 0.0 && v.as_double().is_sign_negative() == sign)
                || (v.has_float() && v.as_float() == 0.0 && v.as_float().is_sign_negative() == sign)
        };
        if is_never_nan(self.proc, a) {
            std::mem::swap(&mut a, &mut b);
        }
        if is_never_nan(self.proc, b) && !is_zero_with_sign(self.proc, b, !is_max) {
            let mut result = select(self, b, a);
            if self.proc.is_wasm() && !gives_quiet_nan(self.proc, a) {
                let origin = self.origin;
                let negative_zero = if self.proc.ty(self.value) == Type::Float {
                    self.proc.add_const_float(origin, -0.0)
                } else {
                    self.proc.add_const_double(origin, -0.0)
                };
                let negative_zero = self.ins_value(negative_zero);
                result = self.ins(Add, &[result, negative_zero]);
            }
            self.proc.replace_with_identity(self.value, result);
            self.changed = true;
            return;
        }
        if is_max && is_never_nan(self.proc, b) {
            let selected = select(self, b, a);
            let result = self.ins(Add, &[selected, b]);
            self.proc.replace_with_identity(self.value, result);
            self.changed = true;
            return;
        }

        let second_if_special = select(self, a, b);
        let first_if_special = select(self, b, a);
        let combined = self.ins(if is_max { BitAnd } else { BitOr }, &[second_if_special, first_if_special]);
        let is_unordered = if is_max {
            self.ins(NotEqual, &[second_if_special, first_if_special])
        } else {
            self.ins(NotEqual, &[combined, combined])
        };
        let origin = self.origin;
        let ordered_result = self.proc.add_upsilon(origin, combined, None);
        self.ins_value(ordered_result);

        let before = self.split_forward();
        let unordered = self.insert_before_block();
        self.replace_last_with_branch(before, is_unordered);
        let block = self.block;
        self.set_successors(before, &[FrequentedBlock::with(unordered, FrequencyClass::Rare), FrequentedBlock::new(block)]);

        let sum = self.app(unordered, Add, &[first_if_special, second_if_special]);
        let unordered_result = self.app_upsilon(unordered, sum, None);
        self.set_successors(unordered, &[FrequentedBlock::new(block)]);
        self.app_jump(unordered);

        let ty = self.proc.ty(self.value);
        let phi = self.insert_phi(ty);
        self.set_phi(ordered_result, phi);
        self.set_phi(unordered_result, phi);
        self.proc.replace_with_identity(self.value, phi);
        self.proc.update_predecessors_after(before);
        self.changed = true;
    }

    fn make_division_chill(&mut self, non_chill_opcode: Opcode) {
        debug_assert!(non_chill_opcode == Div || non_chill_opcode == Mod);
        if is_arm64() {
            return;
        }
        self.changed = true;
        let num = self.child(0);
        let den = self.child(1);
        let value = self.value;
        let one = self.insertion_set.insert_int_constant_like(self.proc, self.index, value, 1);
        let den_plus_one = self.ins(Add, &[den, one]);
        let is_den_ok = self.ins(Above, &[den_plus_one, one]);

        let before = self.split_forward();
        let normal_div_case = self.insert_before_block();
        let shady_den_case = self.insert_before_block();
        let zero_den_case = self.insert_before_block();
        let neg1_den_case = self.insert_before_block();
        let int_min_case = self.insert_before_block();

        self.replace_last_with_branch(before, is_den_ok);
        self.set_successors(
            before,
            &[FrequentedBlock::with(normal_div_case, FrequencyClass::Normal), FrequentedBlock::with(shady_den_case, FrequencyClass::Rare)],
        );

        let block = self.block;
        let inner_result = self.app(normal_div_case, non_chill_opcode, &[num, den]);
        let normal_result = self.app_upsilon(normal_div_case, inner_result, None);
        self.set_successors(normal_div_case, &[FrequentedBlock::new(block)]);
        self.app_jump(normal_div_case);

        self.set_successors(
            shady_den_case,
            &[FrequentedBlock::with(neg1_den_case, FrequencyClass::Normal), FrequentedBlock::with(zero_den_case, FrequencyClass::Rare)],
        );
        self.app_branch(shady_den_case, den);

        let zero = self.proc.append_int_constant_at(zero_den_case, value, 0);
        let zero_result = self.app_upsilon(zero_den_case, zero, None);
        self.set_successors(zero_den_case, &[FrequentedBlock::new(block)]);
        self.app_jump(zero_den_case);

        let bad_numerator_const = match self.proc.ty(value) {
            Type::Int32 => i32::MIN as i64,
            Type::Int64 => i64::MIN,
            _ => {
                debug_assert!(false);
                0
            }
        };
        let bad_numerator = self.proc.append_int_constant_at(neg1_den_case, value, bad_numerator_const);
        let is_bad = self.app(neg1_den_case, Equal, &[num, bad_numerator]);
        self.app_branch(neg1_den_case, is_bad);
        self.set_successors(
            neg1_den_case,
            &[FrequentedBlock::with(int_min_case, FrequencyClass::Rare), FrequentedBlock::with(normal_div_case, FrequencyClass::Normal)],
        );

        let int_min_result = if non_chill_opcode == Div { bad_numerator } else { self.proc.append_int_constant_at(int_min_case, value, 0) };
        let int_min_result_upsilon = self.app_upsilon(int_min_case, int_min_result, None);
        self.set_successors(int_min_case, &[FrequentedBlock::new(block)]);
        self.app_jump(int_min_case);

        let ty = self.proc.ty(value);
        let phi = self.insert_phi(ty);
        self.set_phi(normal_result, phi);
        self.set_phi(zero_result, phi);
        self.set_phi(int_min_result_upsilon, phi);
        self.proc.replace_with_identity(value, phi);
        self.proc.update_predecessors_after(before);
    }

    fn lower_atomic_cas(&mut self) {
        let atomic = self.value;
        let width = self.proc.value(atomic).memory().unwrap().access_width;
        if is_canonical_width(width) {
            return;
        }
        let expected_value = self.child(0);
        if !is_x86() {
            let mask = self.insertion_set.insert_int_constant_like(self.proc, self.index, expected_value, width.mask() as i64);
            let masked_expected_value = self.ins(BitAnd, &[expected_value, mask]);
            self.proc.value_mut(atomic).set_child(0, masked_expected_value);
            self.changed = true;
        }
        if self.proc.opcode(atomic) == AtomicStrongCAS {
            let clone = self.insertion_set.insert_clone(self.proc, self.index, atomic);
            let new_value = self.ins(sign_extend_opcode(width), &[clone]);
            self.proc.replace_with_identity(atomic, new_value);
            self.changed = true;
        }
    }

    fn lower_atomic_xchg(&mut self) {
        let value = self.value;
        if is_x86() {
            if self.proc.opcode(value) == AtomicXchgSub && self.use_counts().num_uses(value) != 0 {
                self.proc.value_mut(value).set_opcode_unsafely(AtomicXchgAdd);
                self.proc.did_add_opcode(AtomicXchgAdd);
                let c0 = self.child(0);
                let negated = self.ins(Neg, &[c0]);
                self.proc.value_mut(value).set_child(0, negated);
            }
            if matches!(self.proc.opcode(value), AtomicXchgAnd | AtomicXchgOr | AtomicXchgSub | AtomicXchgXor) {
                return;
            }
        }
        if self.proc.policy().supports_atomic_memory_operations && self.proc.opcode(value) == AtomicXchgSub {
            self.proc.value_mut(value).set_opcode_unsafely(AtomicXchgAdd);
            self.proc.did_add_opcode(AtomicXchgAdd);
            let c0 = self.child(0);
            let negated = self.ins(Neg, &[c0]);
            self.proc.value_mut(value).set_child(0, negated);
        }
        let width = self.proc.value(value).memory().unwrap().access_width;
        if is_canonical_width(width) {
            return;
        }
        let clone = self.insertion_set.insert_clone(self.proc, self.index, value);
        let new_value = self.ins(sign_extend_opcode(width), &[clone]);
        self.proc.replace_with_identity(value, new_value);
        self.changed = true;
    }

    fn lower_load_zext_with_fence(&mut self) {
        if is_x86() {
            return;
        }
        let memory = self.value;
        let (has_fence, width) = {
            let m = self.proc.value(memory).memory().unwrap();
            (m.has_fence(), m.access_width)
        };
        if !has_fence {
            return;
        }
        let new_load = self.insertion_set.insert_clone(self.proc, self.index, memory);
        let new_opcode = if self.proc.opcode(memory) == Load8Z { Load8S } else { Load16S };
        self.proc.value_mut(new_load).set_opcode_unsafely(new_opcode);
        self.proc.did_add_opcode(new_opcode);
        let mask = self.ins_int(Type::Int32, width.mask() as i64);
        let new_value = self.ins(BitAnd, &[new_load, mask]);
        self.proc.replace_with_identity(memory, new_value);
        self.changed = true;
    }

    fn lower_switch(&mut self) {
        let switch_value = self.value;
        let block = self.block;
        let case_values = self.proc.value(switch_value).case_values().to_vec();
        let mut cases: Vec<SwitchCase> =
            case_values.iter().enumerate().map(|(i, &case_value)| SwitchCase { case_value, target: self.proc.block(block).successor(i) }).collect();
        cases.sort_by_key(|c| c.case_value);
        let fall_through = self.proc.block(block).fall_through();
        self.proc.block_mut(block).values.pop();
        self.recursively_build_switch(&cases, fall_through, 0, false, cases.len(), block);
        self.proc.delete_value(switch_value);
        self.proc.update_predecessors_after(block);
        self.changed = true;
    }

    fn append_jump_through_offset_table(&mut self, cases: &[SwitchCase], fall_through: FrequentedBlock, before: BlockId, index: ValueId, table_size: usize) {
        let origin = self.origin;
        let jump_table = self.proc.add_jump_table(table_size);
        let table = self.proc.add_jump_table_address(origin, jump_table);
        self.proc.append(before, table);
        let amount = self.app_int(before, Type::Int32, 2);
        let shifted = self.app(before, Shl, &[index, amount]);
        let address = self.app_typed(before, Add, pointer_type(), &[shifted, table]);
        let load = self.proc.add_load(Load, Type::Int32, origin, address, 0, crate::heap::HeapRange::top());
        {
            let memory = self.proc.value_mut(load).memory_mut().unwrap();
            memory.control_dependent = false;
            memory.reads_mutability = Mutability::Immutable;
        }
        self.proc.append(before, load);
        let extended = self.app(before, SExt32, &[load]);
        let target = self.app_typed(before, Add, pointer_type(), &[table, extended]);

        let patchpoint = self.proc.add_patchpoint(Type::Void, origin);
        self.proc.value_mut(patchpoint).set_kind_unsafely(cloning_forbidden(Patchpoint));
        let first_value = cases[0].case_value;
        let handled: Vec<usize> = cases.iter().map(|c| (c.case_value - first_value) as usize).collect();
        let record = self.proc.jump_table(jump_table as usize).target_offsets.clone();
        {
            let mut clobbered = crate::value_rep::RegisterSet::new();
            clobbered.add(crate::value_rep::Reg::from_air(overture_air::reg::Reg::from(overture_air::reg::x86::R11)), Width::W64);
            let stackmap = self.proc.value_mut(patchpoint).stackmap_mut().unwrap();
            stackmap.runs_without_frame = true;
            stackmap.clobber(&clobbered);
            let data = stackmap.patchpoint.as_mut().unwrap();
            data.effects = Effects::none();
            data.effects.terminal = true;
            let generator: crate::stackmap::StackmapGenerator =
                std::sync::Arc::new(move |jit: &mut dyn overture_air::masm::MacroAssembler, params: &mut crate::stackmap::StackmapGenerationParams<'_>| {
                    let target = params.get(0).get_reg().to_air().gpr();
                    jit.far_jump_reg(target);
                    let labels = params.successor_labels();
                    let record = record.clone();
                    let handled = handled.clone();
                    params.add_late_path(move |jit, _| {
                        let labels: Vec<overture_air::masm::Label> = labels.iter().map(|l| l.get()).collect();
                        let record = record.clone();
                        let handled = handled.clone();
                        jit.add_link_task(std::sync::Arc::new(move |linker: &mut dyn overture_air::masm::Linker| {
                            let mut offsets = record.lock().unwrap();
                            let fall_through = linker.offset_of(overture_air::masm::label_to_asm(*labels.last().unwrap()));
                            offsets.iter_mut().for_each(|o| *o = fall_through);
                            for (label_index, &entry) in handled.iter().enumerate() {
                                offsets[entry] = linker.offset_of(overture_air::masm::label_to_asm(labels[label_index]));
                            }
                        }));
                    });
                });
            stackmap.generator = Some(generator);
        }
        self.proc.append_stackmap_child(patchpoint, crate::stackmap::ConstrainedValue::new(target, crate::value_rep::ValueRep::new(crate::value_rep::ValueRepKind::SomeRegister)));
        self.proc.append(before, patchpoint);

        let mut successors: Vec<FrequentedBlock> = cases.iter().map(|c| c.target).collect();
        successors.push(fall_through);
        self.set_successors(before, &successors);
    }

    fn describe_value_table_arm(&self, target: BlockId) -> Option<ValueTableArm> {
        let proc = &*self.proc;
        let last = proc.block(target).last();
        let returns = proc.opcode(last) == Return && proc.value(last).num_children() == 1;
        if !returns && (proc.block(target).num_successors() != 1 || proc.opcode(last) != Jump) {
            return None;
        }
        let mut upsilon = None;
        let mut operation = None;
        for &value in &proc.block(target).values {
            match proc.opcode(value) {
                Nop | Jump | Return | Const32 | Const64 => {}
                Upsilon => {
                    if upsilon.is_some() {
                        return None;
                    }
                    upsilon = Some(value);
                }
                Add | BitOr | BitXor => {
                    if operation.is_some() {
                        return None;
                    }
                    operation = Some(value);
                }
                _ => return None,
            }
        }
        if returns == upsilon.is_some() {
            return None;
        }
        let result = if returns { proc.child(last, 0) } else { proc.child(upsilon.unwrap(), 0) };
        if !proc.ty(result).is_int() {
            return None;
        }
        let mut arm = ValueTableArm { ty: proc.ty(result), ..ValueTableArm::default() };
        if let Some(u) = upsilon {
            arm.phi = proc.value(u).phi();
            arm.join = Some(proc.block(target).successor_block(0));
        }
        if proc.value(result).has_int() {
            arm.constant = proc.value(result).as_int();
            return if operation.is_some() { None } else { Some(arm) };
        }
        if Some(result) == operation {
            let op = operation.unwrap();
            let (c0, c1) = (proc.child(op, 0), proc.child(op, 1));
            if !proc.value(c1).has_int() || proc.value(c0).is_constant() {
                return None;
            }
            arm.operation = Some(op);
            arm.operand = Some(c0);
            arm.constant = proc.value(c1).as_int();
            return Some(arm);
        }
        if operation.is_some() {
            return None;
        }
        arm.operand = Some(result);
        Some(arm)
    }

    fn stays_inside_table(proc: &Procedure, subject: ValueId, first_value: i64, table_size: usize) -> bool {
        first_value == 0
            && proc.opcode(subject) == BitAnd
            && proc.value(proc.child(subject, 1)).has_int()
            && (proc.value(proc.child(subject, 1)).as_int() as u64) < table_size as u64
    }

    fn covers_every_value_of(proc: &Procedure, subject: ValueId, cases: &[SwitchCase], table_size: usize) -> bool {
        if cases.len() + 1 != table_size || cases[0].case_value != 0 {
            return false;
        }
        proc.opcode(subject) == BitAnd
            && proc.value(proc.child(subject, 1)).has_int()
            && proc.value(proc.child(subject, 1)).as_int() as u64 <= cases.last().unwrap().case_value as u64
    }

    fn try_build_value_table(&mut self, cases: &[SwitchCase], fall_through: FrequentedBlock, before: BlockId, index: ValueId, table_size: usize) -> bool {
        if !self.proc.policy().uses_value_tables {
            return false;
        }
        let mut constants = vec![0i64; table_size];
        let mut shape = ValueTableArm::default();
        let add = |this: &Self, shape: &mut ValueTableArm, constants: &mut Vec<i64>, target: BlockId, entry: usize| -> bool {
            let arm = match this.describe_value_table_arm(target) {
                Some(arm) => arm,
                None => return false,
            };
            if shape.ty == Type::Void {
                *shape = arm;
            }
            if arm.ty != shape.ty || arm.phi != shape.phi || arm.join != shape.join || arm.operand != shape.operand {
                return false;
            }
            if let Some(op) = arm.operation {
                if let Some(shape_op) = shape.operation {
                    if this.proc.opcode(shape_op) != this.proc.opcode(op) {
                        return false;
                    }
                }
                shape.operation = Some(op);
            }
            constants[entry] = arm.constant;
            true
        };
        let first_value = cases[0].case_value;
        let subject = self.child(0);
        let is_fall_through_taken = !Self::covers_every_value_of(self.proc, subject, cases, table_size);
        if is_fall_through_taken {
            if !add(self, &mut shape, &mut constants, fall_through.block, table_size - 1) {
                return false;
            }
            let last = *constants.last().unwrap();
            constants.iter_mut().for_each(|c| *c = last);
        }
        for switch_case in cases {
            if !add(self, &mut shape, &mut constants, switch_case.target.block, (switch_case.case_value - first_value) as usize) {
                return false;
            }
        }
        if shape.operand.is_some() && shape.operation.is_none() {
            return false;
        }

        let smallest = *constants.iter().min().unwrap();
        let largest = *constants.iter().max().unwrap();
        let ty = shape.ty;
        let mut shift = 3u32;
        let mut load = Load;
        let mut loaded = Type::Int64;
        if smallest >= 0 && largest <= u8::MAX as i64 {
            shift = 0;
            load = Load8Z;
            loaded = Type::Int32;
        } else if smallest >= 0 && largest <= u16::MAX as i64 {
            shift = 1;
            load = Load16Z;
            loaded = Type::Int32;
        } else if ty == Type::Int32 || (smallest >= i32::MIN as i64 && largest <= i32::MAX as i64) {
            shift = 2;
            loaded = Type::Int32;
        }

        let width = 1usize << shift;
        let section = self.proc.add_data_section(table_size * width);
        {
            let data = self.proc.data_section_mut(section);
            for (entry, constant) in constants.iter().enumerate() {
                data[entry * width..(entry + 1) * width].copy_from_slice(&constant.to_le_bytes()[..width]);
            }
        }
        let origin = self.origin;
        let table = self.proc.add_data_section_address(origin, section);
        self.proc.append(before, table);
        let offset = if shift != 0 {
            let amount = self.app_int(before, Type::Int32, shift as i64);
            self.app(before, Shl, &[index, amount])
        } else {
            index
        };
        let address = self.app_typed(before, Add, pointer_type(), &[offset, table]);
        let entry = self.proc.add_load(load, loaded, origin, address, 0, crate::heap::HeapRange::top());
        {
            let memory = self.proc.value_mut(entry).memory_mut().unwrap();
            memory.control_dependent = false;
            memory.reads_mutability = Mutability::Immutable;
        }
        self.proc.append(before, entry);
        let mut result = entry;
        if ty == Type::Int64 && loaded == Type::Int32 {
            result = self.app(before, if load == Load { SExt32 } else { ZExt32 }, &[entry]);
        }
        if let Some(op) = shape.operation {
            let op = self.proc.opcode(op);
            result = self.app(before, op, &[shape.operand.unwrap(), result]);
        }
        match shape.phi {
            None => {
                self.app_return(before, result);
                self.set_successors(before, &[]);
            }
            Some(phi) => {
                self.app_upsilon(before, result, Some(phi));
                self.app_jump(before);
                self.set_successors(before, &[FrequentedBlock::new(shape.join.unwrap())]);
            }
        }
        true
    }

    fn try_build_bit_tests(&mut self, cases: &[SwitchCase], fall_through: FrequentedBlock, start: usize, hard_start: bool, end: usize, mut before: BlockId) -> bool {
        let size = end - start;
        if !self.proc.policy().uses_bit_tests || (size as u32) < limits::MIN_CASES_FOR_BIT_TESTS {
            return false;
        }
        let mut first = cases[start].case_value as u64;
        let mut limit = (cases[end - 1].case_value as u64).wrapping_sub(first);
        if limit >= BITS_PER_BIT_TEST_WINDOW {
            return false;
        }
        let mut needs_range_check = true;
        if hard_start && end < cases.len() && (cases[end].case_value as u64).wrapping_sub(1).wrapping_sub(first) < BITS_PER_BIT_TEST_WINDOW {
            limit = (cases[end].case_value as u64).wrapping_sub(1).wrapping_sub(first);
            needs_range_check = false;
        }

        struct BitTest {
            target: FrequentedBlock,
            mask: u64,
        }
        let mut tests: Vec<BitTest> = Vec::new();
        let mut covered = 0u64;
        for case in &cases[start..end] {
            let target = case.target;
            if target.block == fall_through.block {
                continue;
            }
            let index = match tests.iter().position(|t| t.target.block == target.block) {
                Some(index) => index,
                None => {
                    if tests.len() as u64 == self.proc.limit(Limit::MaxBitTestTargets) {
                        let origin = self.origin;
                        self.proc.did_reach_limit(Limit::MaxBitTestTargets, origin);
                        return false;
                    }
                    tests.push(BitTest { target, mask: 0 });
                    tests.len() - 1
                }
            };
            tests[index].mask |= 1u64 << ((case.case_value as u64).wrapping_sub(first));
            covered |= tests[index].mask;
        }
        tests.sort_by(|a, b| {
            if a.target.is_rare() != b.target.is_rare() {
                return a.target.is_rare().cmp(&b.target.is_rare());
            }
            b.mask.count_ones().cmp(&a.mask.count_ones())
        });
        let covers_all = covered == if limit == BITS_PER_BIT_TEST_WINDOW - 1 { !0u64 } else { (1u64 << (limit + 1)) - 1 };
        if !covers_all && needs_range_check && first < BITS_PER_BIT_TEST_WINDOW && first + limit < BITS_PER_BIT_TEST_WINDOW {
            for test in &mut tests {
                test.mask <<= first;
            }
            limit += first;
            first = 0;
        }

        let mut tree_cost = 4u32;
        let mut remaining = size as u32;
        while remaining > 3 {
            tree_cost += 2;
            remaining = (remaining + 1) / 2;
        }
        let mut tests_cost = (if needs_range_check { 2 } else { 0 }) + (first != 0) as u32;
        let mut i = 0usize;
        while i + (covers_all as usize) < tests.len() {
            let mut mask_cost = 1u32;
            if is_arm64() {
                mask_cost = 0;
                let mut shift = 0;
                while shift < 64 {
                    mask_cost += ((tests[i].mask >> shift) & 0xffff != 0) as u32;
                    shift += 16;
                }
            }
            tests_cost += 2 + mask_cost;
            i += 1;
        }
        if tests_cost > tree_cost + 2 {
            return false;
        }

        let child = self.child(0);
        let ty = self.proc.ty(child);
        let index = if first != 0 {
            let first_constant = self.app_int(before, ty, first as i64);
            self.app(before, Sub, &[child, first_constant])
        } else {
            child
        };
        let is_whole_switch = start == 0 && end == cases.len();
        if is_whole_switch
            && tests.len() == 1
            && !covers_all
            && self.try_build_branchless_bit_test(tests[0].target.block, fall_through.block, tests[0].mask, index, limit, needs_range_check, before)
        {
            return true;
        }
        if needs_range_check {
            let in_range = self.insert_after_block();
            let limit_constant = self.app_int(before, ty, limit as i64);
            let above = self.app(before, Above, &[index, limit_constant]);
            self.app_branch(before, above);
            self.set_successors(before, &[fall_through, FrequentedBlock::new(in_range)]);
            before = in_range;
        }
        let amount = if ty == Type::Int32 { index } else { self.app(before, Trunc, &[index]) };
        let mask_type = if limit < 32 { Type::Int32 } else { Type::Int64 };
        for i in 0..tests.len() {
            let is_last = i + 1 == tests.len();
            if is_last && covers_all {
                break;
            }
            let mask = self.app_int(before, mask_type, tests[i].mask as i64);
            let shifted = self.app(before, ZShr, &[mask, amount]);
            let one = self.app_int(before, mask_type, 1);
            let bit = self.app(before, BitAnd, &[shifted, one]);
            self.app_branch(before, bit);
            if is_last {
                self.set_successors(before, &[tests[i].target, fall_through]);
                return true;
            }
            let next = self.insert_after_block();
            self.set_successors(before, &[tests[i].target, FrequentedBlock::new(next)]);
            before = next;
        }
        let target = if tests.is_empty() { fall_through } else { tests.last().unwrap().target };
        self.set_successors(before, &[target]);
        self.app_jump(before);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn try_build_branchless_bit_test(&mut self, if_set: BlockId, if_clear: BlockId, mask: u64, index: ValueId, limit: u64, needs_range_check: bool, before: BlockId) -> bool {
        let set = self.describe_value_table_arm(if_set);
        let clear = self.describe_value_table_arm(if_clear);
        let (set, clear) = match (set, clear) {
            (Some(s), Some(c)) => (s, c),
            _ => return false,
        };
        if set.operand.is_some() || clear.operand.is_some() || set.ty != clear.ty || set.phi != clear.phi || set.join != clear.join {
            return false;
        }
        let mask_type = if limit < 32 { Type::Int32 } else { Type::Int64 };
        let index_type = self.proc.ty(index);
        let amount = if index_type == Type::Int32 { index } else { self.app(before, Trunc, &[index]) };
        let mask_constant = self.app_int(before, mask_type, mask as i64);
        let mut shifted = self.app(before, ZShr, &[mask_constant, amount]);
        if mask_type == Type::Int64 {
            shifted = self.app(before, Trunc, &[shifted]);
        }
        let is_in_range = if needs_range_check {
            let limit_constant = self.app_int(before, index_type, limit as i64);
            self.app(before, BelowEqual, &[index, limit_constant])
        } else {
            self.app_int(before, Type::Int32, 1)
        };
        let bit = self.app(before, BitAnd, &[shifted, is_in_range]);
        let result = if (set.constant as u64) <= 1 && (set.constant ^ clear.constant) == 1 {
            let mut result = if set.constant != 0 {
                bit
            } else {
                let one = self.app_int(before, Type::Int32, 1);
                self.app(before, BitXor, &[bit, one])
            };
            if set.ty == Type::Int64 {
                result = self.app(before, ZExt32, &[result]);
            }
            result
        } else {
            let a = self.app_int(before, set.ty, set.constant);
            let b = self.app_int(before, set.ty, clear.constant);
            self.app(before, Select, &[bit, a, b])
        };
        match set.phi {
            None => {
                self.app_return(before, result);
                self.set_successors(before, &[]);
            }
            Some(phi) => {
                self.app_upsilon(before, result, Some(phi));
                self.app_jump(before);
                self.set_successors(before, &[FrequentedBlock::new(set.join.unwrap())]);
            }
        }
        true
    }

    fn find_nearest_window_boundary(&mut self, median_index: usize, cases: &[SwitchCase], fall_through: FrequentedBlock, start: usize, end: usize) -> usize {
        if !self.proc.policy().uses_bit_tests {
            return median_index;
        }
        let mut targets: Vec<BlockId> = Vec::new();
        for case in &cases[start..end] {
            let target = case.target.block;
            if target == fall_through.block || targets.contains(&target) {
                continue;
            }
            if targets.len() as u64 == self.proc.limit(Limit::MaxBitTestTargets) {
                return median_index;
            }
            targets.push(target);
        }
        let mut nearest = median_index;
        let mut min_distance = end - start;
        let mut first = start;
        while first < end {
            let mut next = first;
            while next < end && (cases[next].case_value as u64).wrapping_sub(cases[first].case_value as u64) < BITS_PER_BIT_TEST_WINDOW {
                next += 1;
            }
            let distance = if next < median_index { median_index - next } else { next - median_index };
            if next < end && distance < min_distance {
                nearest = next;
                min_distance = distance;
            }
            first = next;
        }
        nearest
    }

    fn recursively_build_switch(&mut self, cases: &[SwitchCase], fall_through: FrequentedBlock, start: usize, hard_start: bool, end: usize, before: BlockId) {
        if self.try_build_bit_tests(cases, fall_through, start, hard_start, end, before) {
            return;
        }
        let child = self.child(0);
        let ty = self.proc.ty(child);
        const DENSITY_LIMIT: u64 = 4;
        let policy = self.proc.policy();
        let (uses_value_tables, uses_jump_tables) = (policy.uses_value_tables, policy.uses_jump_tables);
        if (uses_value_tables || uses_jump_tables) && (end - start) as u32 >= policy.min_cases_for_jump_table {
            let first_value = cases[start].case_value;
            let last_value = cases[end - 1].case_value;
            let range = last_value.checked_sub(first_value).and_then(|r| r.checked_add(1));
            if let Some(range) = range {
                if (range as u64) / ((end - start) as u64) < DENSITY_LIMIT {
                    let table_size = range as usize + 1;
                    let first_constant = self.app_int(before, ty, first_value);
                    let mut index = self.app(before, Sub, &[child, first_constant]);
                    let fallthrough_index = self.app_int(before, ty, table_size as i64 - 1);
                    if !uses_value_tables || !Self::stays_inside_table(self.proc, child, first_value, table_size) {
                        let out_of_range = self.app(before, AboveEqual, &[index, fallthrough_index]);
                        index = self.app(before, Select, &[out_of_range, fallthrough_index, index]);
                    }
                    if self.proc.ty(index) != pointer_type() && self.proc.ty(index) == Type::Int32 {
                        index = self.app(before, ZExt32, &[index]);
                    }
                    if self.try_build_value_table(&cases[start..end], fall_through, before, index, table_size) {
                        return;
                    }
                    if uses_jump_tables && self.proc.policy().addressing.is_position_independent {
                        self.append_jump_through_offset_table(&cases[start..end], fall_through, before, index, table_size);
                        return;
                    }
                }
            }
        }

        const LEAF_THRESHOLD: usize = 3;
        let size = end - start;
        if size <= LEAF_THRESHOLD {
            let mut all_consecutive = false;
            if (hard_start || (start != 0 && cases[start - 1].case_value == cases[start].case_value.wrapping_sub(1)))
                && end < cases.len()
                && cases[end - 1].case_value == cases[end].case_value.wrapping_sub(1)
            {
                all_consecutive = true;
                for i in 0..size - 1 {
                    if cases[start + i].case_value.wrapping_add(1) != cases[start + i + 1].case_value {
                        all_consecutive = false;
                        break;
                    }
                }
            }
            let limit = if all_consecutive { size - 1 } else { size };
            let mut before = before;
            for i in 0..limit {
                let next_check = self.insert_after_block();
                let case_constant = self.app_int(before, ty, cases[start + i].case_value);
                let equal = self.app(before, Equal, &[child, case_constant]);
                self.app_branch(before, equal);
                let leads_to_fall_through = i + 1 == limit && !all_consecutive && self.proc.policy().estimates_frequencies;
                let next_frequency = if leads_to_fall_through { fall_through.frequency } else { FrequencyClass::Normal };
                self.set_successors(before, &[cases[start + i].target, FrequentedBlock::with(next_check, next_frequency)]);
                before = next_check;
            }
            let target = if all_consecutive { cases[end - 1].target } else { fall_through };
            self.set_successors(before, &[target]);
            self.app_jump(before);
            return;
        }

        let median_index = start + (end - start) / 2;
        let median_index = self.find_nearest_window_boundary(median_index, cases, fall_through, start, end);
        let left = self.insert_after_block();
        let right = self.insert_after_block();
        let median_constant = self.app_int(before, ty, cases[median_index].case_value);
        let less_than = self.app(before, LessThan, &[child, median_constant]);
        self.app_branch(before, less_than);
        self.set_successors(before, &[FrequentedBlock::new(left), FrequentedBlock::new(right)]);
        self.recursively_build_switch(cases, fall_through, start, hard_start, median_index, left);
        self.recursively_build_switch(cases, fall_through, median_index, true, end, right);
    }
}

pub fn lower_macros(proc: &mut Procedure) -> bool {
    proc.set_last_phase_name("lowerMacros");
    let root = proc.root();
    let mut lower = LowerMacros {
        proc,
        block_insertion_set: BlockInsertionSet::new(),
        insertion_set: InsertionSet::new(),
        use_counts: None,
        block: root,
        index: 0,
        value: ValueId(0),
        origin: Origin::default(),
        changed: false,
    };
    lower.run()
}
