// Ported from JavaScriptCore assembler/MacroAssemblerARM64.h and AssemblerCommon.h, BSD-2-Clause, Copyright Apple Inc.
use super::assembler::{ARM64Assembler, Condition, ExtendType, UInt12, UInt5};
use super::insn_simd::ShiftMode;
use super::macro_assembler::{
    AbsoluteAddress, Address, BaseIndex, CachedTemp, DoubleCondition, MacroAssemblerARM64, RelationalCondition,
    ResultCondition, ZeroCondition,
};
use super::registers::{FPRegisterID, RegisterID};
use crate::abstract_masm::{Jump, JumpList, Scale, TrustedImm32, TrustedImm64, TrustedImmPtr};
use crate::common::ARM64FPImmediate;

type R = RegisterID;
type F = FPRegisterID;
type M = MacroAssemblerARM64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BranchTruncateType {
    BranchIfTruncateFailed,
    BranchIfTruncateSuccessful,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct V128 {
    pub u64x2: [u64; 2],
}

impl V128 {
    fn u32(&self, i: usize) -> u32 {
        (self.u64x2[i / 2] >> (32 * (i % 2))) as u32
    }

    fn u16(&self, i: usize) -> u16 {
        (self.u64x2[i / 4] >> (16 * (i % 4))) as u16
    }

    fn u8(&self, i: usize) -> u8 {
        (self.u64x2[i / 8] >> (8 * (i % 8))) as u8
    }
}

pub fn arm64_shifted_immediate32(value: u32) -> Option<(u8, u8)> {
    if value == 0 {
        return None;
    }
    let mut shift = 0;
    while shift <= 24 {
        let mask = 0xffu32 << shift;
        if value & !mask == 0 {
            let imm = (value >> shift) as u8;
            if imm != 0 {
                return Some((imm, shift as u8));
            }
        }
        shift += 8;
    }
    None
}

pub fn arm64_shifted_immediate_msl32(value: u32) -> Option<(u8, u8)> {
    if value >> 16 == 0 && value & 0xff == 0xff {
        let imm = ((value >> 8) & 0xff) as u8;
        if imm != 0 {
            return Some((imm, 8));
        }
    }
    if value >> 24 == 0 && value & 0xffff == 0xffff {
        let imm = ((value >> 16) & 0xff) as u8;
        if imm != 0 {
            return Some((imm, 16));
        }
    }
    None
}

pub fn arm64_shifted_immediate16(value: u16) -> Option<(u8, u8)> {
    if value == 0 {
        return None;
    }
    let mut shift = 0;
    while shift <= 8 {
        let mask = 0xffu16 << shift;
        if value & !mask == 0 {
            let imm = (value >> shift) as u8;
            if imm != 0 {
                return Some((imm, shift as u8));
            }
        }
        shift += 8;
    }
    None
}

macro_rules! fp_unary {
    ($($name:ident => $insn:ident<$d:literal>;)*) => {
        impl MacroAssemblerARM64 {
            $(
                pub fn $name(&mut self, src: F, dest: F) {
                    self.assembler.$insn::<$d>(dest, src);
                }
            )*
        }
    };
}

fp_unary! {
    abs_double_ff => fabs<64>;
    abs_float_ff => fabs<32>;
    ceil_double_ff => frintp<64>;
    ceil_float_ff => frintp<32>;
    floor_double_ff => frintm<64>;
    floor_float_ff => frintm<32>;
    trunc_double_ff => frintz<64>;
    trunc_float_ff => frintz<32>;
    round_toward_nearest_int_double_ff => frintn<64>;
    round_toward_nearest_int_float_ff => frintn<32>;
    round_toward_zero_double_ff => frintz<64>;
    round_toward_zero_float_ff => frintz<32>;
    round_toward_zero_int32_double_ff => frint32z<64>;
    round_toward_zero_int32_float_ff => frint32z<32>;
    round_toward_zero_int64_double_ff => frint64z<64>;
    round_toward_zero_int64_float_ff => frint64z<32>;
    negate_double_ff => fneg<64>;
    negate_float_ff => fneg<32>;
    sqrt_double_ff => fsqrt<64>;
    sqrt_float_ff => fsqrt<32>;
}

macro_rules! fp_binary {
    ($($name:ident => $insn:ident<$d:literal>;)*) => {
        impl MacroAssemblerARM64 {
            $(
                pub fn $name(&mut self, op1: F, op2: F, dest: F) {
                    self.assembler.$insn::<$d>(dest, op1, op2);
                }
            )*
        }
    };
}

fp_binary! {
    add_double_fff => fadd<64>;
    add_float_fff => fadd<32>;
    div_double_fff => fdiv<64>;
    div_float_fff => fdiv<32>;
    mul_double_fff => fmul<64>;
    mul_float_fff => fmul<32>;
    multiply_neg_double_fff => fnmul<64>;
    multiply_neg_float_fff => fnmul<32>;
    and_double_fff => vand<64>;
    and_float_fff => vand<64>;
    or_double_fff => vorr<64>;
    or_float_fff => vorr<64>;
    float_max_fff => fmax<32>;
    float_min_fff => fmin<32>;
    double_max_fff => fmax<64>;
    double_min_fff => fmin<64>;
    sub_double_fff => fsub<64>;
    sub_float_fff => fsub<32>;
}

macro_rules! fp_to_int {
    ($($name:ident => $insn:ident<$d:literal, $s:literal>;)*) => {
        impl MacroAssemblerARM64 {
            $(
                pub fn $name(&mut self, src: F, dest: R) {
                    self.assembler.$insn::<$d, $s>(dest, src);
                }
            )*
        }
    };
}

fp_to_int! {
    truncate_double_to_int32_fr => fcvtzs<32, 64>;
    truncate_double_to_uint32_fr => fcvtzu<32, 64>;
    truncate_double_to_int64_fr => fcvtzs<64, 64>;
    truncate_double_to_uint64_fr => fcvtzu<64, 64>;
    truncate_float_to_int32_fr => fcvtzs<32, 32>;
    truncate_float_to_uint32_fr => fcvtzu<32, 32>;
    truncate_float_to_int64_fr => fcvtzs<64, 32>;
    truncate_float_to_uint64_fr => fcvtzu<64, 32>;
}

macro_rules! int_to_fp {
    ($($name:ident => $insn:ident<$d:literal, $s:literal>;)*) => {
        impl MacroAssemblerARM64 {
            $(
                pub fn $name(&mut self, src: R, dest: F) {
                    self.assembler.$insn::<$d, $s>(dest, src);
                }
            )*
        }
    };
}

int_to_fp! {
    convert_int32_to_double_rf => scvtf<64, 32>;
    convert_int32_to_float_rf => scvtf<32, 32>;
    convert_uint32_to_double_rf => ucvtf<64, 32>;
    convert_uint32_to_float_rf => ucvtf<32, 32>;
    convert_int64_to_double_rf => scvtf<64, 64>;
    convert_int64_to_float_rf => scvtf<32, 64>;
    convert_uint64_to_double_rf => ucvtf<64, 64>;
    convert_uint64_to_float_rf => ucvtf<32, 64>;
}

impl MacroAssemblerARM64 {
    pub fn supports_floating_point_rounding() -> bool {
        true
    }

    pub fn supports_count_population() -> bool {
        true
    }

    pub fn supports_float16(&self) -> bool {
        self.features.fp16
    }

    pub(crate) fn fp_mem_ext(&mut self, size: i32, is_load: bool, rt: F, rn: R, rm: R, ext: ExtendType, amount: i32) {
        let a = &mut self.assembler;
        match (size, is_load) {
            (16, true) => a.ldr_fp_ext::<16>(rt, rn, rm, ext, amount),
            (32, true) => a.ldr_fp_ext::<32>(rt, rn, rm, ext, amount),
            (64, true) => a.ldr_fp_ext::<64>(rt, rn, rm, ext, amount),
            (_, true) => a.ldr_fp_ext::<128>(rt, rn, rm, ext, amount),
            (16, false) => a.str_fp_ext::<16>(rt, rn, rm, ext, amount),
            (32, false) => a.str_fp_ext::<32>(rt, rn, rm, ext, amount),
            (64, false) => a.str_fp_ext::<64>(rt, rn, rm, ext, amount),
            (_, false) => a.str_fp_ext::<128>(rt, rn, rm, ext, amount),
        }
    }

    pub(crate) fn fp_mem_reg(&mut self, size: i32, is_load: bool, rt: F, rn: R, rm: R) {
        let a = &mut self.assembler;
        match (size, is_load) {
            (16, true) => a.ldr_fp::<16>(rt, rn, rm),
            (32, true) => a.ldr_fp::<32>(rt, rn, rm),
            (64, true) => a.ldr_fp::<64>(rt, rn, rm),
            (_, true) => a.ldr_fp::<128>(rt, rn, rm),
            (16, false) => a.str_fp::<16>(rt, rn, rm),
            (32, false) => a.str_fp::<32>(rt, rn, rm),
            (64, false) => a.str_fp::<64>(rt, rn, rm),
            (_, false) => a.str_fp::<128>(rt, rn, rm),
        }
    }

    pub(crate) fn try_fp_mem_with_offset(&mut self, size: i32, is_load: bool, rt: F, rn: R, offset: i32) -> bool {
        if ARM64Assembler::can_encode_s_imm_offset(offset) {
            let a = &mut self.assembler;
            match (size, is_load) {
                (16, true) => a.ldur_fp::<16>(rt, rn, offset),
                (32, true) => a.ldur_fp::<32>(rt, rn, offset),
                (64, true) => a.ldur_fp::<64>(rt, rn, offset),
                (_, true) => a.ldur_fp::<128>(rt, rn, offset),
                (16, false) => a.stur_fp::<16>(rt, rn, offset),
                (32, false) => a.stur_fp::<32>(rt, rn, offset),
                (64, false) => a.stur_fp::<64>(rt, rn, offset),
                (_, false) => a.stur_fp::<128>(rt, rn, offset),
            }
            return true;
        }
        let ok = match size {
            16 => ARM64Assembler::can_encode_p_imm_offset::<16>(offset),
            32 => ARM64Assembler::can_encode_p_imm_offset::<32>(offset),
            64 => ARM64Assembler::can_encode_p_imm_offset::<64>(offset),
            _ => ARM64Assembler::can_encode_p_imm_offset::<128>(offset),
        };
        if !ok {
            return false;
        }
        let a = &mut self.assembler;
        let p = offset as u32;
        match (size, is_load) {
            (16, true) => a.ldr_fp_pimm::<16>(rt, rn, p),
            (32, true) => a.ldr_fp_pimm::<32>(rt, rn, p),
            (64, true) => a.ldr_fp_pimm::<64>(rt, rn, p),
            (_, true) => a.ldr_fp_pimm::<128>(rt, rn, p),
            (16, false) => a.str_fp_pimm::<16>(rt, rn, p),
            (32, false) => a.str_fp_pimm::<32>(rt, rn, p),
            (64, false) => a.str_fp_pimm::<64>(rt, rn, p),
            (_, false) => a.str_fp_pimm::<128>(rt, rn, p),
        }
        true
    }

    pub(crate) fn fp_mem_address(&mut self, size: i32, is_load: bool, rt: F, address: Address) {
        if self.try_fp_mem_with_offset(size, is_load, rt, address.base, address.offset) {
            return;
        }
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(TrustedImm32(address.offset), m);
        self.fp_mem_reg(size, is_load, rt, address.base, m);
    }

    pub(crate) fn fp_mem_base_index(&mut self, size: i32, is_load: bool, rt: F, address: BaseIndex) {
        let natural = match size {
            16 => Some(Scale::TimesTwo),
            32 => Some(Scale::TimesFour),
            64 => Some(Scale::TimesEight),
            _ => None,
        };
        if address.scale == Scale::TimesOne || Some(address.scale) == natural {
            if let Some(base) = self.try_fold_base_and_offset_part(address) {
                let ext = Self::index_extend_type(address);
                self.fp_mem_ext(size, is_load, rt, base, address.index, ext, address.scale as i32);
                return;
            }
        }
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(TrustedImm32(address.offset), m);
        self.assembler.add_ext::<64, false>(m, m, address.index, Self::index_extend_type(address), address.scale as i32);
        self.fp_mem_reg(size, is_load, rt, address.base, m);
    }

    pub(crate) fn fp_mem_ptr(&mut self, size: i32, is_load: bool, rt: F, address: TrustedImmPtr) {
        self.move_to_cached_reg_p(address, CachedTemp::Memory);
        self.fp_mem_reg(size, is_load, rt, M::memoryTempRegister, R::Zr);
    }

    pub fn add_double_ff(&mut self, src: F, dest: F) {
        self.add_double_fff(dest, src, dest);
    }

    pub fn add_double_mf(&mut self, src: Address, dest: F) {
        self.load_double_mf(src, M::fpTempRegister);
        self.add_double_ff(M::fpTempRegister, dest);
    }

    pub fn add_double_af(&mut self, address: AbsoluteAddress, dest: F) {
        self.load_double_pf(TrustedImmPtr(address.ptr), M::fpTempRegister);
        self.add_double_ff(M::fpTempRegister, dest);
    }

    pub fn branch_convert_double_to_int32_frf(
        &mut self,
        src: F,
        dest: R,
        failure_cases: &mut JumpList,
        _scratch: F,
        neg_zero_check: bool,
    ) {
        self.assembler.fcvtns::<32, 64>(dest, src);
        if self.supports_round_float_to_integer_float() {
            self.assembler.frint32z::<64>(M::fpTempRegister, src);
        } else {
            self.assembler.scvtf::<64, 32>(M::fpTempRegister, dest);
        }
        let j = self.branch_double(DoubleCondition::DoubleNotEqualOrUnordered, src, M::fpTempRegister);
        failure_cases.append(j);
        if neg_zero_check {
            let value_is_non_zero = self.branch_test32_r(ResultCondition::NonZero, dest);
            let scratch = self.get_cached_memory_temp_register_id_and_invalidate();
            self.assembler.fmov_q_to_x::<64>(scratch, src);
            let j = self.make_test_bit_and_branch(scratch, 63, ZeroCondition::IsNonZero);
            failure_cases.append(j);
            value_is_non_zero.link(self);
        }
    }

    pub fn supports_round_float_to_integer_float(&self) -> bool {
        self.features.frint
    }

    pub fn branch_double(&mut self, cond: DoubleCondition, left: F, right: F) -> Jump {
        self.assembler.fcmp::<64>(left, right);
        self.jump_after_floating_point_compare(cond)
    }

    pub fn branch_float(&mut self, cond: DoubleCondition, left: F, right: F) -> Jump {
        self.assembler.fcmp::<32>(left, right);
        self.jump_after_floating_point_compare(cond)
    }

    pub fn branch_double_with_zero(&mut self, cond: DoubleCondition, left: F) -> Jump {
        self.assembler.fcmp_0::<64>(left);
        self.jump_after_floating_point_compare(cond)
    }

    pub fn branch_float_with_zero(&mut self, cond: DoubleCondition, left: F) -> Jump {
        self.assembler.fcmp_0::<32>(left);
        self.jump_after_floating_point_compare(cond)
    }

    pub fn compare_double_ffr(&mut self, cond: DoubleCondition, left: F, right: F, dest: R) {
        self.floating_point_compare(cond, dest, |m| m.assembler.fcmp::<64>(left, right));
    }

    pub fn compare_float_ffr(&mut self, cond: DoubleCondition, left: F, right: F, dest: R) {
        self.floating_point_compare(cond, dest, |m| m.assembler.fcmp::<32>(left, right));
    }

    pub fn compare_double_with_zero_fr(&mut self, cond: DoubleCondition, left: F, dest: R) {
        self.floating_point_compare(cond, dest, |m| m.assembler.fcmp_0::<64>(left));
    }

    pub fn compare_float_with_zero_fr(&mut self, cond: DoubleCondition, left: F, dest: R) {
        self.floating_point_compare(cond, dest, |m| m.assembler.fcmp_0::<32>(left));
    }

    pub fn branch_double_non_zero(&mut self, reg: F, _scratch: F) -> Jump {
        self.assembler.fcmp_0::<64>(reg);
        let unordered = self.make_branch(Condition::VS);
        let result = self.make_branch(Condition::NE);
        unordered.link(self);
        result
    }

    pub fn branch_double_zero_or_nan(&mut self, reg: F, _scratch: F) -> Jump {
        self.assembler.fcmp_0::<64>(reg);
        let unordered = self.make_branch(Condition::VS);
        let not_equal = self.make_branch(Condition::NE);
        unordered.link(self);
        let result = self.jump();
        not_equal.link(self);
        result
    }

    pub fn branch_truncate_double_to_int32(&mut self, src: F, dest: R, branch_type: BranchTruncateType) -> Jump {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.assembler.fcvtzs::<64, 64>(d, src);
        self.zero_extend32_to_word_rr(d, dest);
        self.assembler.cmp_ext::<64>(d, d, ExtendType::SXTW, 0);
        let cond = if branch_type == BranchTruncateType::BranchIfTruncateSuccessful {
            RelationalCondition::Equal
        } else {
            RelationalCondition::NotEqual
        };
        self.make_branch(cond.0)
    }

    pub fn branch_truncate_double_to_int32_via_int64(&mut self, src: F, dest: R) -> Jump {
        const OVERFLOW_FLAG: i32 = 1;
        self.assembler.fcvtzs::<64, 64>(dest, src);
        self.assembler.cmp_imm::<64>(dest, UInt12(1), 0);
        self.assembler.ccmn_imm::<64>(dest, UInt5(1), OVERFLOW_FLAG, Condition::VC);
        let failed = self.make_branch(Condition::VS);
        self.zero_extend32_to_word_rr(dest, dest);
        failed
    }

    pub fn convert_double_to_float_ff(&mut self, src: F, dest: F) {
        self.assembler.fcvt::<32, 64>(dest, src);
    }

    pub fn convert_float_to_double_ff(&mut self, src: F, dest: F) {
        self.assembler.fcvt::<64, 32>(dest, src);
    }

    pub fn convert_double_to_float16_ff(&mut self, src: F, dest: F) {
        self.assembler.fcvt::<16, 64>(dest, src);
    }

    pub fn convert_float16_to_double_ff(&mut self, src: F, dest: F) {
        self.assembler.fcvt::<64, 16>(dest, src);
    }

    pub fn convert_int32_to_double_if(&mut self, imm: TrustedImm32, dest: F) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, d);
        self.convert_int32_to_double_rf(d, dest);
    }

    pub fn convert_int32_to_double_mf(&mut self, address: Address, dest: F) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(address, d);
        self.convert_int32_to_double_rf(d, dest);
    }

    pub fn convert_int32_to_double_af(&mut self, address: AbsoluteAddress, dest: F) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<32>(address.ptr, d);
        self.convert_int32_to_double_rf(d, dest);
    }

    pub fn div_double_ff(&mut self, src: F, dest: F) {
        self.div_double_fff(dest, src, dest);
    }

    pub fn load_vector_mf(&mut self, address: Address, dest: F) {
        self.fp_mem_address(128, true, dest, address);
    }

    pub fn load_vector_bf(&mut self, address: BaseIndex, dest: F) {
        self.fp_mem_base_index(128, true, dest, address);
    }

    pub fn load_vector_pf(&mut self, address: TrustedImmPtr, dest: F) {
        self.fp_mem_ptr(128, true, dest, address);
    }

    pub fn load_double_mf(&mut self, address: Address, dest: F) {
        self.fp_mem_address(64, true, dest, address);
    }

    pub fn load_double_bf(&mut self, address: BaseIndex, dest: F) {
        self.fp_mem_base_index(64, true, dest, address);
    }

    pub fn load_double_pf(&mut self, address: TrustedImmPtr, dest: F) {
        self.fp_mem_ptr(64, true, dest, address);
    }

    pub fn load_float_mf(&mut self, address: Address, dest: F) {
        self.fp_mem_address(32, true, dest, address);
    }

    pub fn load_float_bf(&mut self, address: BaseIndex, dest: F) {
        self.fp_mem_base_index(32, true, dest, address);
    }

    pub fn load_float_pf(&mut self, address: TrustedImmPtr, dest: F) {
        self.fp_mem_ptr(32, true, dest, address);
    }

    pub fn load_float16_mf(&mut self, address: Address, dest: F) {
        self.fp_mem_address(16, true, dest, address);
    }

    pub fn load_float16_bf(&mut self, address: BaseIndex, dest: F) {
        self.fp_mem_base_index(16, true, dest, address);
    }

    pub fn load_float16_pf(&mut self, address: TrustedImmPtr, dest: F) {
        self.fp_mem_ptr(16, true, dest, address);
    }

    pub fn store_double_fm(&mut self, src: F, address: Address) {
        self.fp_mem_address(64, false, src, address);
    }

    pub fn store_double_fp(&mut self, src: F, address: TrustedImmPtr) {
        self.fp_mem_ptr(64, false, src, address);
    }

    pub fn store_double_fb(&mut self, src: F, address: BaseIndex) {
        self.fp_mem_base_index(64, false, src, address);
    }

    pub fn store_float_fm(&mut self, src: F, address: Address) {
        self.fp_mem_address(32, false, src, address);
    }

    pub fn store_float_fb(&mut self, src: F, address: BaseIndex) {
        self.fp_mem_base_index(32, false, src, address);
    }

    pub fn store_vector_fm(&mut self, src: F, address: Address) {
        self.fp_mem_address(128, false, src, address);
    }

    pub fn store_vector_fp(&mut self, src: F, address: TrustedImmPtr) {
        self.fp_mem_ptr(128, false, src, address);
    }

    pub fn store_vector_fb(&mut self, src: F, address: BaseIndex) {
        self.fp_mem_base_index(128, false, src, address);
    }

    pub fn store_float16_fm(&mut self, src: F, address: Address) {
        self.fp_mem_address(16, false, src, address);
    }

    pub fn store_float16_fb(&mut self, src: F, address: BaseIndex) {
        self.fp_mem_base_index(16, false, src, address);
    }

    pub fn move_double_ff(&mut self, src: F, dest: F) {
        if src != dest {
            self.assembler.fmov::<64>(dest, src);
        }
    }

    pub fn move_vector_ff(&mut self, src: F, dest: F) {
        if src != dest {
            self.assembler.vorr::<128>(dest, src, src);
        }
    }

    pub fn move128_to_vector_f(&mut self, value: V128, dest: F) {
        if value.u64x2 == [0, 0] {
            self.move_zero_to_vector_f(dest);
            return;
        }
        let mut same_u64 = false;
        if value.u64x2[0] == value.u64x2[1] {
            same_u64 = true;
            let repeated = value.u64x2[0];
            if ARM64Assembler::can_encode_fp_imm::<64>(repeated) {
                self.assembler.fmov_v::<128, 64>(dest, repeated);
                return;
            }
            let fp_imm = ARM64FPImmediate::create64(repeated);
            if fp_imm.is_valid() {
                self.assembler.movi::<128, 64>(dest, fp_imm.value());
                return;
            }
        }
        let mut same_u32 = false;
        if value.u32(0) == value.u32(1) && value.u32(0) == value.u32(2) && value.u32(0) == value.u32(3) {
            same_u32 = true;
            let repeated = value.u32(0);
            if ARM64Assembler::can_encode_fp_imm::<32>(repeated as u64) {
                self.assembler.fmov_v::<128, 32>(dest, repeated as u64);
                return;
            }
            if self.try_move_shifted32::<128>(repeated, dest) {
                return;
            }
        }
        let mut same_u16 = false;
        if (1..8).all(|i| value.u16(i) == value.u16(0)) {
            same_u16 = true;
            let repeated = value.u16(0);
            if self.supports_float16() && ARM64Assembler::can_encode_fp_imm::<16>(repeated as u64) {
                self.assembler.fmov_v::<128, 16>(dest, repeated as u64);
                return;
            }
            if self.try_move_shifted16::<128>(repeated, dest) {
                return;
            }
        }
        let byte0 = value.u8(0);
        if (1..16).all(|i| value.u8(i) == byte0) {
            self.assembler.movi::<128, 8>(dest, byte0);
            return;
        }
        if same_u16 {
            let s = self.scratch_register();
            self.move_ir(TrustedImm32(value.u16(0) as i32), s);
            let s = self.scratch_register();
            self.vector_splat_int16_rf(s, dest);
            return;
        }
        if same_u32 {
            let s = self.scratch_register();
            self.move_ir(TrustedImm32(value.u32(0) as i32), s);
            let s = self.scratch_register();
            self.vector_splat_int32_rf(s, dest);
            return;
        }
        if same_u64 {
            let s = self.scratch_register();
            self.move_qr(TrustedImm64(value.u64x2[0] as i64), s);
            let s = self.scratch_register();
            self.vector_splat_int64_rf(s, dest);
            return;
        }
        let s = self.scratch_register();
        self.move_qr(TrustedImm64(value.u64x2[0] as i64), s);
        let s = self.scratch_register();
        self.vector_splat_int64_rf(s, dest);
        let s = self.scratch_register();
        self.move_qr(TrustedImm64(value.u64x2[1] as i64), s);
        let s = self.scratch_register();
        self.vector_replace_lane_int64_irf(TrustedImm32(1), s, dest);
    }

    fn try_move_shifted32<const D: i32>(&mut self, value: u32, dest: F) -> bool {
        if let Some((imm, shift)) = arm64_shifted_immediate32(value) {
            self.assembler.movi_shift::<D, 32>(dest, imm, shift, ShiftMode::LSL);
            return true;
        }
        if let Some((imm, shift)) = arm64_shifted_immediate32(!value) {
            self.assembler.mvni::<D, 32>(dest, imm, shift, ShiftMode::LSL);
            return true;
        }
        if let Some((imm, shift)) = arm64_shifted_immediate_msl32(value) {
            self.assembler.movi_shift::<D, 32>(dest, imm, shift, ShiftMode::MSL);
            return true;
        }
        if let Some((imm, shift)) = arm64_shifted_immediate_msl32(!value) {
            self.assembler.mvni::<D, 32>(dest, imm, shift, ShiftMode::MSL);
            return true;
        }
        false
    }

    fn try_move_shifted16<const D: i32>(&mut self, value: u16, dest: F) -> bool {
        if let Some((imm, shift)) = arm64_shifted_immediate16(value) {
            self.assembler.movi_shift::<D, 16>(dest, imm, shift, ShiftMode::LSL);
            return true;
        }
        if let Some((imm, shift)) = arm64_shifted_immediate16(!value) {
            self.assembler.mvni::<D, 16>(dest, imm, shift, ShiftMode::LSL);
            return true;
        }
        false
    }

    pub fn move_zero_to_double_f(&mut self, reg: F) {
        self.assembler.movi::<128, 8>(reg, 0);
    }

    pub fn move_zero_to_float_f(&mut self, reg: F) {
        self.assembler.movi::<128, 8>(reg, 0);
    }

    pub fn move_zero_to_float16_f(&mut self, reg: F) {
        self.assembler.movi::<128, 8>(reg, 0);
    }

    pub fn move_double_to64_fr(&mut self, src: F, dest: R) {
        self.assembler.fmov_q_to_x::<64>(dest, src);
    }

    pub fn move_float_to32_fr(&mut self, src: F, dest: R) {
        self.assembler.fmov_q_to_x::<32>(dest, src);
    }

    pub fn move_float16_to16_fr(&mut self, src: F, dest: R) {
        self.assembler.fmov_q_to_x::<16>(dest, src);
    }

    pub fn move64_to_double_rf(&mut self, src: R, dest: F) {
        self.assembler.fmov_x_to_q::<64>(dest, src);
    }

    pub fn move64_to_double_qf(&mut self, imm: TrustedImm64, dest: F) {
        if imm.0 == 0 {
            self.move_zero_to_double_f(dest);
            return;
        }
        let value = imm.0 as u64;
        if ARM64Assembler::can_encode_fp_imm::<64>(value) {
            self.assembler.fmov_imm::<64>(dest, value);
            return;
        }
        let fp_imm = ARM64FPImmediate::create64(value);
        if fp_imm.is_valid() {
            self.assembler.movi::<64, 64>(dest, fp_imm.value());
            return;
        }
        let low32 = value as u32;
        let high32 = (value >> 32) as u32;
        if low32 == high32 {
            if ARM64Assembler::can_encode_fp_imm::<32>(low32 as u64) {
                self.assembler.fmov_v::<64, 32>(dest, low32 as u64);
                return;
            }
            if self.try_move_shifted32::<64>(low32, dest) {
                return;
            }
        }
        let lane0 = value as u16;
        if (1..4).all(|i| (value >> (16 * i)) as u16 == lane0) {
            if self.supports_float16() && ARM64Assembler::can_encode_fp_imm::<16>(lane0 as u64) {
                self.assembler.fmov_v::<64, 16>(dest, lane0 as u64);
                return;
            }
            if self.try_move_shifted16::<64>(lane0, dest) {
                return;
            }
        }
        let byte0 = value as u8;
        if (1..8).all(|i| (value >> (8 * i)) as u8 == byte0) {
            self.assembler.movi::<64, 8>(dest, byte0);
            return;
        }
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_qr(imm, d);
        self.assembler.fmov_x_to_q::<64>(dest, d);
    }

    pub fn move32_to_float_rf(&mut self, src: R, dest: F) {
        self.assembler.fmov_x_to_q::<32>(dest, src);
    }

    pub fn move32_to_float_if(&mut self, imm: TrustedImm32, dest: F) {
        if imm.0 == 0 {
            self.move_zero_to_float_f(dest);
            return;
        }
        let value = imm.0 as u32;
        if ARM64Assembler::can_encode_fp_imm::<32>(value as u64) {
            self.assembler.fmov_imm::<32>(dest, value as u64);
            return;
        }
        if self.try_move_shifted32::<64>(value, dest) {
            return;
        }
        let fp_imm = ARM64FPImmediate::create64(value as u64);
        if fp_imm.is_valid() {
            self.assembler.movi::<64, 64>(dest, fp_imm.value());
            return;
        }
        let low16 = value as u16;
        let high16 = (value >> 16) as u16;
        if low16 == high16 {
            if self.supports_float16() && ARM64Assembler::can_encode_fp_imm::<16>(low16 as u64) {
                self.assembler.fmov_v::<64, 16>(dest, low16 as u64);
                return;
            }
            if self.try_move_shifted16::<64>(low16, dest) {
                return;
            }
        }
        let byte0 = value as u8;
        if (1..4).all(|i| (value >> (8 * i)) as u8 == byte0) {
            self.assembler.movi::<64, 8>(dest, byte0);
            return;
        }
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, d);
        self.assembler.fmov_x_to_q::<32>(dest, d);
    }

    pub fn move16_to_float16_rf(&mut self, src: R, dest: F) {
        self.assembler.fmov_x_to_q::<16>(dest, src);
    }

    pub fn move16_to_float16_if(&mut self, imm: TrustedImm32, dest: F) {
        let value = imm.0 as u16;
        if value == 0 {
            self.move_zero_to_float_f(dest);
            return;
        }
        if ARM64Assembler::can_encode_fp_imm::<16>(value as u64) {
            self.assembler.fmov_imm::<16>(dest, value as u64);
            return;
        }
        if self.try_move_shifted16::<64>(value, dest) {
            return;
        }
        if value as u8 == (value >> 8) as u8 {
            self.assembler.movi::<64, 8>(dest, value as u8);
            return;
        }
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, d);
        self.assembler.fmov_x_to_q::<16>(dest, d);
    }

    pub fn move_conditionally_double_ffrr(&mut self, cond: DoubleCondition, left: F, right: F, src: R, dest: R) {
        self.assembler.fcmp::<64>(left, right);
        self.move_conditionally_after_floating_point_compare::<64>(cond, src, dest);
    }

    pub fn move_conditionally_double_ffrrr(
        &mut self,
        cond: DoubleCondition,
        left: F,
        right: F,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.fcmp::<64>(left, right);
        self.move_conditionally_after_floating_point_compare_then_else::<64>(cond, then_case, else_case, dest);
    }

    pub fn move_conditionally_double_with_zero_frr(&mut self, cond: DoubleCondition, left: F, src: R, dest: R) {
        self.assembler.fcmp_0::<64>(left);
        self.move_conditionally_after_floating_point_compare::<64>(cond, src, dest);
    }

    pub fn move_conditionally_double_with_zero_frrr(
        &mut self,
        cond: DoubleCondition,
        left: F,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.fcmp_0::<64>(left);
        self.move_conditionally_after_floating_point_compare_then_else::<64>(cond, then_case, else_case, dest);
    }

    pub fn move_conditionally_float_ffrr(&mut self, cond: DoubleCondition, left: F, right: F, src: R, dest: R) {
        self.assembler.fcmp::<32>(left, right);
        self.move_conditionally_after_floating_point_compare::<64>(cond, src, dest);
    }

    pub fn move_conditionally_float_ffrrr(
        &mut self,
        cond: DoubleCondition,
        left: F,
        right: F,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.fcmp::<32>(left, right);
        self.move_conditionally_after_floating_point_compare_then_else::<64>(cond, then_case, else_case, dest);
    }

    pub fn move_conditionally_float_with_zero_frr(&mut self, cond: DoubleCondition, left: F, src: R, dest: R) {
        self.assembler.fcmp_0::<32>(left);
        self.move_conditionally_after_floating_point_compare::<64>(cond, src, dest);
    }

    pub fn move_conditionally_float_with_zero_frrr(
        &mut self,
        cond: DoubleCondition,
        left: F,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        self.assembler.fcmp_0::<32>(left);
        self.move_conditionally_after_floating_point_compare_then_else::<64>(cond, then_case, else_case, dest);
    }

    pub fn move_conditionally_after_floating_point_compare<const D: i32>(
        &mut self,
        cond: DoubleCondition,
        src: R,
        dest: R,
    ) {
        if cond == DoubleCondition::DoubleNotEqualAndOrdered {
            let unordered = self.make_branch(Condition::VS);
            self.assembler.csel::<D>(dest, src, dest, Condition::NE);
            unordered.link(self);
            return;
        }
        if cond == DoubleCondition::DoubleEqualOrUnordered {
            self.assembler.csel::<D>(dest, src, dest, Condition::VS);
            self.assembler.csel::<D>(dest, src, dest, Condition::EQ);
            return;
        }
        self.assembler.csel::<D>(dest, src, dest, cond.0);
    }

    pub fn move_conditionally_after_floating_point_compare_then_else<const D: i32>(
        &mut self,
        cond: DoubleCondition,
        then_case: R,
        else_case: R,
        dest: R,
    ) {
        if cond == DoubleCondition::DoubleNotEqualAndOrdered {
            if dest == then_case {
                self.assembler.csel::<D>(then_case, else_case, then_case, Condition::VS);
                self.assembler.csel::<D>(dest, then_case, else_case, Condition::NE);
            } else {
                self.move_rr(else_case, dest);
                let unordered = self.make_branch(Condition::VS);
                self.assembler.csel::<D>(dest, then_case, else_case, Condition::NE);
                unordered.link(self);
            }
            return;
        }
        if cond == DoubleCondition::DoubleEqualOrUnordered {
            if dest == else_case {
                self.assembler.csel::<D>(else_case, then_case, else_case, Condition::VS);
                self.assembler.csel::<D>(dest, then_case, else_case, Condition::EQ);
            } else {
                self.move_rr(then_case, dest);
                let unordered = self.make_branch(Condition::VS);
                self.assembler.csel::<D>(dest, then_case, else_case, Condition::EQ);
                unordered.link(self);
            }
            return;
        }
        self.assembler.csel::<D>(dest, then_case, else_case, cond.0);
    }

    pub fn move_double_conditionally_after_floating_point_compare<const D: i32>(
        &mut self,
        cond: DoubleCondition,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        if cond == DoubleCondition::DoubleNotEqualAndOrdered {
            if dest == then_case {
                self.assembler.fcsel::<D>(then_case, else_case, then_case, Condition::VS);
                self.assembler.fcsel::<D>(dest, then_case, else_case, Condition::NE);
            } else {
                self.move_double_ff(else_case, dest);
                let unordered = self.make_branch(Condition::VS);
                self.assembler.fcsel::<D>(dest, then_case, else_case, Condition::NE);
                unordered.link(self);
            }
            return;
        }
        if cond == DoubleCondition::DoubleEqualOrUnordered {
            if dest == else_case {
                self.assembler.fcsel::<D>(else_case, then_case, else_case, Condition::VS);
                self.assembler.fcsel::<D>(dest, then_case, else_case, Condition::EQ);
            } else {
                self.move_double_ff(then_case, dest);
                let unordered = self.make_branch(Condition::VS);
                self.assembler.fcsel::<D>(dest, then_case, else_case, Condition::EQ);
                unordered.link(self);
            }
            return;
        }
        self.assembler.fcsel::<D>(dest, then_case, else_case, cond.0);
    }

    pub fn move_double_conditionally_double_fffff(
        &mut self,
        cond: DoubleCondition,
        left: F,
        right: F,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        self.assembler.fcmp::<64>(left, right);
        self.move_double_conditionally_after_floating_point_compare::<64>(cond, then_case, else_case, dest);
    }

    pub fn move_double_conditionally_double_with_zero_ffff(
        &mut self,
        cond: DoubleCondition,
        left: F,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        self.assembler.fcmp_0::<64>(left);
        self.move_double_conditionally_after_floating_point_compare::<64>(cond, then_case, else_case, dest);
    }

    pub fn move_double_conditionally_float_fffff(
        &mut self,
        cond: DoubleCondition,
        left: F,
        right: F,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        self.assembler.fcmp::<32>(left, right);
        self.move_double_conditionally_after_floating_point_compare::<64>(cond, then_case, else_case, dest);
    }

    pub fn move_double_conditionally_float_with_zero_ffff(
        &mut self,
        cond: DoubleCondition,
        left: F,
        then_case: F,
        else_case: F,
        dest: F,
    ) {
        self.assembler.fcmp_0::<32>(left);
        self.move_double_conditionally_after_floating_point_compare::<64>(cond, then_case, else_case, dest);
    }

    pub fn mul_double_ff(&mut self, src: F, dest: F) {
        self.mul_double_fff(dest, src, dest);
    }

    pub fn mul_double_mf(&mut self, src: Address, dest: F) {
        self.load_double_mf(src, M::fpTempRegister);
        self.mul_double_ff(M::fpTempRegister, dest);
    }

    pub fn sub_double_ff(&mut self, src: F, dest: F) {
        self.sub_double_fff(dest, src, dest);
    }

    pub fn sub_double_mf(&mut self, src: Address, dest: F) {
        self.load_double_mf(src, M::fpTempRegister);
        self.sub_double_ff(M::fpTempRegister, dest);
    }

    pub fn truncate_double_to_uint64_frff(&mut self, src: F, dest: R, _a: F, _b: F) {
        self.truncate_double_to_uint64_fr(src, dest);
    }

    pub fn truncate_float_to_uint64_frff(&mut self, src: F, dest: R, _a: F, _b: F) {
        self.truncate_float_to_uint64_fr(src, dest);
    }
}
