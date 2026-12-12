// Ported from JavaScriptCore assembler/ARM64Assembler.h, BSD-2-Clause, Copyright Apple Inc.

use crate::arm64::assembler::*;
use crate::arm64::registers::{FPRegisterID, RegisterID};

type R = RegisterID;
type F = FPRegisterID;

const fn ds(datasize: i32) -> Datasize {
    datasize_of(datasize)
}

const fn fp_load(datasize: i32) -> MemOp {
    if datasize == 128 {
        MEM_OP_LOAD_V128
    } else {
        MEM_OP_LOAD
    }
}

const fn fp_store(datasize: i32) -> MemOp {
    if datasize == 128 {
        MEM_OP_STORE_V128
    } else {
        MEM_OP_STORE
    }
}

pub type ExoticAtomicLoadStoreOp = i32;
pub const EXOTIC_ATOMIC_LOAD_STORE_OP_ADD: ExoticAtomicLoadStoreOp = 0b0_000_00;
pub const EXOTIC_ATOMIC_LOAD_STORE_OP_CLEAR: ExoticAtomicLoadStoreOp = 0b0_001_00;
pub const EXOTIC_ATOMIC_LOAD_STORE_OP_XOR: ExoticAtomicLoadStoreOp = 0b0_010_00;
pub const EXOTIC_ATOMIC_LOAD_STORE_OP_SET: ExoticAtomicLoadStoreOp = 0b0_011_00;
pub const EXOTIC_ATOMIC_LOAD_STORE_OP_SWAP: ExoticAtomicLoadStoreOp = 0b1_000_00;

macro_rules! fp1 {
    ($($name:ident => $op:ident),* $(,)?) => {
        $(pub fn $name<const D: i32>(&mut self, vd: F, vn: F) {
            self.insn(Self::floating_point_data_processing_1_source(ds(D), $op, vn, vd));
        })*
    };
}

macro_rules! fp2 {
    ($($name:ident => $op:ident),* $(,)?) => {
        $(pub fn $name<const D: i32>(&mut self, vd: F, vn: F, vm: F) {
            self.insn(Self::floating_point_data_processing_2_source(ds(D), vm, $op, vn, vd));
        })*
    };
}

macro_rules! fp_to_int {
    ($($name:ident => $op:ident),* $(,)?) => {
        $(pub fn $name<const DST: i32, const SRC: i32>(&mut self, rd: R, vn: F) {
            self.insn(Self::floating_point_integer_conversions_fr(ds(DST), ds(SRC), $op, vn, rd));
        })*
    };
}

macro_rules! fp4 {
    ($($name:ident => $op:ident),* $(,)?) => {
        $(pub fn $name<const D: i32>(&mut self, vd: F, vn: F) {
            self.insn(Self::floating_point_data_processing_4_source(ds(D), $op, vn, vd));
        })*
    };
}

impl ARM64Assembler {
    fp1!(fabs => FP_DATA_OP_FABS, fneg => FP_DATA_OP_FNEG, fsqrt => FP_DATA_OP_FSQRT, frinta => FP_DATA_OP_FRINTA, frinti => FP_DATA_OP_FRINTI,
        frintm => FP_DATA_OP_FRINTM, frintn => FP_DATA_OP_FRINTN, frintp => FP_DATA_OP_FRINTP, frintx => FP_DATA_OP_FRINTX, frintz => FP_DATA_OP_FRINTZ);
    fp2!(fadd => FP_DATA_OP_FADD, fdiv => FP_DATA_OP_FDIV, fmax => FP_DATA_OP_FMAX, fmaxnm => FP_DATA_OP_FMAXNM, fmin => FP_DATA_OP_FMIN,
        fminnm => FP_DATA_OP_FMINNM, fmul => FP_DATA_OP_FMUL, fnmul => FP_DATA_OP_FNMUL, fsub => FP_DATA_OP_FSUB);
    fp_to_int!(fcvtas => FP_INT_CONV_OP_FCVTAS, fcvtau => FP_INT_CONV_OP_FCVTAU, fcvtms => FP_INT_CONV_OP_FCVTMS, fcvtmu => FP_INT_CONV_OP_FCVTMU,
        fcvtns => FP_INT_CONV_OP_FCVTNS, fcvtnu => FP_INT_CONV_OP_FCVTNU, fcvtps => FP_INT_CONV_OP_FCVTPS, fcvtpu => FP_INT_CONV_OP_FCVTPU,
        fcvtzs => FP_INT_CONV_OP_FCVTZS, fcvtzu => FP_INT_CONV_OP_FCVTZU);
    fp4!(frint32x => FP_DATA_OP_FRINT32X, frint32z => FP_DATA_OP_FRINT32Z, frint64x => FP_DATA_OP_FRINT64X, frint64z => FP_DATA_OP_FRINT64Z);

    pub fn fccmp<const D: i32>(&mut self, vn: F, vm: F, nzcv: i32, cond: Condition) {
        self.insn(Self::floating_point_conditional_compare(ds(D), vm, cond, vn, FP_COND_CMP_OP_FCMP, nzcv));
    }

    pub fn fccmpe<const D: i32>(&mut self, vn: F, vm: F, nzcv: i32, cond: Condition) {
        self.insn(Self::floating_point_conditional_compare(ds(D), vm, cond, vn, FP_COND_CMP_OP_FCMPE, nzcv));
    }

    pub fn fcmp<const D: i32>(&mut self, vn: F, vm: F) {
        self.insn(Self::floating_point_compare(ds(D), vm, vn, FP_CMP_OP_FCMP));
    }

    pub fn fcmp_0<const D: i32>(&mut self, vn: F) {
        self.insn(Self::floating_point_compare(ds(D), FPRegisterID::Q0, vn, FP_CMP_OP_FCMP0));
    }

    pub fn fcmpe<const D: i32>(&mut self, vn: F, vm: F) {
        self.insn(Self::floating_point_compare(ds(D), vm, vn, FP_CMP_OP_FCMPE));
    }

    pub fn fcmpe_0<const D: i32>(&mut self, vn: F) {
        self.insn(Self::floating_point_compare(ds(D), FPRegisterID::Q0, vn, FP_CMP_OP_FCMPE0));
    }

    pub fn fcsel<const D: i32>(&mut self, vd: F, vn: F, vm: F, cond: Condition) {
        self.insn(Self::floating_point_conditional_select(ds(D), vm, cond, vn, vd));
    }

    pub fn fcvt<const DST: i32, const SRC: i32>(&mut self, vd: F, vn: F) {
        debug_assert!(DST != SRC);
        let type_ = if SRC == 64 {
            DATASIZE_64
        } else if SRC == 32 {
            DATASIZE_32
        } else {
            DATASIZE_16
        };
        let opcode = if DST == 64 {
            FP_DATA_OP_FCVT_TO_DOUBLE
        } else if DST == 32 {
            FP_DATA_OP_FCVT_TO_SINGLE
        } else {
            FP_DATA_OP_FCVT_TO_HALF
        };
        self.insn(Self::floating_point_data_processing_1_source(type_, opcode, vn, vd));
    }

    pub fn fmadd<const D: i32>(&mut self, vd: F, vn: F, vm: F, va: F) {
        self.insn(Self::floating_point_data_processing_3_source(ds(D), false, vm, ADD_OP_ADD, va, vn, vd));
    }

    pub fn fmsub<const D: i32>(&mut self, vd: F, vn: F, vm: F, va: F) {
        self.insn(Self::floating_point_data_processing_3_source(ds(D), false, vm, ADD_OP_SUB, va, vn, vd));
    }

    pub fn fnmadd<const D: i32>(&mut self, vd: F, vn: F, vm: F, va: F) {
        self.insn(Self::floating_point_data_processing_3_source(ds(D), true, vm, ADD_OP_ADD, va, vn, vd));
    }

    pub fn fnmsub<const D: i32>(&mut self, vd: F, vn: F, vm: F, va: F) {
        self.insn(Self::floating_point_data_processing_3_source(ds(D), true, vm, ADD_OP_SUB, va, vn, vd));
    }

    pub fn fmov<const D: i32>(&mut self, vd: F, vn: F) {
        self.insn(Self::floating_point_data_processing_1_source(ds(D), FP_DATA_OP_FMOV, vn, vd));
    }

    pub fn fmov_x_to_q<const D: i32>(&mut self, vd: F, rn: R) {
        self.insn(Self::floating_point_integer_conversions_rf(if D == 64 { DATASIZE_64 } else { DATASIZE_32 }, ds(D), FP_INT_CONV_OP_FMOV_XTOQ, rn, vd));
    }

    pub fn fmov_q_to_x<const D: i32>(&mut self, rd: R, vn: F) {
        self.insn(Self::floating_point_integer_conversions_fr(if D == 64 { DATASIZE_64 } else { DATASIZE_32 }, ds(D), FP_INT_CONV_OP_FMOV_QTOX, vn, rd));
    }

    pub fn fmov_imm<const D: i32>(&mut self, vd: F, imm: u64) {
        self.insn(Self::floating_point_immediate(ds(D), Self::encode_fp_imm::<D>(imm), vd));
    }

    pub fn fmov_top_x_to_q(&mut self, vd: F, rn: R) {
        self.insn(Self::floating_point_integer_conversions_rf(DATASIZE_64, DATASIZE_128, FP_INT_CONV_OP_FMOV_XTOQ_TOP, rn, vd));
    }

    pub fn fmov_top_q_to_x(&mut self, rd: R, vn: F) {
        self.insn(Self::floating_point_integer_conversions_fr(DATASIZE_64, DATASIZE_128, FP_INT_CONV_OP_FMOV_QTOX_TOP, vn, rd));
    }

    pub fn vand<const D: i32>(&mut self, vd: F, vn: F, vm: F) {
        self.insn(Self::vector_data_processing_logical(D, SIMD_LOGICAL_OP_AND, vm, vn, vd));
    }

    pub fn vorr<const D: i32>(&mut self, vd: F, vn: F, vm: F) {
        self.insn(Self::vector_data_processing_logical(D, SIMD_LOGICAL_OP_ORR, vm, vn, vd));
    }

    pub fn vbic<const D: i32>(&mut self, vd: F, vn: F, vm: F) {
        self.insn(Self::vector_data_processing_logical(D, SIMD_LOGICAL_OP_BIC, vm, vn, vd));
    }

    pub fn ldr_fp<const D: i32>(&mut self, rt: F, rn: R, rm: R) {
        self.ldr_fp_ext::<D>(rt, rn, rm, ExtendType::UXTX, 0);
    }

    pub fn ldr_fp_ext<const D: i32>(&mut self, rt: F, rn: R, rm: R, extend: ExtendType, amount: i32) {
        self.insn(Self::load_store_register_register_offset(
            memopsize_of(D),
            true,
            fp_load(D),
            rm,
            extend,
            Self::encode_shift_amount::<D>(amount) != 0,
            rn,
            rt,
        ));
    }

    pub fn ldr_fp_pimm<const D: i32>(&mut self, rt: F, rn: R, pimm: u32) {
        self.insn(Self::load_store_register_unsigned_immediate(memopsize_of(D), true, fp_load(D), Self::encode_positive_immediate::<D>(pimm), rn, rt));
    }

    pub fn ldr_fp_post<const D: i32>(&mut self, rt: F, rn: R, simm: PostIndex) {
        self.insn(Self::load_store_register_post_index(memopsize_of(D), true, fp_load(D), simm.0, rn, rt));
    }

    pub fn ldr_fp_pre<const D: i32>(&mut self, rt: F, rn: R, simm: PreIndex) {
        self.insn(Self::load_store_register_pre_index(memopsize_of(D), true, fp_load(D), simm.0, rn, rt));
    }

    pub fn ldr_fp_literal<const D: i32>(&mut self, rt: F, offset: i32) {
        debug_assert!(D == 32 || D == 64 || D == 128);
        debug_assert!(offset & 3 == 0);
        let op = if D == 128 {
            LDR_LITERAL_OP_128BIT
        } else if D == 64 {
            LDR_LITERAL_OP_64BIT
        } else {
            LDR_LITERAL_OP_32BIT
        };
        self.insn(Self::load_register_literal(op, true, offset >> 2, rt));
    }

    pub fn ldur_fp<const D: i32>(&mut self, rt: F, rn: R, simm: i32) {
        self.insn(Self::load_store_register_unscaled_immediate(memopsize_of(D), true, fp_load(D), simm, rn, rt));
    }

    pub fn scvtf<const DST: i32, const SRC: i32>(&mut self, vd: F, rn: R) {
        self.insn(Self::floating_point_integer_conversions_rf(ds(SRC), ds(DST), FP_INT_CONV_OP_SCVTF, rn, vd));
    }

    pub fn ucvtf<const DST: i32, const SRC: i32>(&mut self, vd: F, rn: R) {
        self.insn(Self::floating_point_integer_conversions_rf(ds(SRC), ds(DST), FP_INT_CONV_OP_UCVTF, rn, vd));
    }

    pub fn str_fp<const D: i32>(&mut self, rt: F, rn: R, rm: R) {
        self.str_fp_ext::<D>(rt, rn, rm, ExtendType::UXTX, 0);
    }

    pub fn str_fp_ext<const D: i32>(&mut self, rt: F, rn: R, rm: R, extend: ExtendType, amount: i32) {
        self.insn(Self::load_store_register_register_offset(
            memopsize_of(D),
            true,
            fp_store(D),
            rm,
            extend,
            Self::encode_shift_amount::<D>(amount) != 0,
            rn,
            rt,
        ));
    }

    pub fn str_fp_pimm<const D: i32>(&mut self, rt: F, rn: R, pimm: u32) {
        self.insn(Self::load_store_register_unsigned_immediate(memopsize_of(D), true, fp_store(D), Self::encode_positive_immediate::<D>(pimm), rn, rt));
    }

    pub fn str_fp_post<const D: i32>(&mut self, rt: F, rn: R, simm: PostIndex) {
        self.insn(Self::load_store_register_post_index(memopsize_of(D), true, fp_store(D), simm.0, rn, rt));
    }

    pub fn str_fp_pre<const D: i32>(&mut self, rt: F, rn: R, simm: PreIndex) {
        self.insn(Self::load_store_register_pre_index(memopsize_of(D), true, fp_store(D), simm.0, rn, rt));
    }

    pub fn stur_fp<const D: i32>(&mut self, rt: F, rn: R, simm: i32) {
        self.insn(Self::load_store_register_unscaled_immediate(memopsize_of(D), true, fp_store(D), simm, rn, rt));
    }

    pub fn fjcvtzs(&mut self, rd: R, dn: F) {
        self.insn(Self::fjcvtzs_insn(dn, rd));
    }

    pub fn exotic_atomic_load_store(
        size: MemOpSize,
        op: ExoticAtomicLoadStoreOp,
        load_fence: ExoticLoadFence,
        store_fence: ExoticStoreFence,
        rs: R,
        rt: R,
        rn: R,
    ) -> i32 {
        debug_assert!(load_fence == EXOTIC_LOAD_FENCE_NONE || !is_zr(rt));
        0b00111000_00100000_00000000_00000000u32 as i32
            | size << 30
            | load_fence << 23
            | store_fence << 22
            | Self::x_or_zr(rs) << 16
            | op << 10
            | Self::x_or_sp(rn) << 5
            | Self::x_or_zr(rt)
    }

    pub fn exotic_atomic_cas(size: MemOpSize, load_fence: ExoticLoadFence, store_fence: ExoticStoreFence, rs: R, rt: R, rn: R) -> i32 {
        0b00001000_10100000_01111100_00000000u32 as i32
            | size << 30
            | load_fence << 22
            | Self::x_or_zr(rs) << 16
            | store_fence << 15
            | Self::x_or_sp(rn) << 5
            | Self::x_or_zr(rt)
    }

    pub fn ldaddal<const D: i32>(&mut self, rs: R, rt: R, rn: R) {
        self.insn(Self::exotic_atomic_load_store(memopsize_of(D), EXOTIC_ATOMIC_LOAD_STORE_OP_ADD, EXOTIC_LOAD_FENCE_ACQUIRE, EXOTIC_STORE_FENCE_RELEASE, rs, rt, rn));
    }

    pub fn ldeoral<const D: i32>(&mut self, rs: R, rt: R, rn: R) {
        self.insn(Self::exotic_atomic_load_store(memopsize_of(D), EXOTIC_ATOMIC_LOAD_STORE_OP_XOR, EXOTIC_LOAD_FENCE_ACQUIRE, EXOTIC_STORE_FENCE_RELEASE, rs, rt, rn));
    }

    pub fn ldclral<const D: i32>(&mut self, rs: R, rt: R, rn: R) {
        self.insn(Self::exotic_atomic_load_store(memopsize_of(D), EXOTIC_ATOMIC_LOAD_STORE_OP_CLEAR, EXOTIC_LOAD_FENCE_ACQUIRE, EXOTIC_STORE_FENCE_RELEASE, rs, rt, rn));
    }

    pub fn ldsetal<const D: i32>(&mut self, rs: R, rt: R, rn: R) {
        self.insn(Self::exotic_atomic_load_store(memopsize_of(D), EXOTIC_ATOMIC_LOAD_STORE_OP_SET, EXOTIC_LOAD_FENCE_ACQUIRE, EXOTIC_STORE_FENCE_RELEASE, rs, rt, rn));
    }

    pub fn swpal<const D: i32>(&mut self, rs: R, rt: R, rn: R) {
        self.insn(Self::exotic_atomic_load_store(memopsize_of(D), EXOTIC_ATOMIC_LOAD_STORE_OP_SWAP, EXOTIC_LOAD_FENCE_ACQUIRE, EXOTIC_STORE_FENCE_RELEASE, rs, rt, rn));
    }

    pub fn casal<const D: i32>(&mut self, rs: R, rt: R, rn: R) {
        self.insn(Self::exotic_atomic_cas(memopsize_of(D), EXOTIC_LOAD_FENCE_ACQUIRE, EXOTIC_STORE_FENCE_RELEASE, rs, rt, rn));
    }
}
