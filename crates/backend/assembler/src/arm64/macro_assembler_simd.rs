// Ported from JavaScriptCore assembler/MacroAssemblerARM64.h, BSD-2-Clause, Copyright Apple Inc.
use super::macro_assembler::{Address, DoubleCondition, MacroAssemblerARM64, RelationalCondition};
use super::registers::{FPRegisterID, RegisterID};
use crate::abstract_masm::TrustedImm32;
use crate::simd::{
    element_byte_size, narrowed_lane, scalar_type_is_floating_point, scalar_type_is_integral, SIMDInfo, SIMDLane,
    SIMDSignMode,
};

type R = RegisterID;
type F = FPRegisterID;

impl MacroAssemblerARM64 {
    pub fn vector_replace_lane_irf(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: R, dest: F) {
        self.assembler.ins(dest, src, simd_lane, lane.0 as u32);
    }

    pub fn vector_replace_lane_iff(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: F, dest: F) {
        self.assembler.ins_fp(dest, src, simd_lane, lane.0 as u32);
    }

    pub fn vector_replace_lane_int8_irf(&mut self, lane: TrustedImm32, src: R, dest: F) {
        self.vector_replace_lane_irf(SIMDLane::I8x16, lane, src, dest);
    }

    pub fn vector_replace_lane_int16_irf(&mut self, lane: TrustedImm32, src: R, dest: F) {
        self.vector_replace_lane_irf(SIMDLane::I16x8, lane, src, dest);
    }

    pub fn vector_replace_lane_int32_irf(&mut self, lane: TrustedImm32, src: R, dest: F) {
        self.vector_replace_lane_irf(SIMDLane::I32x4, lane, src, dest);
    }

    pub fn vector_replace_lane_int64_irf(&mut self, lane: TrustedImm32, src: R, dest: F) {
        self.vector_replace_lane_irf(SIMDLane::I64x2, lane, src, dest);
    }

    pub fn vector_replace_lane_float32_iff(&mut self, lane: TrustedImm32, src: F, dest: F) {
        self.vector_replace_lane_iff(SIMDLane::F32x4, lane, src, dest);
    }

    pub fn vector_replace_lane_float64_iff(&mut self, lane: TrustedImm32, src: F, dest: F) {
        self.vector_replace_lane_iff(SIMDLane::F64x2, lane, src, dest);
    }

    pub fn vector_extract_lane_ifr(
        &mut self,
        simd_lane: SIMDLane,
        sign_mode: SIMDSignMode,
        lane: TrustedImm32,
        src: F,
        dest: R,
    ) {
        if sign_mode == SIMDSignMode::Signed {
            self.assembler.smov(dest, src, simd_lane, lane.0 as u32);
        } else {
            self.assembler.umov(dest, src, simd_lane, lane.0 as u32);
        }
    }

    pub fn vector_extract_lane_iff(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: F, dest: F) {
        if lane.0 == 0 {
            if src != dest {
                self.move_double_ff(src, dest);
            }
            return;
        }
        self.assembler.dup_element(dest, src, simd_lane, lane.0 as u32);
    }

    pub fn vector_extract_lane_int8_ifr(&mut self, sign_mode: SIMDSignMode, lane: TrustedImm32, src: F, dest: R) {
        self.vector_extract_lane_ifr(SIMDLane::I8x16, sign_mode, lane, src, dest);
    }

    pub fn vector_extract_lane_int16_ifr(&mut self, sign_mode: SIMDSignMode, lane: TrustedImm32, src: F, dest: R) {
        self.vector_extract_lane_ifr(SIMDLane::I16x8, sign_mode, lane, src, dest);
    }

    pub fn vector_extract_lane_int32_ifr(&mut self, lane: TrustedImm32, src: F, dest: R) {
        self.vector_extract_lane_ifr(SIMDLane::I32x4, SIMDSignMode::None, lane, src, dest);
    }

    pub fn vector_extract_lane_int64_ifr(&mut self, lane: TrustedImm32, src: F, dest: R) {
        self.vector_extract_lane_ifr(SIMDLane::I64x2, SIMDSignMode::None, lane, src, dest);
    }

    pub fn vector_extract_lane_float32_iff(&mut self, lane: TrustedImm32, src: F, dest: F) {
        self.vector_extract_lane_iff(SIMDLane::F32x4, lane, src, dest);
    }

    pub fn vector_extract_lane_float64_iff(&mut self, lane: TrustedImm32, src: F, dest: F) {
        self.vector_extract_lane_iff(SIMDLane::F64x2, lane, src, dest);
    }

    pub fn vector_dup_element_iff(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: F, dest: F) {
        self.assembler.dup_element(dest, src, simd_lane, lane.0 as u32);
    }

    pub fn compare_floating_point_vector_fff(
        &mut self,
        cond: DoubleCondition,
        simd_info: SIMDInfo,
        left: F,
        right: F,
        dest: F,
    ) {
        assert!(scalar_type_is_floating_point(simd_info.lane));
        let lane = simd_info.lane;
        match cond {
            DoubleCondition::DoubleEqualAndOrdered => self.assembler.fcmeq(dest, left, right, lane),
            DoubleCondition::DoubleNotEqualOrUnordered => {
                self.assembler.fcmeq(dest, left, right, lane);
                self.assembler.vector_not(dest, dest);
            }
            DoubleCondition::DoubleGreaterThanAndOrdered => self.assembler.fcmgt(dest, left, right, lane),
            DoubleCondition::DoubleGreaterThanOrEqualAndOrdered => self.assembler.fcmge(dest, left, right, lane),
            DoubleCondition::DoubleLessThanAndOrdered => self.assembler.fcmgt(dest, right, left, lane),
            DoubleCondition::DoubleLessThanOrEqualAndOrdered => self.assembler.fcmge(dest, right, left, lane),
            _ => panic!("unsupported vector floating point comparison"),
        }
    }

    pub fn compare_integer_vector_fff(
        &mut self,
        cond: RelationalCondition,
        simd_info: SIMDInfo,
        left: F,
        right: F,
        dest: F,
    ) {
        assert!(scalar_type_is_integral(simd_info.lane));
        let lane = simd_info.lane;
        match cond {
            RelationalCondition::Equal => self.assembler.cmeq(dest, left, right, lane),
            RelationalCondition::NotEqual => {
                self.assembler.cmeq(dest, left, right, lane);
                self.assembler.vector_not(dest, dest);
            }
            RelationalCondition::Above => self.assembler.cmhi(dest, left, right, lane),
            RelationalCondition::AboveOrEqual => self.assembler.cmhs(dest, left, right, lane),
            RelationalCondition::Below => self.assembler.cmhi(dest, right, left, lane),
            RelationalCondition::BelowOrEqual => self.assembler.cmhs(dest, right, left, lane),
            RelationalCondition::GreaterThan => self.assembler.cmgt(dest, left, right, lane),
            RelationalCondition::GreaterThanOrEqual => self.assembler.cmge(dest, left, right, lane),
            RelationalCondition::LessThan => self.assembler.cmgt(dest, right, left, lane),
            RelationalCondition::LessThanOrEqual => self.assembler.cmge(dest, right, left, lane),
            _ => panic!("unsupported vector integer comparison"),
        }
    }

    pub fn compare_integer_vector_with_zero_ff(
        &mut self,
        cond: RelationalCondition,
        simd_info: SIMDInfo,
        vector: F,
        dest: F,
    ) {
        assert!(scalar_type_is_integral(simd_info.lane));
        match cond {
            RelationalCondition::Equal => self.assembler.cmeqz(dest, vector, simd_info.lane),
            RelationalCondition::NotEqual => {
                self.assembler.cmeqz(dest, vector, simd_info.lane);
                self.assembler.vector_not(dest, dest);
            }
            _ => panic!("unsupported vector comparison with zero"),
        }
    }

    pub fn vector_add_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        if scalar_type_is_floating_point(simd_info.lane) {
            self.assembler.vector_fadd(dest, left, right, simd_info.lane);
        } else {
            self.assembler.vector_add(dest, left, right, simd_info.lane);
        }
    }

    pub fn vector_sub_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        if scalar_type_is_floating_point(simd_info.lane) {
            self.assembler.vector_fsub(dest, left, right, simd_info.lane);
        } else {
            self.assembler.vector_sub(dest, left, right, simd_info.lane);
        }
    }

    pub fn vector_mul_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        if scalar_type_is_floating_point(simd_info.lane) {
            self.assembler.vector_fmul(dest, left, right, simd_info.lane);
        } else {
            self.assembler.vector_mul(dest, left, right, simd_info.lane);
        }
    }

    pub fn vector_mul_by_element_float32_ffif(&mut self, left: F, right: F, lane: TrustedImm32, dest: F) {
        self.assembler.vector_fmul_by_element(dest, left, right, SIMDLane::F32x4, lane.0 as u32);
    }

    pub fn vector_mul_by_element_float64_ffif(&mut self, left: F, right: F, lane: TrustedImm32, dest: F) {
        self.assembler.vector_fmul_by_element(dest, left, right, SIMDLane::F64x2, lane.0 as u32);
    }

    pub fn move_zero_to_vector_f(&mut self, dest: F) {
        self.assembler.movi::<128, 8>(dest, 0);
    }

    pub fn vector_splat_rf(&mut self, lane: SIMDLane, src: R, dest: F) {
        debug_assert!(scalar_type_is_integral(lane));
        self.assembler.dup_general(dest, src, lane);
    }

    pub fn vector_splat_ff(&mut self, lane: SIMDLane, src: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(lane));
        self.assembler.dup_element(dest, src, lane, 0);
    }

    pub fn vector_splat_int8_rf(&mut self, src: R, dest: F) {
        self.vector_splat_rf(SIMDLane::I8x16, src, dest);
    }

    pub fn vector_splat_int16_rf(&mut self, src: R, dest: F) {
        self.vector_splat_rf(SIMDLane::I16x8, src, dest);
    }

    pub fn vector_splat_int32_rf(&mut self, src: R, dest: F) {
        self.vector_splat_rf(SIMDLane::I32x4, src, dest);
    }

    pub fn vector_splat_int64_rf(&mut self, src: R, dest: F) {
        self.vector_splat_rf(SIMDLane::I64x2, src, dest);
    }

    pub fn vector_splat_float32_ff(&mut self, src: F, dest: F) {
        self.vector_splat_ff(SIMDLane::F32x4, src, dest);
    }

    pub fn vector_splat_float64_ff(&mut self, src: F, dest: F) {
        self.vector_splat_ff(SIMDLane::F64x2, src, dest);
    }

    pub fn vector_mul_high_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(!scalar_type_is_floating_point(simd_info.lane));
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.smull2v(dest, left, right, narrowed_lane(simd_info.lane));
        } else {
            self.assembler.umull2v(dest, left, right, narrowed_lane(simd_info.lane));
        }
    }

    pub fn vector_mul_low_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(!scalar_type_is_floating_point(simd_info.lane));
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.smullv(dest, left, right, narrowed_lane(simd_info.lane));
        } else {
            self.assembler.umullv(dest, left, right, narrowed_lane(simd_info.lane));
        }
    }

    pub fn vector_mul_add_low_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, src_dest: F) {
        debug_assert!(!scalar_type_is_floating_point(simd_info.lane));
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.smlalv(src_dest, left, right, narrowed_lane(simd_info.lane));
        } else {
            self.assembler.umlalv(src_dest, left, right, narrowed_lane(simd_info.lane));
        }
    }

    pub fn vector_mul_add_high_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, src_dest: F) {
        debug_assert!(!scalar_type_is_floating_point(simd_info.lane));
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.smlal2v(src_dest, left, right, narrowed_lane(simd_info.lane));
        } else {
            self.assembler.umlal2v(src_dest, left, right, narrowed_lane(simd_info.lane));
        }
    }

    pub fn vector_fused_mul_add_fffff(&mut self, simd_info: SIMDInfo, mul1: F, mul2: F, addend: F, dest: F, scratch: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.move_vector_ff(addend, scratch);
        self.assembler.vector_fmla(scratch, mul1, mul2, simd_info.lane);
        self.move_vector_ff(scratch, dest);
    }

    pub fn vector_fused_neg_mul_add_fffff(&mut self, simd_info: SIMDInfo, mul1: F, mul2: F, addend: F, dest: F, scratch: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.move_vector_ff(addend, scratch);
        self.assembler.vector_fmls(scratch, mul1, mul2, simd_info.lane);
        self.move_vector_ff(scratch, dest);
    }

    pub fn vector_relaxed_min_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.assembler.vector_fmin(dest, left, right, simd_info.lane);
    }

    pub fn vector_relaxed_max_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.assembler.vector_fmax(dest, left, right, simd_info.lane);
    }

    pub fn vector_relaxed_q15_mulr_fff(&mut self, a: F, b: F, dest: F) {
        self.assembler.sqrdmulhv(dest, a, b, SIMDLane::I16x8);
    }

    pub fn vector_relaxed_dot_i8x16_i7x16_ffff(&mut self, a: F, b: F, dest: F, scratch: F) {
        debug_assert!(scratch != dest && scratch != a && scratch != b);
        self.assembler.smullv(scratch, a, b, SIMDLane::I8x16);
        self.assembler.smull2v(dest, a, b, SIMDLane::I8x16);
        self.assembler.addpv(dest, scratch, dest, SIMDLane::I16x8);
    }

    pub fn vector_relaxed_dot_i8x16_i7x16_add_ffffff(&mut self, a: F, b: F, addend: F, dest: F, scratch1: F, scratch2: F) {
        if self.supports_dot_prod() {
            if dest == a || dest == b {
                self.move_vector_ff(dest, scratch1);
                self.move_vector_ff(addend, dest);
                let n = if dest == a { scratch1 } else { a };
                let m = if dest == b { scratch1 } else { b };
                self.assembler.sdotv(dest, n, m);
            } else {
                self.move_vector_ff(addend, dest);
                self.assembler.sdotv(dest, a, b);
            }
        } else {
            debug_assert!(scratch1 != scratch2);
            debug_assert!(scratch1 != a && scratch1 != b && scratch1 != addend && scratch1 != dest);
            debug_assert!(scratch2 != a && scratch2 != b && scratch2 != addend && scratch2 != dest);
            self.assembler.smullv(scratch1, a, b, SIMDLane::I8x16);
            self.assembler.smull2v(scratch2, a, b, SIMDLane::I8x16);
            self.assembler.addpv(scratch1, scratch1, scratch2, SIMDLane::I16x8);
            self.assembler.vector_saddlp(scratch1, scratch1, SIMDLane::I16x8);
            self.assembler.vector_add(dest, scratch1, addend, SIMDLane::I32x4);
        }
    }

    pub fn vector_div_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.assembler.vector_fdiv(dest, left, right, simd_info.lane);
    }

    pub fn vector_max_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        if scalar_type_is_floating_point(simd_info.lane) {
            self.assembler.vector_fmax(dest, left, right, simd_info.lane);
        } else {
            debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
            debug_assert!(simd_info.lane != SIMDLane::I64x2);
            if simd_info.sign_mode == SIMDSignMode::Signed {
                self.assembler.smax(dest, left, right, simd_info.lane);
            } else {
                self.assembler.umax(dest, left, right, simd_info.lane);
            }
        }
    }

    pub fn vector_min_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        if scalar_type_is_floating_point(simd_info.lane) {
            self.assembler.vector_fmin(dest, left, right, simd_info.lane);
        } else {
            debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
            debug_assert!(simd_info.lane != SIMDLane::I64x2);
            if simd_info.sign_mode == SIMDSignMode::Signed {
                self.assembler.smin(dest, left, right, simd_info.lane);
            } else {
                self.assembler.umin(dest, left, right, simd_info.lane);
            }
        }
    }

    pub fn vector_pmin_ffff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F, scratch: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        debug_assert!(left != scratch && right != scratch);
        self.assembler.fcmgt(scratch, left, right, simd_info.lane);
        self.assembler.bsl(scratch, right, left);
        self.move_vector_ff(scratch, dest);
    }

    pub fn vector_pmax_ffff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F, scratch: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        debug_assert!(left != scratch && right != scratch);
        self.assembler.fcmgt(scratch, right, left, simd_info.lane);
        self.assembler.bsl(scratch, right, left);
        self.move_vector_ff(scratch, dest);
    }

    pub fn vector_bitwise_select_fff(&mut self, left: F, right: F, input_bits_and_dest: F) {
        self.assembler.bsl(input_bits_and_dest, left, right);
    }

    pub fn vector_not_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::V128);
        self.assembler.vector_not(dest, input);
    }

    pub fn vector_and_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::V128);
        self.assembler.vand::<128>(dest, left, right);
    }

    pub fn vector_andnot_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::V128);
        self.assembler.vbic::<128>(dest, left, right);
    }

    pub fn vector_or_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::V128);
        self.assembler.vorr::<128>(dest, left, right);
    }

    pub fn vector_xor_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::V128);
        self.assembler.vector_eor(dest, left, right);
    }

    pub fn vector_xor_rotate_right64_ffif(&mut self, a: F, b: F, rotate: TrustedImm32, dest: F) {
        debug_assert!(self.supports_sha3());
        debug_assert!(rotate.0 >= 0 && rotate.0 < 64);
        self.assembler.xar(dest, a, b, rotate.0 as u8);
    }

    pub fn vector_xor3_ffff(&mut self, a: F, b: F, c: F, dest: F) {
        debug_assert!(self.supports_sha3());
        self.assembler.eor3(dest, a, b, c);
    }

    pub fn vector_abs_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        if scalar_type_is_floating_point(simd_info.lane) {
            self.assembler.vector_fabs(dest, input, simd_info.lane);
        } else {
            self.assembler.vector_abs(dest, input, simd_info.lane);
        }
    }

    pub fn vector_neg_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        if scalar_type_is_floating_point(simd_info.lane) {
            self.assembler.vector_fneg(dest, input, simd_info.lane);
        } else {
            self.assembler.vector_neg(dest, input, simd_info.lane);
        }
    }

    pub fn vector_popcnt_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::I8x16);
        self.assembler.vector_cnt(dest, input, simd_info.lane);
    }

    pub fn vector_ceil_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.assembler.vector_frintp(dest, input, simd_info.lane);
    }

    pub fn vector_floor_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.assembler.vector_frintm(dest, input, simd_info.lane);
    }

    pub fn vector_trunc_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.assembler.vector_frintz(dest, input, simd_info.lane);
    }

    pub fn vector_trunc_sat_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.vector_fcvtzs(dest, input, simd_info.lane);
            if simd_info.lane == SIMDLane::F64x2 {
                self.assembler.sqxtn(dest, dest, simd_info.lane);
            }
        } else {
            self.assembler.vector_fcvtzu(dest, input, simd_info.lane);
            if simd_info.lane == SIMDLane::F64x2 {
                self.assembler.uqxtn(dest, dest, simd_info.lane);
            }
        }
    }

    pub fn vector_nearest_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.assembler.vector_frintn(dest, input, simd_info.lane);
    }

    pub fn vector_sqrt_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.assembler.vector_fsqrt(dest, input, simd_info.lane);
    }

    pub fn vector_extend_low_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        debug_assert!(element_byte_size(simd_info.lane) <= 8 && element_byte_size(simd_info.lane) >= 2);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.sxtl(dest, input, simd_info.lane);
        } else {
            self.assembler.uxtl(dest, input, simd_info.lane);
        }
    }

    pub fn vector_extend_high_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        debug_assert!(element_byte_size(simd_info.lane) <= 8 && element_byte_size(simd_info.lane) >= 2);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.sxtl2(dest, input, simd_info.lane);
        } else {
            self.assembler.uxtl2(dest, input, simd_info.lane);
        }
    }

    pub fn vector_promote_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::F32x4);
        self.assembler.fcvtl(dest, input, simd_info.lane);
    }

    pub fn vector_demote_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::F64x2);
        self.assembler.fcvtn(dest, input, simd_info.lane);
    }

    pub fn vector_narrow_ffff(&mut self, simd_info: SIMDInfo, lower: F, upper: F, dest: F, scratch: F) {
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        debug_assert!(scratch != upper);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.sqxtn(scratch, lower, simd_info.lane);
            self.assembler.sqxtn2(scratch, upper, simd_info.lane);
        } else {
            self.assembler.sqxtun(scratch, lower, simd_info.lane);
            self.assembler.sqxtun2(scratch, upper, simd_info.lane);
        }
        self.move_vector_ff(scratch, dest);
    }

    pub fn vector_convert_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        debug_assert!(element_byte_size(simd_info.lane) == 4);
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.vector_scvtf(dest, input, simd_info.lane);
        } else {
            self.assembler.vector_ucvtf(dest, input, simd_info.lane);
        }
    }

    pub fn vector_convert_low_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        debug_assert!(element_byte_size(simd_info.lane) == 4);
        self.vector_extend_low_ff(SIMDInfo { lane: SIMDLane::I64x2, sign_mode: simd_info.sign_mode }, input, dest);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.vector_scvtf(dest, dest, SIMDLane::F64x2);
        } else {
            self.assembler.vector_ucvtf(dest, dest, SIMDLane::F64x2);
        }
    }

    pub fn vector_ushl_fff(&mut self, simd_info: SIMDInfo, input: F, shift: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.ushl(dest, input, shift, simd_info.lane);
    }

    pub fn vector_sshl_fff(&mut self, simd_info: SIMDInfo, input: F, shift: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.sshl(dest, input, shift, simd_info.lane);
    }

    pub fn vector_sshr8_fif(&mut self, simd_info: SIMDInfo, input: F, shift: TrustedImm32, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.sshr_vi(dest, input, shift.0 as u8, simd_info.lane);
    }

    pub fn vector_ushr8_fif(&mut self, simd_info: SIMDInfo, input: F, shift: TrustedImm32, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.ushr_vi(dest, input, shift.0 as u8, simd_info.lane);
    }

    pub fn vector_shl8_fif(&mut self, simd_info: SIMDInfo, input: F, shift: TrustedImm32, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.shl_vi(dest, input, shift.0 as u8, simd_info.lane);
    }

    pub fn vector_horizontal_add_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        assert!(scalar_type_is_integral(simd_info.lane));
        assert!(simd_info.lane != SIMDLane::I64x2);
        self.assembler.addv(dest, input, simd_info.lane);
    }

    pub fn vector_zip_lower_fff(&mut self, simd_info: SIMDInfo, n: F, m: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.zip1(dest, n, m, simd_info.lane);
    }

    pub fn vector_zip_higher_fff(&mut self, simd_info: SIMDInfo, n: F, m: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.zip2(dest, n, m, simd_info.lane);
    }

    pub fn vector_unzip_even_fff(&mut self, simd_info: SIMDInfo, n: F, m: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.uzip1(dest, n, m, simd_info.lane);
    }

    pub fn vector_unzip_odd_fff(&mut self, simd_info: SIMDInfo, n: F, m: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.uzip2(dest, n, m, simd_info.lane);
    }

    pub fn vector_transpose_even_fff(&mut self, simd_info: SIMDInfo, n: F, m: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.trn1(dest, n, m, simd_info.lane);
    }

    pub fn vector_transpose_odd_fff(&mut self, simd_info: SIMDInfo, n: F, m: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        self.assembler.trn2(dest, n, m, simd_info.lane);
    }

    pub fn vector_reverse_iff(&mut self, simd_info: SIMDInfo, group_size: TrustedImm32, input: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        debug_assert!(element_byte_size(simd_info.lane) < group_size.0 as u32);
        match group_size.0 {
            2 => self.assembler.rev16_fp(dest, input, simd_info.lane),
            4 => self.assembler.rev32_fp(dest, input, simd_info.lane),
            8 => self.assembler.rev64(dest, input, simd_info.lane),
            _ => unreachable!(),
        }
    }

    pub fn reverse_bits64_rr(&mut self, src: R, dest: R) {
        self.assembler.rbit::<64>(dest, src);
    }

    pub fn reverse_bits32_rr(&mut self, src: R, dest: R) {
        self.assembler.rbit::<32>(dest, src);
    }

    pub fn vector_extract_pair_iff(&mut self, simd_info: SIMDInfo, first_lane: TrustedImm32, n: F, m: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::I8x16);
        self.assembler.ext(dest, n, m, first_lane.0 as u8, simd_info.lane);
    }

    pub fn vector_add_sat_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.sqadd(dest, left, right, simd_info.lane);
        } else {
            self.assembler.uqadd(dest, left, right, simd_info.lane);
        }
    }

    pub fn vector_sub_sat_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.sqsub(dest, left, right, simd_info.lane);
        } else {
            self.assembler.uqsub(dest, left, right, simd_info.lane);
        }
    }

    pub fn vector_load8_splat_mf(&mut self, address: Address, dest: F) {
        let base = self.extract_simple_address_m(address);
        self.assembler.ld1r::<8>(dest, base);
    }

    pub fn vector_load16_splat_mf(&mut self, address: Address, dest: F) {
        let base = self.extract_simple_address_m(address);
        self.assembler.ld1r::<16>(dest, base);
    }

    pub fn vector_load32_splat_mf(&mut self, address: Address, dest: F) {
        let base = self.extract_simple_address_m(address);
        self.assembler.ld1r::<32>(dest, base);
    }

    pub fn vector_load64_splat_mf(&mut self, address: Address, dest: F) {
        let base = self.extract_simple_address_m(address);
        self.assembler.ld1r::<64>(dest, base);
    }

    pub fn vector_load8_lane_mif(&mut self, address: Address, imm: TrustedImm32, dest: F) {
        let base = self.extract_simple_address_m(address);
        self.assembler.ld1::<8>(dest, base, imm.0);
    }

    pub fn vector_load16_lane_mif(&mut self, address: Address, imm: TrustedImm32, dest: F) {
        let base = self.extract_simple_address_m(address);
        self.assembler.ld1::<16>(dest, base, imm.0);
    }

    pub fn vector_load32_lane_mif(&mut self, address: Address, imm: TrustedImm32, dest: F) {
        let base = self.extract_simple_address_m(address);
        self.assembler.ld1::<32>(dest, base, imm.0);
    }

    pub fn vector_load64_lane_mif(&mut self, address: Address, imm: TrustedImm32, dest: F) {
        let base = self.extract_simple_address_m(address);
        self.assembler.ld1::<64>(dest, base, imm.0);
    }

    pub fn vector_store8_lane_fmi(&mut self, val: F, address: Address, imm: TrustedImm32) {
        let base = self.extract_simple_address_m(address);
        self.assembler.st1::<8>(val, base, imm.0);
    }

    pub fn vector_store16_lane_fmi(&mut self, val: F, address: Address, imm: TrustedImm32) {
        let base = self.extract_simple_address_m(address);
        self.assembler.st1::<16>(val, base, imm.0);
    }

    pub fn vector_store32_lane_fmi(&mut self, val: F, address: Address, imm: TrustedImm32) {
        let base = self.extract_simple_address_m(address);
        self.assembler.st1::<32>(val, base, imm.0);
    }

    pub fn vector_store64_lane_fmi(&mut self, val: F, address: Address, imm: TrustedImm32) {
        let base = self.extract_simple_address_m(address);
        self.assembler.st1::<64>(val, base, imm.0);
    }

    pub fn vector_unsigned_max_ff(&mut self, simd_info: SIMDInfo, vec: F, dst: F) {
        match simd_info.lane {
            SIMDLane::I32x4 => self.assembler.umaxv::<32>(dst, vec),
            SIMDLane::I16x8 => self.assembler.umaxv::<16>(dst, vec),
            SIMDLane::I8x16 => self.assembler.umaxv::<8>(dst, vec),
            _ => unreachable!(),
        }
    }

    pub fn vector_unsigned_min_ff(&mut self, simd_info: SIMDInfo, vec: F, dst: F) {
        match simd_info.lane {
            SIMDLane::I32x4 => self.assembler.uminv::<32>(dst, vec),
            SIMDLane::I16x8 => self.assembler.uminv::<16>(dst, vec),
            SIMDLane::I8x16 => self.assembler.uminv::<8>(dst, vec),
            _ => unreachable!(),
        }
    }

    pub fn vector_any_true_fr(&mut self, _vec: F, _dest: R) {
        unreachable!("vectorAnyTrue should have been lowered");
    }

    pub fn vector_all_true_fr(&mut self, _simd_info: SIMDInfo, _vec: F, _dest: R) {
        unreachable!("vectorAllTrue should have been lowered");
    }

    pub fn vector_bitmask_fr(&mut self, _simd_info: SIMDInfo, _vec: F, _dest: R) {
        unreachable!("vectorBitmask should have been lowered");
    }

    pub fn vector_extadd_pairwise_ff(&mut self, simd_info: SIMDInfo, a: F, dst: F) {
        if simd_info.sign_mode == SIMDSignMode::Signed {
            self.assembler.vector_saddlp(dst, a, simd_info.lane);
        } else {
            self.assembler.vector_uaddlp(dst, a, simd_info.lane);
        }
    }

    pub fn vector_add_pairwise_fff(&mut self, simd_info: SIMDInfo, a: F, b: F, dst: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        debug_assert!(simd_info.sign_mode == SIMDSignMode::None);
        self.assembler.addpv(dst, a, b, simd_info.lane);
    }

    pub fn vector_avg_round_fff(&mut self, simd_info: SIMDInfo, a: F, b: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        debug_assert!(simd_info.lane != SIMDLane::I64x2);
        self.assembler.urhadd(dest, a, b, simd_info.lane);
    }

    pub fn vector_mul_sat_fff(&mut self, a: F, b: F, dest: F) {
        self.assembler.sqrdmulhv(dest, a, b, SIMDLane::I16x8);
    }

    pub fn vector_dot_product_ffff(&mut self, a: F, b: F, dest: F, scratch: F) {
        debug_assert!(scratch != dest && scratch != a && scratch != b);
        self.assembler.smullv(scratch, a, b, SIMDLane::I16x8);
        self.assembler.smull2v(dest, a, b, SIMDLane::I16x8);
        self.assembler.addpv(dest, scratch, dest, SIMDLane::I32x4);
    }

    pub fn vector_swizzle_fff(&mut self, a: F, control: F, dest: F) {
        self.assembler.tbl(dest, a, control);
    }

    pub fn vector_swizzle2_ffff(&mut self, a: F, b: F, control: F, dest: F) {
        self.assembler.tbl2(dest, a, b, control);
    }

    pub fn vector_ushr_int8_ff(&mut self, src: F, shift: u8, dest: F) {
        self.assembler.ushr_vi(dest, src, shift, SIMDLane::I8x16);
    }

    pub fn vector_test_fff(&mut self, simd_info: SIMDInfo, a: F, b: F, dest: F) {
        self.assembler.cmtst(dest, a, b, simd_info.lane);
    }

    pub fn vector_shrn_int8_ff(&mut self, src: F, shift: u8, dest: F) {
        self.assembler.shrn(SIMDLane::I8x16, dest, src, shift);
    }
}
