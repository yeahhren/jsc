// Ported from JavaScriptCore assembler/MacroAssemblerX86_64.h, BSD-2-Clause, Copyright Apple Inc.

use super::assembler::{Condition, RoundingType};
use super::macro_assembler::{
    Address, BaseIndex, BranchTruncateType, DoubleCondition, MacroAssemblerX86_64, Mem, RelationalCondition, ResultCondition,
    StatusCondition, DoubleConditionBitInvert, DoubleConditionBits,
};
use super::registers::{RegisterID, XMMRegisterID};
use crate::abstract_masm::{Jump, JumpList, TrustedImm32, TrustedImm64, TrustedImmPtr};

#[repr(C, align(16))]
struct Align16<T>(T);

static NEGATIVE_ZERO_DOUBLE_CONSTANTS: Align16<[f64; 2]> = Align16([-0.0, -0.0]);
static NEGATIVE_ZERO_FLOAT_CONSTANTS: Align16<[f32; 4]> = Align16([-0.0, -0.0, -0.0, -0.0]);

type R = RegisterID;
type F = XMMRegisterID;

macro_rules! fp_binop {
    ($name2:ident, $name3:ident, $sse:ident, $avx:ident, $commutative:expr) => {
        pub fn $name2(&mut self, src: F, dest: F) {
            if self.supports_avx() {
                self.assembler.$avx(src, dest, dest);
            } else {
                self.assembler.$sse(src, dest);
            }
        }

        pub fn $name3(&mut self, op1: F, op2: F, dest: F) {
            if self.supports_avx() {
                self.assembler.$avx(op2, op1, dest);
                return;
            }
            if op1 == dest {
                self.assembler.$sse(op2, dest);
            } else if $commutative && op2 == dest {
                self.assembler.$sse(op1, dest);
            } else {
                debug_assert!(op2 != dest);
                self.move_double_ff(op1, dest);
                self.assembler.$sse(op2, dest);
            }
        }
    };
}

macro_rules! fp_mem_binop {
    ($name:ident, $name_b:ident, $sse:ident, $sse_b:ident, $avx:ident) => {
        pub fn $name(&mut self, src: Address, dest: F) {
            if self.supports_avx() {
                self.assembler.$avx(src.offset, src.base, dest, dest);
            } else {
                self.assembler.$sse(src.offset, src.base, dest);
            }
        }

        pub fn $name_b(&mut self, src: BaseIndex, dest: F) {
            self.assembler.$sse_b(src.offset, src.base, src.index, src.scale as i32, dest);
        }
    };
}

impl MacroAssemblerX86_64 {
    fp_binop!(add_double_ff, add_double_fff, addsd_rr, vaddsd_rrr, true);
    fp_binop!(add_float_ff, add_float_fff, addss_rr, vaddss_rrr, true);
    fp_binop!(sub_double_ff, sub_double_fff, subsd_rr, vsubsd_rrr, false);
    fp_binop!(sub_float_ff, sub_float_fff, subss_rr, vsubss_rrr, false);
    fp_binop!(mul_double_ff, mul_double_fff, mulsd_rr, vmulsd_rrr, true);
    fp_binop!(mul_float_ff, mul_float_fff, mulss_rr, vmulss_rrr, true);
    fp_binop!(div_double_ff, div_double_fff, divsd_rr, vdivsd_rrr, false);
    fp_binop!(div_float_ff, div_float_fff, divss_rr, vdivss_rrr, false);
    fp_binop!(and_double_ff, and_double_fff, andpd_rr, vandpd_rrr, true);
    fp_binop!(and_float_ff, and_float_fff, andps_rr, vandps_rrr, true);
    fp_binop!(or_double_ff, or_double_fff, orpd_rr, vorpd_rrr, true);
    fp_binop!(or_float_ff, or_float_fff, orps_rr, vorps_rrr, true);
    fp_binop!(xor_double_ff, xor_double_fff, xorpd_rr, vxorpd_rrr, true);
    fp_binop!(xor_float_ff, xor_float_fff, xorps_rr, vxorps_rrr, true);
    fp_binop!(min_or_second_double_ff, min_or_second_double_fff, minsd_rr, vminsd_rrr, false);
    fp_binop!(min_or_second_float_ff, min_or_second_float_fff, minss_rr, vminss_rrr, false);
    fp_binop!(max_or_second_double_ff, max_or_second_double_fff, maxsd_rr, vmaxsd_rrr, false);
    fp_binop!(max_or_second_float_ff, max_or_second_float_fff, maxss_rr, vmaxss_rrr, false);

    fp_mem_binop!(add_double_mf, add_double_bf, addsd_mr, addsd_mr_bi, vaddsd_mrr);
    fp_mem_binop!(add_float_mf, add_float_bf, addss_mr, addss_mr_bi, vaddss_mrr);
    fp_mem_binop!(sub_double_mf, sub_double_bf, subsd_mr, subsd_mr_bi, vsubsd_mrr);
    fp_mem_binop!(sub_float_mf, sub_float_bf, subss_mr, subss_mr_bi, vsubss_mrr);
    fp_mem_binop!(mul_double_mf, mul_double_bf, mulsd_mr, mulsd_mr_bi, vmulsd_mrr);
    fp_mem_binop!(mul_float_mf, mul_float_bf, mulss_mr, mulss_mr_bi, vmulss_mrr);
    fp_mem_binop!(div_double_mf, div_double_bf, divsd_mr, divsd_mr_bi, vdivsd_mrr);
    fp_mem_binop!(div_float_mf, div_float_bf, divss_mr, divss_mr_bi, vdivss_mrr);

    pub fn add_double_mff(&mut self, op1: Address, op2: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vaddsd_mrr(op1.offset, op1.base, op2, dest);
            return;
        }
        if op2 == dest {
            self.add_double_mf(op1, dest);
            return;
        }
        self.load_double_mf(op1, dest);
        self.add_double_ff(op2, dest);
    }

    pub fn add_double_fmf(&mut self, op1: F, op2: Address, dest: F) {
        self.add_double_mff(op2, op1, dest);
    }

    pub fn mul_double_mff(&mut self, op1: Address, op2: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vmulsd_mrr(op1.offset, op1.base, op2, dest);
            return;
        }
        if op2 == dest {
            self.mul_double_mf(op1, dest);
            return;
        }
        self.load_double_mf(op1, dest);
        self.mul_double_ff(op2, dest);
    }

    pub fn sub_double_fmf(&mut self, op1: F, op2: Address, dest: F) {
        if self.supports_avx() {
            self.assembler.vsubsd_mrr(op2.offset, op2.base, op1, dest);
            return;
        }
        self.move_double_ff(op1, dest);
        self.sub_double_mf(op2, dest);
    }

    pub fn sqrt_double_ff(&mut self, src: F, dst: F) {
        self.assembler.sqrtsd_rr(src, dst);
    }

    pub fn sqrt_double_mf(&mut self, src: Address, dst: F) {
        self.assembler.sqrtsd_mr(src.offset, src.base, dst);
    }

    pub fn sqrt_float_ff(&mut self, src: F, dst: F) {
        self.assembler.sqrtss_rr(src, dst);
    }

    pub fn sqrt_float_mf(&mut self, src: Address, dst: F) {
        self.assembler.sqrtss_mr(src.offset, src.base, dst);
    }

    pub fn abs_double_ff(&mut self, src: F, dst: F) {
        if self.supports_avx() {
            self.assembler.vpsllq_i8rr(1, src, dst);
            self.assembler.vpsrlq_i8rr(1, dst, dst);
        } else {
            self.move_double_ff(src, dst);
            self.assembler.psllq_i8r(1, dst);
            self.assembler.psrlq_i8r(1, dst);
        }
    }

    pub fn abs_float_ff(&mut self, src: F, dst: F) {
        if self.supports_avx() {
            self.assembler.vpslld_i8rr(1, src, dst);
            self.assembler.vpsrld_i8rr(1, dst, dst);
        } else {
            self.move_double_ff(src, dst);
            self.assembler.pslld_i8r(1, dst);
            self.assembler.psrld_i8r(1, dst);
        }
    }

    pub fn makes_constants_in_registers(&self) -> bool {
        self.records_process_addresses
    }

    pub fn negate_double_ff(&mut self, src: F, dst: F) {
        if self.makes_constants_in_registers() {
            debug_assert!(src != Self::FP_TEMP_REGISTER && dst != Self::FP_TEMP_REGISTER);
            self.move64_to_double_qf(TrustedImm64((-0.0f64).to_bits() as i64), Self::FP_TEMP_REGISTER);
            self.xor_double_fff(Self::FP_TEMP_REGISTER, src, dst);
            return;
        }
        let scratch = self.scratch_register();
        self.move_pr(TrustedImmPtr::from_ptr(NEGATIVE_ZERO_DOUBLE_CONSTANTS.0.as_ptr()), scratch);
        if self.supports_avx() {
            self.assembler.vxorpd_mrr(0, scratch, src, dst);
        } else {
            if src != dst {
                self.move_double_ff(src, dst);
            }
            self.assembler.xorpd_mr(0, scratch, dst);
        }
    }

    pub fn negate_float_ff(&mut self, src: F, dst: F) {
        if self.makes_constants_in_registers() {
            debug_assert!(src != Self::FP_TEMP_REGISTER && dst != Self::FP_TEMP_REGISTER);
            self.move32_to_float_if(TrustedImm32((-0.0f32).to_bits() as i32), Self::FP_TEMP_REGISTER);
            self.xor_float_fff(Self::FP_TEMP_REGISTER, src, dst);
            return;
        }
        let scratch = self.scratch_register();
        self.move_pr(TrustedImmPtr::from_ptr(NEGATIVE_ZERO_FLOAT_CONSTANTS.0.as_ptr()), scratch);
        if self.supports_avx() {
            self.assembler.vxorps_mrr(0, scratch, src, dst);
        } else {
            if src != dst {
                self.move_double_ff(src, dst);
            }
            self.assembler.xorps_mr(0, scratch, dst);
        }
    }

    fn round_double(&mut self, src: F, dst: F, rounding: RoundingType) {
        if self.supports_avx() {
            self.assembler.vroundsd_i8rrr(rounding, src, src, dst);
        } else {
            self.assembler.roundsd_rr(src, dst, rounding);
        }
    }

    fn round_float(&mut self, src: F, dst: F, rounding: RoundingType) {
        if self.supports_avx() {
            self.assembler.vroundss_i8rrr(rounding, src, src, dst);
        } else {
            self.assembler.roundss_rr(src, dst, rounding);
        }
    }

    pub fn ceil_double_ff(&mut self, src: F, dst: F) {
        self.round_double(src, dst, RoundingType::TowardInfiniti);
    }

    pub fn ceil_double_mf(&mut self, src: Address, dst: F) {
        self.assembler.roundsd_mr(src.offset, src.base, dst, RoundingType::TowardInfiniti);
    }

    pub fn ceil_float_ff(&mut self, src: F, dst: F) {
        self.round_float(src, dst, RoundingType::TowardInfiniti);
    }

    pub fn ceil_float_mf(&mut self, src: Address, dst: F) {
        self.assembler.roundss_mr(src.offset, src.base, dst, RoundingType::TowardInfiniti);
    }

    pub fn floor_double_ff(&mut self, src: F, dst: F) {
        self.round_double(src, dst, RoundingType::TowardNegativeInfiniti);
    }

    pub fn floor_double_mf(&mut self, src: Address, dst: F) {
        self.assembler.roundsd_mr(src.offset, src.base, dst, RoundingType::TowardNegativeInfiniti);
    }

    pub fn floor_float_ff(&mut self, src: F, dst: F) {
        self.round_float(src, dst, RoundingType::TowardNegativeInfiniti);
    }

    pub fn floor_float_mf(&mut self, src: Address, dst: F) {
        self.assembler.roundss_mr(src.offset, src.base, dst, RoundingType::TowardNegativeInfiniti);
    }

    pub fn round_toward_nearest_int_double_ff(&mut self, src: F, dst: F) {
        self.round_double(src, dst, RoundingType::ToNearestWithTiesToEven);
    }

    pub fn round_toward_nearest_int_float_ff(&mut self, src: F, dst: F) {
        self.round_float(src, dst, RoundingType::ToNearestWithTiesToEven);
    }

    pub fn round_toward_zero_double_ff(&mut self, src: F, dst: F) {
        self.round_double(src, dst, RoundingType::TowardZero);
    }

    pub fn round_toward_zero_double_mf(&mut self, src: Address, dst: F) {
        self.assembler.roundsd_mr(src.offset, src.base, dst, RoundingType::TowardZero);
    }

    pub fn round_toward_zero_float_ff(&mut self, src: F, dst: F) {
        self.round_float(src, dst, RoundingType::TowardZero);
    }

    pub fn round_toward_zero_float_mf(&mut self, src: Address, dst: F) {
        self.assembler.roundss_mr(src.offset, src.base, dst, RoundingType::TowardZero);
    }

    pub fn trunc_double_ff(&mut self, src: F, dst: F) {
        self.round_toward_zero_double_ff(src, dst);
    }

    pub fn trunc_float_ff(&mut self, src: F, dst: F) {
        self.round_toward_zero_float_ff(src, dst);
    }

    pub fn move_double_ff(&mut self, src: F, dest: F) {
        if src == dest {
            return;
        }
        if self.supports_avx() {
            self.assembler.vmovaps_rr(src, dest);
        } else {
            self.assembler.movaps_rr(src, dest);
        }
    }

    pub fn move_vector_ff(&mut self, src: F, dest: F) {
        self.move_double_ff(src, dest);
    }

    pub fn swap_double_ff(&mut self, a: F, b: F) {
        if a == b {
            return;
        }
        self.move_double_ff(a, Self::FP_TEMP_REGISTER);
        self.move_double_ff(b, a);
        self.move_double_ff(Self::FP_TEMP_REGISTER, b);
    }

    pub fn swap_ff(&mut self, a: F, b: F) {
        self.swap_double_ff(a, b);
    }

    fn load_double_mem(&mut self, address: Mem, dest: F) {
        let avx = self.supports_avx();
        match (address, avx) {
            (Mem::A(a), true) => self.assembler.vmovsd_mr(a.offset, a.base, dest),
            (Mem::A(a), false) => self.assembler.movsd_mr(a.offset, a.base, dest),
            (Mem::B(b), true) => self.assembler.vmovsd_mr_bi(b.offset, b.base, b.index, b.scale as i32, dest),
            (Mem::B(b), false) => self.assembler.movsd_mr_bi(b.offset, b.base, b.index, b.scale as i32, dest),
        }
    }

    pub fn load_double_mf(&mut self, address: Address, dest: F) {
        self.load_double_mem(Mem::A(address), dest);
    }

    pub fn load_double_bf(&mut self, address: BaseIndex, dest: F) {
        self.load_double_mem(Mem::B(address), dest);
    }

    fn load_float_mem(&mut self, address: Mem, dest: F) {
        let avx = self.supports_avx();
        match (address, avx) {
            (Mem::A(a), true) => self.assembler.vmovss_mr(a.offset, a.base, dest),
            (Mem::A(a), false) => self.assembler.movss_mr(a.offset, a.base, dest),
            (Mem::B(b), true) => self.assembler.vmovss_mr_bi(b.offset, b.base, b.index, b.scale as i32, dest),
            (Mem::B(b), false) => self.assembler.movss_mr_bi(b.offset, b.base, b.index, b.scale as i32, dest),
        }
    }

    pub fn load_float_mf(&mut self, address: Address, dest: F) {
        self.load_float_mem(Mem::A(address), dest);
    }

    pub fn load_float_bf(&mut self, address: BaseIndex, dest: F) {
        self.load_float_mem(Mem::B(address), dest);
    }

    fn store_double_mem(&mut self, src: F, address: Mem) {
        let avx = self.supports_avx();
        match (address, avx) {
            (Mem::A(a), true) => self.assembler.vmovsd_rm(src, a.offset, a.base),
            (Mem::A(a), false) => self.assembler.movsd_rm(src, a.offset, a.base),
            (Mem::B(b), true) => self.assembler.vmovsd_rm_bi(src, b.offset, b.base, b.index, b.scale as i32),
            (Mem::B(b), false) => self.assembler.movsd_rm_bi(src, b.offset, b.base, b.index, b.scale as i32),
        }
    }

    pub fn store_double_fm(&mut self, src: F, address: Address) {
        self.store_double_mem(src, Mem::A(address));
    }

    pub fn store_double_fb(&mut self, src: F, address: BaseIndex) {
        self.store_double_mem(src, Mem::B(address));
    }

    fn store_float_mem(&mut self, src: F, address: Mem) {
        let avx = self.supports_avx();
        match (address, avx) {
            (Mem::A(a), true) => self.assembler.vmovss_rm(src, a.offset, a.base),
            (Mem::A(a), false) => self.assembler.movss_rm(src, a.offset, a.base),
            (Mem::B(b), true) => self.assembler.vmovss_rm_bi(src, b.offset, b.base, b.index, b.scale as i32),
            (Mem::B(b), false) => self.assembler.movss_rm_bi(src, b.offset, b.base, b.index, b.scale as i32),
        }
    }

    pub fn store_float_fm(&mut self, src: F, address: Address) {
        self.store_float_mem(src, Mem::A(address));
    }

    pub fn store_float_fb(&mut self, src: F, address: BaseIndex) {
        self.store_float_mem(src, Mem::B(address));
    }

    pub fn load_vector_mf(&mut self, address: Address, dest: F) {
        if self.supports_avx() {
            self.assembler.vmovups_mr(address.offset, address.base, dest);
        } else {
            self.assembler.movups_mr(address.offset, address.base, dest);
        }
    }

    pub fn load_vector_bf(&mut self, address: BaseIndex, dest: F) {
        if self.supports_avx() {
            self.assembler.vmovups_mr_bi(address.offset, address.base, address.index, address.scale as i32, dest);
        } else {
            self.assembler.movups_mr_bi(address.offset, address.base, address.index, address.scale as i32, dest);
        }
    }

    pub fn store_vector_fm(&mut self, src: F, address: Address) {
        if self.supports_avx() {
            self.assembler.vmovups_rm(src, address.offset, address.base);
        } else {
            self.assembler.movups_rm(src, address.offset, address.base);
        }
    }

    pub fn store_vector_fb(&mut self, src: F, address: BaseIndex) {
        if self.supports_avx() {
            self.assembler.vmovups_rm_bi(src, address.offset, address.base, address.index, address.scale as i32);
        } else {
            self.assembler.movups_rm_bi(src, address.offset, address.base, address.index, address.scale as i32);
        }
    }

    pub fn transfer_double_mm(&mut self, src: Address, dest: Address) {
        self.load_double_mf(src, Self::FP_TEMP_REGISTER);
        self.store_double_fm(Self::FP_TEMP_REGISTER, dest);
    }

    pub fn transfer_float_mm(&mut self, src: Address, dest: Address) {
        self.load_float_mf(src, Self::FP_TEMP_REGISTER);
        self.store_float_fm(Self::FP_TEMP_REGISTER, dest);
    }

    pub fn transfer_vector_mm(&mut self, src: Address, dest: Address) {
        self.load_vector_mf(src, Self::FP_TEMP_REGISTER);
        self.store_vector_fm(Self::FP_TEMP_REGISTER, dest);
    }

    pub fn move64_to_double_rf(&mut self, src: R, dest: F) {
        if self.supports_avx() {
            self.assembler.vmovq_rr_rx(src, dest);
        } else {
            self.assembler.movq_rr_rx(src, dest);
        }
    }

    pub fn move64_to_double_qf(&mut self, imm: TrustedImm64, dest: F) {
        if imm.0 == 0 {
            self.move_zero_to_double_f(dest);
            return;
        }
        self.move_qr(imm, Self::SCRATCH_REGISTER);
        self.move64_to_double_rf(Self::SCRATCH_REGISTER, dest);
    }

    pub fn move_double_to64_fr(&mut self, src: F, dest: R) {
        if self.supports_avx() {
            self.assembler.vmovq_rr_xr(src, dest);
        } else {
            self.assembler.movq_rr_xr(src, dest);
        }
    }

    pub fn move32_to_float_rf(&mut self, src: R, dest: F) {
        if self.supports_avx() {
            self.assembler.vmovd_rr_rx(src, dest);
        } else {
            self.assembler.movd_rr_rx(src, dest);
        }
    }

    pub fn move32_to_float_if(&mut self, imm: TrustedImm32, dest: F) {
        if imm.0 == 0 {
            self.move_zero_to_float_f(dest);
            return;
        }
        self.move_ir(imm, Self::SCRATCH_REGISTER);
        self.move32_to_float_rf(Self::SCRATCH_REGISTER, dest);
    }

    pub fn move_float_to32_fr(&mut self, src: F, dest: R) {
        if self.supports_avx() {
            self.assembler.vmovd_rr_xr(src, dest);
        } else {
            self.assembler.movd_rr_xr(src, dest);
        }
    }

    pub fn move_zero_to_double_f(&mut self, reg: F) {
        if self.supports_avx() {
            self.assembler.vxorps_rrr(reg, reg, reg);
        } else {
            self.assembler.xorps_rr(reg, reg);
        }
    }

    pub fn move_zero_to_float_f(&mut self, reg: F) {
        self.move_zero_to_double_f(reg);
    }

    pub fn move_zero_to_vector_f(&mut self, reg: F) {
        self.move_zero_to_double_f(reg);
    }

    pub fn move_all_ones_to_vector_f(&mut self, reg: F) {
        if self.supports_avx() {
            self.assembler.vpcmpeqb_rrr(reg, reg, reg);
        } else {
            self.assembler.pcmpeqb_rr(reg, reg);
        }
    }

    pub fn convert_int32_to_double_rf(&mut self, src: R, dest: F) {
        if self.supports_avx() {
            self.assembler.vcvtsi2sd_rrr(src, dest, dest);
        } else {
            self.assembler.cvtsi2sd_rr(src, dest);
        }
    }

    pub fn convert_int32_to_double_mf(&mut self, src: Address, dest: F) {
        if self.supports_avx() {
            self.assembler.vcvtsi2sd_mrr(src.offset, src.base, dest, dest);
        } else {
            self.assembler.cvtsi2sd_mr(src.offset, src.base, dest);
        }
    }

    pub fn convert_int32_to_double_if(&mut self, imm: TrustedImm32, dest: F) {
        self.move_ir(imm, Self::SCRATCH_REGISTER);
        self.convert_int32_to_double_rf(Self::SCRATCH_REGISTER, dest);
    }

    pub fn convert_int32_to_float_rf(&mut self, src: R, dest: F) {
        if self.supports_avx() {
            self.assembler.vcvtsi2ss_rrr(src, dest, dest);
        } else {
            self.assembler.cvtsi2ss_rr(src, dest);
        }
    }

    pub fn convert_int32_to_float_mf(&mut self, src: Address, dest: F) {
        if self.supports_avx() {
            self.assembler.vcvtsi2ss_mrr(src.offset, src.base, dest, dest);
        } else {
            self.assembler.cvtsi2ss_mr(src.offset, src.base, dest);
        }
    }

    pub fn convert_int64_to_double_rf(&mut self, src: R, dest: F) {
        if self.supports_avx() {
            self.assembler.vcvtsi2sdq_rrr(src, dest, dest);
        } else {
            self.assembler.cvtsi2sdq_rr(src, dest);
        }
    }

    pub fn convert_int64_to_double_mf(&mut self, src: Address, dest: F) {
        if self.supports_avx() {
            self.assembler.vcvtsi2sdq_mrr(src.offset, src.base, dest, dest);
        } else {
            self.assembler.cvtsi2sdq_mr(src.offset, src.base, dest);
        }
    }

    pub fn convert_int64_to_float_rf(&mut self, src: R, dest: F) {
        if self.supports_avx() {
            self.assembler.vcvtsi2ssq_rrr(src, dest, dest);
        } else {
            self.assembler.cvtsi2ssq_rr(src, dest);
        }
    }

    pub fn convert_int64_to_float_mf(&mut self, src: Address, dest: F) {
        if self.supports_avx() {
            self.assembler.vcvtsi2ssq_mrr(src.offset, src.base, dest, dest);
        } else {
            self.assembler.cvtsi2ssq_mr(src.offset, src.base, dest);
        }
    }

    pub fn convert_uint32_to_double_rf(&mut self, src: R, dest: F) {
        self.zero_extend32_to_word_rr(src, Self::SCRATCH_REGISTER);
        self.convert_int64_to_double_rf(Self::SCRATCH_REGISTER, dest);
    }

    pub fn convert_uint32_to_float_rf(&mut self, src: R, dest: F) {
        self.zero_extend32_to_word_rr(src, Self::SCRATCH_REGISTER);
        self.convert_int64_to_float_rf(Self::SCRATCH_REGISTER, dest);
    }

    fn convert_uint64_common(&mut self, src: R, dest: F, scratch: R, double: bool) {
        let src_is_negative = self.branch_test64_rr(ResultCondition::Signed, src, src);
        if double {
            self.convert_int64_to_double_rf(src, dest);
        } else {
            self.convert_int64_to_float_rf(src, dest);
        }
        let done = self.jump();
        src_is_negative.link(self);
        self.move_rr(src, scratch);
        self.urshift64_ir(TrustedImm32(1), scratch);
        self.move_rr(src, Self::SCRATCH_REGISTER);
        self.and64_ir(TrustedImm32(1), Self::SCRATCH_REGISTER);
        self.or64_rr(Self::SCRATCH_REGISTER, scratch);
        if double {
            self.convert_int64_to_double_rf(scratch, dest);
            self.add_double_ff(dest, dest);
        } else {
            self.convert_int64_to_float_rf(scratch, dest);
            self.add_float_ff(dest, dest);
        }
        done.link(self);
    }

    pub fn convert_uint64_to_double_rfr(&mut self, src: R, dest: F, scratch: R) {
        self.convert_uint64_common(src, dest, scratch, true);
    }

    pub fn convert_uint64_to_float_rfr(&mut self, src: R, dest: F, scratch: R) {
        self.convert_uint64_common(src, dest, scratch, false);
    }

    pub fn convert_double_to_float_ff(&mut self, src: F, dst: F) {
        if self.supports_avx() {
            self.assembler.vcvtsd2ss_rrr(src, dst, dst);
        } else {
            self.assembler.cvtsd2ss_rr(src, dst);
        }
    }

    pub fn convert_double_to_float_mf(&mut self, src: Address, dst: F) {
        if self.supports_avx() {
            self.assembler.vcvtsd2ss_mrr(src.offset, src.base, dst, dst);
        } else {
            self.assembler.cvtsd2ss_mr(src.offset, src.base, dst);
        }
    }

    pub fn convert_float_to_double_ff(&mut self, src: F, dst: F) {
        if self.supports_avx() {
            self.assembler.vcvtss2sd_rrr(src, dst, dst);
        } else {
            self.assembler.cvtss2sd_rr(src, dst);
        }
    }

    pub fn convert_float_to_double_mf(&mut self, src: Address, dst: F) {
        if self.supports_avx() {
            self.assembler.vcvtss2sd_mrr(src.offset, src.base, dst, dst);
        } else {
            self.assembler.cvtss2sd_mr(src.offset, src.base, dst);
        }
    }

    pub fn truncate_double_to_int32_fr(&mut self, src: F, dest: R) {
        self.assembler.cvttsd2si_rr(src, dest);
    }

    pub fn truncate_float_to_int32_fr(&mut self, src: F, dest: R) {
        self.assembler.cvttss2si_rr(src, dest);
    }

    pub fn truncate_double_to_int64_fr(&mut self, src: F, dest: R) {
        self.assembler.cvttsd2siq_rr(src, dest);
    }

    pub fn truncate_float_to_int64_fr(&mut self, src: F, dest: R) {
        self.assembler.cvttss2siq_rr(src, dest);
    }

    pub fn truncate_double_to_uint32_fr(&mut self, src: F, dest: R) {
        self.assembler.cvttsd2siq_rr(src, dest);
    }

    pub fn truncate_float_to_uint32_fr(&mut self, src: F, dest: R) {
        self.assembler.cvttss2siq_rr(src, dest);
    }

    fn truncate_to_uint64_common(&mut self, src: F, dest: R, scratch: F, int64_min: F, double: bool) {
        let large = if double {
            self.branch_double_ff(DoubleCondition::DoubleGreaterThanOrEqualAndOrdered, src, int64_min)
        } else {
            self.branch_float_ff(DoubleCondition::DoubleGreaterThanOrEqualAndOrdered, src, int64_min)
        };
        if double {
            self.assembler.cvttsd2siq_rr(src, dest);
        } else {
            self.assembler.cvttss2siq_rr(src, dest);
        }
        let done = self.jump();
        large.link(self);
        if double {
            self.move_double_ff(src, scratch);
            self.assembler.subsd_rr(int64_min, scratch);
            self.move_qr(TrustedImm64(i64::MIN), Self::SCRATCH_REGISTER);
            self.assembler.cvttsd2siq_rr(scratch, dest);
        } else {
            self.move_double_ff(src, scratch);
            self.assembler.subss_rr(int64_min, scratch);
            self.move_qr(TrustedImm64(i64::MIN), Self::SCRATCH_REGISTER);
            self.assembler.cvttss2siq_rr(scratch, dest);
        }
        self.or64_rr(Self::SCRATCH_REGISTER, dest);
        done.link(self);
    }

    pub fn truncate_double_to_uint64_frff(&mut self, src: F, dest: R, scratch: F, int64_min: F) {
        self.truncate_to_uint64_common(src, dest, scratch, int64_min, true);
    }

    pub fn truncate_float_to_uint64_frff(&mut self, src: F, dest: R, scratch: F, int64_min: F) {
        self.truncate_to_uint64_common(src, dest, scratch, int64_min, false);
    }

    pub fn branch_truncate_double_to_int32_fr(&mut self, src: F, dest: R, kind: BranchTruncateType) -> Jump {
        self.assembler.cvttsd2si_rr(src, dest);
        let cond = if kind == BranchTruncateType::BranchIfTruncateFailed {
            RelationalCondition::Equal
        } else {
            RelationalCondition::NotEqual
        };
        self.branch32_ri(cond, dest, TrustedImm32(i32::MIN))
    }

    pub fn branch_convert_double_to_int32_frjf(&mut self, src: F, dest: R, failure_cases: &mut JumpList, fp_temp: F, neg_zero_check: bool) {
        self.assembler.cvttsd2si_rr(src, dest);
        if neg_zero_check {
            let value_is_non_zero = self.branch_test32_rr(ResultCondition::NonZero, dest, dest);
            self.assembler.movmskpd_rr(src, Self::SCRATCH_REGISTER);
            let j = self.branch_test32_ri(ResultCondition::NonZero, Self::SCRATCH_REGISTER, TrustedImm32(1));
            failure_cases.append(j);
            value_is_non_zero.link(self);
        }
        self.convert_int32_to_double_rf(dest, fp_temp);
        self.assembler.ucomisd_rr(fp_temp, src);
        let p = Jump::new(self.assembler.jp());
        failure_cases.append(p);
        let ne = Jump::new(self.assembler.jne());
        failure_cases.append(ne);
    }

    pub fn branch_double_non_zero_ff(&mut self, reg: F, scratch: F) -> Jump {
        self.move_zero_to_double_f(scratch);
        self.branch_double_ff(DoubleCondition::DoubleNotEqualAndOrdered, reg, scratch)
    }

    pub fn branch_double_zero_or_nan_ff(&mut self, reg: F, scratch: F) -> Jump {
        self.move_zero_to_double_f(scratch);
        self.branch_double_ff(DoubleCondition::DoubleEqualOrUnordered, reg, scratch)
    }

    fn ucomisd(&mut self, a: F, b: F) {
        if self.supports_avx() {
            self.assembler.vucomisd_rr(a, b);
        } else {
            self.assembler.ucomisd_rr(a, b);
        }
    }

    fn ucomiss(&mut self, a: F, b: F) {
        if self.supports_avx() {
            self.assembler.vucomiss_rr(a, b);
        } else {
            self.assembler.ucomiss_rr(a, b);
        }
    }

    fn fp_compare(&mut self, cond: DoubleCondition, left: F, right: F, double: bool) {
        let (a, b) = if cond.0 & DoubleConditionBitInvert != 0 { (left, right) } else { (right, left) };
        if double {
            self.ucomisd(a, b);
        } else {
            self.ucomiss(a, b);
        }
    }

    pub(crate) fn jump_after_floating_point_compare(&mut self, cond: DoubleCondition, left: F, right: F) -> Jump {
        if cond == DoubleCondition::DoubleEqualAndOrdered {
            if left == right {
                return Jump::new(self.assembler.jnp());
            }
            let is_unordered = Jump::new(self.assembler.jp());
            let result = Jump::new(self.assembler.je());
            is_unordered.link(self);
            return result;
        }
        if cond == DoubleCondition::DoubleNotEqualOrUnordered {
            if left == right {
                return Jump::new(self.assembler.jp());
            }
            let is_unordered = Jump::new(self.assembler.jp());
            let is_equal = Jump::new(self.assembler.je());
            is_unordered.link(self);
            let result = self.jump();
            is_equal.link(self);
            return result;
        }
        debug_assert!(cond.0 & super::macro_assembler::DoubleConditionBitSpecial == 0);
        Jump::new(self.assembler.j_cc(Condition::from_u8(cond.0 & !DoubleConditionBits)))
    }

    pub fn branch_double_ff(&mut self, cond: DoubleCondition, left: F, right: F) -> Jump {
        self.fp_compare(cond, left, right, true);
        self.jump_after_floating_point_compare(cond, left, right)
    }

    pub fn branch_float_ff(&mut self, cond: DoubleCondition, left: F, right: F) -> Jump {
        self.fp_compare(cond, left, right, false);
        self.jump_after_floating_point_compare(cond, left, right)
    }

    pub fn branch_double_with_zero(&mut self, cond: DoubleCondition, left: F) -> Jump {
        self.move_zero_to_double_f(Self::FP_TEMP_REGISTER);
        self.branch_double_ff(cond, left, Self::FP_TEMP_REGISTER)
    }

    pub fn branch_float_with_zero(&mut self, cond: DoubleCondition, left: F) -> Jump {
        self.move_zero_to_float_f(Self::FP_TEMP_REGISTER);
        self.branch_float_ff(cond, left, Self::FP_TEMP_REGISTER)
    }

    pub(crate) fn floating_point_compare_set(&mut self, cond: DoubleCondition, left: F, right: F, dest: R) {
        if cond == DoubleCondition::DoubleEqualAndOrdered {
            if left == right {
                self.assembler.setnp_r(dest);
                self.assembler.movzbl_rr(dest, dest);
                return;
            }
            let is_unordered = Jump::new(self.assembler.jp());
            self.set32(Condition::E, dest);
            let done = self.jump();
            is_unordered.link(self);
            self.move_ir(TrustedImm32(0), dest);
            done.link(self);
            return;
        }
        if cond == DoubleCondition::DoubleNotEqualOrUnordered {
            if left == right {
                self.assembler.setp_r(dest);
                self.assembler.movzbl_rr(dest, dest);
                return;
            }
            let is_unordered = Jump::new(self.assembler.jp());
            self.set32(Condition::NE, dest);
            let done = self.jump();
            is_unordered.link(self);
            self.move_ir(TrustedImm32(1), dest);
            done.link(self);
            return;
        }
        self.set32(Condition::from_u8(cond.0 & !DoubleConditionBits), dest);
    }

    pub fn compare_double_ffr(&mut self, cond: DoubleCondition, left: F, right: F, dest: R) {
        self.fp_compare(cond, left, right, true);
        self.floating_point_compare_set(cond, left, right, dest);
    }

    pub fn compare_float_ffr(&mut self, cond: DoubleCondition, left: F, right: F, dest: R) {
        self.fp_compare(cond, left, right, false);
        self.floating_point_compare_set(cond, left, right, dest);
    }

    pub fn compare_double_with_zero(&mut self, cond: DoubleCondition, left: F, dest: R) {
        self.move_zero_to_double_f(Self::FP_TEMP_REGISTER);
        self.compare_double_ffr(cond, left, Self::FP_TEMP_REGISTER, dest);
    }

    pub fn compare_float_with_zero(&mut self, cond: DoubleCondition, left: F, dest: R) {
        self.move_zero_to_float_f(Self::FP_TEMP_REGISTER);
        self.compare_float_ffr(cond, left, Self::FP_TEMP_REGISTER, dest);
    }

    fn move_conditionally_after_floating_point_compare(&mut self, cond: DoubleCondition, left: F, right: F, src: R, dest: R) {
        if cond == DoubleCondition::DoubleEqualAndOrdered {
            if left == right {
                self.assembler.cmovnpq_rr(src, dest);
                return;
            }
            let is_unordered = Jump::new(self.assembler.jp());
            self.assembler.cmoveq_rr(src, dest);
            is_unordered.link(self);
            return;
        }
        if cond == DoubleCondition::DoubleNotEqualOrUnordered {
            if left == right {
                self.assembler.cmovpq_rr(src, dest);
                return;
            }
            self.assembler.cmovpq_rr(src, dest);
            self.assembler.cmovneq_rr(src, dest);
            return;
        }
        self.cmov(Condition::from_u8(cond.0 & !DoubleConditionBits), src, dest);
    }

    pub fn move_conditionally_double_ffrr(&mut self, cond: DoubleCondition, left: F, right: F, src: R, dest: R) {
        self.fp_compare(cond, left, right, true);
        self.move_conditionally_after_floating_point_compare(cond, left, right, src, dest);
    }

    pub fn move_conditionally_double_ffrrr(&mut self, cond: DoubleCondition, left: F, right: F, then_case: R, else_case: R, dest: R) {
        if then_case != dest && else_case != dest {
            self.move_rr(else_case, dest);
        }
        let mut src = then_case;
        let mut c = cond;
        if then_case == dest {
            src = else_case;
            c = Self::invert_double(cond);
        }
        self.fp_compare(c, left, right, true);
        self.move_conditionally_after_floating_point_compare(c, left, right, src, dest);
    }

    pub fn move_conditionally_float_ffrr(&mut self, cond: DoubleCondition, left: F, right: F, src: R, dest: R) {
        self.fp_compare(cond, left, right, false);
        self.move_conditionally_after_floating_point_compare(cond, left, right, src, dest);
    }

    pub fn move_conditionally_float_ffrrr(&mut self, cond: DoubleCondition, left: F, right: F, then_case: R, else_case: R, dest: R) {
        if then_case != dest && else_case != dest {
            self.move_rr(else_case, dest);
        }
        let mut src = then_case;
        let mut c = cond;
        if then_case == dest {
            src = else_case;
            c = Self::invert_double(cond);
        }
        self.fp_compare(c, left, right, false);
        self.move_conditionally_after_floating_point_compare(c, left, right, src, dest);
    }

    pub fn move_conditionally_double_with_zero_frr(&mut self, cond: DoubleCondition, left: F, src: R, dest: R) {
        self.move_zero_to_double_f(Self::FP_TEMP_REGISTER);
        self.move_conditionally_double_ffrr(cond, left, Self::FP_TEMP_REGISTER, src, dest);
    }

    pub(crate) fn select_double_with_branch(&mut self, branch: impl FnOnce(&mut Self, bool) -> Jump, then_case: F, else_case: F, dest: F) {
        if else_case == dest {
            let false_case = branch(self, true);
            self.move_double_ff(then_case, dest);
            false_case.link(self);
        } else if then_case == dest {
            let true_case = branch(self, false);
            self.move_double_ff(else_case, dest);
            true_case.link(self);
        } else {
            let true_case = branch(self, false);
            self.move_double_ff(else_case, dest);
            let false_case = self.jump();
            true_case.link(self);
            self.move_double_ff(then_case, dest);
            false_case.link(self);
        }
    }

    pub fn move_double_conditionally32_rrfff(&mut self, cond: RelationalCondition, left: R, right: R, then_case: F, else_case: F, dest: F) {
        self.select_double_with_branch(
            |s, inverted| s.branch32_rr(if inverted { Self::invert(cond) } else { cond }, left, right),
            then_case,
            else_case,
            dest,
        );
    }

    pub fn move_double_conditionally64_rrfff(&mut self, cond: RelationalCondition, left: R, right: R, then_case: F, else_case: F, dest: F) {
        self.select_double_with_branch(
            |s, inverted| s.branch64_rr(if inverted { Self::invert(cond) } else { cond }, left, right),
            then_case,
            else_case,
            dest,
        );
    }

    pub fn move_double_conditionally_test32_rrfff(&mut self, cond: ResultCondition, left: R, right: R, then_case: F, else_case: F, dest: F) {
        self.select_double_with_branch(
            |s, inverted| s.branch_test32_rr(if inverted { Self::invert_result(cond) } else { cond }, left, right),
            then_case,
            else_case,
            dest,
        );
    }

    pub fn move_double_conditionally_test64_rrfff(&mut self, cond: ResultCondition, left: R, right: R, then_case: F, else_case: F, dest: F) {
        self.select_double_with_branch(
            |s, inverted| s.branch_test64_rr(if inverted { Self::invert_result(cond) } else { cond }, left, right),
            then_case,
            else_case,
            dest,
        );
    }

    pub fn move_double_conditionally_double_fffff(&mut self, cond: DoubleCondition, left: F, right: F, then_case: F, else_case: F, dest: F) {
        self.select_double_with_branch(
            |s, inverted| s.branch_double_ff(if inverted { Self::invert_double(cond) } else { cond }, left, right),
            then_case,
            else_case,
            dest,
        );
    }

    pub fn move_double_conditionally_float_fffff(&mut self, cond: DoubleCondition, left: F, right: F, then_case: F, else_case: F, dest: F) {
        self.select_double_with_branch(
            |s, inverted| s.branch_float_ff(if inverted { Self::invert_double(cond) } else { cond }, left, right),
            then_case,
            else_case,
            dest,
        );
    }
}

macro_rules! atomic_width {
    ($w:literal, $cas:ident, $cas_b:ident, $lock_add_i:ident, $lock_add_i_b:ident, $lock_add_r:ident, $lock_add_r_b:ident,
     $lock_sub_i:ident, $lock_sub_i_b:ident, $lock_sub_r:ident, $lock_sub_r_b:ident,
     $lock_and_i:ident, $lock_and_i_b:ident, $lock_and_r:ident, $lock_and_r_b:ident,
     $lock_or_i:ident, $lock_or_i_b:ident, $lock_or_r:ident, $lock_or_r_b:ident,
     $lock_xor_i:ident, $lock_xor_i_b:ident, $lock_xor_r:ident, $lock_xor_r_b:ident,
     $xadd:ident, $xadd_b:ident, $xchg:ident, $xchg_b:ident, $neg_m:ident, $not_m:ident,
     $strong_cas_m:ident, $strong_cas_b:ident, $strong_cas_status_m:ident, $strong_cas_status_b:ident,
     $branch_cas_m:ident, $branch_cas_b:ident,
     $atomic_add_im:ident, $atomic_add_ib:ident, $atomic_add_rm:ident, $atomic_add_rb:ident,
     $atomic_sub_im:ident, $atomic_sub_ib:ident, $atomic_sub_rm:ident, $atomic_sub_rb:ident,
     $atomic_and_im:ident, $atomic_and_ib:ident, $atomic_and_rm:ident, $atomic_and_rb:ident,
     $atomic_or_im:ident, $atomic_or_ib:ident, $atomic_or_rm:ident, $atomic_or_rb:ident,
     $atomic_xor_im:ident, $atomic_xor_ib:ident, $atomic_xor_rm:ident, $atomic_xor_rb:ident,
     $atomic_neg_m:ident, $atomic_not_m:ident,
     $atomic_xchg_add_rm:ident, $atomic_xchg_add_rb:ident, $atomic_xchg_rm:ident, $atomic_xchg_rb:ident) => {
        impl MacroAssemblerX86_64 {
            fn $cas(&mut self, new_value: R, address: Mem) {
                self.assembler.lock();
                match address {
                    Mem::A(a) => self.assembler.$cas(new_value, a.offset, a.base),
                    Mem::B(b) => self.assembler.$cas_b(new_value, b.offset, b.base, b.index, b.scale as i32),
                }
            }

            pub fn $strong_cas_m(&mut self, expected_and_result: R, new_value: R, address: Address) {
                self.atomic_strong_cas_impl(expected_and_result, Mem::A(address), |s, a| s.$cas(new_value, a), new_value);
            }

            pub fn $strong_cas_b(&mut self, expected_and_result: R, new_value: R, address: BaseIndex) {
                self.atomic_strong_cas_impl(expected_and_result, Mem::B(address), |s, a| s.$cas(new_value, a), new_value);
            }

            pub fn $strong_cas_status_m(&mut self, cond: StatusCondition, expected_and_result: R, new_value: R, address: Address, result: R) {
                self.atomic_strong_cas_impl(expected_and_result, Mem::A(address), |s, a| s.$cas(new_value, a), new_value);
                self.set32(Self::x86_status_condition(cond), result);
            }

            pub fn $strong_cas_status_b(&mut self, cond: StatusCondition, expected_and_result: R, new_value: R, address: BaseIndex, result: R) {
                self.atomic_strong_cas_impl(expected_and_result, Mem::B(address), |s, a| s.$cas(new_value, a), new_value);
                self.set32(Self::x86_status_condition(cond), result);
            }

            pub fn $branch_cas_m(&mut self, cond: StatusCondition, expected_and_clobbered: R, new_value: R, address: Address) -> Jump {
                self.atomic_strong_cas_impl(expected_and_clobbered, Mem::A(address), |s, a| s.$cas(new_value, a), new_value);
                self.branch_atomic_strong_cas_after(cond)
            }

            pub fn $branch_cas_b(&mut self, cond: StatusCondition, expected_and_clobbered: R, new_value: R, address: BaseIndex) -> Jump {
                self.atomic_strong_cas_impl(expected_and_clobbered, Mem::B(address), |s, a| s.$cas(new_value, a), new_value);
                self.branch_atomic_strong_cas_after(cond)
            }

            pub fn $atomic_add_im(&mut self, imm: TrustedImm32, address: Address) {
                self.assembler.lock();
                self.assembler.$lock_add_i(imm.0, address.offset, address.base);
            }

            pub fn $atomic_add_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$lock_add_i_b(imm.0, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_add_rm(&mut self, src: R, address: Address) {
                self.assembler.lock();
                self.assembler.$lock_add_r(src, address.offset, address.base);
            }

            pub fn $atomic_add_rb(&mut self, src: R, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$lock_add_r_b(src, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_sub_im(&mut self, imm: TrustedImm32, address: Address) {
                self.assembler.lock();
                self.assembler.$lock_sub_i(imm.0, address.offset, address.base);
            }

            pub fn $atomic_sub_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$lock_sub_i_b(imm.0, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_sub_rm(&mut self, src: R, address: Address) {
                self.assembler.lock();
                self.assembler.$lock_sub_r(src, address.offset, address.base);
            }

            pub fn $atomic_sub_rb(&mut self, src: R, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$lock_sub_r_b(src, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_and_im(&mut self, imm: TrustedImm32, address: Address) {
                self.assembler.lock();
                self.assembler.$lock_and_i(imm.0, address.offset, address.base);
            }

            pub fn $atomic_and_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$lock_and_i_b(imm.0, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_and_rm(&mut self, src: R, address: Address) {
                self.assembler.lock();
                self.assembler.$lock_and_r(src, address.offset, address.base);
            }

            pub fn $atomic_and_rb(&mut self, src: R, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$lock_and_r_b(src, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_or_im(&mut self, imm: TrustedImm32, address: Address) {
                self.assembler.lock();
                self.assembler.$lock_or_i(imm.0, address.offset, address.base);
            }

            pub fn $atomic_or_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$lock_or_i_b(imm.0, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_or_rm(&mut self, src: R, address: Address) {
                self.assembler.lock();
                self.assembler.$lock_or_r(src, address.offset, address.base);
            }

            pub fn $atomic_or_rb(&mut self, src: R, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$lock_or_r_b(src, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_xor_im(&mut self, imm: TrustedImm32, address: Address) {
                self.assembler.lock();
                self.assembler.$lock_xor_i(imm.0, address.offset, address.base);
            }

            pub fn $atomic_xor_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$lock_xor_i_b(imm.0, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_xor_rm(&mut self, src: R, address: Address) {
                self.assembler.lock();
                self.assembler.$lock_xor_r(src, address.offset, address.base);
            }

            pub fn $atomic_xor_rb(&mut self, src: R, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$lock_xor_r_b(src, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_neg_m(&mut self, address: Address) {
                self.assembler.lock();
                self.assembler.$neg_m(address.offset, address.base);
            }

            pub fn $atomic_not_m(&mut self, address: Address) {
                self.assembler.lock();
                self.assembler.$not_m(address.offset, address.base);
            }

            pub fn $atomic_xchg_add_rm(&mut self, reg: R, address: Address) {
                self.assembler.lock();
                self.assembler.$xadd(reg, address.offset, address.base);
            }

            pub fn $atomic_xchg_add_rb(&mut self, reg: R, address: BaseIndex) {
                self.assembler.lock();
                self.assembler.$xadd_b(reg, address.offset, address.base, address.index, address.scale as i32);
            }

            pub fn $atomic_xchg_rm(&mut self, reg: R, address: Address) {
                self.assembler.$xchg(reg, address.offset, address.base);
            }

            pub fn $atomic_xchg_rb(&mut self, reg: R, address: BaseIndex) {
                self.assembler.$xchg_b(reg, address.offset, address.base, address.index, address.scale as i32);
            }
        }
    };
}

atomic_width!(8, cmpxchgb_rm, cmpxchgb_rm_bi, addb_im, addb_im_bi, addb_rm, addb_rm_bi,
    subb_im, subb_im_bi, subb_rm, subb_rm_bi, andb_im, andb_im_bi, andb_rm, andb_rm_bi,
    orb_im, orb_im_bi, orb_rm, orb_rm_bi, xorb_im, xorb_im_bi, xorb_rm, xorb_rm_bi,
    xaddb_rm, xaddb_rm_bi, xchgb_rm, xchgb_rm_bi, negb_m, notb_m,
    atomic_strong_cas8_rrm, atomic_strong_cas8_rrb, atomic_strong_cas8_status_rrmr, atomic_strong_cas8_status_rrbr,
    branch_atomic_strong_cas8_rrm, branch_atomic_strong_cas8_rrb,
    atomic_add8_im, atomic_add8_ib, atomic_add8_rm, atomic_add8_rb,
    atomic_sub8_im, atomic_sub8_ib, atomic_sub8_rm, atomic_sub8_rb,
    atomic_and8_im, atomic_and8_ib, atomic_and8_rm, atomic_and8_rb,
    atomic_or8_im, atomic_or8_ib, atomic_or8_rm, atomic_or8_rb,
    atomic_xor8_im, atomic_xor8_ib, atomic_xor8_rm, atomic_xor8_rb,
    atomic_neg8_m, atomic_not8_m, atomic_xchg_add8_rm, atomic_xchg_add8_rb, atomic_xchg8_rm, atomic_xchg8_rb);
atomic_width!(16, cmpxchgw_rm, cmpxchgw_rm_bi, addw_im, addw_im_bi, addw_rm, addw_rm_bi,
    subw_im, subw_im_bi, subw_rm, subw_rm_bi, andw_im, andw_im_bi, andw_rm, andw_rm_bi,
    orw_im, orw_im_bi, orw_rm, orw_rm_bi, xorw_im, xorw_im_bi, xorw_rm, xorw_rm_bi,
    xaddw_rm, xaddw_rm_bi, xchgw_rm, xchgw_rm_bi, negw_m, notw_m,
    atomic_strong_cas16_rrm, atomic_strong_cas16_rrb, atomic_strong_cas16_status_rrmr, atomic_strong_cas16_status_rrbr,
    branch_atomic_strong_cas16_rrm, branch_atomic_strong_cas16_rrb,
    atomic_add16_im, atomic_add16_ib, atomic_add16_rm, atomic_add16_rb,
    atomic_sub16_im, atomic_sub16_ib, atomic_sub16_rm, atomic_sub16_rb,
    atomic_and16_im, atomic_and16_ib, atomic_and16_rm, atomic_and16_rb,
    atomic_or16_im, atomic_or16_ib, atomic_or16_rm, atomic_or16_rb,
    atomic_xor16_im, atomic_xor16_ib, atomic_xor16_rm, atomic_xor16_rb,
    atomic_neg16_m, atomic_not16_m, atomic_xchg_add16_rm, atomic_xchg_add16_rb, atomic_xchg16_rm, atomic_xchg16_rb);
atomic_width!(32, cmpxchgl_rm, cmpxchgl_rm_bi, addl_im, addl_im_bi, addl_rm, addl_rm_bi,
    subl_im, subl_im_bi, subl_rm, subl_rm_bi, andl_im, andl_im_bi, andl_rm, andl_rm_bi,
    orl_im, orl_im_bi, orl_rm, orl_rm_bi, xorl_im, xorl_im_bi, xorl_rm, xorl_rm_bi,
    xaddl_rm, xaddl_rm_bi, xchgl_rm, xchgl_rm_bi, negl_m, notl_m,
    atomic_strong_cas32_rrm, atomic_strong_cas32_rrb, atomic_strong_cas32_status_rrmr, atomic_strong_cas32_status_rrbr,
    branch_atomic_strong_cas32_rrm, branch_atomic_strong_cas32_rrb,
    atomic_add32_im, atomic_add32_ib, atomic_add32_rm, atomic_add32_rb,
    atomic_sub32_im, atomic_sub32_ib, atomic_sub32_rm, atomic_sub32_rb,
    atomic_and32_im, atomic_and32_ib, atomic_and32_rm, atomic_and32_rb,
    atomic_or32_im, atomic_or32_ib, atomic_or32_rm, atomic_or32_rb,
    atomic_xor32_im, atomic_xor32_ib, atomic_xor32_rm, atomic_xor32_rb,
    atomic_neg32_m, atomic_not32_m, atomic_xchg_add32_rm, atomic_xchg_add32_rb, atomic_xchg32_rm, atomic_xchg32_rb);
atomic_width!(64, cmpxchgq_rm, cmpxchgq_rm_bi, addq_im, addq_im_bi, addq_rm, addq_rm_bi,
    subq_im, subq_im_bi, subq_rm, subq_rm_bi, andq_im, andq_im_bi, andq_rm, andq_rm_bi,
    orq_im, orq_im_bi, orq_rm, orq_rm_bi, xorq_im, xorq_im_bi, xorq_rm, xorq_rm_bi,
    xaddq_rm, xaddq_rm_bi, xchgq_rm, xchgq_rm_bi, negq_m, notq_m,
    atomic_strong_cas64_rrm, atomic_strong_cas64_rrb, atomic_strong_cas64_status_rrmr, atomic_strong_cas64_status_rrbr,
    branch_atomic_strong_cas64_rrm, branch_atomic_strong_cas64_rrb,
    atomic_add64_im, atomic_add64_ib, atomic_add64_rm, atomic_add64_rb,
    atomic_sub64_im, atomic_sub64_ib, atomic_sub64_rm, atomic_sub64_rb,
    atomic_and64_im, atomic_and64_ib, atomic_and64_rm, atomic_and64_rb,
    atomic_or64_im, atomic_or64_ib, atomic_or64_rm, atomic_or64_rb,
    atomic_xor64_im, atomic_xor64_ib, atomic_xor64_rm, atomic_xor64_rb,
    atomic_neg64_m, atomic_not64_m, atomic_xchg_add64_rm, atomic_xchg_add64_rb, atomic_xchg64_rm, atomic_xchg64_rb);

impl MacroAssemblerX86_64 {
    fn atomic_strong_cas_impl(&mut self, expected_and_result: R, address: Mem, func: impl FnOnce(&mut Self, Mem), _new_value: R) {
        let address = address.with_swapped_register(R::Eax, expected_and_result);
        self.swap_rr(expected_and_result, R::Eax);
        func(self, address);
        self.swap_rr(expected_and_result, R::Eax);
    }

    pub fn atomic_load32_mr(&mut self, address: Address, dest: R) {
        self.load32_mr(address, dest);
    }

    pub fn atomic_load64_mr(&mut self, address: Address, dest: R) {
        self.load64_mr(address, dest);
    }

    pub fn xchg8_rm(&mut self, reg: R, address: Address) {
        self.assembler.xchgb_rm(reg, address.offset, address.base);
    }

    pub fn xchg16_rm(&mut self, reg: R, address: Address) {
        self.assembler.xchgw_rm(reg, address.offset, address.base);
    }

    pub fn xchg32_rm(&mut self, reg: R, address: Address) {
        self.assembler.xchgl_rm(reg, address.offset, address.base);
    }

    pub fn xchg64_rm(&mut self, reg: R, address: Address) {
        self.assembler.xchgq_rm(reg, address.offset, address.base);
    }

    pub fn atomic_weak_cas32_status_rrmr(&mut self, cond: StatusCondition, expected_and_clobbered: R, new_value: R, address: Address, result: R) {
        self.atomic_strong_cas32_status_rrmr(cond, expected_and_clobbered, new_value, address, result);
    }

    pub fn atomic_weak_cas64_status_rrmr(&mut self, cond: StatusCondition, expected_and_clobbered: R, new_value: R, address: Address, result: R) {
        self.atomic_strong_cas64_status_rrmr(cond, expected_and_clobbered, new_value, address, result);
    }

    pub fn branch_atomic_weak_cas32_rrm(&mut self, cond: StatusCondition, expected_and_clobbered: R, new_value: R, address: Address) -> Jump {
        self.branch_atomic_strong_cas32_rrm(cond, expected_and_clobbered, new_value, address)
    }

    pub fn branch_atomic_weak_cas64_rrm(&mut self, cond: StatusCondition, expected_and_clobbered: R, new_value: R, address: Address) -> Jump {
        self.branch_atomic_strong_cas64_rrm(cond, expected_and_clobbered, new_value, address)
    }

    pub fn atomic_relaxed_weak_cas32_status_rrmr(&mut self, cond: StatusCondition, expected_and_clobbered: R, new_value: R, address: Address, result: R) {
        self.atomic_strong_cas32_status_rrmr(cond, expected_and_clobbered, new_value, address, result);
    }

    pub fn atomic_relaxed_weak_cas64_status_rrmr(&mut self, cond: StatusCondition, expected_and_clobbered: R, new_value: R, address: Address, result: R) {
        self.atomic_strong_cas64_status_rrmr(cond, expected_and_clobbered, new_value, address, result);
    }
}
