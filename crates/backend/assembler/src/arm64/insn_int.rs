// Ported from JavaScriptCore assembler/ARM64Assembler.h, BSD-2-Clause, Copyright Apple Inc.

use crate::arm64::assembler::*;
use crate::arm64::registers::{FPRegisterID, RegisterID};

type R = RegisterID;
type F = FPRegisterID;
const ZR: R = RegisterID::Zr;

const fn ds(datasize: i32) -> Datasize {
    datasize_of(datasize)
}

impl ARM64Assembler {
    pub fn adc<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R) {
        self.insn(Self::add_subtract_with_carry(ds(D), ADD_OP_ADD, SF, rm, rn, rd));
    }

    pub fn add_imm<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, imm12: UInt12, shift: i32) {
        debug_assert!(shift == 0 || shift == 12);
        debug_assert!(!is_sp(rd) || !SF);
        self.insn(Self::add_subtract_immediate(ds(D), ADD_OP_ADD, SF, (shift == 12) as i32, imm12.0, rn, rd));
    }

    pub fn add<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R) {
        let (mut rn, mut rm) = (rn, rm);
        if is_sp(rm) && !is_sp(rn) {
            std::mem::swap(&mut rn, &mut rm);
        }
        debug_assert!(!is_sp(rd) || !SF);
        debug_assert!(!is_sp(rm));
        self.add_shift::<D, SF>(rd, rn, rm, ShiftType::LSL, 0);
    }

    pub fn add_ext<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        debug_assert!(!is_sp(rd) || !SF);
        self.insn(Self::add_subtract_extended_register(ds(D), ADD_OP_ADD, SF, rm, extend, amount, rn, rd));
    }

    pub fn add_shift<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R, shift: ShiftType, amount: i32) {
        if is_sp(rd) || is_sp(rn) {
            debug_assert!(!is_sp(rd) || !SF);
            debug_assert!(shift == ShiftType::LSL);
            debug_assert!(!is_sp(rm));
            self.add_ext::<D, SF>(rd, rn, rm, if D == 64 { ExtendType::UXTX } else { ExtendType::UXTW }, amount);
        } else {
            self.insn(Self::add_subtract_shifted_register(ds(D), ADD_OP_ADD, SF, shift, rm, amount, rn, rd));
        }
    }

    pub fn add_fff(&mut self, rd: FPRegisterID, rn: FPRegisterID, rm: FPRegisterID) {
        self.insn((0b01_0_11110_11_1_00000_10000_1_00000_00000u32 | ((rm as u32) << 16) | ((rn as u32) << 5) | rd as u32) as i32);
    }

    pub fn adr(&mut self, rd: R, offset: i32) {
        self.insn(Self::pc_relative(false, offset, rd));
    }

    pub fn adrp(&mut self, rd: R, offset: i64) {
        debug_assert!(offset & 0xfff == 0);
        debug_assert!((-(1i64 << 32)..(1i64 << 32)).contains(&offset));
        self.insn(Self::pc_relative(true, (offset >> 12) as i32, rd));
    }

    pub fn and_<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R) {
        self.and_shift::<D, SF>(rd, rn, rm, ShiftType::LSL, 0);
    }

    pub fn and_shift<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R, shift: ShiftType, amount: i32) {
        self.insn(Self::logical_shifted_register(ds(D), if SF { LOGICAL_OP_ANDS } else { LOGICAL_OP_AND }, shift, false, rm, amount, rn, rd));
    }

    pub fn and_imm<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, imm: LogicalImmediate) {
        self.insn(Self::logical_immediate(ds(D), if SF { LOGICAL_OP_ANDS } else { LOGICAL_OP_AND }, imm.value(), rn, rd));
    }

    pub fn asr_imm<const D: i32>(&mut self, rd: R, rn: R, shift: i32) {
        debug_assert!(shift >= 0 && shift < D);
        self.sbfm::<D>(rd, rn, shift, D - 1);
    }

    pub fn asr<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.asrv::<D>(rd, rn, rm);
    }

    pub fn asrv<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.insn(Self::data_processing_2_source(ds(D), rm, DATA_OP_ASRV, rn, rd));
    }

    pub fn b(&mut self) {
        self.insn(Self::unconditional_branch_immediate(false, 0));
    }

    pub fn b_cond(&mut self, cond: Condition, offset: i32) {
        debug_assert!(offset & 3 == 0);
        let offset = offset >> 2;
        debug_assert!(offset == (offset << 13) >> 13);
        self.insn(Self::conditional_branch_immediate(offset, cond));
    }

    pub fn bfc<const D: i32>(&mut self, rd: R, lsb: i32, width: i32) {
        self.bfi::<D>(rd, ZR, lsb, width);
    }

    pub fn bfi<const D: i32>(&mut self, rd: R, rn: R, lsb: i32, width: i32) {
        debug_assert!(0 <= lsb && lsb < D && width >= 1 && lsb + width <= D);
        self.bfm::<D>(rd, rn, (D - lsb) & (D - 1), width - 1);
    }

    pub fn bfm<const D: i32>(&mut self, rd: R, rn: R, immr: i32, imms: i32) {
        self.insn(Self::bitfield(ds(D), BITFIELD_OP_BFM, immr, imms, rn, rd));
    }

    pub fn bfxil<const D: i32>(&mut self, rd: R, rn: R, lsb: i32, width: i32) {
        debug_assert!(0 <= lsb && lsb < D && width >= 1 && lsb + width <= D);
        self.bfm::<D>(rd, rn, lsb, lsb + width - 1);
    }

    pub fn bic<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R) {
        self.bic_shift::<D, SF>(rd, rn, rm, ShiftType::LSL, 0);
    }

    pub fn bic_shift<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R, shift: ShiftType, amount: i32) {
        self.insn(Self::logical_shifted_register(ds(D), if SF { LOGICAL_OP_ANDS } else { LOGICAL_OP_AND }, shift, true, rm, amount, rn, rd));
    }

    pub fn bl(&mut self) {
        self.insn(Self::unconditional_branch_immediate(true, 0));
    }

    pub fn blr(&mut self, rn: R) {
        self.insn(Self::unconditional_branch_register(BranchType::CALL, rn));
    }

    pub fn br(&mut self, rn: R) {
        self.insn(Self::unconditional_branch_register(BranchType::JMP, rn));
    }

    pub fn brk(&mut self, imm: u16) {
        self.insn(Self::excepn_generation(EXCEPN_OP_BREAKPOINT, imm, 0));
    }

    pub unsafe fn is_brk(address: *const u8) -> bool {
        let expected = Self::excepn_generation(EXCEPN_OP_BREAKPOINT, 0, 0);
        let immediate_mask = Self::excepn_generation_imm_mask();
        let candidate = std::ptr::read_unaligned(address as *const i32);
        (candidate & !immediate_mask) == expected
    }

    pub fn cbnz<const D: i32>(&mut self, rt: R, offset: i32) {
        debug_assert!(offset & 3 == 0);
        self.insn(Self::compare_and_branch_immediate(ds(D), true, offset >> 2, rt));
    }

    pub fn cbz<const D: i32>(&mut self, rt: R, offset: i32) {
        debug_assert!(offset & 3 == 0);
        self.insn(Self::compare_and_branch_immediate(ds(D), false, offset >> 2, rt));
    }

    pub fn ccmn<const D: i32>(&mut self, rn: R, rm: R, nzcv: i32, cond: Condition) {
        self.insn(Self::conditional_compare_register(ds(D), ADD_OP_ADD, rm, cond, rn, nzcv));
    }

    pub fn ccmn_imm<const D: i32>(&mut self, rn: R, imm: UInt5, nzcv: i32, cond: Condition) {
        self.insn(Self::conditional_compare_immediate(ds(D), ADD_OP_ADD, imm.0, cond, rn, nzcv));
    }

    pub fn ccmp<const D: i32>(&mut self, rn: R, rm: R, nzcv: i32, cond: Condition) {
        self.insn(Self::conditional_compare_register(ds(D), ADD_OP_SUB, rm, cond, rn, nzcv));
    }

    pub fn ccmp_imm<const D: i32>(&mut self, rn: R, imm: UInt5, nzcv: i32, cond: Condition) {
        self.insn(Self::conditional_compare_immediate(ds(D), ADD_OP_SUB, imm.0, cond, rn, nzcv));
    }

    pub fn cinc<const D: i32>(&mut self, rd: R, rn: R, cond: Condition) {
        self.csinc::<D>(rd, rn, rn, Self::invert(cond));
    }

    pub fn cinv<const D: i32>(&mut self, rd: R, rn: R, cond: Condition) {
        self.csinv::<D>(rd, rn, rn, Self::invert(cond));
    }

    pub fn cls<const D: i32>(&mut self, rd: R, rn: R) {
        self.insn(Self::data_processing_1_source(ds(D), DATA_OP_CLS, rn, rd));
    }

    pub fn clz<const D: i32>(&mut self, rd: R, rn: R) {
        self.insn(Self::data_processing_1_source(ds(D), DATA_OP_CLZ, rn, rd));
    }

    pub fn cmn_imm<const D: i32>(&mut self, rn: R, imm12: UInt12, shift: i32) {
        self.add_imm::<D, S>(ZR, rn, imm12, shift);
    }

    pub fn cmn<const D: i32>(&mut self, rn: R, rm: R) {
        self.add::<D, S>(ZR, rn, rm);
    }

    pub fn cmn_ext<const D: i32>(&mut self, rn: R, rm: R, extend: ExtendType, amount: i32) {
        self.add_ext::<D, S>(ZR, rn, rm, extend, amount);
    }

    pub fn cmn_shift<const D: i32>(&mut self, rn: R, rm: R, shift: ShiftType, amount: i32) {
        self.add_shift::<D, S>(ZR, rn, rm, shift, amount);
    }

    pub fn cmp_imm<const D: i32>(&mut self, rn: R, imm12: UInt12, shift: i32) {
        self.sub_imm::<D, S>(ZR, rn, imm12, shift);
    }

    pub fn cmp<const D: i32>(&mut self, rn: R, rm: R) {
        self.sub::<D, S>(ZR, rn, rm);
    }

    pub fn cmp_ext<const D: i32>(&mut self, rn: R, rm: R, extend: ExtendType, amount: i32) {
        self.sub_ext::<D, S>(ZR, rn, rm, extend, amount);
    }

    pub fn cmp_shift<const D: i32>(&mut self, rn: R, rm: R, shift: ShiftType, amount: i32) {
        self.sub_shift::<D, S>(ZR, rn, rm, shift, amount);
    }

    pub fn cneg<const D: i32>(&mut self, rd: R, rn: R, cond: Condition) {
        self.csneg::<D>(rd, rn, rn, Self::invert(cond));
    }

    pub fn csel<const D: i32>(&mut self, rd: R, rn: R, rm: R, cond: Condition) {
        self.insn(Self::conditional_select(ds(D), false, rm, cond, false, rn, rd));
    }

    pub fn cset<const D: i32>(&mut self, rd: R, cond: Condition) {
        self.csinc::<D>(rd, ZR, ZR, Self::invert(cond));
    }

    pub fn csetm<const D: i32>(&mut self, rd: R, cond: Condition) {
        self.csinv::<D>(rd, ZR, ZR, Self::invert(cond));
    }

    pub fn csinc<const D: i32>(&mut self, rd: R, rn: R, rm: R, cond: Condition) {
        self.insn(Self::conditional_select(ds(D), false, rm, cond, true, rn, rd));
    }

    pub fn csinv<const D: i32>(&mut self, rd: R, rn: R, rm: R, cond: Condition) {
        self.insn(Self::conditional_select(ds(D), true, rm, cond, false, rn, rd));
    }

    pub fn csneg<const D: i32>(&mut self, rd: R, rn: R, rm: R, cond: Condition) {
        self.insn(Self::conditional_select(ds(D), true, rm, cond, true, rn, rd));
    }

    pub fn eon<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.eon_shift::<D>(rd, rn, rm, ShiftType::LSL, 0);
    }

    pub fn eon_shift<const D: i32>(&mut self, rd: R, rn: R, rm: R, shift: ShiftType, amount: i32) {
        self.insn(Self::logical_shifted_register(ds(D), LOGICAL_OP_EOR, shift, true, rm, amount, rn, rd));
    }

    pub fn eor<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.eor_shift::<D>(rd, rn, rm, ShiftType::LSL, 0);
    }

    pub fn eor_shift<const D: i32>(&mut self, rd: R, rn: R, rm: R, shift: ShiftType, amount: i32) {
        self.insn(Self::logical_shifted_register(ds(D), LOGICAL_OP_EOR, shift, false, rm, amount, rn, rd));
    }

    pub fn eor_imm<const D: i32>(&mut self, rd: R, rn: R, imm: LogicalImmediate) {
        self.insn(Self::logical_immediate(ds(D), LOGICAL_OP_EOR, imm.value(), rn, rd));
    }

    pub fn extr<const D: i32>(&mut self, rd: R, rn: R, rm: R, lsb: i32) {
        self.insn(Self::extract(ds(D), rm, lsb, rn, rd));
    }

    pub fn hint(&mut self, imm: i32) {
        self.insn(Self::hint_pseudo(imm));
    }

    pub fn hlt(&mut self, imm: u16) {
        self.insn(Self::excepn_generation(EXCEPN_OP_HALT, imm, 0));
    }

    pub fn illegal_instruction(&mut self) {
        self.insn(0);
    }

    pub fn ldp_post<const D: i32>(&mut self, rt: R, rt2: R, rn: R, simm: PairPostIndex) {
        self.insn(Self::load_store_register_pair_post_index_r(mempairopsize_int(D), false, MEM_OP_LOAD, simm.0, rn, rt, rt2));
    }

    pub fn ldp_pre<const D: i32>(&mut self, rt: R, rt2: R, rn: R, simm: PairPreIndex) {
        self.insn(Self::load_store_register_pair_pre_index_r(mempairopsize_int(D), false, MEM_OP_LOAD, simm.0, rn, rt, rt2));
    }

    pub fn ldp<const D: i32>(&mut self, rt: R, rt2: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_pair_offset_r(mempairopsize_int(D), false, MEM_OP_LOAD, simm, rn, rt, rt2));
    }

    pub fn ldnp<const D: i32>(&mut self, rt: R, rt2: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_pair_non_temporal_r(mempairopsize_int(D), false, MEM_OP_LOAD, simm, rn, rt, rt2));
    }

    pub fn ldp_fp_post<const D: i32>(&mut self, rt: F, rt2: F, rn: R, simm: PairPostIndex) {
        self.insn(Self::load_store_register_pair_post_index(mempairopsize_fp(D), true, MEM_OP_LOAD, simm.0, rn, rt, rt2));
    }

    pub fn ldp_fp_pre<const D: i32>(&mut self, rt: F, rt2: F, rn: R, simm: PairPreIndex) {
        self.insn(Self::load_store_register_pair_pre_index(mempairopsize_fp(D), true, MEM_OP_LOAD, simm.0, rn, rt, rt2));
    }

    pub fn ldp_fp<const D: i32>(&mut self, rt: F, rt2: F, rn: R, simm: i32) {
        self.insn(Self::load_store_register_pair_offset(mempairopsize_fp(D), true, MEM_OP_LOAD, simm, rn, rt, rt2));
    }

    pub fn ldnp_fp<const D: i32>(&mut self, rt: F, rt2: F, rn: R, simm: i32) {
        self.insn(Self::load_store_register_pair_non_temporal(mempairopsize_fp(D), true, MEM_OP_LOAD, simm, rn, rt, rt2));
    }

    pub fn ldr<const D: i32>(&mut self, rt: R, rn: R, rm: R) {
        self.ldr_ext::<D>(rt, rn, rm, ExtendType::UXTX, 0);
    }

    pub fn ldr_ext<const D: i32>(&mut self, rt: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        self.insn(Self::load_store_register_register_offset_r(
            memopsize_of(D),
            false,
            MEM_OP_LOAD,
            rm,
            extend,
            Self::encode_shift_amount::<D>(amount) != 0,
            rn,
            rt,
        ));
    }

    pub fn ldr_pimm<const D: i32>(&mut self, rt: R, rn: R, pimm: u32) {
        self.insn(Self::load_store_register_unsigned_immediate_r(memopsize_of(D), false, MEM_OP_LOAD, Self::encode_positive_immediate::<D>(pimm), rn, rt));
    }

    pub fn ldr_post<const D: i32>(&mut self, rt: R, rn: R, simm: PostIndex) {
        self.insn(Self::load_store_register_post_index_r(memopsize_of(D), false, MEM_OP_LOAD, simm.0, rn, rt));
    }

    pub fn ldr_pre<const D: i32>(&mut self, rt: R, rn: R, simm: PreIndex) {
        self.insn(Self::load_store_register_pre_index_r(memopsize_of(D), false, MEM_OP_LOAD, simm.0, rn, rt));
    }

    pub fn ldr_literal<const D: i32>(&mut self, rt: R, offset: i32) {
        debug_assert!(offset & 3 == 0);
        self.insn(Self::load_register_literal_r(if D == 64 { LDR_LITERAL_OP_64BIT } else { LDR_LITERAL_OP_32BIT }, false, offset >> 2, rt));
    }

    pub fn ldrb(&mut self, rt: R, rn: R, rm: R) {
        self.insn(Self::load_store_register_register_offset_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_LOAD, rm, ExtendType::UXTX, false, rn, rt));
    }

    pub fn ldrb_ext(&mut self, rt: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        debug_assert!(amount == 0);
        self.insn(Self::load_store_register_register_offset_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_LOAD, rm, extend, true, rn, rt));
    }

    pub fn ldrb_pimm(&mut self, rt: R, rn: R, pimm: u32) {
        self.insn(Self::load_store_register_unsigned_immediate_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_LOAD, Self::encode_positive_immediate::<8>(pimm), rn, rt));
    }

    pub fn ldrb_post(&mut self, rt: R, rn: R, simm: PostIndex) {
        self.insn(Self::load_store_register_post_index_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_LOAD, simm.0, rn, rt));
    }

    pub fn ldrb_pre(&mut self, rt: R, rn: R, simm: PreIndex) {
        self.insn(Self::load_store_register_pre_index_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_LOAD, simm.0, rn, rt));
    }

    pub fn ldrh(&mut self, rt: R, rn: R, rm: R) {
        self.ldrh_ext(rt, rn, rm, ExtendType::UXTX, 0);
    }

    pub fn ldrh_ext(&mut self, rt: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        debug_assert!(amount == 0 || amount == 1);
        self.insn(Self::load_store_register_register_offset_r(MEM_OP_SIZE_16, false, MEM_OP_LOAD, rm, extend, amount == 1, rn, rt));
    }

    pub fn ldrh_pimm(&mut self, rt: R, rn: R, pimm: u32) {
        self.insn(Self::load_store_register_unsigned_immediate_r(MEM_OP_SIZE_16, false, MEM_OP_LOAD, Self::encode_positive_immediate::<16>(pimm), rn, rt));
    }

    pub fn ldrh_post(&mut self, rt: R, rn: R, simm: PostIndex) {
        self.insn(Self::load_store_register_post_index_r(MEM_OP_SIZE_16, false, MEM_OP_LOAD, simm.0, rn, rt));
    }

    pub fn ldrh_pre(&mut self, rt: R, rn: R, simm: PreIndex) {
        self.insn(Self::load_store_register_pre_index_r(MEM_OP_SIZE_16, false, MEM_OP_LOAD, simm.0, rn, rt));
    }

    const fn load_signed(datasize: i32) -> MemOp {
        if datasize == 64 {
            MEM_OP_LOAD_SIGNED64
        } else {
            MEM_OP_LOAD_SIGNED32
        }
    }

    pub fn ldrsb<const D: i32>(&mut self, rt: R, rn: R, rm: R) {
        self.insn(Self::load_store_register_register_offset_r(MEM_OP_SIZE_8_OR_128, false, Self::load_signed(D), rm, ExtendType::UXTX, false, rn, rt));
    }

    pub fn ldrsb_ext<const D: i32>(&mut self, rt: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        debug_assert!(amount == 0);
        self.insn(Self::load_store_register_register_offset_r(MEM_OP_SIZE_8_OR_128, false, Self::load_signed(D), rm, extend, true, rn, rt));
    }

    pub fn ldrsb_pimm<const D: i32>(&mut self, rt: R, rn: R, pimm: u32) {
        self.insn(Self::load_store_register_unsigned_immediate_r(
            MEM_OP_SIZE_8_OR_128,
            false,
            Self::load_signed(D),
            Self::encode_positive_immediate::<8>(pimm),
            rn,
            rt,
        ));
    }

    pub fn ldrsb_post<const D: i32>(&mut self, rt: R, rn: R, simm: PostIndex) {
        self.insn(Self::load_store_register_post_index_r(MEM_OP_SIZE_8_OR_128, false, Self::load_signed(D), simm.0, rn, rt));
    }

    pub fn ldrsb_pre<const D: i32>(&mut self, rt: R, rn: R, simm: PreIndex) {
        self.insn(Self::load_store_register_pre_index_r(MEM_OP_SIZE_8_OR_128, false, Self::load_signed(D), simm.0, rn, rt));
    }

    pub fn ldrsh<const D: i32>(&mut self, rt: R, rn: R, rm: R) {
        self.ldrsh_ext::<D>(rt, rn, rm, ExtendType::UXTX, 0);
    }

    pub fn ldrsh_ext<const D: i32>(&mut self, rt: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        debug_assert!(amount == 0 || amount == 1);
        self.insn(Self::load_store_register_register_offset_r(MEM_OP_SIZE_16, false, Self::load_signed(D), rm, extend, amount == 1, rn, rt));
    }

    pub fn ldrsh_pimm<const D: i32>(&mut self, rt: R, rn: R, pimm: u32) {
        self.insn(Self::load_store_register_unsigned_immediate_r(
            MEM_OP_SIZE_16,
            false,
            Self::load_signed(D),
            Self::encode_positive_immediate::<16>(pimm),
            rn,
            rt,
        ));
    }

    pub fn ldrsh_post<const D: i32>(&mut self, rt: R, rn: R, simm: PostIndex) {
        self.insn(Self::load_store_register_post_index_r(MEM_OP_SIZE_16, false, Self::load_signed(D), simm.0, rn, rt));
    }

    pub fn ldrsh_pre<const D: i32>(&mut self, rt: R, rn: R, simm: PreIndex) {
        self.insn(Self::load_store_register_pre_index_r(MEM_OP_SIZE_16, false, Self::load_signed(D), simm.0, rn, rt));
    }

    pub fn ldrsw<const D: i32>(&mut self, rt: R, rn: R, rm: R) {
        self.ldrsw_ext::<D>(rt, rn, rm, ExtendType::UXTX, 0);
    }

    pub fn ldrsw_ext<const D: i32>(&mut self, rt: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        debug_assert!(D == 64 && (amount == 0 || amount == 2));
        self.insn(Self::load_store_register_register_offset_r(MEM_OP_SIZE_32, false, MEM_OP_LOAD_SIGNED64, rm, extend, amount == 2, rn, rt));
    }

    pub fn ldrsw_pimm<const D: i32>(&mut self, rt: R, rn: R, pimm: u32) {
        debug_assert!(D == 64);
        self.insn(Self::load_store_register_unsigned_immediate_r(
            MEM_OP_SIZE_32,
            false,
            MEM_OP_LOAD_SIGNED64,
            Self::encode_positive_immediate::<32>(pimm),
            rn,
            rt,
        ));
    }

    pub fn ldrsw_post<const D: i32>(&mut self, rt: R, rn: R, simm: PostIndex) {
        debug_assert!(D == 64);
        self.insn(Self::load_store_register_post_index_r(MEM_OP_SIZE_32, false, MEM_OP_LOAD_SIGNED64, simm.0, rn, rt));
    }

    pub fn ldrsw_pre<const D: i32>(&mut self, rt: R, rn: R, simm: PreIndex) {
        debug_assert!(D == 64);
        self.insn(Self::load_store_register_pre_index_r(MEM_OP_SIZE_32, false, MEM_OP_LOAD_SIGNED64, simm.0, rn, rt));
    }

    pub fn ldrsw_literal(&mut self, rt: R, offset: i32) {
        debug_assert!(offset & 3 == 0);
        self.insn(Self::load_register_literal_r(LDR_LITERAL_OP_LDRSW, false, offset >> 2, rt));
    }

    pub fn ldur<const D: i32>(&mut self, rt: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_unscaled_immediate_r(memopsize_of(D), false, MEM_OP_LOAD, simm, rn, rt));
    }

    pub fn ldurb(&mut self, rt: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_unscaled_immediate_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_LOAD, simm, rn, rt));
    }

    pub fn ldurh(&mut self, rt: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_unscaled_immediate_r(MEM_OP_SIZE_16, false, MEM_OP_LOAD, simm, rn, rt));
    }

    pub fn ldursb<const D: i32>(&mut self, rt: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_unscaled_immediate_r(MEM_OP_SIZE_8_OR_128, false, Self::load_signed(D), simm, rn, rt));
    }

    pub fn ldursh<const D: i32>(&mut self, rt: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_unscaled_immediate_r(MEM_OP_SIZE_16, false, Self::load_signed(D), simm, rn, rt));
    }

    pub fn ldursw<const D: i32>(&mut self, rt: R, rn: R, simm: i32) {
        debug_assert!(D == 64);
        self.insn(Self::load_store_register_unscaled_immediate_r(MEM_OP_SIZE_32, false, MEM_OP_LOAD_SIGNED64, simm, rn, rt));
    }

    pub fn lsl_imm<const D: i32>(&mut self, rd: R, rn: R, shift: i32) {
        debug_assert!(shift >= 0 && shift < D);
        self.ubfm::<D>(rd, rn, (D - shift) & (D - 1), D - 1 - shift);
    }

    pub fn lsl<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.lslv::<D>(rd, rn, rm);
    }

    pub fn lslv<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.insn(Self::data_processing_2_source(ds(D), rm, DATA_OP_LSLV, rn, rd));
    }

    pub fn lsr_imm<const D: i32>(&mut self, rd: R, rn: R, shift: i32) {
        debug_assert!(shift >= 0 && shift < D);
        self.ubfm::<D>(rd, rn, shift, D - 1);
    }

    pub fn lsr<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.lsrv::<D>(rd, rn, rm);
    }

    pub fn lsrv<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.insn(Self::data_processing_2_source(ds(D), rm, DATA_OP_LSRV, rn, rd));
    }

    pub fn madd<const D: i32>(&mut self, rd: R, rn: R, rm: R, ra: R) {
        self.insn(Self::data_processing_3_source(ds(D), DATA_OP_MADD, rm, ra, rn, rd));
    }

    pub fn mneg<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.msub::<D>(rd, rn, rm, ZR);
    }

    pub fn movk<const D: i32>(&mut self, rd: R, value: u16, shift: i32) {
        debug_assert!(shift & 0xf == 0);
        self.insn(Self::move_wide_imediate(ds(D), MOVE_WIDE_OP_K, shift >> 4, value, rd));
    }

    pub fn movn<const D: i32>(&mut self, rd: R, value: u16, shift: i32) {
        debug_assert!(shift & 0xf == 0);
        self.insn(Self::move_wide_imediate(ds(D), MOVE_WIDE_OP_N, shift >> 4, value, rd));
    }

    pub fn movz<const D: i32>(&mut self, rd: R, value: u16, shift: i32) {
        debug_assert!(shift & 0xf == 0);
        self.insn(Self::move_wide_imediate(ds(D), MOVE_WIDE_OP_Z, shift >> 4, value, rd));
    }

    pub fn msub<const D: i32>(&mut self, rd: R, rn: R, rm: R, ra: R) {
        self.insn(Self::data_processing_3_source(ds(D), DATA_OP_MSUB, rm, ra, rn, rd));
    }

    pub fn mul<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.madd::<D>(rd, rn, rm, ZR);
    }

    pub fn mvn<const D: i32>(&mut self, rd: R, rm: R) {
        self.orn::<D>(rd, ZR, rm);
    }

    pub fn mvn_shift<const D: i32>(&mut self, rd: R, rm: R, shift: ShiftType, amount: i32) {
        self.orn_shift::<D>(rd, ZR, rm, shift, amount);
    }

    pub fn neg<const D: i32, const SF: bool>(&mut self, rd: R, rm: R) {
        self.sub::<D, SF>(rd, ZR, rm);
    }

    pub fn neg_shift<const D: i32, const SF: bool>(&mut self, rd: R, rm: R, shift: ShiftType, amount: i32) {
        self.sub_shift::<D, SF>(rd, ZR, rm, shift, amount);
    }

    pub fn ngc<const D: i32, const SF: bool>(&mut self, rd: R, rm: R) {
        self.sbc::<D, SF>(rd, ZR, rm);
    }

    pub fn nop(&mut self) {
        self.insn(Self::nop_pseudo());
    }

    pub fn dmb_ish(&mut self) {
        self.insn(0xd5033bbfu32 as i32);
    }

    pub fn dmb_ishst(&mut self) {
        self.insn(0xd5033abfu32 as i32);
    }

    pub fn ldar<const D: i32>(&mut self, dst: R, src: R) {
        self.insn(Self::exotic_load(memopsize_of(D), EXOTIC_LOAD_FENCE_ACQUIRE, EXOTIC_LOAD_ATOMIC_NONE, dst, src));
    }

    pub fn ldxr<const D: i32>(&mut self, dst: R, src: R) {
        self.insn(Self::exotic_load(memopsize_of(D), EXOTIC_LOAD_FENCE_NONE, EXOTIC_LOAD_ATOMIC_LINK, dst, src));
    }

    pub fn ldaxr<const D: i32>(&mut self, dst: R, src: R) {
        self.insn(Self::exotic_load(memopsize_of(D), EXOTIC_LOAD_FENCE_ACQUIRE, EXOTIC_LOAD_ATOMIC_LINK, dst, src));
    }

    pub fn stxr<const D: i32>(&mut self, result: R, src: R, dst: R) {
        debug_assert!(result != src && result != dst);
        self.insn(Self::exotic_store(memopsize_of(D), EXOTIC_STORE_FENCE_NONE, result, src, dst));
    }

    pub fn stlr<const D: i32>(&mut self, src: R, dst: R) {
        self.insn(Self::store_release(memopsize_of(D), src, dst));
    }

    pub fn stlxr<const D: i32>(&mut self, result: R, src: R, dst: R) {
        debug_assert!(result != src && result != dst);
        self.insn(Self::exotic_store(memopsize_of(D), EXOTIC_STORE_FENCE_RELEASE, result, src, dst));
    }

    pub fn mrs_tpidrro_el0(&mut self, dst: R) {
        self.insn(0xd53bd060u32 as i32 | Self::x_or_zr(dst));
    }

    pub fn orn<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.orn_shift::<D>(rd, rn, rm, ShiftType::LSL, 0);
    }

    pub fn orn_shift<const D: i32>(&mut self, rd: R, rn: R, rm: R, shift: ShiftType, amount: i32) {
        self.insn(Self::logical_shifted_register(ds(D), LOGICAL_OP_ORR, shift, true, rm, amount, rn, rd));
    }

    pub fn orr<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.orr_shift::<D>(rd, rn, rm, ShiftType::LSL, 0);
    }

    pub fn orr_shift<const D: i32>(&mut self, rd: R, rn: R, rm: R, shift: ShiftType, amount: i32) {
        self.insn(Self::logical_shifted_register(ds(D), LOGICAL_OP_ORR, shift, false, rm, amount, rn, rd));
    }

    pub fn orr_imm<const D: i32>(&mut self, rd: R, rn: R, imm: LogicalImmediate) {
        self.insn(Self::logical_immediate(ds(D), LOGICAL_OP_ORR, imm.value(), rn, rd));
    }

    pub fn rbit<const D: i32>(&mut self, rd: R, rn: R) {
        self.insn(Self::data_processing_1_source(ds(D), DATA_OP_RBIT, rn, rd));
    }

    pub fn ret(&mut self, rn: R) {
        self.insn(Self::unconditional_branch_register(BranchType::RET, rn));
    }

    pub fn rev<const D: i32>(&mut self, rd: R, rn: R) {
        if D == 32 {
            self.insn(Self::data_processing_1_source(DATASIZE_32, DATA_OP_REV32, rn, rd));
        } else {
            self.insn(Self::data_processing_1_source(DATASIZE_64, DATA_OP_REV64, rn, rd));
        }
    }

    pub fn rev16<const D: i32>(&mut self, rd: R, rn: R) {
        self.insn(Self::data_processing_1_source(ds(D), DATA_OP_REV16, rn, rd));
    }

    pub fn rev32<const D: i32>(&mut self, rd: R, rn: R) {
        debug_assert!(D == 64);
        self.insn(Self::data_processing_1_source(DATASIZE_64, DATA_OP_REV32, rn, rd));
    }

    pub fn ror<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.rorv::<D>(rd, rn, rm);
    }

    pub fn ror_imm<const D: i32>(&mut self, rd: R, rs: R, shift: i32) {
        self.extr::<D>(rd, rs, rs, shift);
    }

    pub fn rorv<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.insn(Self::data_processing_2_source(ds(D), rm, DATA_OP_RORV, rn, rd));
    }

    pub fn sbc<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R) {
        self.insn(Self::add_subtract_with_carry(ds(D), ADD_OP_SUB, SF, rm, rn, rd));
    }

    pub fn sbfiz<const D: i32>(&mut self, rd: R, rn: R, lsb: i32, width: i32) {
        debug_assert!(0 <= lsb && lsb < D && width >= 1 && lsb + width <= D);
        self.sbfm::<D>(rd, rn, (D - lsb) & (D - 1), width - 1);
    }

    pub fn sbfm<const D: i32>(&mut self, rd: R, rn: R, immr: i32, imms: i32) {
        self.insn(Self::bitfield(ds(D), BITFIELD_OP_SBFM, immr, imms, rn, rd));
    }

    pub fn sbfx<const D: i32>(&mut self, rd: R, rn: R, lsb: i32, width: i32) {
        debug_assert!(lsb >= 0 && lsb < D);
        debug_assert!(width >= 1 && width <= D - lsb);
        self.sbfm::<D>(rd, rn, lsb, lsb + width - 1);
    }

    pub fn sdiv<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.insn(Self::data_processing_2_source(ds(D), rm, DATA_OP_SDIV, rn, rd));
    }

    pub fn smaddl(&mut self, rd: R, rn: R, rm: R, ra: R) {
        self.insn(Self::data_processing_3_source(DATASIZE_64, DATA_OP_SMADDL, rm, ra, rn, rd));
    }

    pub fn smnegl(&mut self, rd: R, rn: R, rm: R) {
        self.smsubl(rd, rn, rm, ZR);
    }

    pub fn smsubl(&mut self, rd: R, rn: R, rm: R, ra: R) {
        self.insn(Self::data_processing_3_source(DATASIZE_64, DATA_OP_SMSUBL, rm, ra, rn, rd));
    }

    pub fn smulh(&mut self, rd: R, rn: R, rm: R) {
        self.insn(Self::data_processing_3_source(DATASIZE_64, DATA_OP_SMULH, rm, ZR, rn, rd));
    }

    pub fn smull(&mut self, rd: R, rn: R, rm: R) {
        self.smaddl(rd, rn, rm, ZR);
    }

    pub fn is_valid_stp_imm<const D: i32>(immediate: i32) -> bool {
        Self::is_valid_ldp_imm::<D>(immediate)
    }

    pub fn is_valid_stp_fp_imm<const D: i32>(immediate: i32) -> bool {
        Self::is_valid_ldp_fp_imm::<D>(immediate)
    }

    pub fn stp_post<const D: i32>(&mut self, rt: R, rt2: R, rn: R, simm: PairPostIndex) {
        self.insn(Self::load_store_register_pair_post_index_r(mempairopsize_int(D), false, MEM_OP_STORE, simm.0, rn, rt, rt2));
    }

    pub fn stp_pre<const D: i32>(&mut self, rt: R, rt2: R, rn: R, simm: PairPreIndex) {
        self.insn(Self::load_store_register_pair_pre_index_r(mempairopsize_int(D), false, MEM_OP_STORE, simm.0, rn, rt, rt2));
    }

    pub fn stp<const D: i32>(&mut self, rt: R, rt2: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_pair_offset_r(mempairopsize_int(D), false, MEM_OP_STORE, simm, rn, rt, rt2));
    }

    pub fn stnp<const D: i32>(&mut self, rt: R, rt2: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_pair_non_temporal_r(mempairopsize_int(D), false, MEM_OP_STORE, simm, rn, rt, rt2));
    }

    pub fn stp_fp_post<const D: i32>(&mut self, rt: F, rt2: F, rn: R, simm: PairPostIndex) {
        self.insn(Self::load_store_register_pair_post_index(mempairopsize_fp(D), true, MEM_OP_STORE, simm.0, rn, rt, rt2));
    }

    pub fn stp_fp_pre<const D: i32>(&mut self, rt: F, rt2: F, rn: R, simm: PairPreIndex) {
        self.insn(Self::load_store_register_pair_pre_index(mempairopsize_fp(D), true, MEM_OP_STORE, simm.0, rn, rt, rt2));
    }

    pub fn stp_fp<const D: i32>(&mut self, rt: F, rt2: F, rn: R, simm: i32) {
        self.insn(Self::load_store_register_pair_offset(mempairopsize_fp(D), true, MEM_OP_STORE, simm, rn, rt, rt2));
    }

    pub fn stnp_fp<const D: i32>(&mut self, rt: F, rt2: F, rn: R, simm: i32) {
        self.insn(Self::load_store_register_pair_non_temporal(mempairopsize_fp(D), true, MEM_OP_STORE, simm, rn, rt, rt2));
    }

    pub fn str<const D: i32>(&mut self, rt: R, rn: R, rm: R) {
        self.str_ext::<D>(rt, rn, rm, ExtendType::UXTX, 0);
    }

    pub fn str_ext<const D: i32>(&mut self, rt: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        self.insn(Self::load_store_register_register_offset_r(
            memopsize_of(D),
            false,
            MEM_OP_STORE,
            rm,
            extend,
            Self::encode_shift_amount::<D>(amount) != 0,
            rn,
            rt,
        ));
    }

    pub fn str_pimm<const D: i32>(&mut self, rt: R, rn: R, pimm: u32) {
        self.insn(Self::load_store_register_unsigned_immediate_r(memopsize_of(D), false, MEM_OP_STORE, Self::encode_positive_immediate::<D>(pimm), rn, rt));
    }

    pub fn str_post<const D: i32>(&mut self, rt: R, rn: R, simm: PostIndex) {
        self.insn(Self::load_store_register_post_index_r(memopsize_of(D), false, MEM_OP_STORE, simm.0, rn, rt));
    }

    pub fn str_pre<const D: i32>(&mut self, rt: R, rn: R, simm: PreIndex) {
        self.insn(Self::load_store_register_pre_index_r(memopsize_of(D), false, MEM_OP_STORE, simm.0, rn, rt));
    }

    pub fn strb(&mut self, rt: R, rn: R, rm: R) {
        self.insn(Self::load_store_register_register_offset_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_STORE, rm, ExtendType::UXTX, false, rn, rt));
    }

    pub fn strb_ext(&mut self, rt: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        debug_assert!(amount == 0);
        self.insn(Self::load_store_register_register_offset_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_STORE, rm, extend, true, rn, rt));
    }

    pub fn strb_pimm(&mut self, rt: R, rn: R, pimm: u32) {
        self.insn(Self::load_store_register_unsigned_immediate_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_STORE, Self::encode_positive_immediate::<8>(pimm), rn, rt));
    }

    pub fn strb_post(&mut self, rt: R, rn: R, simm: PostIndex) {
        self.insn(Self::load_store_register_post_index_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_STORE, simm.0, rn, rt));
    }

    pub fn strb_pre(&mut self, rt: R, rn: R, simm: PreIndex) {
        self.insn(Self::load_store_register_pre_index_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_STORE, simm.0, rn, rt));
    }

    pub fn strh(&mut self, rt: R, rn: R, rm: R) {
        self.strh_ext(rt, rn, rm, ExtendType::UXTX, 0);
    }

    pub fn strh_ext(&mut self, rt: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        debug_assert!(amount == 0 || amount == 1);
        self.insn(Self::load_store_register_register_offset_r(MEM_OP_SIZE_16, false, MEM_OP_STORE, rm, extend, amount == 1, rn, rt));
    }

    pub fn strh_pimm(&mut self, rt: R, rn: R, pimm: u32) {
        self.insn(Self::load_store_register_unsigned_immediate_r(MEM_OP_SIZE_16, false, MEM_OP_STORE, Self::encode_positive_immediate::<16>(pimm), rn, rt));
    }

    pub fn strh_post(&mut self, rt: R, rn: R, simm: PostIndex) {
        self.insn(Self::load_store_register_post_index_r(MEM_OP_SIZE_16, false, MEM_OP_STORE, simm.0, rn, rt));
    }

    pub fn strh_pre(&mut self, rt: R, rn: R, simm: PreIndex) {
        self.insn(Self::load_store_register_pre_index_r(MEM_OP_SIZE_16, false, MEM_OP_STORE, simm.0, rn, rt));
    }

    pub fn stur<const D: i32>(&mut self, rt: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_unscaled_immediate_r(memopsize_of(D), false, MEM_OP_STORE, simm, rn, rt));
    }

    pub fn sturb(&mut self, rt: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_unscaled_immediate_r(MEM_OP_SIZE_8_OR_128, false, MEM_OP_STORE, simm, rn, rt));
    }

    pub fn sturh(&mut self, rt: R, rn: R, simm: i32) {
        self.insn(Self::load_store_register_unscaled_immediate_r(MEM_OP_SIZE_16, false, MEM_OP_STORE, simm, rn, rt));
    }

    pub fn sub_imm<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, imm12: UInt12, shift: i32) {
        debug_assert!(shift == 0 || shift == 12);
        debug_assert!(!is_sp(rd) || !SF);
        self.insn(Self::add_subtract_immediate(ds(D), ADD_OP_SUB, SF, (shift == 12) as i32, imm12.0, rn, rd));
    }

    pub fn sub<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R) {
        self.sub_shift::<D, SF>(rd, rn, rm, ShiftType::LSL, 0);
    }

    pub fn sub_ext<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        debug_assert!(!is_sp(rd) || !SF);
        self.insn(Self::add_subtract_extended_register(ds(D), ADD_OP_SUB, SF, rm, extend, amount, rn, rd));
    }

    pub fn sub_shift<const D: i32, const SF: bool>(&mut self, rd: R, rn: R, rm: R, shift: ShiftType, amount: i32) {
        debug_assert!(!is_sp(rm));
        if is_sp(rd) || is_sp(rn) {
            debug_assert!(!is_sp(rd) || !SF);
            debug_assert!(shift == ShiftType::LSL);
            self.sub_ext::<D, SF>(rd, rn, rm, if D == 64 { ExtendType::UXTX } else { ExtendType::UXTW }, amount);
        } else {
            self.insn(Self::add_subtract_shifted_register(ds(D), ADD_OP_SUB, SF, shift, rm, amount, rn, rd));
        }
    }

    pub fn sub_fff(&mut self, rd: F, rn: F, rm: F) {
        self.insn((0b01_1_11110_11_1_00000_10000_1_00000_00000u32 | ((rm as u32) << 16) | ((rn as u32) << 5) | rd as u32) as i32);
    }

    pub fn sxtb<const D: i32>(&mut self, rd: R, rn: R) {
        self.sbfm::<D>(rd, rn, 0, 7);
    }

    pub fn sxth<const D: i32>(&mut self, rd: R, rn: R) {
        self.sbfm::<D>(rd, rn, 0, 15);
    }

    pub fn sxtw(&mut self, rd: R, rn: R) {
        self.sbfm::<64>(rd, rn, 0, 31);
    }

    pub fn tbz(&mut self, rt: R, imm: i32, offset: i32) {
        debug_assert!(offset & 3 == 0);
        self.insn(Self::test_and_branch_immediate(false, imm, offset >> 2, rt));
    }

    pub fn tbnz(&mut self, rt: R, imm: i32, offset: i32) {
        debug_assert!(offset & 3 == 0);
        self.insn(Self::test_and_branch_immediate(true, imm, offset >> 2, rt));
    }

    pub fn tst<const D: i32>(&mut self, rn: R, rm: R) {
        self.and_::<D, S>(ZR, rn, rm);
    }

    pub fn tst_shift<const D: i32>(&mut self, rn: R, rm: R, shift: ShiftType, amount: i32) {
        self.and_shift::<D, S>(ZR, rn, rm, shift, amount);
    }

    pub fn tst_imm<const D: i32>(&mut self, rn: R, imm: LogicalImmediate) {
        self.and_imm::<D, S>(ZR, rn, imm);
    }

    pub fn ubfiz<const D: i32>(&mut self, rd: R, rn: R, lsb: i32, width: i32) {
        debug_assert!(0 <= lsb && lsb < D && width >= 1 && lsb + width <= D);
        self.ubfm::<D>(rd, rn, (D - lsb) & (D - 1), width - 1);
    }

    pub fn ubfm<const D: i32>(&mut self, rd: R, rn: R, immr: i32, imms: i32) {
        self.insn(Self::bitfield(ds(D), BITFIELD_OP_UBFM, immr, imms, rn, rd));
    }

    pub fn ubfx<const D: i32>(&mut self, rd: R, rn: R, lsb: i32, width: i32) {
        debug_assert!(lsb >= 0 && lsb < D);
        debug_assert!(width >= 1 && width <= D - lsb);
        self.ubfm::<D>(rd, rn, lsb, lsb + width - 1);
    }

    pub fn udiv<const D: i32>(&mut self, rd: R, rn: R, rm: R) {
        self.insn(Self::data_processing_2_source(ds(D), rm, DATA_OP_UDIV, rn, rd));
    }

    pub fn umaddl(&mut self, rd: R, rn: R, rm: R, ra: R) {
        self.insn(Self::data_processing_3_source(DATASIZE_64, DATA_OP_UMADDL, rm, ra, rn, rd));
    }

    pub fn umnegl(&mut self, rd: R, rn: R, rm: R) {
        self.umsubl(rd, rn, rm, ZR);
    }

    pub fn umsubl(&mut self, rd: R, rn: R, rm: R, ra: R) {
        self.insn(Self::data_processing_3_source(DATASIZE_64, DATA_OP_UMSUBL, rm, ra, rn, rd));
    }

    pub fn umulh(&mut self, rd: R, rn: R, rm: R) {
        self.insn(Self::data_processing_3_source(DATASIZE_64, DATA_OP_UMULH, rm, ZR, rn, rd));
    }

    pub fn umull(&mut self, rd: R, rn: R, rm: R) {
        self.umaddl(rd, rn, rm, ZR);
    }

    pub fn uxtb<const D: i32>(&mut self, rd: R, rn: R) {
        self.ubfm::<D>(rd, rn, 0, 7);
    }

    pub fn uxth<const D: i32>(&mut self, rd: R, rn: R) {
        self.ubfm::<D>(rd, rn, 0, 15);
    }

    pub fn uxtw(&mut self, rd: R, rn: R) {
        self.ubfm::<64>(rd, rn, 0, 31);
    }
}
