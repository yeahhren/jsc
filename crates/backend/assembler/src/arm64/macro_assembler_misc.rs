// Ported from JavaScriptCore assembler/MacroAssemblerARM64.h and AbstractMacroAssembler.h, BSD-2-Clause, Copyright Apple Inc.
#![allow(non_upper_case_globals)]
use super::assembler::{ARM64Assembler, BranchType, Condition, JumpType, UInt12, UInt5};
use super::macro_assembler::{
    Address, BaseIndex, CachedTemp, MacroAssemblerARM64, RelationalCondition, ResultCondition, StatusCondition,
};
use super::macro_assembler_branch::MemLocation;
use super::registers::{FPRegisterID, RegisterID};
use crate::abstract_masm::{
    AbsoluteAddress, Call, DataLabel32, DataLabelPtr, Extend, Jump, JumpList, Label, PatchableJump, TrustedImm32,
    TrustedImm64, TrustedImmPtr,
};
use crate::common::is_uint12;
use crate::relocation::{PCRelativeReach, RelocationKind};

type R = RegisterID;
type F = FPRegisterID;
type M = MacroAssemblerARM64;

const INSN: usize = 4;

fn load_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn store_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

impl MacroAssemblerARM64 {
    pub fn make_jump_patchable(&self) -> bool {
        self.make_jump_patchable
    }

    pub fn call(&mut self) -> Call {
        let pointer_label = self.assembler.label();
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_with_fixed_width_pr(TrustedImmPtr(0), d);
        self.invalidate_all_temp_registers();
        self.assembler.blr(M::dataTempRegister);
        let call_label = self.assembler.label();
        debug_assert_eq!(
            ARM64Assembler::get_difference_between_labels(call_label, pointer_label) as isize,
            super::macro_assembler::REPATCH_OFFSET_CALL_TO_POINTER
        );
        Call::new(call_label, Call::LINKABLE)
    }

    pub fn call_r(&mut self, target: R) -> Call {
        self.invalidate_all_temp_registers();
        self.assembler.blr(target);
        Call::new(self.assembler.label_ignoring_watchpoints(), Call::NONE)
    }

    pub fn call_m(&mut self, address: Address) -> Call {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(address, d);
        self.call_r(M::dataTempRegister)
    }

    pub fn call_operation(&mut self, operation: usize) {
        let tmp = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_pr(TrustedImmPtr(operation), tmp);
        self.call_r(tmp);
    }

    pub fn jump(&mut self) -> Jump {
        let label = self.assembler.label();
        self.assembler.b();
        let jump_type =
            if self.make_jump_patchable() { JumpType::JumpNoConditionFixedSize } else { JumpType::JumpNoCondition };
        Self::make_jump(label, jump_type, Condition::Invalid)
    }

    pub fn far_jump_r(&mut self, target: R) {
        self.assembler.br(target);
    }

    pub fn far_jump_p(&mut self, target: TrustedImmPtr) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_pr(target, d);
        self.assembler.br(d);
    }

    pub fn far_jump_m(&mut self, address: Address) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(address, d);
        self.assembler.br(d);
    }

    pub fn far_jump_b(&mut self, address: BaseIndex) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_br(address, d);
        self.assembler.br(d);
    }

    pub fn far_jump_a(&mut self, address: AbsoluteAddress) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_pr(TrustedImmPtr(address.ptr), d);
        self.load64_mr(Address::new(d, 0), d);
        self.assembler.br(d);
    }

    pub fn near_call(&mut self) -> Call {
        self.invalidate_all_temp_registers();
        self.assembler.bl();
        Call::new(self.assembler.label_ignoring_watchpoints(), Call::LINKABLE_NEAR)
    }

    pub fn near_tail_call(&mut self) -> Call {
        let label = self.assembler.label();
        self.assembler.b();
        Call::new(label, Call::LINKABLE_NEAR_TAIL)
    }

    pub fn thread_safe_patchable_near_call(&mut self) -> Call {
        self.invalidate_all_temp_registers();
        self.pad_before_patch();
        self.assembler.bl();
        Call::new(self.assembler.label_ignoring_watchpoints(), Call::LINKABLE_NEAR)
    }

    pub fn thread_safe_patchable_near_tail_call(&mut self) -> Call {
        let label = self.assembler.label();
        self.assembler.b();
        Call::new(label, Call::LINKABLE_NEAR_TAIL)
    }

    pub fn ret(&mut self) {
        if self.return_address_signing {
            self.assembler.hint(31);
        }
        self.assembler.ret(R::Lr);
    }

    pub fn compare32_rrr(&mut self, cond: RelationalCondition, left: R, right: R, dest: R) {
        self.assembler.cmp::<32>(left, right);
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn compare32_mrr(&mut self, cond: RelationalCondition, left: Address, right: R, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(left, d);
        self.assembler.cmp::<32>(d, right);
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn compare32_rir(&mut self, cond: RelationalCondition, left: R, right: TrustedImm32, dest: R) {
        if right.0 == 0 {
            if let Some(rc) = cond.commute_compare_to_zero_into_test() {
                self.test32_rrr(rc, left, left, dest);
                return;
            }
        }
        match Self::try_extract_shifted_imm(right.0 as i64) {
            Some((u12, shift, false)) => self.assembler.cmp_imm::<32>(left, u12, shift),
            Some((u12, shift, true)) => self.assembler.cmn_imm::<32>(left, u12, shift),
            None => {
                let d = self.get_cached_data_temp_register_id_and_invalidate();
                self.move_ir(right, d);
                self.assembler.cmp::<32>(left, d);
            }
        }
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn compare64_rrr(&mut self, cond: RelationalCondition, left: R, right: R, dest: R) {
        self.assembler.cmp::<64>(left, right);
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn compare64_rir(&mut self, cond: RelationalCondition, left: R, right: TrustedImm32, dest: R) {
        if right.0 == 0 {
            if let Some(rc) = cond.commute_compare_to_zero_into_test() {
                self.test64_rrr(rc, left, left, dest);
                return;
            }
        }
        match Self::try_extract_shifted_imm(right.0 as i64) {
            Some((u12, shift, false)) => self.assembler.cmp_imm::<64>(left, u12, shift),
            Some((u12, shift, true)) => self.assembler.cmn_imm::<64>(left, u12, shift),
            None => {
                let d = self.get_cached_data_temp_register_id_and_invalidate();
                self.sign_extend32_to_ptr_ir(right, d);
                self.assembler.cmp::<64>(left, d);
            }
        }
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn compare64_rqr(&mut self, cond: RelationalCondition, left: R, right: TrustedImm64, dest: R) {
        if right.0 == 0 {
            if let Some(rc) = cond.commute_compare_to_zero_into_test() {
                self.test64_rrr(rc, left, left, dest);
                return;
            }
        }
        match Self::try_extract_shifted_imm(right.0) {
            Some((u12, shift, false)) => self.assembler.cmp_imm::<64>(left, u12, shift),
            Some((u12, shift, true)) => self.assembler.cmn_imm::<64>(left, u12, shift),
            None => {
                let d = self.get_cached_data_temp_register_id_and_invalidate();
                self.move_qr(right, d);
                self.assembler.cmp::<64>(left, d);
            }
        }
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn compare8_mir(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm32, dest: R) {
        let right8 = cond.mask8(right);
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load_on_condition(cond.is_unsigned(), 8, MemLocation::Address(left), m);
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(right8, d);
        self.compare32_rrr(cond, m, d, dest);
    }

    pub fn compare_on_flags32_rr(&mut self, left: R, right: R) {
        self.assembler.cmp::<32>(left, right);
    }

    pub fn compare_on_flags32_ri(&mut self, left: R, right: TrustedImm32) {
        match Self::try_extract_shifted_imm(right.0 as i64) {
            Some((u12, shift, false)) => self.assembler.cmp_imm::<32>(left, u12, shift),
            Some((u12, shift, true)) => self.assembler.cmn_imm::<32>(left, u12, shift),
            None => {
                self.move_to_cached_reg_i(right, CachedTemp::Data);
                self.assembler.cmp::<32>(left, M::dataTempRegister);
            }
        }
    }

    pub fn compare_on_flags64_rr(&mut self, left: R, right: R) {
        self.assembler.cmp::<64>(left, right);
    }

    pub fn compare_on_flags64_ri(&mut self, left: R, right: TrustedImm32) {
        match Self::try_extract_shifted_imm(right.0 as i64) {
            Some((u12, shift, false)) => self.assembler.cmp_imm::<64>(left, u12, shift),
            Some((u12, shift, true)) => self.assembler.cmn_imm::<64>(left, u12, shift),
            None => {
                self.move_to_cached_reg_q(TrustedImm64(right.0 as i64), CachedTemp::Data);
                self.assembler.cmp::<64>(left, M::dataTempRegister);
            }
        }
    }

    pub fn compare_on_flags_float_ff(&mut self, left: F, right: F) {
        self.assembler.fcmp::<32>(left, right);
    }

    pub fn compare_on_flags_double_ff(&mut self, left: F, right: F) {
        self.assembler.fcmp::<64>(left, right);
    }

    pub fn compare_conditionally_on_flags32_rri(
        &mut self,
        left: R,
        right: R,
        nzcv: TrustedImm32,
        cond: RelationalCondition,
    ) {
        self.assembler.ccmp::<32>(left, right, nzcv.0, cond.0);
    }

    pub fn compare_conditionally_on_flags32_rii(
        &mut self,
        left: R,
        right: TrustedImm32,
        nzcv: TrustedImm32,
        cond: RelationalCondition,
    ) {
        if (-31..=31).contains(&right.0) {
            if right.0 < 0 {
                self.assembler.ccmn_imm::<32>(left, UInt5(-right.0), nzcv.0, cond.0);
            } else {
                self.assembler.ccmp_imm::<32>(left, UInt5(right.0), nzcv.0, cond.0);
            }
            return;
        }
        self.move_to_cached_reg_i(right, CachedTemp::Data);
        self.compare_conditionally_on_flags32_rri(left, M::dataTempRegister, nzcv, cond);
    }

    pub fn compare_conditionally_on_flags64_rri(
        &mut self,
        left: R,
        right: R,
        nzcv: TrustedImm32,
        cond: RelationalCondition,
    ) {
        self.assembler.ccmp::<64>(left, right, nzcv.0, cond.0);
    }

    pub fn compare_conditionally_on_flags64_rii(
        &mut self,
        left: R,
        right: TrustedImm32,
        nzcv: TrustedImm32,
        cond: RelationalCondition,
    ) {
        if (-31..=31).contains(&right.0) {
            if right.0 < 0 {
                self.assembler.ccmn_imm::<64>(left, UInt5(-right.0), nzcv.0, cond.0);
            } else {
                self.assembler.ccmp_imm::<64>(left, UInt5(right.0), nzcv.0, cond.0);
            }
            return;
        }
        self.move_to_cached_reg_q(TrustedImm64(right.0 as i64), CachedTemp::Data);
        self.compare_conditionally_on_flags64_rri(left, M::dataTempRegister, nzcv, cond);
    }

    pub fn compare_conditionally_on_flags_float_ffi(
        &mut self,
        left: F,
        right: F,
        nzcv: TrustedImm32,
        cond: RelationalCondition,
    ) {
        self.assembler.fccmp::<32>(left, right, nzcv.0, cond.0);
    }

    pub fn compare_conditionally_on_flags_double_ffi(
        &mut self,
        left: F,
        right: F,
        nzcv: TrustedImm32,
        cond: RelationalCondition,
    ) {
        self.assembler.fccmp::<64>(left, right, nzcv.0, cond.0);
    }

    pub fn branch_on_flags(&mut self, cond: RelationalCondition) -> Jump {
        self.make_branch(cond.0)
    }

    pub fn move_conditionally_on_flags64_rr(&mut self, cond: RelationalCondition, src: R, dest: R) {
        self.assembler.csel::<64>(dest, src, dest, cond.0);
    }

    pub fn move_conditionally_on_flags64_rrr(&mut self, cond: RelationalCondition, then_case: R, else_case: R, dest: R) {
        self.assembler.csel::<64>(dest, then_case, else_case, cond.0);
    }

    pub fn test_on_flags32_rr(&mut self, value: R, mask: R) {
        self.assembler.tst::<32>(value, mask);
    }

    pub fn test_on_flags32_ri(&mut self, value: R, mask: TrustedImm32) {
        self.test32_ri(value, mask);
    }

    pub fn test_on_flags64_rr(&mut self, value: R, mask: R) {
        self.assembler.tst::<64>(value, mask);
    }

    pub fn test_on_flags64_ri(&mut self, value: R, mask: TrustedImm32) {
        if mask.0 == -1 {
            self.assembler.tst::<64>(value, value);
            return;
        }
        let logical_imm = super::assembler::LogicalImmediate::create64(mask.0 as i64 as u64);
        if logical_imm.is_valid() {
            self.assembler.tst_imm::<64>(value, logical_imm);
            return;
        }
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(mask, d);
        self.assembler.tst::<64>(value, d);
    }

    pub fn set_on_flags(&mut self, cond: RelationalCondition, dest: R) {
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn test32_rrr(&mut self, cond: ResultCondition, src: R, mask: R, dest: R) {
        self.assembler.tst::<32>(src, mask);
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn test32_rir(&mut self, cond: ResultCondition, src: R, mask: TrustedImm32, dest: R) {
        self.test32_ri(src, mask);
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn add_one_conditionally32_rr(&mut self, cond: ResultCondition, src: R, dest: R) {
        self.assembler.cinc::<32>(dest, src, cond.0);
    }

    pub fn test32_mir(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32, dest: R) {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load32_mr(address, m);
        self.test32_rir(cond, m, mask, dest);
    }

    pub fn test8_mir(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32, dest: R) {
        let mask8 = cond.mask8(mask);
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load_on_condition(cond.is_unsigned(), 8, MemLocation::Address(address), m);
        self.test32_rir(cond, m, mask8, dest);
    }

    pub fn test64_rrr(&mut self, cond: ResultCondition, op1: R, op2: R, dest: R) {
        self.assembler.tst::<64>(op1, op2);
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn test64_rir(&mut self, cond: ResultCondition, src: R, mask: TrustedImm32, dest: R) {
        if mask.0 == -1 {
            self.assembler.tst::<64>(src, src);
        } else {
            debug_assert!(src != M::dataTempRegister);
            let d = self.get_cached_data_temp_register_id_and_invalidate();
            self.sign_extend32_to_ptr_ir(mask, d);
            self.assembler.tst::<64>(src, d);
        }
        self.assembler.cset::<32>(dest, cond.0);
    }

    pub fn set_carry_r(&mut self, dest: R) {
        self.assembler.cset::<32>(dest, Condition::CS);
    }

    pub fn move_with_patch_ir(&mut self, imm: TrustedImm32, dest: R) -> DataLabel32 {
        let label = DataLabel32 { label: self.assembler.label() };
        self.move_with_fixed_width_ir(imm, dest);
        label
    }

    pub fn move_with_patch_pr(&mut self, imm: TrustedImmPtr, dest: R) -> DataLabelPtr {
        let label = DataLabelPtr { label: self.assembler.label() };
        self.move_with_fixed_width_pr(imm, dest);
        label
    }

    pub fn branch_ptr_with_patch_r(
        &mut self,
        cond: RelationalCondition,
        left: R,
        data_label: &mut DataLabelPtr,
        initial_right_value: TrustedImmPtr,
    ) -> Jump {
        *data_label = DataLabelPtr { label: self.assembler.label() };
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_with_patch_pr(initial_right_value, d);
        self.branch64_rr(cond, left, d)
    }

    pub fn branch_ptr_with_patch_m(
        &mut self,
        cond: RelationalCondition,
        left: Address,
        data_label: &mut DataLabelPtr,
        initial_right_value: TrustedImmPtr,
    ) -> Jump {
        *data_label = DataLabelPtr { label: self.assembler.label() };
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_with_patch_pr(initial_right_value, d);
        self.branch64_mr(cond, left, d)
    }

    pub fn branch32_with_patch_m(
        &mut self,
        cond: RelationalCondition,
        left: Address,
        data_label: &mut DataLabel32,
        initial_right_value: TrustedImm32,
    ) -> Jump {
        *data_label = DataLabel32 { label: self.assembler.label() };
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_with_patch_ir(initial_right_value, d);
        self.branch32_mr(cond, left, d)
    }

    fn patchable<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.set_make_jump_patchable(true);
        let result = f(self);
        let _ = saved;
        self.set_make_jump_patchable(false);
        result
    }

    pub fn patchable_branch_ptr_mp(&mut self, cond: RelationalCondition, left: Address, right: TrustedImmPtr) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.branch64_mq(cond, left, right.as_imm64())))
    }

    pub fn patchable_branch8_mi(&mut self, cond: RelationalCondition, left: Address, imm: TrustedImm32) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.branch8_mi(cond, left, imm)))
    }

    pub fn patchable_branch16_mi(&mut self, cond: RelationalCondition, left: Address, imm: TrustedImm32) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.branch16_mi(cond, left, imm)))
    }

    pub fn patchable_branch_test32_ri(&mut self, cond: ResultCondition, reg: R, mask: TrustedImm32) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.branch_test32_ri(cond, reg, mask)))
    }

    pub fn patchable_branch32_ri(&mut self, cond: RelationalCondition, reg: R, imm: TrustedImm32) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.branch32_ri(cond, reg, imm)))
    }

    pub fn patchable_branch32_mi(&mut self, cond: RelationalCondition, left: Address, imm: TrustedImm32) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.branch32_mi(cond, left, imm)))
    }

    pub fn patchable_branch64_rq(&mut self, cond: RelationalCondition, reg: R, imm: TrustedImm64) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.branch64_rq(cond, reg, imm)))
    }

    pub fn patchable_branch64_rr(&mut self, cond: RelationalCondition, left: R, right: R) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.branch64_rr(cond, left, right)))
    }

    pub fn patchable_branch_ptr_with_patch_m(
        &mut self,
        cond: RelationalCondition,
        left: Address,
        data_label: &mut DataLabelPtr,
        initial_right_value: TrustedImmPtr,
    ) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.branch_ptr_with_patch_m(cond, left, data_label, initial_right_value)))
    }

    pub fn patchable_branch32_with_patch_m(
        &mut self,
        cond: RelationalCondition,
        left: Address,
        data_label: &mut DataLabel32,
        initial_right_value: TrustedImm32,
    ) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.branch32_with_patch_m(cond, left, data_label, initial_right_value)))
    }

    pub fn patchable_jump(&mut self) -> PatchableJump {
        PatchableJump::new(self.patchable(|m| m.jump()))
    }

    pub fn store_ptr_with_patch_pm(&mut self, initial_value: TrustedImmPtr, address: Address) -> DataLabelPtr {
        let label = DataLabelPtr { label: self.assembler.label() };
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_with_fixed_width_pr(initial_value, d);
        self.store64_rm(d, address);
        label
    }

    pub fn store_ptr_with_patch_m(&mut self, address: Address) -> DataLabelPtr {
        self.store_ptr_with_patch_pm(TrustedImmPtr(0), address)
    }

    pub unsafe fn reemit_initial_move_with_patch(address: *mut u8, value: usize) {
        ARM64Assembler::set_pointer(address, value, M::dataTempRegister, true);
    }

    pub fn move_pc_relative_address(&mut self, dest: R, reach: PCRelativeReach) -> Label {
        assert!(dest != R::Sp && dest != R::Zr);
        let start = self.label();
        match reach {
            PCRelativeReach::Near => self.assembler.adr(dest, 0),
            PCRelativeReach::Far => {
                self.assembler.adrp(dest, 0);
                self.assembler.add_imm::<64, false>(dest, dest, UInt12(0), 0);
            }
        }
        start
    }

    pub fn load_pc_relative64(&mut self, dest: R) -> Label {
        assert!(dest != R::Sp && dest != R::Zr);
        let start = self.label();
        self.assembler.ldr_literal::<64>(dest, 0);
        start
    }

    pub fn move_number32_with_patch(&mut self, dest: R) -> Label {
        assert!(dest != R::Sp && dest != R::Zr);
        let start = self.label();
        self.assembler.movz::<64>(dest, 0, 0);
        self.assembler.movk::<64>(dest, 0, 16);
        start
    }

    pub fn move_instance_address(&mut self, instance: R, dest: R) -> Label {
        let start = self.move_instance_page_address(instance, dest);
        self.assembler.add_imm::<64, false>(dest, dest, UInt12(0), 0);
        start
    }

    pub fn load_instance_word8(&mut self, instance: R, dest: R) -> Label {
        let start = self.move_instance_page_address(instance, dest);
        self.assembler.ldrb_pimm(dest, dest, 0);
        start
    }

    pub fn load_instance_word32(&mut self, instance: R, dest: R) -> Label {
        let start = self.move_instance_page_address(instance, dest);
        self.assembler.ldr_pimm::<32>(dest, dest, 0);
        start
    }

    pub fn load_instance_word64(&mut self, instance: R, dest: R) -> Label {
        let start = self.move_instance_page_address(instance, dest);
        self.assembler.ldr_pimm::<64>(dest, dest, 0);
        start
    }

    pub fn load_instance_double(&mut self, instance: R, dest: F) -> Label {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        let start = self.move_instance_page_address(instance, m);
        self.assembler.ldr_fp_pimm::<64>(dest, m, 0);
        start
    }

    pub fn store_instance_word8(&mut self, source: R, instance: R) -> Label {
        let start = self.move_instance_page_address_for_store_of(source, instance);
        self.assembler.strb_pimm(source, M::memoryTempRegister, 0);
        start
    }

    pub fn store_instance_word32(&mut self, source: R, instance: R) -> Label {
        let start = self.move_instance_page_address_for_store_of(source, instance);
        self.assembler.str_pimm::<32>(source, M::memoryTempRegister, 0);
        start
    }

    pub fn store_instance_word64(&mut self, source: R, instance: R) -> Label {
        let start = self.move_instance_page_address_for_store_of(source, instance);
        self.assembler.str_pimm::<64>(source, M::memoryTempRegister, 0);
        start
    }

    pub fn store_instance_double(&mut self, source: F, instance: R) -> Label {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        let start = self.move_instance_page_address(instance, m);
        self.assembler.str_fp_pimm::<64>(source, m, 0);
        start
    }

    fn move_instance_page_address(&mut self, instance: R, dest: R) -> Label {
        assert!(instance != R::Zr && dest != instance && dest != R::Sp && dest != R::Zr);
        let start = self.label();
        self.assembler.add_imm::<64, false>(dest, instance, UInt12(0), 12);
        start
    }

    fn move_instance_page_address_for_store_of(&mut self, source: R, instance: R) -> Label {
        assert!(source != M::memoryTempRegister && source != R::Sp);
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.move_instance_page_address(instance, m)
    }

    pub const number32Reach: i64 = 4 * 1024 * 1024 * 1024;
    pub const instanceWordReach: i64 = 16 * 1024 * 1024;
    pub const instanceWordDistanceReadReach: i64 = Self::loadLiteralReach;
    pub const instanceWordDetourSize: u32 = 3 * INSN as u32;

    pub const fn relocation_size(kind: RelocationKind) -> u32 {
        match kind {
            RelocationKind::Call
            | RelocationKind::Jump
            | RelocationKind::ConditionalJump
            | RelocationKind::TestBitJump
            | RelocationKind::AddressNear
            | RelocationKind::Load64
            | RelocationKind::Distance32
            | RelocationKind::NumberWord => INSN as u32,
            RelocationKind::ConditionalJumpThenNop
            | RelocationKind::TestBitJumpThenNop
            | RelocationKind::InvertedJumpThenJump
            | RelocationKind::AddressFar
            | RelocationKind::InstanceOffset
            | RelocationKind::Number32
            | RelocationKind::InstanceAccess => 2 * INSN as u32,
            RelocationKind::ShortJump | RelocationKind::ShortConditionalJump => 0,
        }
    }

    pub const fn relocation_reach(kind: RelocationKind) -> i64 {
        match kind {
            RelocationKind::Call | RelocationKind::Jump | RelocationKind::InvertedJumpThenJump => Self::nearJumpRange,
            RelocationKind::ConditionalJump | RelocationKind::ConditionalJumpThenNop => Self::conditionalJumpReach,
            RelocationKind::TestBitJump | RelocationKind::TestBitJumpThenNop => Self::testBitJumpReach,
            RelocationKind::AddressNear => Self::nearAddressReach,
            RelocationKind::AddressFar => Self::farAddressReach,
            RelocationKind::Load64 => Self::loadLiteralReach,
            RelocationKind::Distance32 => Self::distance32Reach,
            RelocationKind::InstanceOffset | RelocationKind::InstanceAccess => Self::instanceWordReach,
            RelocationKind::Number32 | RelocationKind::NumberWord => Self::number32Reach,
            RelocationKind::ShortJump | RelocationKind::ShortConditionalJump => 0,
        }
    }

    fn add_to_distance32(word: &mut [u8], distance: i64) -> bool {
        let sum = load_u32(word, 0) as i32 as i64 + distance;
        if sum != sum as i32 as i64 {
            return false;
        }
        store_u32(word, 0, sum as i32 as u32);
        true
    }

    pub fn set_relocation_distance(kind: RelocationKind, instructions: &mut [u8], distance: i64) -> bool {
        assert_eq!(instructions.len() as u32, Self::relocation_size(kind));
        match kind {
            RelocationKind::Call => ARM64Assembler::set_branch_distance(instructions, BranchType::CALL, distance),
            RelocationKind::Jump => ARM64Assembler::set_branch_distance(instructions, BranchType::JMP, distance),
            RelocationKind::ConditionalJump => ARM64Assembler::set_conditional_branch_distance(instructions, distance),
            RelocationKind::ConditionalJumpThenNop => {
                ARM64Assembler::set_conditional_branch_distance(&mut instructions[..INSN], distance)
            }
            RelocationKind::TestBitJump => ARM64Assembler::set_test_bit_branch_distance(instructions, distance),
            RelocationKind::TestBitJumpThenNop => {
                ARM64Assembler::set_test_bit_branch_distance(&mut instructions[..INSN], distance)
            }
            RelocationKind::InvertedJumpThenJump => ARM64Assembler::set_branch_distance(
                &mut instructions[INSN..],
                BranchType::JMP,
                distance - INSN as i64,
            ),
            RelocationKind::AddressNear => ARM64Assembler::set_adr_distance(instructions, distance),
            RelocationKind::AddressFar => ARM64Assembler::set_adr_then_add_distance(instructions, distance),
            RelocationKind::Load64 => ARM64Assembler::set_load_literal_distance(instructions, distance),
            RelocationKind::Distance32 => Self::add_to_distance32(instructions, distance),
            _ => panic!("relocation kind has no distance"),
        }
    }

    pub fn set_relocation_number(kind: RelocationKind, instructions: &mut [u8], number: u32) -> bool {
        assert_eq!(instructions.len() as u32, Self::relocation_size(kind));
        match kind {
            RelocationKind::Number32 => ARM64Assembler::set_move_wide_immediates(instructions, number),
            RelocationKind::NumberWord => {
                store_u32(instructions, 0, number);
                true
            }
            RelocationKind::InstanceOffset | RelocationKind::InstanceAccess => {
                Self::set_instance_word_distance(kind, instructions, number as i32)
            }
            _ => panic!("relocation kind has no number"),
        }
    }

    pub fn apply_relocation(kind: RelocationKind, code: &mut [u8], site: usize, target: usize) -> bool {
        let size = Self::relocation_size(kind) as usize;
        assert!(size != 0 && size <= code.len() && site <= code.len() - size);
        match kind {
            RelocationKind::InstanceOffset
            | RelocationKind::Number32
            | RelocationKind::InstanceAccess
            | RelocationKind::NumberWord => {
                target <= u32::MAX as usize
                    && Self::set_relocation_number(kind, &mut code[site..site + size], target as u32)
            }
            RelocationKind::AddressFar => {
                assert!(target <= code.len());
                ARM64Assembler::set_adrp_then_add_target(&mut code[site..site + size], site as u64, target as u64)
            }
            RelocationKind::ShortJump | RelocationKind::ShortConditionalJump => panic!("short relocations are x86 only"),
            _ => {
                assert!(target <= code.len());
                Self::set_relocation_distance(kind, &mut code[site..site + size], target as i64 - site as i64)
            }
        }
    }

    pub fn clear_relocation(kind: RelocationKind, instructions: &mut [u8]) {
        match kind {
            RelocationKind::Distance32 => {}
            RelocationKind::InstanceOffset
            | RelocationKind::Number32
            | RelocationKind::InstanceAccess
            | RelocationKind::NumberWord => assert!(Self::set_relocation_number(kind, instructions, 0)),
            RelocationKind::InvertedJumpThenJump => {
                assert!(Self::set_relocation_distance(kind, instructions, INSN as i64))
            }
            RelocationKind::ShortJump | RelocationKind::ShortConditionalJump => panic!("short relocations are x86 only"),
            _ => assert!(Self::set_relocation_distance(kind, instructions, 0)),
        }
    }

    pub fn holds_instance_word_distance_in_immediates(distance: i32) -> bool {
        is_uint12(((distance >> 12) as i64).abs())
    }

    pub fn read_instance_word_distance(kind: RelocationKind, code: &mut [u8], site: usize, literal: usize) -> bool {
        const LOAD_LITERAL32: u32 = 0x18000000;
        const IMMEDIATE_MASK: u32 = 0x7ffff;
        Self::check_instance_word_site(kind, code, site);
        assert!(4 <= code.len() && literal <= code.len() - 4);
        let distance_to_literal = literal as i64 - site as i64;
        if distance_to_literal & 3 != 0
            || distance_to_literal < -Self::instanceWordDistanceReadReach
            || distance_to_literal >= Self::instanceWordDistanceReadReach
        {
            return false;
        }
        let two_words = &mut code[site..site + 2 * INSN];
        let distance_register = Self::add_instance_word_distance_in_register(kind, two_words);
        store_u32(
            two_words,
            0,
            LOAD_LITERAL32 | ((((distance_to_literal >> 2) as u32) & IMMEDIATE_MASK) << 5) | distance_register,
        );
        true
    }

    pub fn make_instance_word_distance_in_detour(
        kind: RelocationKind,
        code: &mut [u8],
        site: usize,
        detour: usize,
        distance: i32,
    ) -> bool {
        const JUMP_WITHOUT_DISTANCE: u32 = 0x14000000;
        const JUMP_IMMEDIATE_MASK: u32 = 0x3ffffff;
        const MOVE_LOWER_HALF32: u32 = 0x52800000;
        const MOVE_UPPER_HALF32_KEEPING_LOWER: u32 = 0x72a00000;
        Self::check_instance_word_site(kind, code, site);
        let detour_size = Self::instanceWordDetourSize as usize;
        assert!(detour_size <= code.len() && detour <= code.len() - detour_size);
        let distance_to_detour = detour as i64 - site as i64;
        if distance_to_detour & 3 != 0 || distance_to_detour.abs() + detour_size as i64 >= Self::nearJumpRange {
            return false;
        }
        let jump_by = |bytes: i64| JUMP_WITHOUT_DISTANCE | (((bytes >> 2) as u32) & JUMP_IMMEDIATE_MASK);
        let distance_register = Self::add_instance_word_distance_in_register(kind, &mut code[site..site + 2 * INSN]);
        let bits = distance as u32;
        store_u32(code, site, jump_by(distance_to_detour));
        store_u32(code, detour, MOVE_LOWER_HALF32 | ((bits & 0xffff) << 5) | distance_register);
        store_u32(code, detour + INSN, MOVE_UPPER_HALF32_KEEPING_LOWER | ((bits >> 16) << 5) | distance_register);
        store_u32(code, detour + 2 * INSN, jump_by(-distance_to_detour - INSN as i64));
        true
    }

    fn check_instance_word_site(kind: RelocationKind, code: &[u8], site: usize) {
        assert!(kind == RelocationKind::InstanceOffset || kind == RelocationKind::InstanceAccess);
        let size = Self::relocation_size(kind) as usize;
        assert!(size <= code.len() && site <= code.len() - size);
    }

    fn add_instance_word_distance_in_register(kind: RelocationKind, two_words: &mut [u8]) -> u32 {
        const REGISTER_MASK: u32 = 0x1f;
        const SIGN_EXTENDS_WORD: u32 = 6 << 13;
        const SIZE_AND_KIND_OF_ACCESS_AND_REGISTER: u32 = 0xc4c0001f;
        const ACCESS_WITH_REGISTER_OFFSET: u32 = 0x38200800;
        const ADD_EXTENDED_REGISTER64: u32 = 0x8b200000;
        assert_eq!(two_words.len(), 2 * INSN);
        let upper = load_u32(two_words, 0);
        let mut lower = load_u32(two_words, INSN);
        assert_eq!(upper & 0xbfc00000, 0x91400000);
        let distance_register = upper & REGISTER_MASK;
        let instance = (upper >> 5) & REGISTER_MASK;
        assert!(
            ((lower >> 5) & REGISTER_MASK) == distance_register
                && instance != distance_register
                && instance != REGISTER_MASK
                && distance_register != REGISTER_MASK
        );
        let instance_plus_distance = (distance_register << 16) | SIGN_EXTENDS_WORD | (instance << 5);
        if kind == RelocationKind::InstanceAccess {
            Self::shift_of_access_width(lower);
            lower = (lower & SIZE_AND_KIND_OF_ACCESS_AND_REGISTER) | ACCESS_WITH_REGISTER_OFFSET | instance_plus_distance;
        } else {
            assert!(lower & 0xffc00000 == 0x91000000 && lower & REGISTER_MASK == distance_register);
            lower = ADD_EXTENDED_REGISTER64 | instance_plus_distance | distance_register;
        }
        store_u32(two_words, INSN, lower);
        distance_register
    }

    fn shift_of_access_width(load_or_store: u32) -> u32 {
        const ACCESS_OF128_BITS: u32 = (1 << 26) | (1 << 23);
        assert_eq!(load_or_store & 0x3b000000, 0x39000000);
        assert!(load_or_store & ACCESS_OF128_BITS != ACCESS_OF128_BITS);
        load_or_store >> 30
    }

    fn set_instance_word_distance(kind: RelocationKind, two_words: &mut [u8], distance: i32) -> bool {
        const IMMEDIATE_MASK: u32 = 0xfff << 10;
        const SUBTRACTS: u32 = 1 << 30;
        const REGISTER_MASK: u32 = 0x1f;
        assert_eq!(two_words.len(), 2 * INSN);
        let mut upper = load_u32(two_words, 0);
        let mut lower = load_u32(two_words, INSN);
        assert_eq!(upper & 0xbfc00000, 0x91400000);
        assert_eq!((lower >> 5) & REGISTER_MASK, upper & REGISTER_MASK);
        let mut width_shift = 0;
        if kind == RelocationKind::InstanceAccess {
            width_shift = Self::shift_of_access_width(lower);
        } else {
            assert!(kind == RelocationKind::InstanceOffset);
            assert!(lower & 0xffc00000 == 0x91000000 && lower & REGISTER_MASK == upper & REGISTER_MASK);
        }
        let pages = distance >> 12;
        let rest = (distance as u32) & 0xfff;
        if !is_uint12((pages as i64).abs()) || rest & ((1u32 << width_shift) - 1) != 0 {
            return false;
        }
        upper = (upper & !(SUBTRACTS | IMMEDIATE_MASK))
            | (if pages < 0 { SUBTRACTS } else { 0 })
            | ((pages.unsigned_abs()) << 10);
        lower = (lower & !IMMEDIATE_MASK) | ((rest >> width_shift) << 10);
        store_u32(two_words, 0, upper);
        store_u32(two_words, INSN, lower);
        true
    }

    pub fn breakpoint(&mut self, imm: u16) {
        if self.traps_with_illegal_instruction {
            self.assembler.illegal_instruction();
            return;
        }
        self.assembler.brk(imm);
    }

    pub fn is_breakpoint(address: *const u8) -> bool {
        unsafe { ARM64Assembler::is_brk(address) }
    }

    pub fn nop(&mut self) {
        self.assembler.nop();
    }

    pub fn memory_fence(&mut self) {
        self.assembler.dmb_ish();
    }

    pub fn store_fence(&mut self) {
        self.assembler.dmb_ishst();
    }

    pub fn load_fence(&mut self) {
        self.assembler.dmb_ish();
    }

    pub fn extract_simple_address_m(&mut self, address: Address) -> R {
        if address.offset == 0 {
            return address.base;
        }
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(TrustedImm32(address.offset), m);
        self.add64_rr(address.base, m);
        m
    }

    pub fn extract_simple_address_b(&mut self, address: BaseIndex) -> R {
        let result = self.get_cached_memory_temp_register_id_and_invalidate();
        if address.extend == Extend::None {
            self.lshift64_rir(address.index, TrustedImm32(address.scale as i32), result);
            self.add64_rr(address.base, result);
        } else {
            self.assembler.add_ext::<64, false>(
                result,
                address.base,
                address.index,
                Self::index_extend_type(address),
                address.scale as i32,
            );
        }
        self.add64_ir(TrustedImm32(address.offset), result);
        result
    }

    pub fn supports_lse(&self) -> bool {
        self.features.lse
    }

    pub fn supports_dot_prod(&self) -> bool {
        self.features.dotprod
    }

    pub fn supports_double_to_int32_conversion_using_java_script_semantics(&self) -> bool {
        self.features.jscvt
    }

    pub fn supports_sha3(&self) -> bool {
        self.features.sha3
    }

    pub fn convert_double_to_int32_using_java_script_semantics_fr(&mut self, src: F, dest: R) {
        assert!(self.supports_double_to_int32_conversion_using_java_script_semantics());
        self.assembler.fjcvtzs(dest, src);
    }

    pub fn depend32_rr(&mut self, src: R, dest: R) {
        self.assembler.eor::<32>(dest, src, src);
    }

    pub fn depend64_rr(&mut self, src: R, dest: R) {
        self.assembler.eor::<64>(dest, src, src);
    }

    pub fn load_from_tls32(&mut self, offset: u32, dst: R) {
        self.assembler.mrs_tpidrro_el0(dst);
        self.load32_mr(Address::new(dst, offset as i32), dst);
    }

    pub fn load_from_tls64(&mut self, offset: u32, dst: R) {
        self.assembler.mrs_tpidrro_el0(dst);
        self.load64_mr(Address::new(dst, offset as i32), dst);
    }

    pub fn load_from_tls_ptr_needs_macro_scratch_register() -> bool {
        true
    }

    pub fn store_to_tls32(&mut self, src: R, offset: u32) {
        let tmp = self.get_cached_data_temp_register_id_and_invalidate();
        debug_assert!(src != tmp);
        self.assembler.mrs_tpidrro_el0(tmp);
        self.store32_rm(src, Address::new(tmp, offset as i32));
    }

    pub fn store_to_tls64(&mut self, src: R, offset: u32) {
        let tmp = self.get_cached_data_temp_register_id_and_invalidate();
        debug_assert!(src != tmp);
        self.assembler.mrs_tpidrro_el0(tmp);
        self.store64_rm(src, Address::new(tmp, offset as i32));
    }

    pub fn store_to_tls_ptr_needs_macro_scratch_register() -> bool {
        true
    }

    fn zero_extend_sized<const D: i32>(&mut self, src: R, dest: R) {
        match D {
            8 => self.zero_extend8_to32_rr(src, dest),
            16 => self.zero_extend16_to32_rr(src, dest),
            _ => self.move_rr(src, dest),
        }
    }

    fn branch_sized<const D: i32>(&mut self, cond: RelationalCondition, left: R, right: R) -> Jump {
        if D == 64 {
            self.branch64_rr(cond, left, right)
        } else {
            self.branch32_rr(cond, left, right)
        }
    }

    fn simple_address(&mut self, address: MemLocation) -> R {
        match address {
            MemLocation::Address(a) => self.extract_simple_address_m(a),
            MemLocation::BaseIndex(b) => self.extract_simple_address_b(b),
            MemLocation::Absolute(_) => panic!("atomic accesses take an Address or a BaseIndex"),
        }
    }

    fn ll<const D: i32>(&mut self, acquire: bool, src: R, dest: R) {
        if acquire {
            self.assembler.ldaxr::<D>(dest, src);
        } else {
            self.assembler.ldxr::<D>(dest, src);
        }
    }

    fn sc<const D: i32>(&mut self, release: bool, src: R, dest: R, result: R) {
        if release {
            self.assembler.stlxr::<D>(result, src, dest);
        } else {
            self.assembler.stxr::<D>(result, src, dest);
        }
    }

    pub fn atomic_strong_cas<const D: i32>(
        &mut self,
        cond: StatusCondition,
        expected_and_result: R,
        new_value: R,
        address: MemLocation,
        result: R,
    ) {
        self.zero_extend_sized::<D>(expected_and_result, expected_and_result);
        let simple_address = self.simple_address(address);
        let tmp = self.get_cached_data_temp_register_id_and_invalidate();
        let reloop = self.label();
        self.ll::<D>(true, simple_address, tmp);
        let failure = self.branch_sized::<D>(RelationalCondition::NotEqual, expected_and_result, tmp);
        self.sc::<D>(true, new_value, simple_address, result);
        let j = self.branch_test32_r(ResultCondition::NonZero, result);
        j.link_to(reloop, self);
        self.move_ir(TrustedImm32((cond == StatusCondition::Success) as i32), result);
        let done = self.jump();
        failure.link(self);
        self.sc::<D>(true, tmp, simple_address, result);
        let j = self.branch_test32_r(ResultCondition::NonZero, result);
        j.link_to(reloop, self);
        self.move_rr(tmp, expected_and_result);
        self.move_ir(TrustedImm32((cond == StatusCondition::Failure) as i32), result);
        done.link(self);
    }

    pub fn atomic_relaxed_strong_cas<const D: i32>(
        &mut self,
        cond: StatusCondition,
        expected_and_result: R,
        new_value: R,
        address: MemLocation,
        result: R,
    ) {
        self.zero_extend_sized::<D>(expected_and_result, expected_and_result);
        let simple_address = self.simple_address(address);
        let tmp = self.get_cached_data_temp_register_id_and_invalidate();
        let reloop = self.label();
        self.ll::<D>(false, simple_address, tmp);
        let failure = self.branch_sized::<D>(RelationalCondition::NotEqual, expected_and_result, tmp);
        self.sc::<D>(false, new_value, simple_address, result);
        let j = self.branch_test32_r(ResultCondition::NonZero, result);
        j.link_to(reloop, self);
        self.move_ir(TrustedImm32((cond == StatusCondition::Success) as i32), result);
        let done = self.jump();
        failure.link(self);
        self.move_rr(tmp, expected_and_result);
        self.move_ir(TrustedImm32((cond == StatusCondition::Failure) as i32), result);
        done.link(self);
    }

    fn branch_atomic_weak_cas_impl<const D: i32>(
        &mut self,
        ordered: bool,
        cond: StatusCondition,
        expected_and_clobbered: R,
        new_value: R,
        address: MemLocation,
    ) -> JumpList {
        self.zero_extend_sized::<D>(expected_and_clobbered, expected_and_clobbered);
        let simple_address = self.simple_address(address);
        let tmp = self.get_cached_data_temp_register_id_and_invalidate();
        let mut success = JumpList::new();
        let mut failure = JumpList::new();
        self.ll::<D>(ordered, simple_address, tmp);
        let j = self.branch_sized::<D>(RelationalCondition::NotEqual, expected_and_clobbered, tmp);
        failure.append(j);
        self.sc::<D>(ordered, new_value, simple_address, expected_and_clobbered);
        match cond {
            StatusCondition::Success => {
                let j = self.branch_test32_r(ResultCondition::Zero, expected_and_clobbered);
                success.append(j);
                failure.link(self);
                success
            }
            StatusCondition::Failure => {
                let j = self.branch_test32_r(ResultCondition::NonZero, expected_and_clobbered);
                failure.append(j);
                failure
            }
        }
    }

    pub fn branch_atomic_weak_cas<const D: i32>(
        &mut self,
        cond: StatusCondition,
        expected_and_clobbered: R,
        new_value: R,
        address: MemLocation,
    ) -> JumpList {
        self.branch_atomic_weak_cas_impl::<D>(true, cond, expected_and_clobbered, new_value, address)
    }

    pub fn branch_atomic_relaxed_weak_cas<const D: i32>(
        &mut self,
        cond: StatusCondition,
        expected_and_clobbered: R,
        new_value: R,
        address: MemLocation,
    ) -> JumpList {
        self.branch_atomic_weak_cas_impl::<D>(false, cond, expected_and_clobbered, new_value, address)
    }

    pub fn atomic_load32_mr(&mut self, address: Address, dest: R) {
        self.load_acq32_mr(address, dest);
    }

    pub fn atomic_load64_mr(&mut self, address: Address, dest: R) {
        self.load_acq64_mr(address, dest);
    }

    pub fn atomic_load32_br(&mut self, address: BaseIndex, dest: R) {
        self.load_acq32_br(address, dest);
    }

    pub fn atomic_load64_br(&mut self, address: BaseIndex, dest: R) {
        self.load_acq64_br(address, dest);
    }

    pub fn load_acq8_signed_extend_to32_mr(&mut self, address: Address, dest: R) {
        self.load_acq8_mr(address, dest);
        self.sign_extend8_to32_rr(dest, dest);
    }

    pub fn load_acq8_signed_extend_to64_mr(&mut self, address: Address, dest: R) {
        self.load_acq8_mr(address, dest);
        self.sign_extend8_to64_rr(dest, dest);
    }

    pub fn load_acq16_signed_extend_to32_mr(&mut self, address: Address, dest: R) {
        self.load_acq16_mr(address, dest);
        self.sign_extend16_to32_rr(dest, dest);
    }

    pub fn load_acq16_signed_extend_to64_mr(&mut self, address: Address, dest: R) {
        self.load_acq16_mr(address, dest);
        self.sign_extend16_to64_rr(dest, dest);
    }

    pub fn load_acq32_signed_extend_to64_mr(&mut self, address: Address, dest: R) {
        self.load_acq32_mr(address, dest);
        self.sign_extend32_to64_rr(dest, dest);
    }

    pub fn load_acq32_br(&mut self, address: BaseIndex, dest: R) {
        let a = self.extract_simple_address_b(address);
        self.assembler.ldar::<32>(dest, a);
    }

    pub fn load_acq64_br(&mut self, address: BaseIndex, dest: R) {
        let a = self.extract_simple_address_b(address);
        self.assembler.ldar::<64>(dest, a);
    }

    pub fn atomic_strong_cas_lse_rrm<const D: i32>(&mut self, expected_and_result: R, new_value: R, address: Address) {
        let a = self.extract_simple_address_m(address);
        self.assembler.casal::<D>(expected_and_result, new_value, a);
    }
}

macro_rules! simple_address_ops {
    ($($name:ident => $insn:ident<$d:literal>, $kind:ident;)*) => {
        impl MacroAssemblerARM64 {
            $(simple_address_ops!(@one $name, $insn, $d, $kind);)*
        }
    };
    (@one $name:ident, $insn:ident, $d:literal, load) => {
        pub fn $name(&mut self, address: Address, dest: R) {
            let a = self.extract_simple_address_m(address);
            self.assembler.$insn::<$d>(dest, a);
        }
    };
    (@one $name:ident, $insn:ident, $d:literal, store) => {
        pub fn $name(&mut self, src: R, address: Address) {
            let a = self.extract_simple_address_m(address);
            self.assembler.$insn::<$d>(src, a);
        }
    };
    (@one $name:ident, $insn:ident, $d:literal, cond) => {
        pub fn $name(&mut self, src: R, address: Address, result: R) {
            let a = self.extract_simple_address_m(address);
            self.assembler.$insn::<$d>(result, src, a);
        }
    };
    (@one $name:ident, $insn:ident, $d:literal, lse) => {
        pub fn $name(&mut self, src: R, address: Address, dest: R) {
            debug_assert!(self.supports_lse());
            let a = self.extract_simple_address_m(address);
            self.assembler.$insn::<$d>(src, dest, a);
        }
    };
}

simple_address_ops! {
    load_acq8_mr => ldar<8>, load;
    store_rel8_rm => stlr<8>, store;
    load_acq16_mr => ldar<16>, load;
    store_rel16_rm => stlr<16>, store;
    load_acq32_mr => ldar<32>, load;
    load_acq64_mr => ldar<64>, load;
    store_rel32_rm => stlr<32>, store;
    store_rel64_rm => stlr<64>, store;
    load_link8_mr => ldxr<8>, load;
    load_link_acq8_mr => ldaxr<8>, load;
    store_cond8_rmr => stxr<8>, cond;
    store_cond_rel8_rmr => stlxr<8>, cond;
    load_link16_mr => ldxr<16>, load;
    load_link_acq16_mr => ldaxr<16>, load;
    store_cond16_rmr => stxr<16>, cond;
    store_cond_rel16_rmr => stlxr<16>, cond;
    load_link32_mr => ldxr<32>, load;
    load_link_acq32_mr => ldaxr<32>, load;
    store_cond32_rmr => stxr<32>, cond;
    store_cond_rel32_rmr => stlxr<32>, cond;
    load_link64_mr => ldxr<64>, load;
    load_link_acq64_mr => ldaxr<64>, load;
    store_cond64_rmr => stxr<64>, cond;
    store_cond_rel64_rmr => stlxr<64>, cond;
    atomic_xchg_add8_rmr => ldaddal<8>, lse;
    atomic_xchg_add16_rmr => ldaddal<16>, lse;
    atomic_xchg_add32_rmr => ldaddal<32>, lse;
    atomic_xchg_add64_rmr => ldaddal<64>, lse;
    atomic_xchg_xor8_rmr => ldeoral<8>, lse;
    atomic_xchg_xor16_rmr => ldeoral<16>, lse;
    atomic_xchg_xor32_rmr => ldeoral<32>, lse;
    atomic_xchg_xor64_rmr => ldeoral<64>, lse;
    atomic_xchg_or8_rmr => ldsetal<8>, lse;
    atomic_xchg_or16_rmr => ldsetal<16>, lse;
    atomic_xchg_or32_rmr => ldsetal<32>, lse;
    atomic_xchg_or64_rmr => ldsetal<64>, lse;
    atomic_xchg_clear8_rmr => ldclral<8>, lse;
    atomic_xchg_clear16_rmr => ldclral<16>, lse;
    atomic_xchg_clear32_rmr => ldclral<32>, lse;
    atomic_xchg_clear64_rmr => ldclral<64>, lse;
    atomic_xchg8_rmr => swpal<8>, lse;
    atomic_xchg16_rmr => swpal<16>, lse;
    atomic_xchg32_rmr => swpal<32>, lse;
    atomic_xchg64_rmr => swpal<64>, lse;
}
