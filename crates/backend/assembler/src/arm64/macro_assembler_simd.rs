// Ported from JavaScriptCore assembler/MacroAssemblerARM64.h, BSD-2-Clause, Copyright Apple Inc.
use super::macro_assembler::{DoubleCondition, MacroAssemblerARM64, RelationalCondition};
use super::registers::{FPRegisterID, RegisterID};
use crate::abstract_masm::TrustedImm32;
use crate::simd::{scalar_type_is_floating_point, scalar_type_is_integral, SIMDInfo, SIMDLane, SIMDSignMode};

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
}
