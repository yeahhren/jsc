// Ported from JavaScriptCore assembler/ARM64Assembler.h, BSD-2-Clause, Copyright Apple Inc.

use crate::arm64::assembler::*;
use crate::arm64::registers::{FPRegisterID, RegisterID};
use crate::simd::{element_byte_size, element_count, narrowed_lane, scalar_type_is_integral, SIMDLane};

type R = RegisterID;
type F = FPRegisterID;

const fn v(r: F) -> i32 {
    r as i32
}

const fn e(bits: u32) -> i32 {
    bits as i32
}

fn sz(lane: SIMDLane) -> i32 {
    ARM64Assembler::size_for_integral_simd_op(lane) << 22
}

fn fsz(lane: SIMDLane) -> i32 {
    (ARM64Assembler::size_for_floating_point_simd_op(lane) as i32) << 22
}

macro_rules! simd3 {
    ($size:ident; $($name:ident => $bits:expr),* $(,)?) => {
        $(pub fn $name(&mut self, vd: F, vn: F, vm: F, lane: SIMDLane) {
            self.insn(e($bits) | $size(lane) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
        })*
    };
}

macro_rules! simd2 {
    ($size:ident; $($name:ident => $bits:expr),* $(,)?) => {
        $(pub fn $name(&mut self, vd: F, vn: F, lane: SIMDLane) {
            self.insn(e($bits) | $size(lane) | (v(vn) << 5) | v(vd));
        })*
    };
}

macro_rules! simd3_int_no_i64 {
    ($($name:ident => $bits:expr),* $(,)?) => {
        $(pub fn $name(&mut self, vd: F, vn: F, vm: F, lane: SIMDLane) {
            assert!(lane != SIMDLane::I64x2 && scalar_type_is_integral(lane));
            self.insn(e($bits) | sz(lane) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
        })*
    };
}

macro_rules! narrow {
    ($($name:ident => $bits:expr),* $(,)?) => {
        $(pub fn $name(&mut self, vd: F, vn: F, input_lane: SIMDLane) {
            self.insn(e($bits) | sz(narrowed_lane(input_lane)) | (v(vn) << 5) | v(vd));
        })*
    };
}

macro_rules! extend {
    ($($name:ident => $bits:expr),* $(,)?) => {
        $(pub fn $name(&mut self, vd: F, vn: F, lane: SIMDLane) {
            self.insn(e($bits) | (Self::immh_for_extend(lane) << 19) | (v(vn) << 5) | v(vd));
        })*
    };
}

impl ARM64Assembler {
    pub fn ins(&mut self, vd: F, rn: R, lane: SIMDLane, lane_index: u32) {
        self.insn(Self::simd_general(false, true, Self::encode_lane_and_index(lane, lane_index), 0b0011, Self::x_or_zr(rn), v(vd)));
    }

    pub fn ins_fp(&mut self, vd: F, vn: F, lane: SIMDLane, lane_index: u32) {
        let mut inst = e(0b01101110000000000000010000000000);
        inst |= Self::encode_lane_and_index(lane, lane_index) << 16;
        inst |= v(vn) << 5;
        inst |= v(vd);
        self.insn(inst);
    }

    pub fn umov(&mut self, rd: R, vn: F, lane: SIMDLane, lane_index: u32) {
        debug_assert!(scalar_type_is_integral(lane));
        self.insn(Self::simd_general(false, Self::simd_q_bit(lane), Self::encode_lane_and_index(lane, lane_index), 0b0111, v(vn), Self::x_or_zr(rd)));
    }

    pub fn smov(&mut self, rd: R, vn: F, lane: SIMDLane, lane_index: u32) {
        debug_assert!(scalar_type_is_integral(lane));
        debug_assert!(element_byte_size(lane) < 8);
        self.insn(Self::simd_general(false, element_byte_size(lane) == 4, Self::encode_lane_and_index(lane, lane_index), 0b0101, v(vn), Self::x_or_zr(rd)));
    }

    pub fn dup_element(&mut self, vd: F, vn: F, lane: SIMDLane, lane_index: u32) {
        self.insn(Self::simd_general(false, true, Self::encode_lane_and_index(lane, lane_index), 0b0000, v(vn), v(vd)));
    }

    pub fn dup_general(&mut self, vd: F, rn: R, lane: SIMDLane) {
        debug_assert!(scalar_type_is_integral(lane));
        self.insn(Self::simd_general(false, true, Self::encode_lane_and_index(lane, 0), 0b0001, Self::x_or_zr(rn), v(vd)));
    }

    pub fn fcmeq(&mut self, vd: F, vn: F, vm: F, lane: SIMDLane) {
        self.insn(Self::simd_floating_point_vector_compare(false, false, false, lane, vd, vn, vm));
    }

    pub fn fcmgt(&mut self, vd: F, vn: F, vm: F, lane: SIMDLane) {
        self.insn(Self::simd_floating_point_vector_compare(true, true, false, lane, vd, vn, vm));
    }

    pub fn fcmge(&mut self, vd: F, vn: F, vm: F, lane: SIMDLane) {
        self.insn(Self::simd_floating_point_vector_compare(true, false, false, lane, vd, vn, vm));
    }

    pub fn vector_not(&mut self, vd: F, vn: F) {
        self.insn(e(0b01101110001000000101100000000000) | (v(vn) << 5) | v(vd));
    }

    simd3!(sz;
        cmeq => 0b01101110001000001000110000000000,
        cmhi => 0b01101110001000000011010000000000,
        cmhs => 0b01101110001000000011110000000000,
        cmgt => 0b01001110001000000011010000000000,
        cmge => 0b01001110001000000011110000000000,
        vector_add => 0b01001110001000001000010000000000,
        addpv => 0b01001110001000001011110000000000,
        zip1 => 0b01_001110_00_0_00000_001110_00000_00000,
        zip2 => 0b01_001110_00_0_00000_011110_00000_00000,
        uzip1 => 0b01_001110_00_0_00000_0_0_01_10_00000_00000,
        uzip2 => 0b01_001110_00_0_00000_0_1_01_10_00000_00000,
        trn1 => 0b01_001110_00_0_00000_0_0_10_10_00000_00000,
        trn2 => 0b01_001110_00_0_00000_0_1_10_10_00000_00000,
        vector_sub => 0b01101110001000001000010000000000,
        ushl => 0b01101110001000000100010000000000,
        sshl => 0b01001110001000000100010000000000,
        cmtst => 0b01001110_00_1_00000_10001_1_00000_00000,
        sqadd => 0b01001110001000000000110000000000,
        sqsub => 0b01001110001000000010110000000000,
        uqadd => 0b01101110001000000000110000000000,
        uqsub => 0b01101110001000000010110000000000,
    );

    simd3!(fsz;
        vector_fadd => 0b01001110001000001101010000000000,
        vector_fsub => 0b01001110101000001101010000000000,
        vector_fmul => 0b01101110001000001101110000000000,
        vector_fdiv => 0b01101110001000001111110000000000,
        vector_fmla => 0b01001110001000001100110000000000,
        vector_fmls => 0b01001110101000001100110000000000,
        vector_fmax => 0b01001110001000001111010000000000,
        vector_fmin => 0b01001110101000001111010000000000,
    );

    simd3_int_no_i64!(
        urhadd => 0b01101110001000000001010000000000,
        umax => 0b01101110001000000110010000000000,
        smax => 0b01001110001000000110010000000000,
        umin => 0b01101110001000000110110000000000,
        smin => 0b01001110001000000110110000000000,
    );

    simd2!(sz;
        cmeqz => 0b01_0_01110_00_10000_0100_1_10_00000_00000,
        vector_abs => 0b01001110001000001011100000000000,
        vector_neg => 0b0_1_1_01110_00_10000_01011_10_00000_00000,
    );

    simd2!(fsz;
        vector_fabs => 0b01001110101000001111100000000000,
        vector_fneg => 0b01101110101000001111100000000000,
        vector_fcvtms => 0b01001110001000011011100000000000,
        vector_frintz => 0b01001110101000011001100000000000,
        vector_fcvtns => 0b01001110001000011010100000000000,
        vector_fsqrt => 0b01101110101000011111100000000000,
        vector_fcvtzs => 0b01001110101000011011100000000000,
        vector_fcvtzu => 0b01101110101000011011100000000000,
        vector_frintp => 0b010_01110_1_0_10000_1100_0_10_00000_00000,
        vector_frintn => 0b010_01110_0_0_10000_1100_0_10_00000_00000,
        vector_frintm => 0b010_01110_0_0_10000_1100_1_10_00000_00000,
        vector_scvtf => 0b01001110001000011101100000000000,
    );

    narrow!(
        uqxtn => 0b001_01110_00_10000_10100_10_0000000000,
        sqxtn => 0b00001110001000010100100000000000,
        sqxtn2 => 0b01001110001000010100100000000000,
        sqxtun => 0b00101110001000010010100000000000,
        sqxtun2 => 0b01101110001000010010100000000000,
    );

    extend!(
        uxtl => 0b00101111000000001010010000000000,
        uxtl2 => 0b01101111000000001010010000000000,
        sxtl => 0b000_011110_0000_000_10100_1_00000_00000,
        sxtl2 => 0b0100_11110_0000_000_10100_1_00000_00000,
    );

    pub fn addv(&mut self, vd: F, vn: F, lane: SIMDLane) {
        assert!(lane != SIMDLane::I64x2 && scalar_type_is_integral(lane));
        self.insn(e(0b010_01110_00_11000_11011_10_00000_00000) | sz(lane) | (v(vn) << 5) | v(vd));
    }

    pub fn rev64(&mut self, vd: F, vn: F, lane: SIMDLane) {
        assert!(lane != SIMDLane::I64x2 && scalar_type_is_integral(lane));
        self.insn(e(0b01_001110_00_10000_00000_10_00000_00000) | sz(lane) | (v(vn) << 5) | v(vd));
    }

    pub fn rev32_fp(&mut self, vd: F, vn: F, lane: SIMDLane) {
        assert!(lane == SIMDLane::I8x16 || lane == SIMDLane::I16x8);
        self.insn(e(0b01_101110_00_10000_00000_10_00000_00000) | sz(lane) | (v(vn) << 5) | v(vd));
    }

    pub fn rev16_fp(&mut self, vd: F, vn: F, lane: SIMDLane) {
        debug_assert!(lane == SIMDLane::I8x16);
        self.insn(e(0b01_001110_00_10000_00001_10_00000_00000) | sz(lane) | (v(vn) << 5) | v(vd));
    }

    pub fn ext(&mut self, vd: F, vn: F, vm: F, first_lane: u8, lane: SIMDLane) {
        debug_assert!(lane == SIMDLane::I8x16 && first_lane < element_count(lane));
        self.insn(e(0b01_101110_00_0_00000_0_0000_0_00000_00000) | (v(vm) << 16) | ((first_lane as i32) << 11) | (v(vn) << 5) | v(vd));
    }

    pub fn vector_mul(&mut self, vd: F, vn: F, vm: F, lane: SIMDLane) {
        assert!(lane == SIMDLane::I16x8 || lane == SIMDLane::I32x4);
        self.insn(e(0b010_01110_00_1_00000_10011_1_00000_00000) | sz(lane) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
    }

    pub fn smullv_qu(&mut self, vd: F, vn: F, vm: F, input_lane: SIMDLane, q: bool, u_: bool) {
        assert!(input_lane != SIMDLane::I64x2 && scalar_type_is_integral(input_lane));
        self.insn(e(0b00001110001000001100000000000000) | ((q as i32) << 30) | ((u_ as i32) << 29) | sz(input_lane) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
    }

    pub fn smullv(&mut self, vd: F, vn: F, vm: F, input_lane: SIMDLane) {
        self.smullv_qu(vd, vn, vm, input_lane, false, false);
    }

    pub fn smull2v(&mut self, vd: F, vn: F, vm: F, input_lane: SIMDLane) {
        self.smullv_qu(vd, vn, vm, input_lane, true, false);
    }

    pub fn umullv(&mut self, vd: F, vn: F, vm: F, input_lane: SIMDLane) {
        self.smullv_qu(vd, vn, vm, input_lane, false, true);
    }

    pub fn umull2v(&mut self, vd: F, vn: F, vm: F, input_lane: SIMDLane) {
        self.smullv_qu(vd, vn, vm, input_lane, true, true);
    }

    pub fn smlalv_qu(&mut self, vd: F, vn: F, vm: F, input_lane: SIMDLane, q: bool, u_: bool) {
        assert!(input_lane != SIMDLane::I64x2 && scalar_type_is_integral(input_lane));
        self.insn(e(0b00_0_01110_00_1_00000_10_0_000_00000_00000) | ((q as i32) << 30) | ((u_ as i32) << 29) | sz(input_lane) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
    }

    pub fn smlalv(&mut self, vd: F, vn: F, vm: F, input_lane: SIMDLane) {
        self.smlalv_qu(vd, vn, vm, input_lane, false, false);
    }

    pub fn smlal2v(&mut self, vd: F, vn: F, vm: F, input_lane: SIMDLane) {
        self.smlalv_qu(vd, vn, vm, input_lane, true, false);
    }

    pub fn umlalv(&mut self, vd: F, vn: F, vm: F, input_lane: SIMDLane) {
        self.smlalv_qu(vd, vn, vm, input_lane, false, true);
    }

    pub fn umlal2v(&mut self, vd: F, vn: F, vm: F, input_lane: SIMDLane) {
        self.smlalv_qu(vd, vn, vm, input_lane, true, true);
    }

    pub fn sdotv(&mut self, vd: F, vn: F, vm: F) {
        self.insn(e(0b01001110_10_0_00000_10010_1_00000_00000) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
    }

    pub fn sqrdmlahv(&mut self, vd: F, vn: F, vm: F, lane: SIMDLane) {
        assert!(lane == SIMDLane::I16x8);
        self.insn(e(0b01101110_00_0_00000_100001_00000_00000) | sz(lane) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
    }

    pub fn sqrdmulhv(&mut self, vd: F, vn: F, vm: F, lane: SIMDLane) {
        assert!(lane == SIMDLane::I16x8);
        self.insn(e(0b01101110_00_1_00000_101101_00000_00000) | sz(lane) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
    }

    pub fn encode_lane_and_index_to_hlm(lane: SIMDLane, lane_index: u32) -> i32 {
        match element_byte_size(lane) {
            4 => {
                debug_assert!(lane_index < 4);
                ((((lane_index & 0b10) >> 1) << 11) | ((lane_index & 0b01) << 21)) as i32
            }
            8 => {
                debug_assert!(lane_index < 2);
                (lane_index << 11) as i32
            }
            _ => unreachable!(),
        }
    }

    pub fn vector_fmul_by_element(&mut self, vd: F, vn: F, vm: F, lane: SIMDLane, lane_index: u32) {
        self.insn(e(0b010_01111_1000_0000_1001_0_0_00000_00000) | fsz(lane) | Self::encode_lane_and_index_to_hlm(lane, lane_index) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
    }

    const fn across_size(dest_size: u32) -> i32 {
        match dest_size {
            8 => 0,
            16 => 1,
            32 => 2,
            _ => panic!("dest_size"),
        }
    }

    pub fn umaxv<const DEST_SIZE: u32>(&mut self, vd: F, vn: F) {
        let size = Self::across_size(DEST_SIZE);
        self.insn(e(0b00101110001100001010100000000000) | (1 << 30) | (size << 22) | (v(vn) << 5) | v(vd));
    }

    pub fn uminv<const DEST_SIZE: u32>(&mut self, vd: F, vn: F) {
        let size = Self::across_size(DEST_SIZE);
        self.insn(e(0b00101110001100011010100000000000) | (1 << 30) | (size << 22) | (v(vn) << 5) | v(vd));
    }

    pub fn bsl(&mut self, vd: F, vn: F, vm: F) {
        self.insn(e(0b01101110011000000001110000000000) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
    }

    pub fn vector_eor(&mut self, vd: F, vn: F, vm: F) {
        self.insn(e(0b01101110001000000001110000000000) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
    }

    pub fn vector_cnt(&mut self, vd: F, vn: F, lane: SIMDLane) {
        debug_assert!(lane == SIMDLane::I8x16);
        self.insn(e(0b01001110001000000101100000000000) | sz(lane) | (v(vn) << 5) | v(vd));
    }

    pub fn vector_fcvtps(&mut self, vd: F, vn: F, lane: SIMDLane) {
        debug_assert!(lane == SIMDLane::F32x4 || lane == SIMDLane::F64x2);
        self.insn(e(0b010_01110_1_0_10000_1101_0_10_00000_00000) | fsz(lane) | (v(vn) << 5) | v(vd));
    }

    pub fn immh_for_extend(lane: SIMDLane) -> i32 {
        match element_byte_size(lane) {
            2 => 0b0001,
            4 => 0b0010,
            8 => 0b0100,
            _ => unreachable!(),
        }
    }

    pub fn fcvtl(&mut self, vd: F, vn: F, lane: SIMDLane) {
        debug_assert!(lane == SIMDLane::F32x4);
        self.insn(e(0b00001110011000010111100000000000) | (v(vn) << 5) | v(vd));
    }

    pub fn fcvtn(&mut self, vd: F, vn: F, lane: SIMDLane) {
        debug_assert!(lane == SIMDLane::F64x2);
        self.insn(e(0b00001110011000010110100000000000) | (v(vn) << 5) | v(vd));
    }

    fn shift_imm(lane: SIMDLane, shift: u8) -> i32 {
        let immh = element_byte_size(lane) | ((shift as u32 & 0b0111000) >> 3);
        let immb = shift as u32 & 0b0111;
        debug_assert!(immh != 0 && immh & !0b1111 == 0);
        ((immh << 19) | (immb << 16)) as i32
    }

    pub fn sshr_vi(&mut self, vd: F, vn: F, shift: u8, lane: SIMDLane) {
        let max_shift = (element_byte_size(lane) * 8) as u8;
        debug_assert!(shift != 0 && shift <= max_shift);
        self.insn(e(0b010_011110_0000_000_000001_00000_00000) | Self::shift_imm(lane, max_shift - shift) | (v(vn) << 5) | v(vd));
    }

    pub fn ushr_vi(&mut self, vd: F, vn: F, shift: u8, lane: SIMDLane) {
        let max_shift = (element_byte_size(lane) * 8) as u8;
        debug_assert!(shift != 0 && shift <= max_shift);
        self.insn(e(0b011_011110_0000_000_000001_00000_00000) | Self::shift_imm(lane, max_shift - shift) | (v(vn) << 5) | v(vd));
    }

    pub fn shl_vi(&mut self, vd: F, vn: F, shift: u8, lane: SIMDLane) {
        debug_assert!((shift as u32) < element_byte_size(lane) * 8);
        self.insn(e(0b010_011110_0000_000_010101_00000_00000) | Self::shift_imm(lane, shift) | (v(vn) << 5) | v(vd));
    }

    pub fn shrn(&mut self, narrowed: SIMDLane, vd: F, vn: F, shift: u8) {
        let dest_bit_size: u32 = match narrowed {
            SIMDLane::I8x16 => 8,
            SIMDLane::I16x8 => 16,
            SIMDLane::I32x4 => 32,
            _ => panic!("SHRN destination lane must be i8x16, i16x8, or i32x4"),
        };
        debug_assert!(shift > 0 && shift as u32 <= dest_bit_size);
        let immhb = dest_bit_size * 2 - shift as u32;
        self.insn(e(0b000_011110_0000_000_100001_00000_00000) | ((immhb >> 3) << 19) as i32 | ((immhb & 0b111) << 16) as i32 | (v(vn) << 5) | v(vd));
    }

    simd2!(fsz;
        vector_ucvtf => 0b01101110001000011101100000000000,
    );

    pub fn vector_saddlp(&mut self, vd: F, vn: F, lane: SIMDLane) {
        assert!(lane != SIMDLane::I64x2 && scalar_type_is_integral(lane));
        self.insn(e(0b010_01110_00_10000_00_0_10_10_00000_00000) | sz(lane) | (v(vn) << 5) | v(vd));
    }

    pub fn vector_uaddlp(&mut self, vd: F, vn: F, lane: SIMDLane) {
        assert!(lane != SIMDLane::I64x2 && scalar_type_is_integral(lane));
        self.insn(e(0b011_01110_00_10000_00_0_10_10_00000_00000) | sz(lane) | (v(vn) << 5) | v(vd));
    }

    pub fn xar(&mut self, vd: F, vn: F, vm: F, imm6: u8) {
        debug_assert!(imm6 < 64);
        self.insn(e(0b11001110100_00000_000000_00000_00000) | (v(vm) << 16) | ((imm6 as i32) << 10) | (v(vn) << 5) | v(vd));
    }

    pub fn eor3(&mut self, vd: F, vn: F, vm: F, va: F) {
        self.insn(e(0b110011100_00_00000_0_00000_00000_00000) | (v(vm) << 16) | (v(va) << 10) | (v(vn) << 5) | v(vd));
    }

    pub fn tbl(&mut self, vd: F, vn: F, vm: F) {
        self.insn(e(0b00001110000000000000000000000000) | (1 << 30) | (v(vm) << 16) | (v(vn) << 5) | v(vd));
    }

    pub const fn is_consecutive_vector_register_pair(first: F, second: F) -> bool {
        second as u32 == ((first as u32 + 1) & 31)
    }

    pub fn tbl2(&mut self, vd: F, vn: F, vn2: F, vm: F) {
        assert!(Self::is_consecutive_vector_register_pair(vn, vn2));
        self.insn(e(0b00001110000000000000000000000000) | (1 << 30) | (v(vm) << 16) | (1 << 13) | (v(vn) << 5) | v(vd));
    }

    pub fn ld1r<const D: i32>(&mut self, vt: F, rn: R) {
        let size_encoding = match D {
            8 => 0,
            16 => 1,
            32 => 2,
            64 => 3,
            _ => unreachable!(),
        };
        self.insn(e(0b01001101010000001100000000000000) | (size_encoding << 10) | (Self::x_or_sp(rn) << 5) | v(vt));
    }

    fn lane_load_store_fields<const D: i32>(lane_index: i32) -> i32 {
        let l = lane_index as u32;
        let (q, s, size, opcode): (u32, u32, u32, u32) = match D {
            8 => {
                assert!(l < 16);
                ((l >> 3) & 1, (l >> 2) & 1, l & 0b11, 0)
            }
            16 => {
                assert!(l < 8);
                ((l >> 2) & 1, (l >> 1) & 1, (l & 1) << 1, 1)
            }
            32 => {
                assert!(l < 4);
                ((l >> 1) & 1, l & 1, 0, 2)
            }
            64 => {
                assert!(l < 2);
                (l & 1, 0, 1, 2)
            }
            _ => unreachable!(),
        };
        ((q << 30) | (opcode << 14) | (s << 12) | (size << 10)) as i32
    }

    pub fn ld1<const D: i32>(&mut self, vt: F, rn: R, lane_index: i32) {
        self.insn(e(0b00001101010000000000000000000000) | Self::lane_load_store_fields::<D>(lane_index) | (Self::x_or_sp(rn) << 5) | v(vt));
    }

    pub fn st1<const D: i32>(&mut self, vt: F, rn: R, lane_index: i32) {
        self.insn(e(0b0_0_0011010_0_0_000000000000000000000) | Self::lane_load_store_fields::<D>(lane_index) | (Self::x_or_sp(rn) << 5) | v(vt));
    }

    pub fn mov<const D: i32>(&mut self, rd: R, rm: R) {
        if is_sp(rd) && is_zr(rm) {
            let imm = if D == 64 { LogicalImmediate::create64(1) } else { LogicalImmediate::create32(1) };
            self.and_imm::<D, false>(rd, rm, imm);
        } else if is_zr(rd) && is_sp(rm) {
            self.nop();
        } else if is_sp(rd) || is_sp(rm) {
            self.add_imm::<D, false>(rd, rm, UInt12::new(0), 0);
        } else {
            self.orr::<D>(rd, RegisterID::Zr, rm);
        }
    }

    pub fn movi_logical<const D: i32>(&mut self, rd: R, imm: LogicalImmediate) {
        self.orr_imm::<D>(rd, RegisterID::Zr, imm);
    }

    pub fn movi<const D: i32, const LANEWIDTH: i32>(&mut self, rd: F, imm: u8) {
        const { assert!(D == 64 || D == 128) };
        const { assert!(LANEWIDTH == 8 || LANEWIDTH == 64) };
        self.insn(Self::simd_move_immediate(D == 128, LANEWIDTH == 64, 0b1110, false, imm, rd));
    }

    fn shifted_cmode<const LANEWIDTH: i32>(mode: ShiftMode, shift: u8) -> u8 {
        match mode {
            ShiftMode::MSL => {
                debug_assert!(LANEWIDTH == 32 && (shift == 8 || shift == 16));
                0b1100 | ((shift >> 4) & 1)
            }
            ShiftMode::LSL if LANEWIDTH == 16 => {
                debug_assert!(shift == 0 || shift == 8);
                0b1000 | (shift >> 2)
            }
            ShiftMode::LSL => {
                debug_assert!(shift == 0 || shift == 8 || shift == 16 || shift == 24);
                shift >> 2
            }
        }
    }

    pub fn movi_shift<const D: i32, const LANEWIDTH: i32>(&mut self, rd: F, imm: u8, shift: u8, mode: ShiftMode) {
        const { assert!(D == 64 || D == 128) };
        const { assert!(LANEWIDTH == 16 || LANEWIDTH == 32) };
        let cmode = Self::shifted_cmode::<LANEWIDTH>(mode, shift);
        self.insn(Self::simd_move_immediate(D == 128, false, cmode, false, imm, rd));
    }

    pub fn mvni<const D: i32, const LANEWIDTH: i32>(&mut self, rd: F, imm: u8, shift: u8, mode: ShiftMode) {
        const { assert!(D == 64 || D == 128) };
        const { assert!(LANEWIDTH == 16 || LANEWIDTH == 32) };
        let cmode = Self::shifted_cmode::<LANEWIDTH>(mode, shift);
        self.insn(Self::simd_move_immediate(D == 128, true, cmode, false, imm, rd));
    }

    pub fn fmov_v<const D: i32, const LANEWIDTH: i32>(&mut self, rd: F, value: u64) {
        const { assert!(D == 64 || D == 128) };
        const { assert!(LANEWIDTH == 16 || LANEWIDTH == 32 || LANEWIDTH == 64) };
        const { assert!(LANEWIDTH != 64 || D == 128) };
        match LANEWIDTH {
            64 => {
                let imm8 = Self::encode_fp_imm::<64>(value) as u8;
                self.insn(Self::simd_move_immediate(true, true, 0b1111, false, imm8, rd));
            }
            32 => {
                let imm8 = Self::encode_fp_imm::<32>(value) as u8;
                self.insn(Self::simd_move_immediate(D == 128, false, 0b1111, false, imm8, rd));
            }
            _ => {
                let imm8 = Self::encode_fp_imm::<16>(value) as u8;
                self.insn(Self::simd_move_immediate(D == 128, false, 0b1111, true, imm8, rd));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShiftMode {
    LSL,
    MSL,
}
