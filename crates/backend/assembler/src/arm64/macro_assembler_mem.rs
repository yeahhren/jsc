// Ported from JavaScriptCore assembler/MacroAssemblerARM64.h, BSD-2-Clause, Copyright Apple Inc.
use super::assembler::{
    get_halfword, ARM64Assembler, ExtendType, LogicalImmediate, PairPostIndex, PairPreIndex, PostIndex, PreIndex,
    ShiftType,
};
use super::macro_assembler::{
    Address, BaseIndex, CachedTemp, ExtendedAddress, MacroAssemblerARM64, PostIndexAddress, PreIndexAddress,
};
use super::registers::{FPRegisterID, RegisterID};
use crate::abstract_masm::{
    ConvertibleLoadLabel, DataLabel32, DataLabelCompact, Extend, Scale, TrustedImm32, TrustedImm64, TrustedImmPtr,
};

type R = RegisterID;
type F = FPRegisterID;
type M = MacroAssemblerARM64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GprMemOp {
    Ldr64,
    Ldr32,
    Ldrh,
    Ldrb,
    Ldrsh32,
    Ldrsh64,
    Ldrsb32,
    Ldrsb64,
    Ldrsw,
    Str64,
    Str32,
    Strh,
    Strb,
}

impl GprMemOp {
    pub fn access_size(self) -> i32 {
        match self {
            GprMemOp::Ldr64 | GprMemOp::Str64 => 64,
            GprMemOp::Ldr32 | GprMemOp::Ldrsw | GprMemOp::Str32 => 32,
            GprMemOp::Ldrh | GprMemOp::Ldrsh32 | GprMemOp::Ldrsh64 | GprMemOp::Strh => 16,
            GprMemOp::Ldrb | GprMemOp::Ldrsb32 | GprMemOp::Ldrsb64 | GprMemOp::Strb => 8,
        }
    }

    pub fn is_load(self) -> bool {
        !matches!(self, GprMemOp::Str64 | GprMemOp::Str32 | GprMemOp::Strh | GprMemOp::Strb)
    }

    fn scale_ok(self, scale: Scale) -> bool {
        let natural = match self.access_size() {
            64 => Scale::TimesEight,
            32 => Scale::TimesFour,
            16 => Scale::TimesTwo,
            _ => Scale::TimesOne,
        };
        scale == Scale::TimesOne || scale == natural
    }

    fn can_encode_pimm(self, offset: i32) -> bool {
        match self.access_size() {
            64 => ARM64Assembler::can_encode_p_imm_offset::<64>(offset),
            32 => ARM64Assembler::can_encode_p_imm_offset::<32>(offset),
            16 => ARM64Assembler::can_encode_p_imm_offset::<16>(offset),
            _ => ARM64Assembler::can_encode_p_imm_offset::<8>(offset),
        }
    }
}

impl MacroAssemblerARM64 {
    pub(crate) fn mem_ext(&mut self, op: GprMemOp, rt: R, rn: R, rm: R, extend: ExtendType, amount: i32) {
        let a = &mut self.assembler;
        match op {
            GprMemOp::Ldr64 => a.ldr_ext::<64>(rt, rn, rm, extend, amount),
            GprMemOp::Ldr32 => a.ldr_ext::<32>(rt, rn, rm, extend, amount),
            GprMemOp::Ldrh => a.ldrh_ext(rt, rn, rm, extend, amount),
            GprMemOp::Ldrb => a.ldrb_ext(rt, rn, rm, extend, amount),
            GprMemOp::Ldrsh32 => a.ldrsh_ext::<32>(rt, rn, rm, extend, amount),
            GprMemOp::Ldrsh64 => a.ldrsh_ext::<64>(rt, rn, rm, extend, amount),
            GprMemOp::Ldrsb32 => a.ldrsb_ext::<32>(rt, rn, rm, extend, amount),
            GprMemOp::Ldrsb64 => a.ldrsb_ext::<64>(rt, rn, rm, extend, amount),
            GprMemOp::Ldrsw => a.ldrsw_ext::<64>(rt, rn, rm, extend, amount),
            GprMemOp::Str64 => a.str_ext::<64>(rt, rn, rm, extend, amount),
            GprMemOp::Str32 => a.str_ext::<32>(rt, rn, rm, extend, amount),
            GprMemOp::Strh => a.strh_ext(rt, rn, rm, extend, amount),
            GprMemOp::Strb => a.strb_ext(rt, rn, rm, extend, amount),
        }
    }

    pub(crate) fn mem_reg(&mut self, op: GprMemOp, rt: R, rn: R, rm: R) {
        let a = &mut self.assembler;
        match op {
            GprMemOp::Ldr64 => a.ldr::<64>(rt, rn, rm),
            GprMemOp::Ldr32 => a.ldr::<32>(rt, rn, rm),
            GprMemOp::Ldrh => a.ldrh(rt, rn, rm),
            GprMemOp::Ldrb => a.ldrb(rt, rn, rm),
            GprMemOp::Ldrsh32 => a.ldrsh::<32>(rt, rn, rm),
            GprMemOp::Ldrsh64 => a.ldrsh::<64>(rt, rn, rm),
            GprMemOp::Ldrsb32 => a.ldrsb::<32>(rt, rn, rm),
            GprMemOp::Ldrsb64 => a.ldrsb::<64>(rt, rn, rm),
            GprMemOp::Ldrsw => a.ldrsw::<64>(rt, rn, rm),
            GprMemOp::Str64 => a.str::<64>(rt, rn, rm),
            GprMemOp::Str32 => a.str::<32>(rt, rn, rm),
            GprMemOp::Strh => a.strh(rt, rn, rm),
            GprMemOp::Strb => a.strb(rt, rn, rm),
        }
    }

    pub(crate) fn mem_pimm(&mut self, op: GprMemOp, rt: R, rn: R, pimm: u32) {
        let a = &mut self.assembler;
        match op {
            GprMemOp::Ldr64 => a.ldr_pimm::<64>(rt, rn, pimm),
            GprMemOp::Ldr32 => a.ldr_pimm::<32>(rt, rn, pimm),
            GprMemOp::Ldrh => a.ldrh_pimm(rt, rn, pimm),
            GprMemOp::Ldrb => a.ldrb_pimm(rt, rn, pimm),
            GprMemOp::Ldrsh32 => a.ldrsh_pimm::<32>(rt, rn, pimm),
            GprMemOp::Ldrsh64 => a.ldrsh_pimm::<64>(rt, rn, pimm),
            GprMemOp::Ldrsb32 => a.ldrsb_pimm::<32>(rt, rn, pimm),
            GprMemOp::Ldrsb64 => a.ldrsb_pimm::<64>(rt, rn, pimm),
            GprMemOp::Ldrsw => a.ldrsw_pimm::<64>(rt, rn, pimm),
            GprMemOp::Str64 => a.str_pimm::<64>(rt, rn, pimm),
            GprMemOp::Str32 => a.str_pimm::<32>(rt, rn, pimm),
            GprMemOp::Strh => a.strh_pimm(rt, rn, pimm),
            GprMemOp::Strb => a.strb_pimm(rt, rn, pimm),
        }
    }

    pub(crate) fn mem_unscaled(&mut self, op: GprMemOp, rt: R, rn: R, simm: i32) {
        let a = &mut self.assembler;
        match op {
            GprMemOp::Ldr64 => a.ldur::<64>(rt, rn, simm),
            GprMemOp::Ldr32 => a.ldur::<32>(rt, rn, simm),
            GprMemOp::Ldrh => a.ldurh(rt, rn, simm),
            GprMemOp::Ldrb => a.ldurb(rt, rn, simm),
            GprMemOp::Ldrsh32 => a.ldursh::<32>(rt, rn, simm),
            GprMemOp::Ldrsh64 => a.ldursh::<64>(rt, rn, simm),
            GprMemOp::Ldrsb32 => a.ldursb::<32>(rt, rn, simm),
            GprMemOp::Ldrsb64 => a.ldursb::<64>(rt, rn, simm),
            GprMemOp::Ldrsw => a.ldursw::<64>(rt, rn, simm),
            GprMemOp::Str64 => a.stur::<64>(rt, rn, simm),
            GprMemOp::Str32 => a.stur::<32>(rt, rn, simm),
            GprMemOp::Strh => a.sturh(rt, rn, simm),
            GprMemOp::Strb => a.sturb(rt, rn, simm),
        }
    }

    pub(crate) fn try_mem_with_offset(&mut self, op: GprMemOp, rt: R, rn: R, offset: i32) -> bool {
        if ARM64Assembler::can_encode_s_imm_offset(offset) {
            self.mem_unscaled(op, rt, rn, offset);
            return true;
        }
        if op.can_encode_pimm(offset) {
            self.mem_pimm(op, rt, rn, offset as u32);
            return true;
        }
        false
    }

    pub(crate) fn mem_address(&mut self, op: GprMemOp, rt: R, address: Address) {
        if self.try_mem_with_offset(op, rt, address.base, address.offset) {
            return;
        }
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(TrustedImm32(address.offset), m);
        self.mem_reg(op, rt, address.base, m);
    }

    pub(crate) fn mem_base_index(&mut self, op: GprMemOp, rt: R, address: BaseIndex) {
        if op.scale_ok(address.scale) {
            if let Some(base) = self.try_fold_base_and_offset_part(address) {
                self.mem_ext(op, rt, base, address.index, Self::index_extend_type(address), address.scale as i32);
                return;
            }
        }
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(TrustedImm32(address.offset), m);
        self.assembler.add_ext::<64, false>(m, m, address.index, Self::index_extend_type(address), address.scale as i32);
        self.mem_reg(op, rt, address.base, m);
    }

    pub(crate) fn mem_cached_ptr(&mut self, op: GprMemOp, rt: R, address: usize) {
        self.move_to_cached_reg_p(TrustedImmPtr(address), CachedTemp::Memory);
        self.mem_reg(op, rt, M::memoryTempRegister, R::Zr);
        if op.is_load() && rt == M::memoryTempRegister {
            self.cached_invalidate(CachedTemp::Memory);
        }
    }

    pub(crate) fn mem_extended(&mut self, op: GprMemOp, rt: R, address: ExtendedAddress, amount: i32) {
        self.move_to_cached_reg_p(TrustedImmPtr(address.offset as usize), CachedTemp::Memory);
        self.mem_ext(op, rt, M::memoryTempRegister, address.base, ExtendType::UXTX, amount);
        if rt == M::memoryTempRegister {
            self.cached_invalidate(CachedTemp::Memory);
        }
    }

    pub fn try_fold_base_and_offset_part(&mut self, address: BaseIndex) -> Option<R> {
        let immediate = address.offset;
        if immediate == 0 {
            return Some(address.base);
        }
        match Self::try_extract_shifted_imm(immediate as i64) {
            Some((u12, shift, inverted)) => {
                let m = self.get_cached_memory_temp_register_id_and_invalidate();
                if !inverted {
                    self.assembler.add_imm::<64, false>(m, address.base, u12, shift);
                } else {
                    self.assembler.sub_imm::<64, false>(m, address.base, u12, shift);
                }
                Some(M::memoryTempRegister)
            }
            None => None,
        }
    }

    pub(crate) fn load_abs<const D: i32>(&mut self, address: usize, dest: R) {
        let op = match D {
            64 => GprMemOp::Ldr64,
            32 => GprMemOp::Ldr32,
            16 => GprMemOp::Ldrh,
            _ => GprMemOp::Ldrb,
        };
        if let Some(current) = self.cached_value(CachedTemp::Memory) {
            let address_as_int = address as i64;
            let address_delta = address_as_int.wrapping_sub(current);
            if dest == M::memoryTempRegister {
                self.cached_invalidate(CachedTemp::Memory);
            }
            if address_delta == address_delta as i32 as i64 {
                let delta = address_delta as i32;
                if ARM64Assembler::can_encode_s_imm_offset(delta) {
                    self.mem_unscaled(op, dest, M::memoryTempRegister, delta);
                    return;
                }
                if op.can_encode_pimm(delta) {
                    self.mem_pimm(op, dest, M::memoryTempRegister, delta as u32);
                    return;
                }
            }
            if address_as_int & !0xffff == current & !0xffff {
                self.assembler.movk::<64>(M::memoryTempRegister, (address_as_int & 0xffff) as u16, 0);
                if dest != M::memoryTempRegister {
                    self.cached_set_value(CachedTemp::Memory, address_as_int);
                }
                self.mem_reg(op, dest, M::memoryTempRegister, R::Zr);
                return;
            }
        }
        self.move_pr(TrustedImmPtr(address), M::memoryTempRegister);
        if dest == M::memoryTempRegister {
            self.cached_invalidate(CachedTemp::Memory);
        } else {
            self.cached_set_value(CachedTemp::Memory, address as i64);
        }
        self.mem_reg(op, dest, M::memoryTempRegister, R::Zr);
    }

    pub(crate) fn store_abs<const D: i32>(&mut self, src: R, address: usize) {
        let op = match D {
            64 => GprMemOp::Str64,
            32 => GprMemOp::Str32,
            16 => GprMemOp::Strh,
            _ => GprMemOp::Strb,
        };
        debug_assert!(src != M::memoryTempRegister);
        if let Some(current) = self.cached_value(CachedTemp::Memory) {
            let address_as_int = address as i64;
            let address_delta = address_as_int.wrapping_sub(current);
            if address_delta == address_delta as i32 as i64 {
                let delta = address_delta as i32;
                if ARM64Assembler::can_encode_s_imm_offset(delta) {
                    self.mem_unscaled(op, src, M::memoryTempRegister, delta);
                    return;
                }
                if op.can_encode_pimm(delta) {
                    self.mem_pimm(op, src, M::memoryTempRegister, delta as u32);
                    return;
                }
            }
            if address_as_int & !0xffff == current & !0xffff {
                self.assembler.movk::<64>(M::memoryTempRegister, (address_as_int & 0xffff) as u16, 0);
                self.cached_set_value(CachedTemp::Memory, address_as_int);
                self.mem_reg(op, src, M::memoryTempRegister, R::Zr);
                return;
            }
        }
        self.move_pr(TrustedImmPtr(address), M::memoryTempRegister);
        self.cached_set_value(CachedTemp::Memory, address as i64);
        self.mem_reg(op, src, M::memoryTempRegister, R::Zr);
    }

    pub fn load64_mr(&mut self, address: Address, dest: R) {
        self.mem_address(GprMemOp::Ldr64, dest, address);
    }

    pub fn load64_br(&mut self, address: BaseIndex, dest: R) {
        self.mem_base_index(GprMemOp::Ldr64, dest, address);
    }

    pub fn load64_er(&mut self, address: ExtendedAddress, dest: R) {
        self.mem_extended(GprMemOp::Ldr64, dest, address, 3);
    }

    pub fn load64_ar(&mut self, address: usize, dest: R) {
        self.load_abs::<64>(address, dest);
    }

    pub fn load64_pre_r(&mut self, src: PreIndexAddress, dest: R) {
        self.assembler.ldr_pre::<64>(dest, src.base, PreIndex(src.index));
    }

    pub fn load64_post_r(&mut self, src: PostIndexAddress, dest: R) {
        self.assembler.ldr_post::<64>(dest, src.base, PostIndex(src.index));
    }

    pub fn load64_with_address_offset_patch_mr(&mut self, address: Address, dest: R) -> DataLabel32 {
        let label = DataLabel32 { label: self.assembler.label() };
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_with_fixed_width(address.offset, m);
        self.assembler.ldr_ext::<64>(dest, address.base, m, ExtendType::SXTW, 0);
        label
    }

    pub fn load64_with_compact_address_offset_patch_mr(&mut self, address: Address, dest: R) -> DataLabelCompact {
        debug_assert!(Self::is_compact_ptr_aligned_address_offset(address.offset as isize));
        let label = DataLabelCompact { label: self.assembler.label() };
        self.assembler.ldr_pimm::<64>(dest, address.base, address.offset as u32);
        label
    }

    pub fn load_pair32_rrr(&mut self, src: R, dest1: R, dest2: R) {
        self.load_pair32_rirr(src, TrustedImm32(0), dest1, dest2);
    }

    pub fn load_pair32_rirr(&mut self, src: R, offset: TrustedImm32, dest1: R, dest2: R) {
        debug_assert!(dest1 != dest2);
        if ARM64Assembler::is_valid_ldp_imm::<32>(offset.0) {
            self.assembler.ldp::<32>(dest1, dest2, src, offset.0);
            return;
        }
        if src == dest1 {
            self.load32_mr(Address::new(src, offset.0 + 4), dest2);
            self.load32_mr(Address::new(src, offset.0), dest1);
        } else {
            self.load32_mr(Address::new(src, offset.0), dest1);
            self.load32_mr(Address::new(src, offset.0 + 4), dest2);
        }
    }

    pub fn load_pair32_pre_rr(&mut self, src: PreIndexAddress, dest1: R, dest2: R) {
        debug_assert!(dest1 != dest2);
        self.assembler.ldp_pre::<32>(dest1, dest2, src.base, PairPreIndex(src.index));
    }

    pub fn load_pair32_post_rr(&mut self, src: PostIndexAddress, dest1: R, dest2: R) {
        debug_assert!(dest1 != dest2);
        self.assembler.ldp_post::<32>(dest1, dest2, src.base, PairPostIndex(src.index));
    }

    pub fn load_pair32_mrr(&mut self, address: Address, dest1: R, dest2: R) {
        self.load_pair32_rirr(address.base, TrustedImm32(address.offset), dest1, dest2);
    }

    pub fn load_pair32_riff(&mut self, src: R, offset: TrustedImm32, dest1: F, dest2: F) {
        debug_assert!(dest1 != dest2);
        if ARM64Assembler::is_valid_ldp_fp_imm::<32>(offset.0) {
            self.assembler.ldp_fp::<32>(dest1, dest2, src, offset.0);
            return;
        }
        self.load_float_mf(Address::new(src, offset.0), dest1);
        self.load_float_mf(Address::new(src, offset.0 + 4), dest2);
    }

    pub fn load_pair_float_mff(&mut self, src: Address, dest1: F, dest2: F) {
        self.load_pair32_riff(src.base, TrustedImm32(src.offset), dest1, dest2);
    }

    pub fn load_pair64_rrr(&mut self, src: R, dest1: R, dest2: R) {
        self.load_pair64_rirr(src, TrustedImm32(0), dest1, dest2);
    }

    pub fn load_pair64_rirr(&mut self, src: R, offset: TrustedImm32, dest1: R, dest2: R) {
        debug_assert!(dest1 != dest2);
        if ARM64Assembler::is_valid_ldp_imm::<64>(offset.0) {
            self.assembler.ldp::<64>(dest1, dest2, src, offset.0);
            return;
        }
        if src == dest1 {
            self.load64_mr(Address::new(src, offset.0 + 8), dest2);
            self.load64_mr(Address::new(src, offset.0), dest1);
        } else {
            self.load64_mr(Address::new(src, offset.0), dest1);
            self.load64_mr(Address::new(src, offset.0 + 8), dest2);
        }
    }

    pub fn load_pair64_pre_rr(&mut self, src: PreIndexAddress, dest1: R, dest2: R) {
        debug_assert!(dest1 != dest2);
        self.assembler.ldp_pre::<64>(dest1, dest2, src.base, PairPreIndex(src.index));
    }

    pub fn load_pair64_post_rr(&mut self, src: PostIndexAddress, dest1: R, dest2: R) {
        debug_assert!(dest1 != dest2);
        self.assembler.ldp_post::<64>(dest1, dest2, src.base, PairPostIndex(src.index));
    }

    pub fn load_pair_vector_post_ff(&mut self, src: PostIndexAddress, dest1: F, dest2: F) {
        self.assembler.ldp_fp_post::<128>(dest1, dest2, src.base, PairPostIndex(src.index));
    }

    pub fn load_pair64_mrr(&mut self, address: Address, dest1: R, dest2: R) {
        self.load_pair64_rirr(address.base, TrustedImm32(address.offset), dest1, dest2);
    }

    pub fn load_pair64_with_non_temporal_access_rrr(&mut self, src: R, dest1: R, dest2: R) {
        self.load_pair64_with_non_temporal_access_rirr(src, TrustedImm32(0), dest1, dest2);
    }

    pub fn load_pair64_with_non_temporal_access_rirr(&mut self, src: R, offset: TrustedImm32, dest1: R, dest2: R) {
        debug_assert!(dest1 != dest2);
        if ARM64Assembler::is_valid_ldp_imm::<64>(offset.0) {
            self.assembler.ldnp::<64>(dest1, dest2, src, offset.0);
            return;
        }
        if src == dest1 {
            self.load64_mr(Address::new(src, offset.0 + 8), dest2);
            self.load64_mr(Address::new(src, offset.0), dest1);
        } else {
            self.load64_mr(Address::new(src, offset.0), dest1);
            self.load64_mr(Address::new(src, offset.0 + 8), dest2);
        }
    }

    pub fn load_pair64_rff(&mut self, src: R, dest1: F, dest2: F) {
        self.load_pair64_riff(src, TrustedImm32(0), dest1, dest2);
    }

    pub fn load_pair64_riff(&mut self, src: R, offset: TrustedImm32, dest1: F, dest2: F) {
        debug_assert!(dest1 != dest2);
        if ARM64Assembler::is_valid_ldp_fp_imm::<64>(offset.0) {
            self.assembler.ldp_fp::<64>(dest1, dest2, src, offset.0);
            return;
        }
        self.load_double_mf(Address::new(src, offset.0), dest1);
        self.load_double_mf(Address::new(src, offset.0 + 8), dest2);
    }

    pub fn load_pair_double_mff(&mut self, src: Address, dest1: F, dest2: F) {
        self.load_pair64_riff(src.base, TrustedImm32(src.offset), dest1, dest2);
    }

    pub fn abort_with_reason(&mut self, reason: i32) {
        self.move_ir(TrustedImm32(reason), M::dataTempRegister);
        self.breakpoint(0xc471);
    }

    pub fn abort_with_reason_misc(&mut self, reason: i32, misc: i64) {
        self.move_qr(TrustedImm64(misc), M::memoryTempRegister);
        self.abort_with_reason(reason);
    }

    pub fn convertible_load_ptr_mr(&mut self, address: Address, dest: R) -> ConvertibleLoadLabel {
        let result = ConvertibleLoadLabel { label: self.label().label };
        debug_assert!(address.offset & !0xff8 == 0);
        self.assembler.ldr_pimm::<64>(dest, address.base, address.offset as u32);
        result
    }

    pub fn load32_mr(&mut self, address: Address, dest: R) {
        self.mem_address(GprMemOp::Ldr32, dest, address);
    }

    pub fn load32_br(&mut self, address: BaseIndex, dest: R) {
        self.mem_base_index(GprMemOp::Ldr32, dest, address);
    }

    pub fn load32_ar(&mut self, address: usize, dest: R) {
        self.load_abs::<32>(address, dest);
    }

    pub fn load32_pre_r(&mut self, src: PreIndexAddress, dest: R) {
        self.assembler.ldr_pre::<32>(dest, src.base, PreIndex(src.index));
    }

    pub fn load32_post_r(&mut self, src: PostIndexAddress, dest: R) {
        self.assembler.ldr_post::<32>(dest, src.base, PostIndex(src.index));
    }

    pub fn load32_with_unaligned_half_words_br(&mut self, address: BaseIndex, dest: R) {
        self.load32_br(address, dest);
    }

    pub fn load16_mr(&mut self, address: Address, dest: R) {
        self.mem_address(GprMemOp::Ldrh, dest, address);
    }

    pub fn load16_br(&mut self, address: BaseIndex, dest: R) {
        self.mem_base_index(GprMemOp::Ldrh, dest, address);
    }

    pub fn load16_er(&mut self, address: ExtendedAddress, dest: R) {
        self.mem_extended(GprMemOp::Ldrh, dest, address, 1);
    }

    pub fn load16_ar(&mut self, address: usize, dest: R) {
        self.load_abs::<16>(address, dest);
    }

    pub fn load16_unaligned_mr(&mut self, address: Address, dest: R) {
        self.load16_mr(address, dest);
    }

    pub fn load16_unaligned_br(&mut self, address: BaseIndex, dest: R) {
        self.load16_br(address, dest);
    }

    pub fn load16_signed_extend_to32_mr(&mut self, address: Address, dest: R) {
        self.mem_address(GprMemOp::Ldrsh32, dest, address);
    }

    pub fn load16_signed_extend_to32_br(&mut self, address: BaseIndex, dest: R) {
        self.mem_base_index(GprMemOp::Ldrsh32, dest, address);
    }

    pub fn load16_signed_extend_to32_ar(&mut self, address: usize, dest: R) {
        self.mem_cached_ptr(GprMemOp::Ldrsh32, dest, address);
    }

    pub fn load16_signed_extend_to64_mr(&mut self, address: Address, dest: R) {
        self.mem_address(GprMemOp::Ldrsh64, dest, address);
    }

    pub fn load16_signed_extend_to64_br(&mut self, address: BaseIndex, dest: R) {
        self.mem_base_index(GprMemOp::Ldrsh64, dest, address);
    }

    pub fn load16_signed_extend_to64_ar(&mut self, address: usize, dest: R) {
        self.mem_cached_ptr(GprMemOp::Ldrsh64, dest, address);
    }

    pub fn load32_signed_extend_to64_mr(&mut self, address: Address, dest: R) {
        self.mem_address(GprMemOp::Ldrsw, dest, address);
    }

    pub fn load32_signed_extend_to64_br(&mut self, address: BaseIndex, dest: R) {
        self.mem_base_index(GprMemOp::Ldrsw, dest, address);
    }

    pub fn load32_signed_extend_to64_ar(&mut self, address: usize, dest: R) {
        self.mem_cached_ptr(GprMemOp::Ldrsw, dest, address);
    }

    pub fn zero_extend16_to32_rr(&mut self, src: R, dest: R) {
        self.and32_irr(TrustedImm32(0xffff), src, dest);
    }

    pub fn sign_extend16_to32_rr(&mut self, src: R, dest: R) {
        self.assembler.sxth::<32>(dest, src);
    }

    pub fn zero_extend16_to64_rr(&mut self, src: R, dest: R) {
        self.and64_qrr(TrustedImm64(0xffff), src, dest);
    }

    pub fn sign_extend16_to64_rr(&mut self, src: R, dest: R) {
        self.assembler.sxth::<64>(dest, src);
    }

    pub fn load8_mr(&mut self, address: Address, dest: R) {
        self.mem_address(GprMemOp::Ldrb, dest, address);
    }

    pub fn load8_br(&mut self, address: BaseIndex, dest: R) {
        self.mem_base_index(GprMemOp::Ldrb, dest, address);
    }

    pub fn load8_ar(&mut self, address: usize, dest: R) {
        self.mem_cached_ptr(GprMemOp::Ldrb, dest, address);
    }

    pub fn load8_post_rr(&mut self, src: R, simm: PostIndex, dest: R) {
        self.assembler.ldrb_post(dest, src, simm);
    }

    pub fn load8_signed_extend_to32_mr(&mut self, address: Address, dest: R) {
        self.mem_address(GprMemOp::Ldrsb32, dest, address);
    }

    pub fn load8_signed_extend_to32_br(&mut self, address: BaseIndex, dest: R) {
        self.mem_base_index(GprMemOp::Ldrsb32, dest, address);
    }

    pub fn load8_signed_extend_to32_ar(&mut self, address: usize, dest: R) {
        self.mem_cached_ptr(GprMemOp::Ldrsb32, dest, address);
    }

    pub fn load8_signed_extend_to64_mr(&mut self, address: Address, dest: R) {
        self.mem_address(GprMemOp::Ldrsb64, dest, address);
    }

    pub fn load8_signed_extend_to64_br(&mut self, address: BaseIndex, dest: R) {
        self.mem_base_index(GprMemOp::Ldrsb64, dest, address);
    }

    pub fn load8_signed_extend_to64_ar(&mut self, address: usize, dest: R) {
        self.mem_cached_ptr(GprMemOp::Ldrsb64, dest, address);
    }

    pub fn zero_extend8_to32_rr(&mut self, src: R, dest: R) {
        self.and32_irr(TrustedImm32(0xff), src, dest);
    }

    pub fn sign_extend8_to32_rr(&mut self, src: R, dest: R) {
        self.assembler.sxtb::<32>(dest, src);
    }

    pub fn zero_extend8_to64_rr(&mut self, src: R, dest: R) {
        self.and64_qrr(TrustedImm64(0xff), src, dest);
    }

    pub fn sign_extend8_to64_rr(&mut self, src: R, dest: R) {
        self.assembler.sxtb::<64>(dest, src);
    }

    pub fn store64_rm(&mut self, src: R, address: Address) {
        self.mem_address(GprMemOp::Str64, src, address);
    }

    pub fn store64_rb(&mut self, src: R, address: BaseIndex) {
        self.mem_base_index(GprMemOp::Str64, src, address);
    }

    pub fn store64_r_pre(&mut self, src: R, dest: PreIndexAddress) {
        self.assembler.str_pre::<64>(src, dest.base, PreIndex(dest.index));
    }

    pub fn store64_r_post(&mut self, src: R, dest: PostIndexAddress) {
        self.assembler.str_post::<64>(src, dest.base, PostIndex(dest.index));
    }

    pub fn store64_ra(&mut self, src: R, address: usize) {
        self.store_abs::<64>(src, address);
    }

    pub fn store64_qa(&mut self, imm: TrustedImm64, address: usize) {
        if imm.0 == 0 {
            self.store64_ra(R::Zr, address);
            return;
        }
        self.move_to_cached_reg_q(imm, CachedTemp::Data);
        self.store64_ra(M::dataTempRegister, address);
    }

    pub fn store64_im(&mut self, imm: TrustedImm32, address: Address) {
        self.store64_qm(TrustedImm64(imm.0 as i64), address);
    }

    pub fn store64_qm(&mut self, imm: TrustedImm64, address: Address) {
        if imm.0 == 0 {
            self.store64_rm(R::Zr, address);
            return;
        }
        self.move_to_cached_reg_q(imm, CachedTemp::Data);
        self.store64_rm(M::dataTempRegister, address);
    }

    pub fn store64_pm(&mut self, imm: TrustedImmPtr, address: Address) {
        if imm.0 == 0 {
            self.store64_rm(R::Zr, address);
            return;
        }
        self.move_to_cached_reg_p(imm, CachedTemp::Data);
        self.store64_rm(M::dataTempRegister, address);
    }

    pub fn store64_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        self.store64_qb(TrustedImm64(imm.0 as i64), address);
    }

    pub fn store64_qb(&mut self, imm: TrustedImm64, address: BaseIndex) {
        if imm.0 == 0 {
            self.store64_rb(R::Zr, address);
            return;
        }
        self.move_to_cached_reg_q(imm, CachedTemp::Data);
        self.store64_rb(M::dataTempRegister, address);
    }

    pub fn transfer8_mm(&mut self, src: Address, dest: Address) {
        if src == dest {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.load8_mr(src, t);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.store8_rm(t, dest);
    }

    pub fn transfer16_mm(&mut self, src: Address, dest: Address) {
        if src == dest {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.load16_mr(src, t);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.store16_rm(t, dest);
    }

    pub fn transfer32_mm(&mut self, src: Address, dest: Address) {
        if src == dest {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(src, t);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.store32_rm(t, dest);
    }

    pub fn transfer64_mm(&mut self, src: Address, dest: Address) {
        if src == dest {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(src, t);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.store64_rm(t, dest);
    }

    pub fn transfer64_bb(&mut self, src: BaseIndex, dest: BaseIndex) {
        if src == dest {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_br(src, t);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.store64_rb(t, dest);
    }

    pub fn transfer64_post_post(&mut self, src: PostIndexAddress, dest: PostIndexAddress) {
        let temp = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_post_r(src, temp);
        self.store64_r_post(temp, dest);
    }

    pub fn transfer_pair64_post_post(&mut self, src: PostIndexAddress, dest: PostIndexAddress) {
        let temp1 = self.get_cached_data_temp_register_id_and_invalidate();
        let temp2 = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load_pair64_post_rr(src, temp1, temp2);
        self.store_pair64_rr_post(temp1, temp2, dest);
    }

    pub fn transfer_ptr_mm(&mut self, src: Address, dest: Address) {
        self.transfer64_mm(src, dest);
    }

    pub fn transfer_float_mm(&mut self, src: Address, dest: Address) {
        self.transfer32_mm(src, dest);
    }

    pub fn transfer_double_mm(&mut self, src: Address, dest: Address) {
        self.transfer64_mm(src, dest);
    }

    pub fn transfer_vector_mm(&mut self, src: Address, dest: Address) {
        if src == dest {
            return;
        }
        self.load_vector_mf(src, M::fpTempRegister);
        self.store_vector_fm(M::fpTempRegister, dest);
    }

    pub fn store64_with_address_offset_patch_rm(&mut self, src: R, address: Address) -> DataLabel32 {
        let label = DataLabel32 { label: self.assembler.label() };
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_with_fixed_width(address.offset, m);
        self.assembler.str_ext::<64>(src, address.base, m, ExtendType::SXTW, 0);
        label
    }

    pub fn store_pair32_rrr(&mut self, src1: R, src2: R, dest: R) {
        self.store_pair32_rrri(src1, src2, dest, TrustedImm32(0));
    }

    pub fn store_pair32_rrri(&mut self, src1: R, src2: R, dest: R, offset: TrustedImm32) {
        if ARM64Assembler::is_valid_stp_imm::<32>(offset.0) {
            self.assembler.stp::<32>(src1, src2, dest, offset.0);
            return;
        }
        self.store32_rm(src1, Address::new(dest, offset.0));
        self.store32_rm(src2, Address::new(dest, offset.0 + 4));
    }

    pub fn store_pair32_rr_pre(&mut self, src1: R, src2: R, dest: PreIndexAddress) {
        self.assembler.stp_pre::<32>(src1, src2, dest.base, PairPreIndex(dest.index));
    }

    pub fn store_pair32_rr_post(&mut self, src1: R, src2: R, dest: PostIndexAddress) {
        self.assembler.stp_post::<32>(src1, src2, dest.base, PairPostIndex(dest.index));
    }

    pub fn store_pair32_rrm(&mut self, src1: R, src2: R, dest: Address) {
        self.store_pair32_rrri(src1, src2, dest.base, TrustedImm32(dest.offset));
    }

    pub fn store_pair32_ffri(&mut self, src1: F, src2: F, dest: R, offset: TrustedImm32) {
        if ARM64Assembler::is_valid_stp_fp_imm::<32>(offset.0) {
            self.assembler.stp_fp::<32>(src1, src2, dest, offset.0);
            return;
        }
        self.store_float_fm(src1, Address::new(dest, offset.0));
        self.store_float_fm(src2, Address::new(dest, offset.0 + 4));
    }

    pub fn store_pair_float_ffm(&mut self, src1: F, src2: F, dest: Address) {
        self.store_pair32_ffri(src1, src2, dest.base, TrustedImm32(dest.offset));
    }

    pub fn store_pair64_rrr(&mut self, src1: R, src2: R, dest: R) {
        self.store_pair64_rrri(src1, src2, dest, TrustedImm32(0));
    }

    pub fn store_pair64_rrri(&mut self, src1: R, src2: R, dest: R, offset: TrustedImm32) {
        if ARM64Assembler::is_valid_stp_imm::<64>(offset.0) {
            self.assembler.stp::<64>(src1, src2, dest, offset.0);
            return;
        }
        self.store64_rm(src1, Address::new(dest, offset.0));
        self.store64_rm(src2, Address::new(dest, offset.0 + 8));
    }

    pub fn store_pair64_rr_pre(&mut self, src1: R, src2: R, dest: PreIndexAddress) {
        self.assembler.stp_pre::<64>(src1, src2, dest.base, PairPreIndex(dest.index));
    }

    pub fn store_pair64_rr_post(&mut self, src1: R, src2: R, dest: PostIndexAddress) {
        self.assembler.stp_post::<64>(src1, src2, dest.base, PairPostIndex(dest.index));
    }

    pub fn store_pair_vector_ff_post(&mut self, src1: F, src2: F, dest: PostIndexAddress) {
        self.assembler.stp_fp_post::<128>(src1, src2, dest.base, PairPostIndex(dest.index));
    }

    pub fn store_pair64_with_non_temporal_access_rrr(&mut self, src1: R, src2: R, dest: R) {
        self.store_pair64_with_non_temporal_access_rrri(src1, src2, dest, TrustedImm32(0));
    }

    pub fn store_pair64_with_non_temporal_access_rrri(&mut self, src1: R, src2: R, dest: R, offset: TrustedImm32) {
        if ARM64Assembler::is_valid_stp_imm::<64>(offset.0) {
            self.assembler.stnp::<64>(src1, src2, dest, offset.0);
            return;
        }
        self.store64_rm(src1, Address::new(dest, offset.0));
        self.store64_rm(src2, Address::new(dest, offset.0 + 8));
    }

    pub fn store_pair64_rrm(&mut self, src1: R, src2: R, dest: Address) {
        self.store_pair64_rrri(src1, src2, dest.base, TrustedImm32(dest.offset));
    }

    pub fn store_pair64_ffr(&mut self, src1: F, src2: F, dest: R) {
        self.store_pair64_ffri(src1, src2, dest, TrustedImm32(0));
    }

    pub fn store_pair64_ffri(&mut self, src1: F, src2: F, dest: R, offset: TrustedImm32) {
        if ARM64Assembler::is_valid_stp_fp_imm::<64>(offset.0) {
            self.assembler.stp_fp::<64>(src1, src2, dest, offset.0);
            return;
        }
        self.store_double_fm(src1, Address::new(dest, offset.0));
        self.store_double_fm(src2, Address::new(dest, offset.0 + 8));
    }

    pub fn store_pair_double_ffm(&mut self, src1: F, src2: F, dest: Address) {
        self.store_pair64_ffri(src1, src2, dest.base, TrustedImm32(dest.offset));
    }

    pub fn store32_rm(&mut self, src: R, address: Address) {
        self.mem_address(GprMemOp::Str32, src, address);
    }

    pub fn store32_rb(&mut self, src: R, address: BaseIndex) {
        self.mem_base_index(GprMemOp::Str32, src, address);
    }

    pub fn store32_ra(&mut self, src: R, address: usize) {
        self.store_abs::<32>(src, address);
    }

    pub fn store32_im(&mut self, imm: TrustedImm32, address: Address) {
        if imm.0 == 0 {
            self.store32_rm(R::Zr, address);
            return;
        }
        self.move_to_cached_reg_i(imm, CachedTemp::Data);
        self.store32_rm(M::dataTempRegister, address);
    }

    pub fn store32_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        if imm.0 == 0 {
            self.store32_rb(R::Zr, address);
            return;
        }
        self.move_to_cached_reg_i(imm, CachedTemp::Data);
        self.store32_rb(M::dataTempRegister, address);
    }

    pub fn store32_ia(&mut self, imm: TrustedImm32, address: usize) {
        if imm.0 == 0 {
            self.store32_ra(R::Zr, address);
            return;
        }
        self.move_to_cached_reg_i(imm, CachedTemp::Data);
        self.store32_ra(M::dataTempRegister, address);
    }

    pub fn store32_r_pre(&mut self, src: R, dest: PreIndexAddress) {
        self.assembler.str_pre::<32>(src, dest.base, PreIndex(dest.index));
    }

    pub fn store32_r_post(&mut self, src: R, dest: PostIndexAddress) {
        self.assembler.str_post::<32>(src, dest.base, PostIndex(dest.index));
    }

    pub fn store16_rm(&mut self, src: R, address: Address) {
        self.mem_address(GprMemOp::Strh, src, address);
    }

    pub fn store16_rb(&mut self, src: R, address: BaseIndex) {
        self.mem_base_index(GprMemOp::Strh, src, address);
    }

    pub fn store16_ra(&mut self, src: R, address: usize) {
        self.store_abs::<16>(src, address);
    }

    pub fn store16_ia(&mut self, imm: TrustedImm32, address: usize) {
        if imm.0 == 0 {
            self.store16_ra(R::Zr, address);
            return;
        }
        self.move_to_cached_reg_i(imm, CachedTemp::Data);
        self.store16_ra(M::dataTempRegister, address);
    }

    pub fn store16_im(&mut self, imm: TrustedImm32, address: Address) {
        let imm16 = TrustedImm32(imm.0 as i16 as i32);
        if imm16.0 == 0 {
            self.store16_rm(R::Zr, address);
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm16, t);
        self.store16_rm(t, address);
    }

    pub fn store16_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        let imm16 = TrustedImm32(imm.0 as i16 as i32);
        if imm16.0 == 0 {
            self.store16_rb(R::Zr, address);
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm16, t);
        self.store16_rb(t, address);
    }

    pub fn store8_rb(&mut self, src: R, address: BaseIndex) {
        self.mem_base_index(GprMemOp::Strb, src, address);
    }

    pub fn store8_ra(&mut self, src: R, address: usize) {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.move_pr(TrustedImmPtr(address), m);
        self.assembler.strb_pimm(src, m, 0);
    }

    pub fn store8_rm(&mut self, src: R, address: Address) {
        self.mem_address(GprMemOp::Strb, src, address);
    }

    pub fn store8_ia(&mut self, imm: TrustedImm32, address: usize) {
        let imm8 = TrustedImm32(imm.0 as i8 as i32);
        if imm8.0 == 0 {
            self.store8_ra(R::Zr, address);
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm8, t);
        self.store8_ra(t, address);
    }

    pub fn store8_im(&mut self, imm: TrustedImm32, address: Address) {
        let imm8 = TrustedImm32(imm.0 as i8 as i32);
        if imm8.0 == 0 {
            self.store8_rm(R::Zr, address);
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm8, t);
        self.store8_rm(t, address);
    }

    pub fn store8_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        let imm8 = TrustedImm32(imm.0 as i8 as i32);
        if imm8.0 == 0 {
            self.store8_rb(R::Zr, address);
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm8, t);
        self.store8_rb(t, address);
    }

    pub fn store8_rr_post(&mut self, src: R, dest: R, simm: PostIndex) {
        self.assembler.strb_post(src, dest, simm);
    }

    pub fn get_effective_address_br(&mut self, address: BaseIndex, dest: R) {
        if address.extend == Extend::None {
            self.assembler.add_shift::<64, false>(dest, address.base, address.index, ShiftType::LSL, address.scale as i32);
        } else {
            self.assembler.add_ext::<64, false>(
                dest,
                address.base,
                address.index,
                Self::index_extend_type(address),
                address.scale as i32,
            );
        }
        if address.offset != 0 {
            self.add64_ir(TrustedImm32(address.offset), dest);
        }
    }

    pub fn pop_pair_rr(&mut self, dest1: R, dest2: R) {
        debug_assert!(dest1 != dest2);
        self.assembler.ldp_post::<64>(dest1, dest2, R::Sp, PairPostIndex(16));
    }

    pub fn push_pair_rr(&mut self, src1: R, src2: R) {
        self.assembler.stp_pre::<64>(src1, src2, R::Sp, PairPreIndex(-16));
    }

    pub fn pop_to_restore_r(&mut self, dest: R) {
        self.assembler.ldr_post::<64>(dest, R::Sp, PostIndex(16));
    }

    pub fn push_to_save_r(&mut self, src: R) {
        self.assembler.str_pre::<64>(src, R::Sp, PreIndex(-16));
    }

    pub fn push_to_save_immediate_without_touching_registers_i(&mut self, imm: TrustedImm32) {
        let reg = M::dataTempRegister;
        self.push_pair_rr(reg, reg);
        self.move_ir(imm, reg);
        self.store64_rm(reg, Address::new(R::Sp, 0));
        self.load64_mr(Address::new(R::Sp, 8), reg);
    }

    pub fn push_to_save_m(&mut self, address: Address) {
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(address, t);
        self.push_to_save_r(t);
    }

    pub fn push_to_save_i(&mut self, imm: TrustedImm32) {
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, t);
        self.push_to_save_r(t);
    }

    pub fn pop_to_restore_f(&mut self, dest: F) {
        self.load_double_mf(Address::new(R::Sp, 0), dest);
        self.add64_ir(TrustedImm32(16), R::Sp);
    }

    pub fn push_to_save_f(&mut self, src: F) {
        self.sub64_ir(TrustedImm32(16), R::Sp);
        self.store_double_fm(src, Address::new(R::Sp, 0));
    }

    pub const fn push_to_save_byte_offset() -> isize {
        16
    }

    pub fn move_rr(&mut self, src: R, dest: R) {
        if src != dest {
            if src == R::Zr && dest != R::Sp {
                self.assembler.movz::<64>(dest, 0, 0);
            } else {
                self.assembler.mov::<64>(dest, src);
            }
        }
    }

    pub fn move_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.move_internal::<32>(imm.0 as u32 as u64, dest);
    }

    pub fn move_pr(&mut self, imm: TrustedImmPtr, dest: R) {
        self.move_internal::<64>(imm.0 as u64, dest);
    }

    pub fn move_qr(&mut self, imm: TrustedImm64, dest: R) {
        self.move_internal::<64>(imm.0 as u64, dest);
    }

    pub fn swap_rr(&mut self, reg1: R, reg2: R) {
        if reg1 == reg2 {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_rr(reg1, t);
        self.move_rr(reg2, reg1);
        self.move_rr(t, reg2);
    }

    pub fn swap_double_ff(&mut self, reg1: F, reg2: F) {
        if reg1 == reg2 {
            return;
        }
        self.move_double_ff(reg1, M::fpTempRegister);
        self.move_double_ff(reg2, reg1);
        self.move_double_ff(M::fpTempRegister, reg2);
    }

    pub fn sign_extend32_to64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.move_qr(TrustedImm64(imm.0 as i64), dest);
    }

    pub fn sign_extend32_to64_rr(&mut self, src: R, dest: R) {
        self.assembler.sxtw(dest, src);
    }

    pub fn sign_extend32_to_ptr_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.sign_extend32_to64_ir(imm, dest);
    }

    pub fn sign_extend32_to_ptr_rr(&mut self, src: R, dest: R) {
        self.sign_extend32_to64_rr(src, dest);
    }

    pub fn zero_extend32_to_word_rr(&mut self, src: R, dest: R) {
        if src == R::Zr && dest != R::Sp {
            self.assembler.movz::<32>(dest, 0, 0);
        } else {
            self.assembler.mov::<32>(dest, src);
        }
    }

    pub fn zero_extend48_to_word_rr(&mut self, src: R, dest: R) {
        self.assembler.ubfx::<64>(dest, src, 0, 48);
    }

    pub(crate) fn move_internal<const D: i32>(&mut self, value: u64, dest: R) {
        let number_half_words = (D / 16) as usize;
        let value = if D == 32 { value & 0xffff_ffff } else { value };
        let all_ones = if D == 32 { 0xffff_ffffu64 } else { u64::MAX };
        if value == 0 {
            self.assembler.movz::<D>(dest, 0, 0);
            return;
        }
        if value == all_ones {
            self.assembler.movn::<D>(dest, 0, 0);
            return;
        }
        let logical_imm =
            if D == 64 { LogicalImmediate::create64(value) } else { LogicalImmediate::create32(value as u32) };
        if logical_imm.is_valid() {
            self.assembler.orr_imm::<D>(dest, R::Zr, logical_imm);
            return;
        }
        let mut halfword = [0u16; 4];
        let mut zero_or_negate_vote = 0;
        for (i, h) in halfword.iter_mut().enumerate().take(number_half_words) {
            *h = get_halfword(value, i as i32);
            if *h == 0 {
                zero_or_negate_vote += 1;
            } else if *h == 0xffff {
                zero_or_negate_vote -= 1;
            }
        }
        let mut need_to_clear_register = true;
        if zero_or_negate_vote >= 0 {
            for (i, &h) in halfword.iter().enumerate().take(number_half_words) {
                if h != 0 {
                    if need_to_clear_register {
                        self.assembler.movz::<D>(dest, h, 16 * i as i32);
                        need_to_clear_register = false;
                    } else {
                        self.assembler.movk::<D>(dest, h, 16 * i as i32);
                    }
                }
            }
        } else {
            for (i, &h) in halfword.iter().enumerate().take(number_half_words) {
                if h != 0xffff {
                    if need_to_clear_register {
                        self.assembler.movn::<D>(dest, !h, 16 * i as i32);
                        need_to_clear_register = false;
                    } else {
                        self.assembler.movk::<D>(dest, h, 16 * i as i32);
                    }
                }
            }
        }
    }

    pub fn move_with_fixed_width_ir(&mut self, imm: TrustedImm32, dest: R) {
        let value = imm.0 as u32 as u64;
        self.assembler.movz::<32>(dest, get_halfword(value, 0), 0);
        self.assembler.movk::<32>(dest, get_halfword(value, 1), 16);
    }

    pub fn move_with_fixed_width_pr(&mut self, imm: TrustedImmPtr, dest: R) {
        let value = imm.0 as u64;
        self.assembler.movz::<64>(dest, get_halfword(value, 0), 0);
        self.assembler.movk::<64>(dest, get_halfword(value, 1), 16);
        if ARM64Assembler::NUMBER_OF_ADDRESS_ENCODING_INSTRUCTIONS > 2 {
            self.assembler.movk::<64>(dest, get_halfword(value, 2), 32);
        }
        if ARM64Assembler::NUMBER_OF_ADDRESS_ENCODING_INSTRUCTIONS > 3 {
            self.assembler.movk::<64>(dest, get_halfword(value, 3), 48);
        }
    }

    pub fn sign_extend32_to_ptr_with_fixed_width(&mut self, value: i32, dest: R) {
        let v = value as u32 as u64;
        if value >= 0 {
            self.assembler.movz::<32>(dest, get_halfword(v, 0), 0);
            self.assembler.movk::<32>(dest, get_halfword(v, 1), 16);
        } else {
            self.assembler.movn::<32>(dest, !get_halfword(v, 0), 0);
            self.assembler.movk::<32>(dest, get_halfword(v, 1), 16);
        }
    }

    fn try_move_using_cache_register_contents<const D: i32>(&mut self, mut immediate: i64, which: CachedTemp) -> bool {
        if D == 32 {
            immediate = immediate as u32 as i64;
        }
        let reg = if which == CachedTemp::Data { M::dataTempRegister } else { M::memoryTempRegister };
        if let Some(current) = self.cached_value(which) {
            if current == immediate {
                return true;
            }
            let logical_imm = if D == 64 {
                LogicalImmediate::create64(immediate as u64)
            } else {
                LogicalImmediate::create32(immediate as u32)
            };
            if logical_imm.is_valid() {
                self.assembler.orr_imm::<D>(reg, R::Zr, logical_imm);
                self.cached_set_value(which, immediate);
                return true;
            }
            const MASK_UPPER_WORD: i64 = 0xffffffff00000000u64 as i64;
            if immediate & MASK_UPPER_WORD == current & MASK_UPPER_WORD {
                if immediate & 0xffff0000 != current & 0xffff0000 {
                    self.assembler.movk::<D>(reg, ((immediate & 0xffff0000) >> 16) as u16, 16);
                }
                if immediate & 0xffff != current & 0xffff {
                    self.assembler.movk::<D>(reg, (immediate & 0xffff) as u16, 0);
                }
                self.cached_set_value(which, immediate);
                return true;
            }
        }
        false
    }

    pub(crate) fn move_to_cached_reg_i(&mut self, imm: TrustedImm32, which: CachedTemp) {
        if self.try_move_using_cache_register_contents::<32>(imm.0 as i64, which) {
            return;
        }
        let reg = if which == CachedTemp::Data { M::dataTempRegister } else { M::memoryTempRegister };
        self.move_internal::<32>(imm.0 as u32 as u64, reg);
        self.cached_set_value(which, imm.0 as u32 as i64);
    }

    pub(crate) fn move_to_cached_reg_p(&mut self, imm: TrustedImmPtr, which: CachedTemp) {
        if self.try_move_using_cache_register_contents::<64>(imm.0 as i64, which) {
            return;
        }
        let reg = if which == CachedTemp::Data { M::dataTempRegister } else { M::memoryTempRegister };
        self.move_internal::<64>(imm.0 as u64, reg);
        self.cached_set_value(which, imm.0 as i64);
    }

    pub(crate) fn move_to_cached_reg_q(&mut self, imm: TrustedImm64, which: CachedTemp) {
        if self.try_move_using_cache_register_contents::<64>(imm.0, which) {
            return;
        }
        let reg = if which == CachedTemp::Data { M::dataTempRegister } else { M::memoryTempRegister };
        self.move_internal::<64>(imm.0 as u64, reg);
        self.cached_set_value(which, imm.0);
    }
}
