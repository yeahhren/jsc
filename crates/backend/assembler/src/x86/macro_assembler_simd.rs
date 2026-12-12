// Ported from JavaScriptCore assembler/MacroAssemblerX86_64.h and MacroAssemblerX86_64.cpp, BSD-2-Clause, Copyright Apple Inc.

use super::assembler::{PackedCompareCondition as P, RoundingType};
use super::macro_assembler::{Address, DoubleCondition, MacroAssemblerX86_64, RelationalCondition};
use super::registers::{RegisterID, XMMRegisterID};
use crate::abstract_masm::{Jump, TrustedImm32, TrustedImm64, TrustedImmPtr};
use crate::common::{X86ContiguousBitPattern32, X86ContiguousBitPattern64};
use crate::simd::{element_byte_size, scalar_type_is_floating_point, scalar_type_is_integral, SIMDInfo, SIMDLane, SIMDSignMode, V128};

type R = RegisterID;
type F = XMMRegisterID;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum VectorOperationWithoutAVX {
    Add,
    Sub,
    Mul,
    Div,
    MaxSigned,
    MinSigned,
    MaxUnsigned,
    MinUnsigned,
    NarrowSigned,
    NarrowUnsigned,
    And,
    Or,
    Xor,
    Swizzle,
    DotProduct,
}

const WITH66: u16 = 0x100;
const WITH6638: u16 = 0x300;

static ARITHMETIC: [[u16; 6]; 10] = [
    [WITH66 | 0xfc, WITH66 | 0xfd, WITH66 | 0xfe, WITH66 | 0xd4, 0x58, WITH66 | 0x58],
    [WITH66 | 0xf8, WITH66 | 0xf9, WITH66 | 0xfa, WITH66 | 0xfb, 0x5c, WITH66 | 0x5c],
    [0, WITH66 | 0xd5, WITH6638 | 0x40, 0, 0x59, WITH66 | 0x59],
    [0, 0, 0, 0, 0x5e, WITH66 | 0x5e],
    [WITH6638 | 0x3c, WITH66 | 0xee, WITH6638 | 0x3d, 0, 0, 0],
    [WITH6638 | 0x38, WITH66 | 0xea, WITH6638 | 0x39, 0, 0, 0],
    [WITH66 | 0xde, WITH6638 | 0x3e, WITH6638 | 0x3f, 0, 0, 0],
    [WITH66 | 0xda, WITH6638 | 0x3a, WITH6638 | 0x3b, 0, 0, 0],
    [0, WITH66 | 0x63, WITH66 | 0x6b, 0, 0, 0],
    [0, WITH66 | 0x67, WITH6638 | 0x2b, 0, 0, 0],
];
static WHATEVER_LANE: [u16; 5] = [0x54, 0x56, 0x57, WITH6638, WITH66 | 0xf5];

impl MacroAssemblerX86_64 {
    pub fn emit_vector_operation_without_avx(&mut self, operation: VectorOperationWithoutAVX, lane: SIMDLane, mut left: F, mut right: F, dest: F) {
        use VectorOperationWithoutAVX as O;
        let may_change_sides = operation != O::Sub && operation != O::Div && operation != O::NarrowSigned && operation != O::NarrowUnsigned && operation != O::Swizzle && !scalar_type_is_floating_point(lane);
        if dest == right && may_change_sides {
            std::mem::swap(&mut left, &mut right);
        }
        if dest == right && dest != left {
            self.move_vector_ff(right, Self::FP_TEMP_REGISTER);
            right = Self::FP_TEMP_REGISTER;
        }
        if dest != left {
            self.move_vector_ff(left, dest);
        }
        let instruction = if operation >= O::And {
            WHATEVER_LANE[operation as usize - 10]
        } else {
            assert!(lane as u8 >= SIMDLane::I8x16 as u8 && lane as u8 <= SIMDLane::F64x2 as u8);
            ARITHMETIC[operation as usize][lane as usize - SIMDLane::I8x16 as usize]
        };
        assert!(instruction != 0);
        self.assembler.vector_op_rr(instruction & 0x100 != 0, instruction & 0x200 != 0, instruction as u8, right, dest);
    }

    pub fn move128_to_vector_f(&mut self, value: V128, dest: F) {
        let u64x2 = value.u64x2;
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&u64x2[0].to_le_bytes());
        bytes[8..].copy_from_slice(&u64x2[1].to_le_bytes());
        let u16x8: [u16; 8] = std::array::from_fn(|i| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]));
        let u32x4: [u32; 4] = std::array::from_fn(|i| u32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]]));
        if u64x2 == [0, 0] {
            self.move_zero_to_vector_f(dest);
            return;
        }
        if u64x2 == [u64::MAX, u64::MAX] {
            self.move_all_ones_to_vector_f(dest);
            return;
        }
        let all8_same = bytes.iter().all(|&b| b == bytes[0]);
        let all16_same = u16x8.iter().all(|&b| b == u16x8[0]);
        let all32_same = u32x4.iter().all(|&b| b == u32x4[0]);
        let all64_same = u64x2[0] == u64x2[1];

        if all32_same {
            if let Some(pattern32) = X86ContiguousBitPattern32::create(u32x4[0]) {
                self.move_all_ones_to_vector_f(dest);
                if pattern32.left_shift != 0 {
                    if self.supports_avx() {
                        self.assembler.vpslld_i8rr(pattern32.left_shift, dest, dest);
                    } else {
                        self.assembler.pslld_i8r(pattern32.left_shift as i32, dest);
                    }
                }
                if pattern32.right_shift != 0 {
                    if self.supports_avx() {
                        self.assembler.vpsrld_i8rr(pattern32.right_shift, dest, dest);
                    } else {
                        self.assembler.psrld_i8r(pattern32.right_shift as i32, dest);
                    }
                }
                if self.supports_avx2() {
                    self.assembler.vbroadcastss_rr(dest, dest);
                } else if self.supports_avx() {
                    self.assembler.vshufps_i8rrr(0, dest, dest, dest);
                } else {
                    self.assembler.shufps_i8rr(0, dest, dest);
                }
                return;
            }
        }

        if all64_same {
            if let Some(pattern64) = X86ContiguousBitPattern64::create(u64x2[0]) {
                self.move_all_ones_to_vector_f(dest);
                if pattern64.left_shift != 0 {
                    if self.supports_avx() {
                        self.assembler.vpsllq_i8rr(pattern64.left_shift, dest, dest);
                    } else {
                        self.assembler.psllq_i8r(pattern64.left_shift as i32, dest);
                    }
                }
                if pattern64.right_shift != 0 {
                    if self.supports_avx() {
                        self.assembler.vpsrlq_i8rr(pattern64.right_shift, dest, dest);
                    } else {
                        self.assembler.psrlq_i8r(pattern64.right_shift as i32, dest);
                    }
                }
                if self.supports_avx() {
                    self.assembler.vmovddup_rr(dest, dest);
                } else {
                    self.assembler.punpcklqdq_rr(dest, dest);
                }
                return;
            }
        }

        let scratch = self.scratch_register();
        if u64x2[1] == 0 {
            self.move_qr(TrustedImm64(u64x2[0] as i64), scratch);
            if self.supports_avx() {
                self.assembler.vmovq_rr_rx(scratch, dest);
            } else {
                self.assembler.movq_rr_rx(scratch, dest);
            }
            return;
        }

        if all8_same && self.supports_avx2() {
            self.move_ir(TrustedImm32(bytes[0] as i32), scratch);
            self.assembler.vmovd_rr_rx(scratch, dest);
            self.assembler.vpbroadcastb_rr(dest, dest);
            return;
        }

        if all16_same && self.supports_avx2() {
            self.move_ir(TrustedImm32(u16x8[0] as i32), scratch);
            self.assembler.vmovd_rr_rx(scratch, dest);
            self.assembler.vpbroadcastw_rr(dest, dest);
            return;
        }

        if all32_same {
            self.move_ir(TrustedImm32(u32x4[0] as i32), scratch);
            self.move32_to_float_rf(scratch, dest);
            if self.supports_avx2() {
                self.assembler.vbroadcastss_rr(dest, dest);
            } else if self.supports_avx() {
                self.assembler.vshufps_i8rrr(0, dest, dest, dest);
            } else {
                self.assembler.shufps_i8rr(0, dest, dest);
            }
            return;
        }

        if all64_same {
            self.move_qr(TrustedImm64(u64x2[0] as i64), scratch);
            if self.supports_avx() {
                self.assembler.vmovq_rr_rx(scratch, dest);
                self.assembler.vmovddup_rr(dest, dest);
            } else {
                self.assembler.movq_rr_rx(scratch, dest);
                self.assembler.punpcklqdq_rr(dest, dest);
            }
            return;
        }

        self.move_qr(TrustedImm64(u64x2[0] as i64), scratch);
        if self.supports_avx() {
            self.assembler.vmovq_rr_rx(scratch, dest);
        } else {
            self.assembler.movq_rr_rx(scratch, dest);
        }
        self.move_qr(TrustedImm64(u64x2[1] as i64), scratch);
        if self.supports_avx() {
            self.assembler.vpinsrq_i8rrr(1, scratch, dest, dest);
        } else {
            self.assembler.movq_rr_rx(scratch, Self::FP_TEMP_REGISTER);
            self.assembler.movlhps_rr(Self::FP_TEMP_REGISTER, dest);
        }
    }

    pub fn load_vector_pf(&mut self, address: TrustedImmPtr, dest: F) {
        let scratch = self.scratch_register();
        self.move_pr(address, scratch);
        self.load_vector_mf(Address { base: scratch, offset: 0 }, dest);
    }

    pub fn sign_extend_for_simd_lane(&mut self, reg: R, simd_lane: SIMDLane) {
        assert!(scalar_type_is_integral(simd_lane));
        match element_byte_size(simd_lane) {
            1 => self.assembler.movsbl_rr(reg, reg),
            2 => self.assembler.movswl_rr(reg, reg),
            _ => unreachable!(),
        }
    }

    pub fn vector_replace_lane_avx_irf(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: R, dest: F) {
        let l = lane.0 as u8;
        match simd_lane {
            SIMDLane::I8x16 => self.assembler.vpinsrb_i8rrr(l, src, dest, dest),
            SIMDLane::I16x8 => self.assembler.vpinsrw_i8rrr(l, src, dest, dest),
            SIMDLane::I32x4 => self.assembler.vpinsrd_i8rrr(l, src, dest, dest),
            SIMDLane::I64x2 => self.assembler.vpinsrq_i8rrr(l, src, dest, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_replace_lane_irf(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: R, dest: F) {
        if self.supports_avx() {
            return self.vector_replace_lane_avx_irf(simd_lane, lane, src, dest);
        }
        let l = lane.0 as u8;
        match simd_lane {
            SIMDLane::I8x16 => self.assembler.pinsrb_i8rr(l, src, dest),
            SIMDLane::I16x8 => self.assembler.pinsrw_i8rr(l, src, dest),
            SIMDLane::I32x4 => self.assembler.pinsrd_i8rr(l, src, dest),
            SIMDLane::I64x2 => self.assembler.pinsrq_i8rr(l, src, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_replace_lane_avx_iff(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: F, dest: F) {
        match simd_lane {
            SIMDLane::F32x4 => self.assembler.vinsertps_i8rrr(lane.0 as u8, src, dest, dest),
            SIMDLane::F64x2 => {
                debug_assert!(lane.0 < 2);
                if lane.0 != 0 {
                    self.assembler.vunpcklpd_rrr(src, dest, dest);
                } else {
                    self.assembler.vmovsd_rrr(src, dest, dest);
                }
            }
            _ => unreachable!(),
        }
    }

    pub fn vector_replace_lane_iff(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: F, dest: F) {
        if self.supports_avx() {
            return self.vector_replace_lane_avx_iff(simd_lane, lane, src, dest);
        }
        match simd_lane {
            SIMDLane::F32x4 => {
                assert!(self.supports_sse4_1());
                self.assembler.insertps_i8rr(lane.0 as u8, src, dest);
            }
            SIMDLane::F64x2 => {
                debug_assert!(lane.0 < 2);
                if lane.0 != 0 {
                    self.assembler.unpcklpd_rr(src, dest);
                } else {
                    self.assembler.movsd_rr(src, dest);
                }
            }
            _ => unreachable!(),
        }
    }

    pub fn vector_extract_lane_ifr(&mut self, simd_lane: SIMDLane, sign_mode: SIMDSignMode, lane: TrustedImm32, src: F, dest: R) {
        let l = lane.0 as u8;
        let avx = self.supports_avx();
        match simd_lane {
            SIMDLane::I8x16 => if avx { self.assembler.vpextrb_i8rr(l, src, dest) } else { self.assembler.pextrb_i8rr(l, src, dest) },
            SIMDLane::I16x8 => if avx { self.assembler.vpextrw_i8rr(l, src, dest) } else { self.assembler.pextrw_i8rr(l, src, dest) },
            SIMDLane::I32x4 => if avx { self.assembler.vpextrd_i8rr(l, src, dest) } else { self.assembler.pextrd_i8rr(l, src, dest) },
            SIMDLane::I64x2 => if avx { self.assembler.vpextrq_i8rr(l, src, dest) } else { self.assembler.pextrq_i8rr(l, src, dest) },
            _ => unreachable!(),
        }
        if sign_mode == SIMDSignMode::Signed {
            self.sign_extend_for_simd_lane(dest, simd_lane);
        }
    }

    pub fn vector_extract_lane_avx_iff(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: F, dest: F) {
        if lane.0 == 0 {
            if src != dest {
                self.assembler.vmovaps_rr(src, dest);
            }
            return;
        }
        match simd_lane {
            SIMDLane::F32x4 => {
                debug_assert!(lane.0 < 4);
                if lane.0 == 1 {
                    self.assembler.vmovshdup_rr(src, dest);
                    return;
                }
                if lane.0 == 2 {
                    self.assembler.vmovhlps_rrr(src, dest, dest);
                    return;
                }
                if src != dest {
                    self.assembler.vpshufd_i8rr(lane.0 as u8, src, dest);
                } else {
                    self.assembler.vshufps_i8rrr(lane.0 as u8, dest, dest, dest);
                }
            }
            SIMDLane::F64x2 => {
                debug_assert!(lane.0 == 1);
                self.assembler.vmovhlps_rrr(src, dest, dest);
            }
            _ => unreachable!(),
        }
    }

    pub fn vector_extract_lane_iff(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: F, dest: F) {
        if self.supports_avx() {
            return self.vector_extract_lane_avx_iff(simd_lane, lane, src, dest);
        }
        if lane.0 == 0 {
            if src != dest {
                self.assembler.movaps_rr(src, dest);
            }
            return;
        }
        match simd_lane {
            SIMDLane::F32x4 => {
                debug_assert!(lane.0 < 4);
                if lane.0 == 1 && self.supports_sse3() {
                    self.assembler.movshdup_rr(src, dest);
                    return;
                }
                if lane.0 == 2 {
                    self.assembler.movhlps_rr(src, dest);
                    return;
                }
                if src != dest {
                    self.assembler.pshufd_i8rr(lane.0 as u8, src, dest);
                } else {
                    self.assembler.shufps_i8rr(lane.0 as u8, dest, dest);
                }
            }
            SIMDLane::F64x2 => {
                debug_assert!(lane.0 == 1);
                self.assembler.movhlps_rr(src, dest);
            }
            _ => unreachable!(),
        }
    }

    pub fn vector_dup_element_iff(&mut self, simd_lane: SIMDLane, lane: TrustedImm32, src: F, dest: F) {
        assert!(self.supports_avx());
        let l = lane.0 as u32;
        match simd_lane {
            SIMDLane::I64x2 | SIMDLane::F64x2 => {
                if l == 0 {
                    self.assembler.vmovddup_rr(src, dest);
                } else {
                    self.assembler.vpunpckhqdq_rrr(src, src, dest);
                }
            }
            SIMDLane::I32x4 | SIMDLane::F32x4 => {
                let imm = (l | (l << 2) | (l << 4) | (l << 6)) as u8;
                self.assembler.vpshufd_i8rr(imm, src, dest);
            }
            SIMDLane::I16x8 => {
                if l == 0 && self.supports_avx2() {
                    self.assembler.vpbroadcastw_rr(src, dest);
                } else {
                    self.dup_int16_element(l, src, dest);
                }
            }
            SIMDLane::I8x16 => {
                if self.supports_avx2() {
                    if l != 0 {
                        self.assembler.vpalignr_i8rrr(l as u8, src, src, dest);
                        self.assembler.vpbroadcastb_rr(dest, dest);
                    } else {
                        self.assembler.vpbroadcastb_rr(src, dest);
                    }
                    return;
                }
                if l < 8 {
                    self.assembler.vpunpcklbw_rrr(src, src, dest);
                } else {
                    self.assembler.vpunpckhbw_rrr(src, src, dest);
                }
                self.dup_int16_element(l % 8, dest, dest);
            }
            _ => unreachable!(),
        }
    }

    pub fn compare_floating_point_vector_unordered_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        assert!(self.supports_avx());
        assert!(scalar_type_is_floating_point(simd_info.lane));
        if simd_info.lane == SIMDLane::F32x4 {
            self.assembler.vcmpps_rrr(P::Unordered, right, left, dest);
        } else {
            self.assembler.vcmppd_rrr(P::Unordered, right, left, dest);
        }
    }

    pub fn compare_floating_point_vector_fff(&mut self, cond: DoubleCondition, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        assert!(self.supports_avx());
        assert!(scalar_type_is_floating_point(simd_info.lane));
        let c = match cond {
            DoubleCondition::DoubleEqualAndOrdered => P::EqualAndOrdered,
            DoubleCondition::DoubleNotEqualOrUnordered => P::NotEqualOrUnordered,
            DoubleCondition::DoubleGreaterThanAndOrdered => P::GreaterThanAndOrdered,
            DoubleCondition::DoubleGreaterThanOrEqualAndOrdered => P::GreaterThanOrEqualAndOrdered,
            DoubleCondition::DoubleLessThanAndOrdered => P::LessThanAndOrdered,
            DoubleCondition::DoubleLessThanOrEqualAndOrdered => P::LessThanOrEqualAndOrdered,
            _ => unreachable!(),
        };
        if simd_info.lane == SIMDLane::F32x4 {
            self.assembler.vcmpps_rrr(c, right, left, dest);
        } else {
            self.assembler.vcmppd_rrr(c, right, left, dest);
        }
    }

    pub fn compare_integer_vector_ffff(&mut self, cond: RelationalCondition, simd_info: SIMDInfo, left: F, right: F, dest: F, scratch: F) {
        assert!(self.supports_avx());
        assert!(scalar_type_is_integral(simd_info.lane));
        let lane = simd_info.lane;
        let a = &mut self.assembler;
        macro_rules! eq {
            ($x:expr, $y:expr, $d:expr) => {
                match lane {
                    SIMDLane::I8x16 => a.vpcmpeqb_rrr($x, $y, $d),
                    SIMDLane::I16x8 => a.vpcmpeqw_rrr($x, $y, $d),
                    SIMDLane::I32x4 => a.vpcmpeqd_rrr($x, $y, $d),
                    SIMDLane::I64x2 => a.vpcmpeqq_rrr($x, $y, $d),
                    _ => unreachable!("Unsupported SIMD lane for comparison"),
                }
            };
        }
        macro_rules! gt {
            ($x:expr, $y:expr, $d:expr) => {
                match lane {
                    SIMDLane::I8x16 => a.vpcmpgtb_rrr($x, $y, $d),
                    SIMDLane::I16x8 => a.vpcmpgtw_rrr($x, $y, $d),
                    SIMDLane::I32x4 => a.vpcmpgtd_rrr($x, $y, $d),
                    SIMDLane::I64x2 => a.vpcmpgtq_rrr($x, $y, $d),
                    _ => unreachable!("Unsupported SIMD lane for comparison"),
                }
            };
        }
        macro_rules! minmax {
            ($b:ident, $w:ident, $d32:ident) => {{
                match lane {
                    SIMDLane::I8x16 => a.$b(right, left, scratch),
                    SIMDLane::I16x8 => a.$w(right, left, scratch),
                    SIMDLane::I32x4 => a.$d32(right, left, scratch),
                    _ => unreachable!("Unsupported SIMD lane for comparison"),
                }
                eq!(left, scratch, dest);
            }};
        }
        match cond {
            RelationalCondition::Equal => eq!(right, left, dest),
            RelationalCondition::AboveOrEqual => minmax!(vpmaxub_rrr, vpmaxuw_rrr, vpmaxud_rrr),
            RelationalCondition::BelowOrEqual => minmax!(vpminub_rrr, vpminuw_rrr, vpminud_rrr),
            RelationalCondition::GreaterThan => gt!(right, left, dest),
            RelationalCondition::GreaterThanOrEqual => minmax!(vpmaxsb_rrr, vpmaxsw_rrr, vpmaxsd_rrr),
            RelationalCondition::LessThan => gt!(left, right, dest),
            RelationalCondition::LessThanOrEqual => minmax!(vpminsb_rrr, vpminsw_rrr, vpminsd_rrr),
            _ => unreachable!("Shouldn't emit this integer vector comparison directly."),
        }
    }

    pub fn compare_integer_vector_fff(&mut self, cond: RelationalCondition, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        let _ = self.scratch_register();
        self.compare_integer_vector_ffff(cond, simd_info, left, right, dest, Self::FP_TEMP_REGISTER);
    }

    pub fn compare_integer_vector_with_zero_ffr(&mut self, cond: RelationalCondition, simd_info: SIMDInfo, vector: F, dest: F, scratch: R) {
        assert!(scalar_type_is_integral(simd_info.lane));
        assert!(self.supports_avx());
        assert!(cond == RelationalCondition::Equal || cond == RelationalCondition::NotEqual);
        self.assembler.vptest_rr(vector, vector);
        self.assembler.set_cc_r(cond.0, scratch);
        self.vector_splat_int8_rf(scratch, dest);
    }

    pub fn add64_fff(&mut self, left: F, right: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vpaddq_rrr(right, left, dest);
            return;
        }
        if left == dest && right == dest {
            self.assembler.paddq_rr(dest, dest);
        } else if left == dest {
            self.assembler.paddq_rr(right, dest);
        } else if right == dest {
            self.assembler.paddq_rr(left, dest);
        } else {
            self.assembler.movaps_rr(left, dest);
            self.assembler.paddq_rr(right, dest);
        }
    }

    pub fn sub64_fff(&mut self, left: F, right: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vpsubq_rrr(right, left, dest);
            return;
        }
        if dest == left {
            self.assembler.psubq_rr(right, dest);
            return;
        }
        let mut safe_right = right;
        if dest == right {
            self.move_double_ff(right, Self::FP_TEMP_REGISTER);
            safe_right = Self::FP_TEMP_REGISTER;
        }
        self.move_double_ff(left, dest);
        self.assembler.psubq_rr(safe_right, dest);
    }

    pub fn vector_add_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        if !self.supports_avx() {
            return self.emit_vector_operation_without_avx(VectorOperationWithoutAVX::Add, simd_info.lane, left, right, dest);
        }
        match simd_info.lane {
            SIMDLane::F32x4 => self.assembler.vaddps_rrr(right, left, dest),
            SIMDLane::F64x2 => self.assembler.vaddpd_rrr(right, left, dest),
            SIMDLane::I8x16 => self.assembler.vpaddb_rrr(right, left, dest),
            SIMDLane::I16x8 => self.assembler.vpaddw_rrr(right, left, dest),
            SIMDLane::I32x4 => self.assembler.vpaddd_rrr(right, left, dest),
            SIMDLane::I64x2 => self.assembler.vpaddq_rrr(right, left, dest),
            _ => unreachable!("Invalid SIMD lane for vector add."),
        }
    }

    pub fn vector_sub_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        if !self.supports_avx() {
            return self.emit_vector_operation_without_avx(VectorOperationWithoutAVX::Sub, simd_info.lane, left, right, dest);
        }
        match simd_info.lane {
            SIMDLane::F32x4 => self.assembler.vsubps_rrr(right, left, dest),
            SIMDLane::F64x2 => self.assembler.vsubpd_rrr(right, left, dest),
            SIMDLane::I8x16 => self.assembler.vpsubb_rrr(right, left, dest),
            SIMDLane::I16x8 => self.assembler.vpsubw_rrr(right, left, dest),
            SIMDLane::I32x4 => self.assembler.vpsubd_rrr(right, left, dest),
            SIMDLane::I64x2 => self.assembler.vpsubq_rrr(right, left, dest),
            _ => unreachable!("Invalid SIMD lane for vector subtract."),
        }
    }

    pub fn vector_mul_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        if !self.supports_avx() {
            return self.emit_vector_operation_without_avx(VectorOperationWithoutAVX::Mul, simd_info.lane, left, right, dest);
        }
        match simd_info.lane {
            SIMDLane::F32x4 => self.assembler.vmulps_rrr(right, left, dest),
            SIMDLane::F64x2 => self.assembler.vmulpd_rrr(right, left, dest),
            SIMDLane::I16x8 => self.assembler.vpmullw_rrr(right, left, dest),
            SIMDLane::I32x4 => self.assembler.vpmulld_rrr(right, left, dest),
            _ => unreachable!("Invalid SIMD lane for vector multiply."),
        }
    }

    pub fn vector_mul_high_ffff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F, scratch: F) {
        assert!(self.supports_avx());
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        let signed = simd_info.sign_mode == SIMDSignMode::Signed;
        match simd_info.lane {
            SIMDLane::I16x8 => {
                if signed {
                    self.assembler.vpunpckhbw_rrr(left, left, scratch);
                    self.assembler.vpsraw_i8rr(8, scratch, scratch);
                    self.assembler.vpunpckhbw_rrr(right, right, dest);
                    self.assembler.vpsraw_i8rr(8, dest, dest);
                    self.assembler.vpmullw_rrr(scratch, dest, dest);
                } else {
                    self.move_zero_to_vector_f(scratch);
                    if left == right {
                        self.assembler.vpunpckhbw_rrr(scratch, right, dest);
                        self.assembler.vpmullw_rrr(dest, dest, dest);
                    } else {
                        if dest == left {
                            self.assembler.vpunpckhbw_rrr(scratch, left, dest);
                            self.assembler.vpunpckhbw_rrr(scratch, right, scratch);
                        } else {
                            self.assembler.vpunpckhbw_rrr(scratch, right, dest);
                            self.assembler.vpunpckhbw_rrr(scratch, left, scratch);
                        }
                        self.assembler.vpmullw_rrr(dest, scratch, dest);
                    }
                }
            }
            SIMDLane::I32x4 => {
                self.assembler.vpmullw_rrr(right, left, scratch);
                if signed {
                    self.assembler.vpmulhw_rrr(right, left, dest);
                } else {
                    self.assembler.vpmulhuw_rrr(right, left, dest);
                }
                self.assembler.vpunpckhwd_rrr(dest, scratch, dest);
            }
            SIMDLane::I64x2 => {
                self.assembler.vpunpckhdq_rrr(left, left, scratch);
                self.assembler.vpunpckhdq_rrr(right, right, dest);
                if signed {
                    self.assembler.vpmuldq_rrr(scratch, dest, dest);
                } else {
                    self.assembler.vpmuludq_rrr(scratch, dest, dest);
                }
            }
            _ => unreachable!("Invalid SIMD lane for vector multiply."),
        }
    }

    pub fn vector_mul_low_ffff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F, scratch: F) {
        assert!(self.supports_avx());
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        let signed = simd_info.sign_mode == SIMDSignMode::Signed;
        match simd_info.lane {
            SIMDLane::I16x8 => {
                if signed {
                    self.assembler.vpmovsxbw_rr(left, scratch);
                    self.assembler.vpmovsxbw_rr(right, dest);
                } else {
                    self.assembler.vpmovzxbw_rr(left, scratch);
                    self.assembler.vpmovzxbw_rr(right, dest);
                }
                self.assembler.vpmullw_rrr(scratch, dest, dest);
            }
            SIMDLane::I32x4 => {
                self.assembler.vpmullw_rrr(right, left, scratch);
                if signed {
                    self.assembler.vpmulhw_rrr(right, left, dest);
                } else {
                    self.assembler.vpmulhuw_rrr(right, left, dest);
                }
                self.assembler.vpunpcklwd_rrr(dest, scratch, dest);
            }
            SIMDLane::I64x2 => {
                self.assembler.vpunpckldq_rrr(left, left, scratch);
                self.assembler.vpunpckldq_rrr(right, right, dest);
                if signed {
                    self.assembler.vpmuldq_rrr(scratch, dest, dest);
                } else {
                    self.assembler.vpmuludq_rrr(scratch, dest, dest);
                }
            }
            _ => unreachable!("Invalid SIMD lane for vector multiply."),
        }
    }

    pub fn vector_fused_mul_add_fffff(&mut self, simd_info: SIMDInfo, mul1: F, mul2: F, addend: F, dest: F, scratch: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.vector_mul_fff(simd_info, mul1, mul2, scratch);
        self.vector_add_fff(simd_info, addend, scratch, dest);
    }

    pub fn vector_fused_neg_mul_add_fffff(&mut self, simd_info: SIMDInfo, mul1: F, mul2: F, addend: F, dest: F, scratch: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        self.vector_mul_fff(simd_info, mul1, mul2, scratch);
        self.vector_sub_fff(simd_info, addend, scratch, dest);
    }

    pub fn vector_relaxed_min_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        assert!(self.supports_avx());
        if simd_info.lane == SIMDLane::F32x4 {
            self.assembler.vminps_rrr(right, left, dest);
        } else {
            self.assembler.vminpd_rrr(right, left, dest);
        }
    }

    pub fn vector_relaxed_max_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        assert!(self.supports_avx());
        if simd_info.lane == SIMDLane::F32x4 {
            self.assembler.vmaxps_rrr(right, left, dest);
        } else {
            self.assembler.vmaxpd_rrr(right, left, dest);
        }
    }

    pub fn vector_relaxed_q15_mulr_fff(&mut self, a: F, b: F, dest: F) {
        assert!(self.supports_avx());
        self.assembler.vpmulhrsw_rrr(b, a, dest);
    }

    pub fn vector_relaxed_dot_i8x16_i7x16_ffff(&mut self, a: F, b: F, dest: F, _scratch: F) {
        assert!(self.supports_avx());
        self.assembler.vpmaddubsw_rrr(a, b, dest);
    }

    pub fn vector_relaxed_dot_i8x16_i7x16_add_ffffff(&mut self, a: F, b: F, addend: F, dest: F, scratch1: F, scratch2: F) {
        assert!(self.supports_avx());
        debug_assert!(scratch1 != scratch2 && scratch1 != a && scratch1 != b && scratch1 != addend && scratch1 != dest);
        debug_assert!(scratch2 != a && scratch2 != b && scratch2 != addend && scratch2 != dest);
        self.assembler.vpmaddubsw_rrr(a, b, scratch1);
        self.assembler.vpcmpeqd_rrr(scratch2, scratch2, scratch2);
        self.assembler.vpsrlw_i8rr(15, scratch2, scratch2);
        self.assembler.vpmaddwd_rrr(scratch2, scratch1, scratch1);
        self.assembler.vpaddd_rrr(addend, scratch1, dest);
    }

    pub fn vector_div_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        if !self.supports_avx() {
            return self.emit_vector_operation_without_avx(VectorOperationWithoutAVX::Div, simd_info.lane, left, right, dest);
        }
        match simd_info.lane {
            SIMDLane::F32x4 => self.assembler.vdivps_rrr(right, left, dest),
            SIMDLane::F64x2 => self.assembler.vdivpd_rrr(right, left, dest),
            _ => unreachable!("Invalid SIMD lane for vector divide."),
        }
    }

    pub fn vector_max_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        let signed = simd_info.sign_mode == SIMDSignMode::Signed;
        if !self.supports_avx() && scalar_type_is_integral(simd_info.lane) {
            let op = if signed { VectorOperationWithoutAVX::MaxSigned } else { VectorOperationWithoutAVX::MaxUnsigned };
            return self.emit_vector_operation_without_avx(op, simd_info.lane, left, right, dest);
        }
        match simd_info.lane {
            SIMDLane::I8x16 => if signed { self.assembler.vpmaxsb_rrr(right, left, dest) } else { self.assembler.vpmaxub_rrr(right, left, dest) },
            SIMDLane::I16x8 => if signed { self.assembler.vpmaxsw_rrr(right, left, dest) } else { self.assembler.vpmaxuw_rrr(right, left, dest) },
            SIMDLane::I32x4 => if signed { self.assembler.vpmaxsd_rrr(right, left, dest) } else { self.assembler.vpmaxud_rrr(right, left, dest) },
            _ => unreachable!("Should have expanded f32x4/f64x2 maximum before reaching macro assembler."),
        }
    }

    pub fn vector_min_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        let signed = simd_info.sign_mode == SIMDSignMode::Signed;
        if !self.supports_avx() && scalar_type_is_integral(simd_info.lane) {
            let op = if signed { VectorOperationWithoutAVX::MinSigned } else { VectorOperationWithoutAVX::MinUnsigned };
            return self.emit_vector_operation_without_avx(op, simd_info.lane, left, right, dest);
        }
        match simd_info.lane {
            SIMDLane::I8x16 => if signed { self.assembler.vpminsb_rrr(right, left, dest) } else { self.assembler.vpminub_rrr(right, left, dest) },
            SIMDLane::I16x8 => if signed { self.assembler.vpminsw_rrr(right, left, dest) } else { self.assembler.vpminuw_rrr(right, left, dest) },
            SIMDLane::I32x4 => if signed { self.assembler.vpminsd_rrr(right, left, dest) } else { self.assembler.vpminud_rrr(right, left, dest) },
            _ => unreachable!("Should have expanded f32x4/f64x2 minimum before reaching macro assembler."),
        }
    }

    pub fn vector_pmin_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        assert!(self.supports_avx());
        if simd_info.lane == SIMDLane::F32x4 {
            self.assembler.vminps_rrr(left, right, dest);
        } else {
            self.assembler.vminpd_rrr(left, right, dest);
        }
    }

    pub fn vector_pmax_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        assert!(self.supports_avx());
        if simd_info.lane == SIMDLane::F32x4 {
            self.assembler.vmaxps_rrr(left, right, dest);
        } else {
            self.assembler.vmaxpd_rrr(left, right, dest);
        }
    }

    pub fn vector_bitwise_select_fff(&mut self, _left: F, _right: F, _input_bits_and_dest: F) {}

    pub fn vector_and_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        assert!(simd_info.lane == SIMDLane::V128);
        if !self.supports_avx() {
            return self.emit_vector_operation_without_avx(VectorOperationWithoutAVX::And, simd_info.lane, left, right, dest);
        }
        self.assembler.vandps_rrr(right, left, dest);
    }

    pub fn vector_andnot_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        assert!(self.supports_avx());
        assert!(simd_info.lane == SIMDLane::V128);
        self.assembler.vandnps_rrr(left, right, dest);
    }

    pub fn vector_or_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        assert!(simd_info.lane == SIMDLane::V128);
        if !self.supports_avx() {
            return self.emit_vector_operation_without_avx(VectorOperationWithoutAVX::Or, simd_info.lane, left, right, dest);
        }
        self.assembler.vorps_rrr(right, left, dest);
    }

    pub fn vector_xor_fff(&mut self, simd_info: SIMDInfo, left: F, right: F, dest: F) {
        assert!(simd_info.lane == SIMDLane::V128);
        if !self.supports_avx() {
            return self.emit_vector_operation_without_avx(VectorOperationWithoutAVX::Xor, simd_info.lane, left, right, dest);
        }
        self.assembler.vxorps_rrr(right, left, dest);
    }
}

#[repr(C, align(16))]
struct Align16<T>(T);

static TRUNC_SAT_F32_MASKS: Align16<[f32; 4]> = Align16([2147483648.0; 4]);
static TRUNC_SAT_U_F32_MASKS: Align16<[f32; 4]> = Align16([2147483647.0; 4]);
static TRUNC_SAT_S_F64_MASKS: Align16<[f64; 2]> = Align16([2147483647.0; 2]);
static TRUNC_SAT_U_F64_MASKS: Align16<[f64; 4]> = Align16([4294967295.0, 4294967295.0, 4503599627370496.0, 4503599627370496.0]);
static CONVERT_LOW_U_I32_MASKS: Align16<[f64; 2]> = Align16([4503599627370496.0; 2]);

impl MacroAssemblerX86_64 {
    pub fn vector_abs_int64_fff(&mut self, input: F, dest: F, scratch: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vpxor_rrr(scratch, scratch, scratch);
        self.assembler.vpsubq_rrr(input, scratch, scratch);
        self.assembler.vblendvpd_rrrr(input, scratch, input, dest);
    }

    pub fn vector_abs_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        let avx = self.supports_avx();
        if !avx {
            assert!(self.supports_supplemental_sse3());
        }
        match simd_info.lane {
            SIMDLane::I8x16 => if avx { self.assembler.vpabsb_rr(input, dest) } else { self.assembler.pabsb_rr(input, dest) },
            SIMDLane::I16x8 => if avx { self.assembler.vpabsw_rr(input, dest) } else { self.assembler.pabsw_rr(input, dest) },
            SIMDLane::I32x4 => if avx { self.assembler.vpabsd_rr(input, dest) } else { self.assembler.pabsd_rr(input, dest) },
            _ => unreachable!("i64, f32, f64 vector absolute value are not supported on x86, so this should have been expanded out prior to reaching the macro assembler."),
        }
    }

    fn vector_round(&mut self, simd_info: SIMDInfo, input: F, dest: F, rounding: RoundingType) {
        assert!(self.supports_avx());
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        if simd_info.lane == SIMDLane::F32x4 {
            self.assembler.vroundps_rr(input, dest, rounding);
        } else {
            self.assembler.vroundpd_rr(input, dest, rounding);
        }
    }

    pub fn vector_ceil_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        self.vector_round(simd_info, input, dest, RoundingType::TowardInfiniti);
    }

    pub fn vector_floor_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        self.vector_round(simd_info, input, dest, RoundingType::TowardNegativeInfiniti);
    }

    pub fn vector_trunc_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        self.vector_round(simd_info, input, dest, RoundingType::TowardZero);
    }

    pub fn vector_nearest_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        self.vector_round(simd_info, input, dest, RoundingType::ToNearestWithTiesToEven);
    }

    pub fn vector_trunc_sat_ffrff(&mut self, simd_info: SIMDInfo, src: F, dest: F, scratch_gpr: R, scratch_fpr1: F, scratch_fpr2: F) {
        debug_assert!(self.supports_avx());
        debug_assert!(simd_info.sign_mode == SIMDSignMode::Signed && simd_info.lane == SIMDLane::F32x4);
        self.assembler.vmovaps_rr(src, scratch_fpr1);
        self.assembler.vcmpunordps_rrr(scratch_fpr1, scratch_fpr1, scratch_fpr1);
        self.assembler.vandnps_rrr(src, scratch_fpr1, scratch_fpr1);
        if self.makes_constants_in_registers() {
            self.move_ir(TrustedImm32(TRUNC_SAT_F32_MASKS.0[0].to_bits() as i32), scratch_gpr);
            self.vector_splat_int32_rf(scratch_gpr, scratch_fpr2);
            self.assembler.vcmpps_rrr(P::GreaterThanOrEqualAndOrdered, scratch_fpr2, scratch_fpr1, scratch_fpr2);
        } else {
            self.move_pr(TrustedImmPtr::from_ptr(TRUNC_SAT_F32_MASKS.0.as_ptr()), scratch_gpr);
            self.assembler.vcmpnltps_mrr(0, scratch_gpr, scratch_fpr1, scratch_fpr2);
        }
        self.assembler.vcvttps2dq_rr(scratch_fpr1, scratch_fpr1);
        self.assembler.vpxor_rrr(scratch_fpr2, scratch_fpr1, dest);
    }

    pub fn vector_trunc_sat_unsigned_float32_ffrff(&mut self, src: F, dest: F, scratch_gpr: R, scratch_fpr1: F, scratch_fpr2: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vxorps_rrr(scratch_fpr1, scratch_fpr1, scratch_fpr1);
        self.assembler.vmaxps_rrr(scratch_fpr1, src, dest);
        if !self.makes_constants_in_registers() {
            self.move_pr(TrustedImmPtr::from_ptr(TRUNC_SAT_U_F32_MASKS.0.as_ptr()), scratch_gpr);
        }
        self.assembler.vmovaps_rr(dest, scratch_fpr2);
        if self.makes_constants_in_registers() {
            self.move_ir(TrustedImm32(TRUNC_SAT_U_F32_MASKS.0[0].to_bits() as i32), scratch_gpr);
            self.vector_splat_int32_rf(scratch_gpr, scratch_fpr1);
            self.assembler.vsubps_rrr(scratch_fpr1, scratch_fpr2, scratch_fpr2);
            self.assembler.vcmpps_rrr(P::GreaterThanOrEqualAndOrdered, scratch_fpr1, scratch_fpr2, scratch_fpr1);
        } else {
            self.assembler.vsubps_mrr(0, scratch_gpr, scratch_fpr2, scratch_fpr2);
            self.assembler.vcmpnltps_mrr(0, scratch_gpr, scratch_fpr2, scratch_fpr1);
        }
        self.assembler.vcvttps2dq_rr(scratch_fpr2, scratch_fpr2);
        self.assembler.vpxor_rrr(scratch_fpr1, scratch_fpr2, scratch_fpr2);
        self.assembler.vpxor_rrr(scratch_fpr1, scratch_fpr1, scratch_fpr1);
        self.assembler.vpmaxsd_rrr(scratch_fpr1, scratch_fpr2, scratch_fpr2);
        self.assembler.vcvttps2dq_rr(dest, dest);
        self.assembler.vpaddd_rrr(scratch_fpr2, dest, dest);
    }

    pub fn vector_relaxed_trunc_unsigned_float32_ffrff(&mut self, src: F, dest: F, scratch_gpr: R, scratch_fpr1: F, scratch_fpr2: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vcvttps2dq_rr(src, scratch_fpr1);
        self.move_ir(TrustedImm32(0x4f000000), scratch_gpr);
        self.assembler.vmovd_rr_rx(scratch_gpr, scratch_fpr2);
        self.assembler.vshufps_i8rrr(0, scratch_fpr2, scratch_fpr2, scratch_fpr2);
        self.assembler.vsubps_rrr(scratch_fpr2, src, dest);
        self.assembler.vcvttps2dq_rr(dest, dest);
        self.assembler.vxorps_rrr(scratch_fpr2, scratch_fpr2, scratch_fpr2);
        self.assembler.vpmaxsd_rrr(scratch_fpr2, dest, dest);
        self.assembler.vpaddd_rrr(dest, scratch_fpr1, dest);
    }

    pub fn vector_trunc_sat_signed_float64_ffrf(&mut self, src: F, dest: F, scratch_gpr: R, scratch_fpr: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vcmppd_rrr(P::EqualAndOrdered, src, src, scratch_fpr);
        if self.makes_constants_in_registers() {
            let t = Self::FP_TEMP_REGISTER;
            debug_assert!(src != t && dest != t && scratch_fpr != t);
            self.move_qr(TrustedImm64(TRUNC_SAT_S_F64_MASKS.0[0].to_bits() as i64), scratch_gpr);
            self.vector_splat_int64_rf(scratch_gpr, t);
            self.assembler.vandpd_rrr(t, scratch_fpr, scratch_fpr);
        } else {
            self.move_pr(TrustedImmPtr::from_ptr(TRUNC_SAT_S_F64_MASKS.0.as_ptr()), scratch_gpr);
            self.assembler.vandpd_mrr(0, scratch_gpr, scratch_fpr, scratch_fpr);
        }
        self.assembler.vminpd_rrr(scratch_fpr, src, dest);
        self.assembler.vcvttpd2dq_rr(dest, dest);
    }

    pub fn vector_trunc_sat_unsigned_float64_ffrf(&mut self, src: F, dest: F, scratch_gpr: R, scratch_fpr: F) {
        debug_assert!(self.supports_avx());
        let masks = &TRUNC_SAT_U_F64_MASKS.0;
        if !self.makes_constants_in_registers() {
            self.move_pr(TrustedImmPtr::from_ptr(masks.as_ptr()), scratch_gpr);
        }
        self.assembler.vxorpd_rrr(scratch_fpr, scratch_fpr, scratch_fpr);
        self.assembler.vmaxpd_rrr(scratch_fpr, src, dest);
        if self.makes_constants_in_registers() {
            let t = Self::FP_TEMP_REGISTER;
            debug_assert!(src != t && dest != t && scratch_fpr != t);
            self.move_qr(TrustedImm64(masks[0].to_bits() as i64), scratch_gpr);
            self.vector_splat_int64_rf(scratch_gpr, t);
            self.assembler.vminpd_rrr(t, dest, dest);
            self.assembler.vroundpd_rr(dest, dest, RoundingType::TowardZero);
            self.move_qr(TrustedImm64(masks[2].to_bits() as i64), scratch_gpr);
            self.vector_splat_int64_rf(scratch_gpr, t);
            self.assembler.vaddpd_rrr(t, dest, dest);
        } else {
            self.assembler.vminpd_mrr(0, scratch_gpr, dest, dest);
            self.assembler.vroundpd_rr(dest, dest, RoundingType::TowardZero);
            self.assembler.vaddpd_mrr(16, scratch_gpr, dest, dest);
        }
        self.assembler.vshufps_i8rrr(0x88, scratch_fpr, dest, dest);
    }

    pub fn vector_sqrt_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(scalar_type_is_floating_point(simd_info.lane));
        let f32 = simd_info.lane == SIMDLane::F32x4;
        if !self.supports_avx() {
            if f32 {
                self.assembler.sqrtps_rr(input, dest);
            } else {
                self.assembler.sqrtpd_rr(input, dest);
            }
            return;
        }
        if f32 {
            self.assembler.vsqrtps_rr(input, dest);
        } else {
            self.assembler.vsqrtpd_rr(input, dest);
        }
    }

    pub fn vector_extend_low_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        let avx = self.supports_avx();
        if !avx {
            assert!(self.supports_sse4_1());
        }
        let signed = simd_info.sign_mode == SIMDSignMode::Signed;
        let a = &mut self.assembler;
        match (simd_info.lane, signed, avx) {
            (SIMDLane::I16x8, true, true) => a.vpmovsxbw_rr(input, dest),
            (SIMDLane::I16x8, true, false) => a.pmovsxbw(input, dest),
            (SIMDLane::I16x8, false, true) => a.vpmovzxbw_rr(input, dest),
            (SIMDLane::I16x8, false, false) => a.pmovzxbw(input, dest),
            (SIMDLane::I32x4, true, true) => a.vpmovsxwd_rr(input, dest),
            (SIMDLane::I32x4, true, false) => a.pmovsxwd(input, dest),
            (SIMDLane::I32x4, false, true) => a.vpmovzxwd_rr(input, dest),
            (SIMDLane::I32x4, false, false) => a.pmovzxwd(input, dest),
            (SIMDLane::I64x2, true, true) => a.vpmovsxdq_rr(input, dest),
            (SIMDLane::I64x2, true, false) => a.pmovsxdq(input, dest),
            (SIMDLane::I64x2, false, true) => a.vpmovzxdq_rr(input, dest),
            (SIMDLane::I64x2, false, false) => a.pmovzxdq(input, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_extend_high_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vunpckhpd_rrr(dest, input, dest);
        } else {
            if input != dest {
                self.assembler.movapd_rr(input, dest);
            }
            self.assembler.shufpd_i8rr(1, dest, dest);
        }
        self.vector_extend_low_ff(simd_info, dest, dest);
    }

    pub fn vector_promote_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::F32x4 && self.supports_avx());
        self.assembler.vcvtps2pd_rr(input, dest);
    }

    pub fn vector_demote_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(simd_info.lane == SIMDLane::F64x2 && self.supports_avx());
        self.assembler.vcvtpd2ps_rr(input, dest);
    }

    pub fn vector_narrow_ffff(&mut self, simd_info: SIMDInfo, lower: F, upper: F, dest: F, _scratch: F) {
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        let signed = simd_info.sign_mode == SIMDSignMode::Signed;
        if !self.supports_avx() {
            let op = if signed { VectorOperationWithoutAVX::NarrowSigned } else { VectorOperationWithoutAVX::NarrowUnsigned };
            return self.emit_vector_operation_without_avx(op, simd_info.lane, lower, upper, dest);
        }
        match (simd_info.lane, signed) {
            (SIMDLane::I16x8, true) => self.assembler.vpacksswb_rrr(upper, lower, dest),
            (SIMDLane::I16x8, false) => self.assembler.vpackuswb_rrr(upper, lower, dest),
            (SIMDLane::I32x4, true) => self.assembler.vpackssdw_rrr(upper, lower, dest),
            (SIMDLane::I32x4, false) => self.assembler.vpackusdw_rrr(upper, lower, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_convert_ff(&mut self, simd_info: SIMDInfo, input: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane) && element_byte_size(simd_info.lane) == 4);
        debug_assert!(simd_info.sign_mode == SIMDSignMode::Signed);
        if self.supports_avx() {
            self.assembler.vcvtdq2ps_rr(input, dest);
        } else {
            self.assembler.cvtdq2ps_rr(input, dest);
        }
    }

    pub fn vector_convert_unsigned_fff(&mut self, src: F, dst: F, scratch: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vpxor_rrr(scratch, scratch, scratch);
        self.assembler.vpblendw_i8rrr(0x55, src, scratch, scratch);
        self.assembler.vpsubd_rrr(scratch, src, dst);
        self.assembler.vcvtdq2ps_rr(scratch, scratch);
        self.assembler.vpsrld_i8rr(1, dst, dst);
        self.assembler.vcvtdq2ps_rr(dst, dst);
        self.assembler.vaddps_rrr(dst, dst, dst);
        self.assembler.vaddps_rrr(scratch, dst, dst);
    }

    pub fn vector_convert_low_unsigned_int32_ffrf(&mut self, input: F, dest: F, scratch_gpr: R, scratch_fpr: F) {
        debug_assert!(self.supports_avx());
        debug_assert!(scratch_fpr != dest);
        self.move_ir(TrustedImm32(0x43300000), scratch_gpr);
        self.vector_splat_int32_rf(scratch_gpr, scratch_fpr);
        self.assembler.vunpcklps_rrr(scratch_fpr, input, dest);
        if self.makes_constants_in_registers() {
            self.move_qr(TrustedImm64(CONVERT_LOW_U_I32_MASKS.0[0].to_bits() as i64), scratch_gpr);
            self.vector_splat_int64_rf(scratch_gpr, scratch_fpr);
        } else {
            self.move_pr(TrustedImmPtr::from_ptr(CONVERT_LOW_U_I32_MASKS.0.as_ptr()), scratch_gpr);
            self.load_vector_mf(Address { base: scratch_gpr, offset: 0 }, scratch_fpr);
        }
        self.assembler.vsubpd_rrr(scratch_fpr, dest, dest);
    }

    pub fn vector_convert_low_signed_int32_ff(&mut self, input: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vcvtdq2pd_rr(input, dest);
        } else {
            self.assembler.cvtdq2pd_rr(input, dest);
        }
    }

    pub fn vector_ushl_fff(&mut self, simd_info: SIMDInfo, input: F, shift: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        assert!(self.supports_avx());
        match simd_info.lane {
            SIMDLane::I8x16 => {}
            SIMDLane::I16x8 => self.assembler.vpsllw_rrr(shift, input, dest),
            SIMDLane::I32x4 => self.assembler.vpslld_rrr(shift, input, dest),
            SIMDLane::I64x2 => self.assembler.vpsllq_rrr(shift, input, dest),
            _ => unreachable!("Invalid lane kind for unsigned vector left shift."),
        }
    }

    pub fn vector_ushl8_fffff(&mut self, input: F, shift: F, dest: F, tmp1: F, tmp2: F) {
        assert!(self.supports_avx());
        let a = &mut self.assembler;
        a.vxorps_rrr(tmp2, tmp2, tmp2);
        a.vpunpcklbw_rrr(tmp2, input, tmp1);
        a.vpsllw_rrr(shift, tmp1, tmp1);
        a.vpunpckhbw_rrr(tmp2, input, tmp2);
        a.vpsllw_rrr(shift, tmp2, tmp2);
        a.vpsllw_i8rr(8, tmp1, tmp1);
        a.vpsllw_i8rr(8, tmp2, tmp2);
        a.vpsrlw_i8rr(8, tmp1, tmp1);
        a.vpsrlw_i8rr(8, tmp2, tmp2);
        a.vpackuswb_rrr(tmp2, tmp1, dest);
    }

    pub fn vector_ushr8_fffff(&mut self, input: F, shift: F, dest: F, tmp1: F, tmp2: F) {
        assert!(self.supports_avx());
        let a = &mut self.assembler;
        a.vxorps_rrr(tmp2, tmp2, tmp2);
        a.vpunpcklbw_rrr(tmp2, input, tmp1);
        a.vpsrlw_rrr(shift, tmp1, tmp1);
        a.vpunpckhbw_rrr(tmp2, input, tmp2);
        a.vpsrlw_rrr(shift, tmp2, tmp2);
        a.vpackuswb_rrr(tmp2, tmp1, dest);
    }

    pub fn vector_sshr8_fffff(&mut self, input: F, shift: F, dest: F, tmp1: F, tmp2: F) {
        assert!(self.supports_avx());
        let a = &mut self.assembler;
        a.vpmovsxbw_rr(input, tmp1);
        a.vpsraw_rrr(shift, tmp1, tmp1);
        a.vpshufd_i8rr(0b00001110, input, tmp2);
        a.vpmovsxbw_rr(tmp2, tmp2);
        a.vpsraw_rrr(shift, tmp2, tmp2);
        a.vpacksswb_rrr(tmp2, tmp1, dest);
    }

    pub fn vector_sshr8_fif(&mut self, simd_info: SIMDInfo, input: F, shift: TrustedImm32, dest: F) {
        assert!(scalar_type_is_integral(simd_info.lane) && simd_info.lane != SIMDLane::I8x16);
        assert!(self.supports_avx());
        match simd_info.lane {
            SIMDLane::I16x8 => self.assembler.vpsraw_i8rr(shift.0 as u8, input, dest),
            SIMDLane::I32x4 => self.assembler.vpsrad_i8rr(shift.0 as u8, input, dest),
            SIMDLane::I64x2 => unreachable!("i64x2 signed shift right is not supported natively on Intel."),
            _ => unreachable!("Invalid lane kind for signed vector right shift."),
        }
    }

    pub fn vector_ushr8_fif(&mut self, simd_info: SIMDInfo, input: F, shift: TrustedImm32, dest: F) {
        assert!(scalar_type_is_integral(simd_info.lane) && simd_info.lane != SIMDLane::I8x16);
        assert!(self.supports_avx());
        match simd_info.lane {
            SIMDLane::I16x8 => self.assembler.vpsrlw_i8rr(shift.0 as u8, input, dest),
            SIMDLane::I32x4 => self.assembler.vpsrld_i8rr(shift.0 as u8, input, dest),
            SIMDLane::I64x2 => self.assembler.vpsrlq_i8rr(shift.0 as u8, input, dest),
            _ => unreachable!("Invalid lane kind for unsigned vector right shift."),
        }
    }

    pub fn vector_ushr_fff(&mut self, simd_info: SIMDInfo, input: F, shift: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        assert!(self.supports_avx());
        match simd_info.lane {
            SIMDLane::I8x16 => {}
            SIMDLane::I16x8 => self.assembler.vpsrlw_rrr(shift, input, dest),
            SIMDLane::I32x4 => self.assembler.vpsrld_rrr(shift, input, dest),
            SIMDLane::I64x2 => self.assembler.vpsrlq_rrr(shift, input, dest),
            _ => unreachable!("Invalid lane kind for unsigned vector right shift."),
        }
    }

    pub fn vector_sshr_fff(&mut self, simd_info: SIMDInfo, input: F, shift: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        assert!(self.supports_avx());
        match simd_info.lane {
            SIMDLane::I8x16 => {}
            SIMDLane::I16x8 => self.assembler.vpsraw_rrr(shift, input, dest),
            SIMDLane::I32x4 => self.assembler.vpsrad_rrr(shift, input, dest),
            SIMDLane::I64x2 => unreachable!("i64x2 signed shift right is not supported natively on Intel."),
            _ => unreachable!("Invalid lane kind for unsigned vector right shift."),
        }
    }

    pub fn vector_splat_avx_rf(&mut self, lane: SIMDLane, src: R, dest: F) {
        self.assembler.vmovq_rr_rx(src, dest);
        match lane {
            SIMDLane::I64x2 => self.assembler.vmovddup_rr(dest, dest),
            SIMDLane::I32x4 => self.assembler.vshufps_i8rrr(0, dest, dest, dest),
            SIMDLane::I8x16 | SIMDLane::I16x8 => {
                if lane == SIMDLane::I8x16 {
                    self.vector_replace_lane_irf(SIMDLane::I8x16, TrustedImm32(1), src, dest);
                }
                self.assembler.vpshuflw_i8rr(0, dest, dest);
                self.assembler.vpunpcklqdq_rrr(dest, dest, dest);
            }
            _ => unreachable!(),
        }
    }

    pub fn vector_splat_rf(&mut self, lane: SIMDLane, src: R, dest: F) {
        if self.supports_avx() {
            return self.vector_splat_avx_rf(lane, src, dest);
        }
        self.assembler.movq_rr_rx(src, dest);
        match lane {
            SIMDLane::I64x2 => {
                if self.supports_sse3() {
                    self.assembler.movddup_rr(dest, dest);
                } else {
                    self.assembler.shufpd_i8rr(0, dest, dest);
                }
            }
            SIMDLane::I32x4 => self.assembler.shufps_i8rr(0, dest, dest),
            SIMDLane::I8x16 | SIMDLane::I16x8 => {
                if lane == SIMDLane::I8x16 {
                    self.vector_replace_lane_irf(SIMDLane::I8x16, TrustedImm32(1), src, dest);
                }
                self.assembler.pshuflw_i8rr(0, dest, dest);
                self.assembler.punpcklqdq_rr(dest, dest);
            }
            _ => unreachable!(),
        }
    }

    pub fn vector_splat_avx_ff(&mut self, lane: SIMDLane, src: F, dest: F) {
        match lane {
            SIMDLane::F32x4 => {
                if src != dest {
                    self.assembler.vpshufd_i8rr(0, src, dest);
                } else {
                    self.assembler.vshufps_i8rrr(0, dest, dest, dest);
                }
            }
            SIMDLane::F64x2 => self.assembler.vmovddup_rr(src, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_splat_ff(&mut self, lane: SIMDLane, src: F, dest: F) {
        if self.supports_avx() {
            return self.vector_splat_avx_ff(lane, src, dest);
        }
        match lane {
            SIMDLane::F32x4 => {
                if src != dest {
                    self.assembler.pshufd_i8rr(0, src, dest);
                } else {
                    self.assembler.shufps_i8rr(0, dest, dest);
                }
            }
            SIMDLane::F64x2 => {
                if self.supports_sse3() {
                    self.assembler.movddup_rr(src, dest);
                } else {
                    if src != dest {
                        self.assembler.movapd_rr(src, dest);
                    }
                    self.assembler.shufpd_i8rr(0, dest, dest);
                }
            }
            _ => unreachable!(),
        }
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

    pub fn vector_add_sat_fff(&mut self, simd_info: SIMDInfo, mut left: F, mut right: F, dest: F) {
        debug_assert!(simd_info.sign_mode != SIMDSignMode::None);
        if dest == right {
            std::mem::swap(&mut left, &mut right);
        }
        let signed = simd_info.sign_mode == SIMDSignMode::Signed;
        if self.supports_avx() {
            match (simd_info.lane, signed) {
                (SIMDLane::I8x16, true) => self.assembler.vpaddsb_rrr(right, left, dest),
                (SIMDLane::I8x16, false) => self.assembler.vpaddusb_rrr(right, left, dest),
                (SIMDLane::I16x8, true) => self.assembler.vpaddsw_rrr(right, left, dest),
                (SIMDLane::I16x8, false) => self.assembler.vpaddusw_rrr(right, left, dest),
                _ => unreachable!(),
            }
            return;
        }
        if left != dest {
            self.assembler.movapd_rr(left, dest);
        }
        match (simd_info.lane, signed) {
            (SIMDLane::I8x16, true) => self.assembler.paddsb_rr(right, dest),
            (SIMDLane::I8x16, false) => self.assembler.paddusb_rr(right, dest),
            (SIMDLane::I16x8, true) => self.assembler.paddsw_rr(right, dest),
            (SIMDLane::I16x8, false) => self.assembler.paddusw_rr(right, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_sub_sat_fff(&mut self, simd_info: SIMDInfo, left: F, mut right: F, dest: F) {
        debug_assert!(scalar_type_is_integral(simd_info.lane));
        let avx = self.supports_avx();
        if !avx && dest == right && dest != left {
            self.move_vector_ff(right, Self::FP_TEMP_REGISTER);
            right = Self::FP_TEMP_REGISTER;
        }
        let signed = simd_info.sign_mode == SIMDSignMode::Signed;
        if avx {
            match (simd_info.lane, signed) {
                (SIMDLane::I8x16, true) => self.assembler.vpsubsb_rrr(right, left, dest),
                (SIMDLane::I8x16, false) => self.assembler.vpsubusb_rrr(right, left, dest),
                (SIMDLane::I16x8, true) => self.assembler.vpsubsw_rrr(right, left, dest),
                (SIMDLane::I16x8, false) => self.assembler.vpsubusw_rrr(right, left, dest),
                _ => unreachable!(),
            }
            return;
        }
        if left != dest {
            self.assembler.movapd_rr(left, dest);
        }
        match (simd_info.lane, signed) {
            (SIMDLane::I8x16, true) => self.assembler.psubsb_rr(right, dest),
            (SIMDLane::I8x16, false) => self.assembler.psubusb_rr(right, dest),
            (SIMDLane::I16x8, true) => self.assembler.psubsw_rr(right, dest),
            (SIMDLane::I16x8, false) => self.assembler.psubusw_rr(right, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_load8_splat_mff(&mut self, address: Address, dest: F, scratch: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vpinsrb_i8mrr(0, address.offset, address.base, dest, dest);
        self.assembler.vpxor_rrr(scratch, scratch, scratch);
        self.assembler.vpshufb_rrr(scratch, dest, dest);
    }

    pub fn vector_load16_splat_mf(&mut self, address: Address, dest: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vpinsrw_i8mrr(0, address.offset, address.base, dest, dest);
        self.assembler.vpshuflw_i8rr(0, dest, dest);
        self.assembler.vpunpcklqdq_rrr(dest, dest, dest);
    }

    pub fn vector_load32_splat_mf(&mut self, address: Address, dest: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vbroadcastss_mr(address.offset, address.base, dest);
    }

    pub fn vector_load64_splat_mf(&mut self, address: Address, dest: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vmovddup_mr(address.offset, address.base, dest);
    }

    pub fn vector_load8_lane_mif(&mut self, address: Address, imm: TrustedImm32, dest: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vpinsrb_i8mrr(imm.0 as u8, address.offset, address.base, dest, dest);
    }

    pub fn vector_load16_lane_mif(&mut self, address: Address, imm: TrustedImm32, dest: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vpinsrw_i8mrr(imm.0 as u8, address.offset, address.base, dest, dest);
    }

    pub fn vector_load32_lane_mif(&mut self, address: Address, imm: TrustedImm32, dest: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vpinsrd_i8mrr(imm.0 as u8, address.offset, address.base, dest, dest);
    }

    pub fn vector_load64_lane_mif(&mut self, address: Address, imm: TrustedImm32, dest: F) {
        debug_assert!(self.supports_avx());
        self.assembler.vpinsrq_i8mrr(imm.0 as u8, address.offset, address.base, dest, dest);
    }

    pub fn vector_store8_lane_fmi(&mut self, src: F, address: Address, imm: TrustedImm32) {
        debug_assert!(self.supports_avx());
        self.assembler.vpextrb_i8rm(imm.0 as u8, src, address.offset, address.base);
    }

    pub fn vector_store16_lane_fmi(&mut self, src: F, address: Address, imm: TrustedImm32) {
        debug_assert!(self.supports_avx());
        self.assembler.vpextrw_i8rm(imm.0 as u8, src, address.offset, address.base);
    }

    pub fn vector_store32_lane_fmi(&mut self, src: F, address: Address, imm: TrustedImm32) {
        debug_assert!(self.supports_avx());
        self.assembler.vpextrd_i8rm(imm.0 as u8, src, address.offset, address.base);
    }

    pub fn vector_store64_lane_fmi(&mut self, src: F, address: Address, imm: TrustedImm32) {
        debug_assert!(self.supports_avx());
        self.assembler.vpextrq_i8rm(imm.0 as u8, src, address.offset, address.base);
    }

    pub fn branch_test128_f(&mut self, cond: super::macro_assembler::ResultCondition, vec: F) -> Jump {
        assert!(self.supports_avx());
        self.assembler.vptest_rr(vec, vec);
        self.jcc(cond.0)
    }

    pub fn vector_any_true_fr(&mut self, vec: F, dest: R) {
        assert!(self.supports_avx());
        self.assembler.vptest_rr(vec, vec);
        self.assembler.set_cc_r(super::macro_assembler::ResultCondition::NonZero.0, dest);
        self.assembler.movzbl_rr(dest, dest);
    }

    pub fn vector_all_true_frf(&mut self, simd_info: SIMDInfo, vec: F, dest: R, scratch: F) {
        assert!(self.supports_avx());
        self.assembler.vpxor_rrr(scratch, scratch, scratch);
        match simd_info.lane {
            SIMDLane::I8x16 => self.assembler.vpcmpeqb_rrr(vec, scratch, scratch),
            SIMDLane::I16x8 => self.assembler.vpcmpeqw_rrr(vec, scratch, scratch),
            SIMDLane::I32x4 => self.assembler.vpcmpeqd_rrr(vec, scratch, scratch),
            SIMDLane::I64x2 => self.assembler.vpcmpeqq_rrr(vec, scratch, scratch),
            _ => unreachable!("Invalid SIMD lane for vector all-true."),
        }
        self.assembler.vptest_rr(scratch, scratch);
        self.assembler.set_cc_r(RelationalCondition::Equal.0, dest);
        self.assembler.movzbl_rr(dest, dest);
    }

    pub fn vector_bitmask_frf(&mut self, simd_info: SIMDInfo, vec: F, dest: R, tmp: F) {
        assert!(self.supports_avx());
        match simd_info.lane {
            SIMDLane::I8x16 => self.assembler.vpmovmskb_rr(vec, dest),
            SIMDLane::I16x8 => {
                self.assembler.vpxor_rrr(tmp, tmp, tmp);
                self.assembler.vpacksswb_rrr(tmp, vec, tmp);
                self.assembler.vpmovmskb_rr(tmp, dest);
            }
            SIMDLane::I32x4 => self.assembler.vmovmskps_rr(vec, dest),
            SIMDLane::I64x2 => self.assembler.vmovmskpd_rr(vec, dest),
            _ => unreachable!("Invalid SIMD lane for vector bitmask."),
        }
    }

    pub fn vector_extadd_pairwise_ffrf(&mut self, simd_info: SIMDInfo, vec: F, dest: F, scratch_gpr: R, scratch_fpr: F) {
        assert!(self.supports_avx());
        self.move_qr(TrustedImm64(1), scratch_gpr);
        let signed = simd_info.sign_mode == SIMDSignMode::Signed;
        match simd_info.lane {
            SIMDLane::I8x16 => {
                self.vector_splat_int8_rf(scratch_gpr, scratch_fpr);
                if signed {
                    self.assembler.vpmaddubsw_rrr(vec, scratch_fpr, dest);
                } else {
                    self.assembler.vpmaddubsw_rrr(scratch_fpr, vec, dest);
                }
            }
            SIMDLane::I16x8 => {
                self.vector_splat_int16_rf(scratch_gpr, scratch_fpr);
                assert!(signed);
                self.assembler.vpmaddwd_rrr(vec, scratch_fpr, dest);
            }
            _ => unreachable!(),
        }
    }

    pub fn vector_extadd_pairwise_unsigned_int16_fff(&mut self, src: F, dest: F, scratch: F) {
        assert!(self.supports_avx());
        debug_assert!(dest != scratch && src != scratch);
        self.assembler.vpsrld_i8rr(16, src, scratch);
        self.assembler.vpblendw_i8rrr(0xAA, scratch, src, dest);
        self.assembler.vpaddd_rrr(scratch, dest, dest);
    }

    pub fn vector_avg_round_fff(&mut self, simd_info: SIMDInfo, mut a: F, mut b: F, dest: F) {
        if dest == b {
            std::mem::swap(&mut a, &mut b);
        }
        let avx = self.supports_avx();
        if !avx && a != dest {
            self.assembler.movapd_rr(a, dest);
        }
        match (simd_info.lane, avx) {
            (SIMDLane::I8x16, true) => self.assembler.vpavgb_rrr(b, a, dest),
            (SIMDLane::I8x16, false) => self.assembler.pavgb_rr(b, dest),
            (SIMDLane::I16x8, true) => self.assembler.vpavgw_rrr(b, a, dest),
            (SIMDLane::I16x8, false) => self.assembler.pavgw_rr(b, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_mul_sat_fffrf(&mut self, a: F, b: F, dest: F, scratch_gpr: R, scratch_fpr: F) {
        assert!(self.supports_avx());
        self.assembler.vpmulhrsw_rrr(b, a, dest);
        self.assembler.movq_i64r(0x8000, scratch_gpr);
        self.vector_splat_rf(SIMDLane::I16x8, scratch_gpr, scratch_fpr);
        self.assembler.vpcmpeqw_rrr(scratch_fpr, dest, scratch_fpr);
        self.assembler.vpxor_rrr(scratch_fpr, dest, dest);
    }

    pub fn vector_zip_lower_fff(&mut self, simd_info: SIMDInfo, n: F, m: F, dest: F) {
        assert!(self.supports_avx());
        match simd_info.lane {
            SIMDLane::I8x16 => self.assembler.vpunpcklbw_rrr(m, n, dest),
            SIMDLane::I16x8 => self.assembler.vpunpcklwd_rrr(m, n, dest),
            SIMDLane::I32x4 => self.assembler.vpunpckldq_rrr(m, n, dest),
            SIMDLane::I64x2 => self.assembler.vpunpcklqdq_rrr(m, n, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_zip_higher_fff(&mut self, simd_info: SIMDInfo, n: F, m: F, dest: F) {
        assert!(self.supports_avx());
        match simd_info.lane {
            SIMDLane::I8x16 => self.assembler.vpunpckhbw_rrr(m, n, dest),
            SIMDLane::I16x8 => self.assembler.vpunpckhwd_rrr(m, n, dest),
            SIMDLane::I32x4 => self.assembler.vpunpckhdq_rrr(m, n, dest),
            SIMDLane::I64x2 => self.assembler.vpunpckhqdq_rrr(m, n, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_unzip_even_fff(&mut self, simd_info: SIMDInfo, n: F, m: F, dest: F) {
        assert!(self.supports_avx());
        match simd_info.lane {
            SIMDLane::I64x2 => self.assembler.vpunpcklqdq_rrr(m, n, dest),
            SIMDLane::I32x4 => self.assembler.vshufps_i8rrr(0x88, m, n, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_unzip_odd_fff(&mut self, simd_info: SIMDInfo, n: F, m: F, dest: F) {
        assert!(self.supports_avx());
        match simd_info.lane {
            SIMDLane::I64x2 => self.assembler.vpunpckhqdq_rrr(m, n, dest),
            SIMDLane::I32x4 => self.assembler.vshufps_i8rrr(0xDD, m, n, dest),
            _ => unreachable!(),
        }
    }

    pub fn vector_extract_pair_ifff(&mut self, simd_info: SIMDInfo, first_lane: TrustedImm32, n: F, m: F, dest: F) {
        assert!(self.supports_avx());
        debug_assert!(simd_info.lane == SIMDLane::I8x16);
        self.assembler.vpalignr_i8rrr(first_lane.0 as u8, n, m, dest);
    }

    pub fn vector_reverse_iff(&mut self, simd_info: SIMDInfo, group_size: TrustedImm32, input: F, dest: F) {
        assert!(self.supports_avx());
        debug_assert!(simd_info.lane == SIMDLane::I32x4 && group_size.0 == 8);
        self.assembler.vpshufd_i8rr(0xB1, input, dest);
    }

    pub fn vector_swizzle_fff(&mut self, a: F, b: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vpshufb_rrr(b, a, dest);
        } else {
            self.emit_vector_operation_without_avx(VectorOperationWithoutAVX::Swizzle, SIMDLane::I8x16, a, b, dest);
        }
    }

    pub fn vector_dot_product_fff(&mut self, a: F, b: F, dest: F) {
        if !self.supports_avx() {
            return self.emit_vector_operation_without_avx(VectorOperationWithoutAVX::DotProduct, SIMDLane::I32x4, a, b, dest);
        }
        self.assembler.vpmaddwd_rrr(b, a, dest);
    }

    fn dup_int16_element(&mut self, lane: u32, src: F, dest: F) {
        debug_assert!(lane < 8);
        let word_shuffle = ((lane % 4) * 0x55) as u8;
        if lane < 4 {
            self.assembler.vpshuflw_i8rr(word_shuffle, src, dest);
        } else {
            self.assembler.vpshufhw_i8rr(word_shuffle, src, dest);
        }
        self.vector_dup_element_iff(SIMDLane::I32x4, TrustedImm32(if lane < 4 { 0 } else { 2 }), dest, dest);
    }
}
