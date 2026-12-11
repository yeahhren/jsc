// Ported from JavaScriptCore assembler/MacroAssemblerARM64.h and MacroAssemblerHelpers.h, BSD-2-Clause, Copyright Apple Inc.
use super::assembler::{ARM64Assembler, Condition, ExtendType, JumpType, LogicalImmediate, ShiftType, UInt12, S};
use super::macro_assembler::{
    AbsoluteAddress, Address, BaseIndex, CachedTemp, DoubleCondition, ExtendedAddress, MacroAssemblerARM64,
    RelationalCondition, ResultCondition, ZeroCondition,
};
use super::registers::{FPRegisterID, RegisterID};
use crate::abstract_masm::{Jump, TrustedImm32, TrustedImm64};
use crate::common::is_uint12;

type R = RegisterID;
type F = FPRegisterID;
type M = MacroAssemblerARM64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlaglessBranchForm {
    CompareWithZero,
    TestSignBit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlaglessBranch {
    pub form: FlaglessBranchForm,
    pub condition: ZeroCondition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemLocation {
    Address(Address),
    BaseIndex(BaseIndex),
    Absolute(usize),
}

impl RelationalCondition {
    pub fn is_signed(self) -> bool {
        matches!(self.0, Condition::EQ | Condition::NE | Condition::GT | Condition::GE | Condition::LT | Condition::LE)
    }

    pub fn is_unsigned(self) -> bool {
        matches!(self.0, Condition::EQ | Condition::NE | Condition::HI | Condition::HS | Condition::LO | Condition::LS)
    }

    pub fn invert(self) -> Self {
        RelationalCondition(ARM64Assembler::invert(self.0))
    }

    pub fn mask8(self, value: TrustedImm32) -> TrustedImm32 {
        if self.is_unsigned() {
            TrustedImm32(value.0 as u8 as i32)
        } else {
            TrustedImm32(value.0 as i8 as i32)
        }
    }

    pub fn mask16(self, value: TrustedImm32) -> TrustedImm32 {
        if self.is_unsigned() {
            TrustedImm32(value.0 as u16 as i32)
        } else {
            TrustedImm32(value.0 as i16 as i32)
        }
    }

    pub fn commute_compare_to_zero_into_test(self) -> Option<ResultCondition> {
        match self {
            RelationalCondition::Equal => Some(ResultCondition::Zero),
            RelationalCondition::NotEqual => Some(ResultCondition::NonZero),
            RelationalCondition::LessThan => Some(ResultCondition::Signed),
            RelationalCondition::GreaterThanOrEqual => Some(ResultCondition::PositiveOrZero),
            RelationalCondition::Above => Some(ResultCondition::NonZero),
            RelationalCondition::BelowOrEqual => Some(ResultCondition::Zero),
            _ => None,
        }
    }
}

impl ResultCondition {
    pub fn is_signed(self) -> bool {
        matches!(self.0, Condition::MI | Condition::PL | Condition::EQ | Condition::NE)
    }

    pub fn is_unsigned(self) -> bool {
        matches!(self.0, Condition::EQ | Condition::NE)
    }

    pub fn mask8(self, value: TrustedImm32) -> TrustedImm32 {
        if (self == ResultCondition::Zero || self == ResultCondition::NonZero) && value.0 == -1 {
            return value;
        }
        if self.is_unsigned() {
            return TrustedImm32(value.0 as u8 as i32);
        }
        TrustedImm32(value.0 as i8 as i32)
    }

    pub fn mask16(self, value: TrustedImm32) -> TrustedImm32 {
        if (self == ResultCondition::Zero || self == ResultCondition::NonZero) && value.0 == -1 {
            return value;
        }
        if self.is_unsigned() {
            return TrustedImm32(value.0 as u16 as i32);
        }
        TrustedImm32(value.0 as i16 as i32)
    }
}

fn flagless_branch_for<const D: u32>(cond: RelationalCondition, immediate: i64) -> Option<FlaglessBranch> {
    let sign_bit: i64 = if D == 32 { i32::MIN as i64 } else { i64::MIN };
    let all_bits_below_sign_bit: i64 = if D == 32 { i32::MAX as i64 } else { i64::MAX };
    let fb = |form, condition| Some(FlaglessBranch { form, condition });
    if immediate == 0 {
        let test = cond.commute_compare_to_zero_into_test()?;
        return match test {
            ResultCondition::Zero => fb(FlaglessBranchForm::CompareWithZero, ZeroCondition::IsZero),
            ResultCondition::NonZero => fb(FlaglessBranchForm::CompareWithZero, ZeroCondition::IsNonZero),
            ResultCondition::Signed => fb(FlaglessBranchForm::TestSignBit, ZeroCondition::IsNonZero),
            ResultCondition::PositiveOrZero => fb(FlaglessBranchForm::TestSignBit, ZeroCondition::IsZero),
            _ => None,
        };
    }
    match cond {
        RelationalCondition::LessThanOrEqual if immediate == -1 => {
            fb(FlaglessBranchForm::TestSignBit, ZeroCondition::IsNonZero)
        }
        RelationalCondition::GreaterThan if immediate == -1 => fb(FlaglessBranchForm::TestSignBit, ZeroCondition::IsZero),
        RelationalCondition::Below if immediate == sign_bit => {
            fb(FlaglessBranchForm::TestSignBit, ZeroCondition::IsZero)
        }
        RelationalCondition::BelowOrEqual if immediate == all_bits_below_sign_bit => {
            fb(FlaglessBranchForm::TestSignBit, ZeroCondition::IsZero)
        }
        RelationalCondition::Above if immediate == all_bits_below_sign_bit => {
            fb(FlaglessBranchForm::TestSignBit, ZeroCondition::IsNonZero)
        }
        RelationalCondition::AboveOrEqual if immediate == sign_bit => {
            fb(FlaglessBranchForm::TestSignBit, ZeroCondition::IsNonZero)
        }
        _ => None,
    }
}

impl MacroAssemblerARM64 {
    pub fn can_branch_without_flags<const D: u32>(cond: RelationalCondition, immediate: i64) -> bool {
        flagless_branch_for::<D>(cond, immediate).is_some()
    }

    pub fn try_branch_without_flags<const D: u32>(
        &mut self,
        cond: RelationalCondition,
        left: R,
        immediate: i64,
    ) -> Option<Jump> {
        let fb = flagless_branch_for::<D>(cond, immediate)?;
        Some(match fb.form {
            FlaglessBranchForm::CompareWithZero => {
                if D == 32 {
                    self.make_compare_and_branch::<32>(fb.condition, left)
                } else {
                    self.make_compare_and_branch::<64>(fb.condition, left)
                }
            }
            FlaglessBranchForm::TestSignBit => self.make_test_bit_and_branch(left, D - 1, fb.condition),
        })
    }

    pub fn make_branch(&mut self, cond: Condition) -> Jump {
        if self.make_jump_patchable() {
            self.pad_before_patch();
        }
        self.assembler.b_cond(cond, 0);
        let label = self.assembler.label_ignoring_watchpoints();
        self.assembler.nop();
        let jump_type =
            if self.make_jump_patchable() { JumpType::JumpConditionFixedSize } else { JumpType::JumpCondition };
        Self::make_jump(label, jump_type, cond)
    }

    pub fn make_branch_after_subtract(&mut self, cond: ResultCondition) -> Jump {
        if cond == ResultCondition::Carry {
            return self.make_branch(Condition::CC);
        }
        self.make_branch(cond.0)
    }

    pub fn make_compare_and_branch<const D: i32>(&mut self, cond: ZeroCondition, reg: R) -> Jump {
        if self.make_jump_patchable() {
            self.pad_before_patch();
        }
        if cond == ZeroCondition::IsZero {
            self.assembler.cbz::<D>(reg, 0);
        } else {
            self.assembler.cbnz::<D>(reg, 0);
        }
        let label = self.assembler.label_ignoring_watchpoints();
        self.assembler.nop();
        let jump_type = if self.make_jump_patchable() {
            JumpType::JumpCompareAndBranchFixedSize
        } else {
            JumpType::JumpCompareAndBranch
        };
        let mut jump = Self::make_jump(label, jump_type, cond.0);
        jump.is_64bit = D == 64;
        jump.compare_register = reg as u8;
        jump
    }

    pub fn make_test_bit_and_branch(&mut self, reg: R, bit: u32, cond: ZeroCondition) -> Jump {
        if self.make_jump_patchable() {
            self.pad_before_patch();
        }
        debug_assert!(bit < 64);
        let bit = bit & 0x3f;
        if cond == ZeroCondition::IsZero {
            self.assembler.tbz(reg, bit as i32, 0);
        } else {
            self.assembler.tbnz(reg, bit as i32, 0);
        }
        let label = self.assembler.label_ignoring_watchpoints();
        self.assembler.nop();
        let jump_type =
            if self.make_jump_patchable() { JumpType::JumpTestBitFixedSize } else { JumpType::JumpTestBit };
        let mut jump = Self::make_jump(label, jump_type, cond.0);
        jump.bit_number = bit as u8;
        jump.compare_register = reg as u8;
        jump
    }

    fn compare_imm_or_cached32(&mut self, left: R, immediate: i32) {
        match Self::try_extract_shifted_imm(immediate as i64) {
            Some((u12, shift, false)) => self.assembler.cmp_imm::<32>(left, u12, shift),
            Some((u12, shift, true)) => self.assembler.cmn_imm::<32>(left, u12, shift),
            None => {
                self.move_to_cached_reg_i(TrustedImm32(immediate), CachedTemp::Data);
                self.assembler.cmp::<32>(left, M::dataTempRegister);
            }
        }
    }

    fn compare_imm_or_cached64(&mut self, left: R, immediate: i64) {
        match Self::try_extract_shifted_imm(immediate) {
            Some((u12, shift, false)) => self.assembler.cmp_imm::<64>(left, u12, shift),
            Some((u12, shift, true)) => self.assembler.cmn_imm::<64>(left, u12, shift),
            None => {
                self.move_to_cached_reg_q(TrustedImm64(immediate), CachedTemp::Data);
                self.assembler.cmp::<64>(left, M::dataTempRegister);
            }
        }
    }

    pub fn compare_with_immediate<const D: i32>(&mut self, left: R, right: TrustedImm32) {
        match Self::try_extract_shifted_imm(right.0 as i64) {
            Some((u12, shift, false)) => self.assembler.cmp_imm::<D>(left, u12, shift),
            Some((u12, shift, true)) => self.assembler.cmn_imm::<D>(left, u12, shift),
            None => {
                if D == 64 {
                    let t = self.get_cached_data_temp_register_id_and_invalidate();
                    self.sign_extend32_to_ptr_ir(right, t);
                } else {
                    self.move_to_cached_reg_i(right, CachedTemp::Data);
                }
                self.assembler.cmp::<D>(left, M::dataTempRegister);
            }
        }
    }

    pub fn move_conditionally32_rrrr(&mut self, cond: RelationalCondition, left: R, right: R, src: R, dest: R) {
        self.assembler.cmp::<32>(left, right);
        self.assembler.csel::<64>(dest, src, dest, cond.0);
    }

    pub fn move_conditionally32_rrrrr(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: R,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.cmp::<32>(left, right);
        self.assembler.csel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_conditionally32_rirrr(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: TrustedImm32,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        if right.0 == 0 {
            if let Some(rc) = cond.commute_compare_to_zero_into_test() {
                self.move_conditionally_test32_rrrrr(rc, left, left, then_case, else_case, dest);
                return;
            }
        }
        self.compare_imm_or_cached32(left, right.0);
        self.assembler.csel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_conditionally32_rirr_then_imm(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: TrustedImm32,
        then_case: TrustedImm32,
        else_case: R,
        dest: R,
    ) {
        if right.0 == 0 {
            if let Some(rc) = cond.commute_compare_to_zero_into_test() {
                self.move_conditionally_test32_rrirr(rc, left, left, then_case, else_case, dest);
                return;
            }
        }
        self.compare_imm_or_cached32(left, right.0);
        self.move_to_cached_reg_i(then_case, CachedTemp::Data);
        self.assembler.csel::<64>(dest, M::dataTempRegister, else_case, cond.0);
    }

    pub fn move_conditionally_incremented32_rrrrr(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: R,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.cmp::<32>(left, right);
        self.assembler.csinc::<64>(dest, else_case, then_case, ARM64Assembler::invert(cond.0));
    }

    pub fn move_conditionally_incremented32_rirrr(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: TrustedImm32,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.compare_with_immediate::<32>(left, right);
        self.assembler.csinc::<64>(dest, else_case, then_case, ARM64Assembler::invert(cond.0));
    }

    pub fn move_conditionally_incremented64_rrrrr(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: R,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.cmp::<64>(left, right);
        self.assembler.csinc::<64>(dest, else_case, then_case, ARM64Assembler::invert(cond.0));
    }

    pub fn move_conditionally_incremented64_rirrr(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: TrustedImm32,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.compare_with_immediate::<64>(left, right);
        self.assembler.csinc::<64>(dest, else_case, then_case, ARM64Assembler::invert(cond.0));
    }

    pub fn move_conditionally_incremented_test32_rrrrr(
        &mut self,
        cond: ResultCondition,
        left: R,
        right: R,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.tst::<32>(left, right);
        self.assembler.csinc::<64>(dest, else_case, then_case, ARM64Assembler::invert(cond.0));
    }

    pub fn move_conditionally_incremented_test64_rrrrr(
        &mut self,
        cond: ResultCondition,
        left: R,
        right: R,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.tst::<64>(left, right);
        self.assembler.csinc::<64>(dest, else_case, then_case, ARM64Assembler::invert(cond.0));
    }

    pub fn move_conditionally64_rrrr(&mut self, cond: RelationalCondition, left: R, right: R, src: R, dest: R) {
        self.assembler.cmp::<64>(left, right);
        self.assembler.csel::<64>(dest, src, dest, cond.0);
    }

    pub fn move_conditionally64_rrrrr(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: R,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.cmp::<64>(left, right);
        self.assembler.csel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_conditionally64_rirrr(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: TrustedImm32,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.move_conditionally64_rqrrr(cond, left, TrustedImm64(right.0 as i64), then_case, else_case, dest);
    }

    pub fn move_conditionally64_rqrrr(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: TrustedImm64,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        if right.0 == 0 {
            if let Some(rc) = cond.commute_compare_to_zero_into_test() {
                self.move_conditionally_test64_rrrrr(rc, left, left, then_case, else_case, dest);
                return;
            }
        }
        self.compare_imm_or_cached64(left, right.0);
        self.assembler.csel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_conditionally_test32_rrrr(&mut self, cond: ResultCondition, test_reg: R, mask: R, src: R, dest: R) {
        self.assembler.tst::<32>(test_reg, mask);
        self.assembler.csel::<64>(dest, src, dest, cond.0);
    }

    pub fn move_conditionally_test32_rirr(
        &mut self,
        cond: ResultCondition,
        test_reg: R,
        mask: TrustedImm32,
        src: R,
        dest: R,
    ) {
        self.test32_ri(test_reg, mask);
        self.assembler.csel::<64>(dest, src, dest, cond.0);
    }

    pub fn move_conditionally_test32_rrrrr(
        &mut self,
        cond: ResultCondition,
        left: R,
        right: R,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.tst::<32>(left, right);
        self.assembler.csel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_conditionally_test32_rrirr(
        &mut self,
        cond: ResultCondition,
        left: R,
        right: R,
        then_case: TrustedImm32,
        else_case: R,
        dest: R,
    ) {
        self.assembler.tst::<32>(left, right);
        self.move_to_cached_reg_i(then_case, CachedTemp::Data);
        self.assembler.csel::<64>(dest, M::dataTempRegister, else_case, cond.0);
    }

    pub fn move_conditionally_test32_rirrr(
        &mut self,
        cond: ResultCondition,
        left: R,
        right: TrustedImm32,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.test32_ri(left, right);
        self.assembler.csel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_conditionally_test32_riirr(
        &mut self,
        cond: ResultCondition,
        left: R,
        right: TrustedImm32,
        then_case: TrustedImm32,
        else_case: R,
        dest: R,
    ) {
        self.test32_ri(left, right);
        self.move_to_cached_reg_i(then_case, CachedTemp::Data);
        self.assembler.csel::<64>(dest, M::dataTempRegister, else_case, cond.0);
    }

    pub fn move_conditionally_test64_rrrr(&mut self, cond: ResultCondition, test_reg: R, mask: R, src: R, dest: R) {
        self.assembler.tst::<64>(test_reg, mask);
        self.assembler.csel::<64>(dest, src, dest, cond.0);
    }

    pub fn move_conditionally_test64_rrrrr(
        &mut self,
        cond: ResultCondition,
        left: R,
        right: R,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.tst::<64>(left, right);
        self.assembler.csel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_double_conditionally32_rrfff(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: R,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        self.assembler.cmp::<32>(left, right);
        self.assembler.fcsel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_double_conditionally32_rifff(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: TrustedImm32,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        if right.0 == 0 {
            if let Some(rc) = cond.commute_compare_to_zero_into_test() {
                self.move_double_conditionally_test32_rrfff(rc, left, left, then_case, else_case, dest);
                return;
            }
        }
        self.compare_imm_or_cached32(left, right.0);
        self.assembler.fcsel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_double_conditionally64_rrfff(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: R,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        self.assembler.cmp::<64>(left, right);
        self.assembler.fcsel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_double_conditionally64_rifff(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: TrustedImm32,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        if right.0 == 0 {
            if let Some(rc) = cond.commute_compare_to_zero_into_test() {
                self.move_double_conditionally_test64_rrfff(rc, left, left, then_case, else_case, dest);
                return;
            }
        }
        self.compare_imm_or_cached64(left, right.0 as i64);
        self.assembler.fcsel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_double_conditionally_test32_rrfff(
        &mut self,
        cond: ResultCondition,
        left: R,
        right: R,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        self.assembler.tst::<32>(left, right);
        self.assembler.fcsel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_double_conditionally_test32_rifff(
        &mut self,
        cond: ResultCondition,
        left: R,
        right: TrustedImm32,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        self.test32_ri(left, right);
        self.assembler.fcsel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn move_double_conditionally_test64_rrfff(
        &mut self,
        cond: ResultCondition,
        left: R,
        right: R,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        self.assembler.tst::<64>(left, right);
        self.assembler.fcsel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn branch32_rr(&mut self, cond: RelationalCondition, left: R, right: R) -> Jump {
        self.assembler.cmp::<32>(left, right);
        self.make_branch(cond.0)
    }

    pub fn branch32_ri(&mut self, cond: RelationalCondition, left: R, right: TrustedImm32) -> Jump {
        if let Some(j) = self.try_branch_without_flags::<32>(cond, left, right.0 as i64) {
            return j;
        }
        self.compare_imm_or_cached32(left, right.0);
        self.make_branch(cond.0)
    }

    pub fn branch32_rm(&mut self, cond: RelationalCondition, left: R, right: Address) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load32_mr(right, m);
        self.branch32_rr(cond, left, m)
    }

    pub fn branch32_mr(&mut self, cond: RelationalCondition, left: Address, right: R) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load32_mr(left, m);
        self.branch32_rr(cond, m, right)
    }

    pub fn branch32_mi(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm32) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load32_mr(left, m);
        self.branch32_ri(cond, m, right)
    }

    pub fn branch32_br(&mut self, cond: RelationalCondition, left: BaseIndex, right: R) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load32_br(left, m);
        self.branch32_rr(cond, m, right)
    }

    pub fn branch32_bi(&mut self, cond: RelationalCondition, left: BaseIndex, right: TrustedImm32) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load32_br(left, m);
        self.branch32_ri(cond, m, right)
    }

    pub fn branch32_ar(&mut self, cond: RelationalCondition, left: AbsoluteAddress, right: R) -> Jump {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<32>(left.ptr, d);
        self.branch32_rr(cond, d, right)
    }

    pub fn branch32_ai(&mut self, cond: RelationalCondition, left: AbsoluteAddress, right: TrustedImm32) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load_abs::<32>(left.ptr, m);
        self.branch32_ri(cond, m, right)
    }

    pub fn branch64_rr(&mut self, cond: RelationalCondition, mut left: R, mut right: R) -> Jump {
        if right == R::Sp {
            if cond == RelationalCondition::Equal && left != R::Sp {
                std::mem::swap(&mut left, &mut right);
            } else {
                let d = self.get_cached_data_temp_register_id_and_invalidate();
                self.move_rr(right, d);
                right = d;
            }
        }
        self.assembler.cmp::<64>(left, right);
        self.make_branch(cond.0)
    }

    pub fn branch64_left_shift_rrir(
        &mut self,
        cond: RelationalCondition,
        left: R,
        right: R,
        amount: TrustedImm32,
    ) -> Jump {
        debug_assert!(left != R::Sp && right != R::Sp);
        self.assembler.cmp_shift::<64>(left, right, ShiftType::LSL, amount.0);
        self.make_branch(cond.0)
    }

    pub fn branch64_ri(&mut self, cond: RelationalCondition, left: R, right: TrustedImm32) -> Jump {
        self.branch64_rq(cond, left, TrustedImm64(right.0 as i64))
    }

    pub fn branch64_rq(&mut self, cond: RelationalCondition, left: R, right: TrustedImm64) -> Jump {
        if let Some(j) = self.try_branch_without_flags::<64>(cond, left, right.0) {
            return j;
        }
        self.compare_imm_or_cached64(left, right.0);
        self.make_branch(cond.0)
    }

    pub fn branch64_rm(&mut self, cond: RelationalCondition, left: R, right: Address) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load64_mr(right, m);
        self.branch64_rr(cond, left, m)
    }

    pub fn branch64_ar(&mut self, cond: RelationalCondition, left: AbsoluteAddress, right: R) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load_abs::<64>(left.ptr, m);
        self.branch64_rr(cond, m, right)
    }

    pub fn branch64_mr(&mut self, cond: RelationalCondition, left: Address, right: R) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load64_mr(left, m);
        self.branch64_rr(cond, m, right)
    }

    pub fn branch64_mi(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm32) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load64_mr(left, m);
        self.branch64_ri(cond, m, right)
    }

    pub fn branch64_mq(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm64) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load64_mr(left, m);
        self.branch64_rq(cond, m, right)
    }

    pub fn branch64_br(&mut self, cond: RelationalCondition, left: BaseIndex, right: R) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load64_br(left, m);
        self.branch64_rr(cond, m, right)
    }

    pub fn branch64_mm(&mut self, cond: RelationalCondition, left: Address, right: Address) -> Jump {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(left, d);
        self.branch64_rm(cond, d, right)
    }

    pub fn branch_ptr_mm(&mut self, cond: RelationalCondition, left: Address, right: Address) -> Jump {
        self.branch64_mm(cond, left, right)
    }

    pub fn branch_ptr_br(&mut self, cond: RelationalCondition, left: BaseIndex, right: R) -> Jump {
        self.branch64_br(cond, left, right)
    }

    pub(crate) fn load_on_condition(&mut self, is_unsigned: bool, bits: u32, loc: MemLocation, dest: R) {
        match (bits, is_unsigned, loc) {
            (8, true, MemLocation::Address(a)) => self.load8_mr(a, dest),
            (8, true, MemLocation::BaseIndex(b)) => self.load8_br(b, dest),
            (8, true, MemLocation::Absolute(p)) => self.load8_ar(p, dest),
            (8, false, MemLocation::Address(a)) => self.load8_signed_extend_to32_mr(a, dest),
            (8, false, MemLocation::BaseIndex(b)) => self.load8_signed_extend_to32_br(b, dest),
            (8, false, MemLocation::Absolute(p)) => self.load8_signed_extend_to32_ar(p, dest),
            (_, true, MemLocation::Address(a)) => self.load16_mr(a, dest),
            (_, true, MemLocation::BaseIndex(b)) => self.load16_br(b, dest),
            (_, true, MemLocation::Absolute(p)) => self.load16_ar(p, dest),
            (_, false, MemLocation::Address(a)) => self.load16_signed_extend_to32_mr(a, dest),
            (_, false, MemLocation::BaseIndex(b)) => self.load16_signed_extend_to32_br(b, dest),
            (_, false, MemLocation::Absolute(p)) => self.load16_signed_extend_to32_ar(p, dest),
        }
    }

    fn branch_small(&mut self, bits: u32, cond: RelationalCondition, left: MemLocation, right: TrustedImm32) -> Jump {
        let narrowed = if bits == 8 { cond.mask8(right) } else { cond.mask16(right) };
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load_on_condition(cond.is_unsigned(), bits, left, m);
        self.branch32_ri(cond, m, narrowed)
    }

    pub fn branch8_mi(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm32) -> Jump {
        self.branch_small(8, cond, MemLocation::Address(left), right)
    }

    pub fn branch8_bi(&mut self, cond: RelationalCondition, left: BaseIndex, right: TrustedImm32) -> Jump {
        self.branch_small(8, cond, MemLocation::BaseIndex(left), right)
    }

    pub fn branch8_ai(&mut self, cond: RelationalCondition, left: AbsoluteAddress, right: TrustedImm32) -> Jump {
        self.branch_small(8, cond, MemLocation::Absolute(left.ptr), right)
    }

    pub fn branch16_mi(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm32) -> Jump {
        self.branch_small(16, cond, MemLocation::Address(left), right)
    }

    pub fn branch16_bi(&mut self, cond: RelationalCondition, left: BaseIndex, right: TrustedImm32) -> Jump {
        self.branch_small(16, cond, MemLocation::BaseIndex(left), right)
    }

    pub fn branch16_ai(&mut self, cond: RelationalCondition, left: AbsoluteAddress, right: TrustedImm32) -> Jump {
        self.branch_small(16, cond, MemLocation::Absolute(left.ptr), right)
    }

    pub fn branch_test32_rr(&mut self, cond: ResultCondition, reg: R, mask: R) -> Jump {
        if reg == mask && (cond == ResultCondition::Zero || cond == ResultCondition::NonZero) {
            return self.make_compare_and_branch::<32>(ZeroCondition(cond.0), reg);
        }
        self.assembler.tst::<32>(reg, mask);
        self.make_branch(cond.0)
    }

    pub fn test32_ri(&mut self, reg: R, mask: TrustedImm32) {
        if mask.0 == -1 {
            self.assembler.tst::<32>(reg, reg);
        } else {
            let logical_imm = LogicalImmediate::create32(mask.0 as u32);
            if logical_imm.is_valid() {
                self.assembler.tst_imm::<32>(reg, logical_imm);
            } else {
                debug_assert!(reg != M::dataTempRegister);
                let d = self.get_cached_data_temp_register_id_and_invalidate();
                self.move_ir(mask, d);
                self.assembler.tst::<32>(reg, d);
            }
        }
    }

    pub fn branch(&mut self, cond: ResultCondition) -> Jump {
        self.make_branch(cond.0)
    }

    pub fn branch_test32_r(&mut self, cond: ResultCondition, reg: R) -> Jump {
        self.branch_test32_ri(cond, reg, TrustedImm32(-1))
    }

    pub fn branch_test32_ri(&mut self, cond: ResultCondition, reg: R, mask: TrustedImm32) -> Jump {
        let zero_or_non_zero = cond == ResultCondition::Zero || cond == ResultCondition::NonZero;
        if mask.0 == -1 {
            if zero_or_non_zero {
                return self.make_compare_and_branch::<32>(ZeroCondition(cond.0), reg);
            }
            self.assembler.tst::<32>(reg, reg);
        } else if (mask.0 as u32).count_ones() == 1 && zero_or_non_zero {
            return self.make_test_bit_and_branch(reg, (mask.0 as u32).trailing_zeros(), ZeroCondition(cond.0));
        } else {
            let logical_imm = LogicalImmediate::create32(mask.0 as u32);
            if logical_imm.is_valid() {
                self.assembler.tst_imm::<32>(reg, logical_imm);
                return self.make_branch(cond.0);
            }
            debug_assert!(reg != M::dataTempRegister);
            let d = self.get_cached_data_temp_register_id_and_invalidate();
            self.move_ir(mask, d);
            self.assembler.tst::<32>(reg, d);
        }
        self.make_branch(cond.0)
    }

    pub fn branch_test32_mi(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load32_mr(address, m);
        self.branch_test32_ri(cond, m, mask)
    }

    pub fn branch_test32_bi(&mut self, cond: ResultCondition, address: BaseIndex, mask: TrustedImm32) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load32_br(address, m);
        self.branch_test32_ri(cond, m, mask)
    }

    pub fn branch_test32_ai(&mut self, cond: ResultCondition, address: AbsoluteAddress, mask: TrustedImm32) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.move_pr(crate::abstract_masm::TrustedImmPtr(address.ptr), m);
        self.load32_mr(Address::new(m, 0), m);
        self.branch_test32_ri(cond, m, mask)
    }

    pub fn branch_test64_rr(&mut self, cond: ResultCondition, reg: R, mask: R) -> Jump {
        if reg == mask && (cond == ResultCondition::Zero || cond == ResultCondition::NonZero) {
            return self.make_compare_and_branch::<64>(ZeroCondition(cond.0), reg);
        }
        self.assembler.tst::<64>(reg, mask);
        self.make_branch(cond.0)
    }

    pub fn branch_test64_r(&mut self, cond: ResultCondition, reg: R) -> Jump {
        self.branch_test64_ri(cond, reg, TrustedImm32(-1))
    }

    pub fn branch_test64_ri(&mut self, cond: ResultCondition, reg: R, mask: TrustedImm32) -> Jump {
        let zero_or_non_zero = cond == ResultCondition::Zero || cond == ResultCondition::NonZero;
        let wide = mask.0 as i64 as u64;
        if mask.0 == -1 {
            if zero_or_non_zero {
                return self.make_compare_and_branch::<64>(ZeroCondition(cond.0), reg);
            }
            self.assembler.tst::<64>(reg, reg);
        } else if wide.count_ones() == 1 && zero_or_non_zero {
            return self.make_test_bit_and_branch(reg, wide.trailing_zeros(), ZeroCondition(cond.0));
        } else {
            let logical_imm = LogicalImmediate::create64(wide);
            if logical_imm.is_valid() {
                self.assembler.tst_imm::<64>(reg, logical_imm);
                return self.make_branch(cond.0);
            }
            let mask_register = if reg == M::dataTempRegister {
                self.get_cached_memory_temp_register_id_and_invalidate()
            } else {
                self.get_cached_data_temp_register_id_and_invalidate()
            };
            self.sign_extend32_to_ptr_ir(mask, mask_register);
            self.assembler.tst::<64>(reg, mask_register);
        }
        self.make_branch(cond.0)
    }

    pub fn branch_test64_rq(&mut self, cond: ResultCondition, reg: R, mask: TrustedImm64) -> Jump {
        let zero_or_non_zero = cond == ResultCondition::Zero || cond == ResultCondition::NonZero;
        let wide = mask.0 as u64;
        if mask.0 == -1 {
            if zero_or_non_zero {
                return self.make_compare_and_branch::<64>(ZeroCondition(cond.0), reg);
            }
            self.assembler.tst::<64>(reg, reg);
        } else if wide.count_ones() == 1 && zero_or_non_zero {
            return self.make_test_bit_and_branch(reg, wide.trailing_zeros(), ZeroCondition(cond.0));
        } else {
            let logical_imm = LogicalImmediate::create64(wide);
            if logical_imm.is_valid() {
                self.assembler.tst_imm::<64>(reg, logical_imm);
                return self.make_branch(cond.0);
            }
            let mask_register = if reg == M::dataTempRegister {
                self.get_cached_memory_temp_register_id_and_invalidate()
            } else {
                self.get_cached_data_temp_register_id_and_invalidate()
            };
            self.move_qr(mask, mask_register);
            self.assembler.tst::<64>(reg, mask_register);
        }
        self.make_branch(cond.0)
    }

    pub fn branch_test64_mr(&mut self, cond: ResultCondition, address: Address, mask: R) -> Jump {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(address, d);
        self.branch_test64_rr(cond, d, mask)
    }

    pub fn branch_test64_mi(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load64_mr(address, m);
        self.branch_test64_ri(cond, m, mask)
    }

    pub fn branch_test64_bi(&mut self, cond: ResultCondition, address: BaseIndex, mask: TrustedImm32) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load64_br(address, m);
        self.branch_test64_ri(cond, m, mask)
    }

    pub fn branch_test64_ai(&mut self, cond: ResultCondition, address: AbsoluteAddress, mask: TrustedImm32) -> Jump {
        self.load_abs::<64>(address.ptr, M::memoryTempRegister);
        self.branch_test64_ri(cond, M::memoryTempRegister, mask)
    }

    fn branch_test_small(&mut self, bits: u32, cond: ResultCondition, loc: MemLocation, mask: TrustedImm32) -> Jump {
        let narrowed = if bits == 8 { cond.mask8(mask) } else { cond.mask16(mask) };
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load_on_condition(cond.is_unsigned(), bits, loc, m);
        self.branch_test32_ri(cond, m, narrowed)
    }

    pub fn branch_test8_mi(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32) -> Jump {
        self.branch_test_small(8, cond, MemLocation::Address(address), mask)
    }

    pub fn branch_test8_ai(&mut self, cond: ResultCondition, address: AbsoluteAddress, mask: TrustedImm32) -> Jump {
        self.branch_test_small(8, cond, MemLocation::Absolute(address.ptr), mask)
    }

    pub fn branch_test8_bi(&mut self, cond: ResultCondition, address: BaseIndex, mask: TrustedImm32) -> Jump {
        self.branch_test_small(8, cond, MemLocation::BaseIndex(address), mask)
    }

    pub fn branch_test8_ei(&mut self, cond: ResultCondition, address: ExtendedAddress, mask: TrustedImm32) -> Jump {
        let mask8 = cond.mask8(mask);
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.move_pr(crate::abstract_masm::TrustedImmPtr(address.offset as usize), m);
        if cond.is_unsigned() {
            self.assembler.ldrb(m, m, address.base);
        } else {
            self.assembler.ldrsb::<32>(m, m, address.base);
        }
        self.branch_test32_ri(cond, m, mask8)
    }

    pub fn branch_test16_mi(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32) -> Jump {
        self.branch_test_small(16, cond, MemLocation::Address(address), mask)
    }

    pub fn branch_test16_ai(&mut self, cond: ResultCondition, address: AbsoluteAddress, mask: TrustedImm32) -> Jump {
        self.branch_test_small(16, cond, MemLocation::Absolute(address.ptr), mask)
    }

    pub fn branch_test16_bi(&mut self, cond: ResultCondition, address: BaseIndex, mask: TrustedImm32) -> Jump {
        self.branch_test_small(16, cond, MemLocation::BaseIndex(address), mask)
    }

    pub fn branch_test16_ei(&mut self, cond: ResultCondition, address: ExtendedAddress, mask: TrustedImm32) -> Jump {
        let mask16 = cond.mask16(mask);
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.move_pr(crate::abstract_masm::TrustedImmPtr(address.offset as usize), m);
        if cond.is_unsigned() {
            self.assembler.ldrh_ext(m, m, address.base, ExtendType::UXTX, 1);
        } else {
            self.assembler.ldrsh_ext::<32>(m, m, address.base, ExtendType::UXTX, 1);
        }
        self.branch_test32_ri(cond, m, mask16)
    }

    pub fn branch32_with_unaligned_half_words_bi(
        &mut self,
        cond: RelationalCondition,
        left: BaseIndex,
        right: TrustedImm32,
    ) -> Jump {
        self.branch32_bi(cond, left, right)
    }

    pub fn branch32_with_memory16_mr(&mut self, cond: RelationalCondition, left: Address, right: R) -> Jump {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load_on_condition(cond.is_unsigned(), 16, MemLocation::Address(left), m);
        self.branch32_rr(cond, m, right)
    }

    pub fn branch_add32_rrr(&mut self, cond: ResultCondition, op1: R, op2: R, dest: R) -> Jump {
        self.assembler.add::<32, S>(dest, op1, op2);
        self.make_branch(cond.0)
    }

    pub fn branch_add32_rir(&mut self, cond: ResultCondition, op1: R, imm: TrustedImm32, dest: R) -> Jump {
        if self.try_add_sub_imm::<32, S>(dest, op1, imm.0 as i64) {
            return self.make_branch(cond.0);
        }
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(imm, d);
        self.branch_add32_rrr(cond, op1, d, dest)
    }

    pub fn branch_add32_mr(&mut self, cond: ResultCondition, src: Address, dest: R) -> Jump {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(src, d);
        self.branch_add32_rrr(cond, dest, d, dest)
    }

    pub fn branch_or32_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.or32_rr(src, dest);
        self.branch_test32_r(cond, dest)
    }

    pub fn branch_add32_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.branch_add32_rrr(cond, dest, src, dest)
    }

    pub fn branch_add32_ir(&mut self, cond: ResultCondition, imm: TrustedImm32, dest: R) -> Jump {
        self.branch_add32_rir(cond, dest, imm, dest)
    }

    fn add32_and_set_flags_data_temp(&mut self, imm: TrustedImm32) {
        let d = M::dataTempRegister;
        if self.try_add_sub_imm::<32, S>(d, d, imm.0 as i64) {
            return;
        }
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.move_ir(imm, m);
        self.assembler.add::<32, S>(d, d, m);
    }

    pub fn branch_add32_ia(&mut self, cond: ResultCondition, imm: TrustedImm32, address: AbsoluteAddress) -> Jump {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<32>(address.ptr, d);
        self.add32_and_set_flags_data_temp(imm);
        self.store_abs::<32>(d, address.ptr);
        self.make_branch(cond.0)
    }

    pub fn branch_add32_im(&mut self, cond: ResultCondition, imm: TrustedImm32, address: Address) -> Jump {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(address, d);
        self.add32_and_set_flags_data_temp(imm);
        self.store32_rm(d, address);
        self.make_branch(cond.0)
    }

    pub fn branch_add64_rrr(&mut self, cond: ResultCondition, op1: R, op2: R, dest: R) -> Jump {
        self.assembler.add::<64, S>(dest, op1, op2);
        self.make_branch(cond.0)
    }

    pub fn branch_add64_rir(&mut self, cond: ResultCondition, op1: R, imm: TrustedImm32, dest: R) -> Jump {
        if self.try_add_sub_imm::<64, S>(dest, op1, imm.0 as i64) {
            return self.make_branch(cond.0);
        }
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(imm, d);
        self.branch_add64_rrr(cond, op1, d, dest)
    }

    pub fn branch_add64_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.branch_add64_rrr(cond, dest, src, dest)
    }

    pub fn branch_add64_ir(&mut self, cond: ResultCondition, imm: TrustedImm32, dest: R) -> Jump {
        self.branch_add64_rir(cond, dest, imm, dest)
    }

    pub fn branch_add64_relational_ir(&mut self, cond: RelationalCondition, imm: TrustedImm32, dest: R) -> Jump {
        debug_assert!(is_uint12(imm.0 as i64));
        self.assembler.add_imm::<64, S>(dest, dest, UInt12(imm.0), 0);
        self.make_branch(cond.0)
    }

    pub fn branch_mul32_rrr(&mut self, cond: ResultCondition, src1: R, src2: R, dest: R) -> Jump {
        debug_assert!(cond != ResultCondition::Signed);
        if cond != ResultCondition::Overflow {
            self.assembler.mul::<32>(dest, src1, src2);
            return self.branch_test32_r(cond, dest);
        }
        self.assembler.smull(dest, src1, src2);
        self.assembler.cmp_ext::<64>(dest, dest, ExtendType::SXTW, 0);
        self.zero_extend32_to_word_rr(dest, dest);
        self.make_branch(Condition::NE)
    }

    pub fn branch_mul32_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.branch_mul32_rrr(cond, dest, src, dest)
    }

    pub fn branch_mul32_rir(&mut self, cond: ResultCondition, src: R, imm: TrustedImm32, dest: R) -> Jump {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, d);
        self.branch_mul32_rrr(cond, d, src, dest)
    }

    pub fn branch_mul64_rrrr(&mut self, cond: ResultCondition, src1: R, src2: R, scratch1: R, dest: R) -> Jump {
        debug_assert!(cond != ResultCondition::Signed);
        debug_assert!(src1 != scratch1 && src2 != scratch1);
        if cond != ResultCondition::Overflow {
            self.assembler.mul::<64>(dest, src1, src2);
            return self.branch_test64_r(cond, dest);
        }
        self.assembler.smulh(scratch1, src1, src2);
        self.assembler.mul::<64>(dest, src1, src2);
        self.assembler.cmp_shift::<64>(scratch1, dest, ShiftType::ASR, 63);
        self.make_branch(Condition::NE)
    }

    pub fn branch_mul64_rrr(&mut self, cond: ResultCondition, src1: R, src2: R, dest: R) -> Jump {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.branch_mul64_rrrr(cond, src1, src2, d, dest)
    }

    pub fn branch_neg32_r(&mut self, cond: ResultCondition, dest: R) -> Jump {
        self.assembler.neg::<32, S>(dest, dest);
        self.make_branch_after_subtract(cond)
    }

    pub fn branch_neg64_r(&mut self, cond: ResultCondition, src_dest: R) -> Jump {
        self.assembler.neg::<64, S>(src_dest, src_dest);
        self.make_branch_after_subtract(cond)
    }

    pub fn branch_sub32_r(&mut self, cond: ResultCondition, dest: R) -> Jump {
        self.assembler.neg::<32, S>(dest, dest);
        self.make_branch_after_subtract(cond)
    }

    pub fn branch_sub32_rrr(&mut self, cond: ResultCondition, op1: R, op2: R, dest: R) -> Jump {
        self.assembler.sub::<32, S>(dest, op1, op2);
        self.make_branch_after_subtract(cond)
    }

    pub fn branch_sub32_rir(&mut self, cond: ResultCondition, op1: R, imm: TrustedImm32, dest: R) -> Jump {
        if self.try_sub_add_imm::<32, S>(dest, op1, imm.0 as i64) {
            return self.make_branch_after_subtract(cond);
        }
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(imm, d);
        self.branch_sub32_rrr(cond, op1, d, dest)
    }

    pub fn branch_sub32_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.branch_sub32_rrr(cond, dest, src, dest)
    }

    pub fn branch_sub32_ir(&mut self, cond: ResultCondition, imm: TrustedImm32, dest: R) -> Jump {
        self.branch_sub32_rir(cond, dest, imm, dest)
    }

    pub fn branch_sub64_rrr(&mut self, cond: ResultCondition, op1: R, op2: R, dest: R) -> Jump {
        self.assembler.sub::<64, S>(dest, op1, op2);
        self.make_branch_after_subtract(cond)
    }

    pub fn branch_sub64_rir(&mut self, cond: ResultCondition, op1: R, imm: TrustedImm32, dest: R) -> Jump {
        if self.try_sub_add_imm::<64, S>(dest, op1, imm.0 as i64) {
            return self.make_branch_after_subtract(cond);
        }
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(imm, d);
        self.branch_sub64_rrr(cond, op1, d, dest)
    }

    pub fn branch_sub64_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.branch_sub64_rrr(cond, dest, src, dest)
    }

    pub fn branch_sub64_ir(&mut self, cond: ResultCondition, imm: TrustedImm32, dest: R) -> Jump {
        self.branch_sub64_rir(cond, dest, imm, dest)
    }

    pub fn branch_sub64_relational_ir(&mut self, cond: RelationalCondition, imm: TrustedImm32, dest: R) -> Jump {
        debug_assert!(is_uint12(imm.0 as i64));
        self.assembler.sub_imm::<64, S>(dest, dest, UInt12(imm.0), 0);
        self.make_branch(cond.0)
    }

    pub fn jump_after_floating_point_compare(&mut self, cond: DoubleCondition) -> Jump {
        if cond == DoubleCondition::DoubleNotEqualAndOrdered {
            let unordered = self.make_branch(Condition::VS);
            let result = self.make_branch(Condition::NE);
            unordered.link(self);
            return result;
        }
        if cond == DoubleCondition::DoubleEqualOrUnordered {
            let unordered = self.make_branch(Condition::VS);
            let not_equal = self.make_branch(Condition::NE);
            unordered.link(self);
            let result = self.jump();
            not_equal.link(self);
            return result;
        }
        self.make_branch(cond.0)
    }

    pub fn floating_point_compare(&mut self, cond: DoubleCondition, dest: R, compare: impl Fn(&mut Self)) {
        if cond == DoubleCondition::DoubleNotEqualAndOrdered {
            self.move_ir(TrustedImm32(0), dest);
            compare(self);
            let unordered = self.make_branch(Condition::VS);
            self.assembler.cset::<32>(dest, Condition::NE);
            unordered.link(self);
            return;
        }
        if cond == DoubleCondition::DoubleEqualOrUnordered {
            self.move_ir(TrustedImm32(1), dest);
            compare(self);
            let unordered = self.make_branch(Condition::VS);
            self.assembler.cset::<32>(dest, Condition::EQ);
            unordered.link(self);
            return;
        }
        compare(self);
        self.assembler.cset::<32>(dest, cond.0);
    }
}
