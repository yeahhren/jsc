// Ported from JavaScriptCore assembler/MacroAssemblerARM64.h, BSD-2-Clause, Copyright Apple Inc.
use super::assembler::{ExtendType, LogicalImmediate};
use super::macro_assembler::{AbsoluteAddress, Address, BaseIndex, MacroAssemblerARM64};
use super::registers::RegisterID;
use crate::abstract_masm::{Extend, TrustedImm32, TrustedImm64};

type R = RegisterID;
type M = MacroAssemblerARM64;

impl MacroAssemblerARM64 {
    pub fn or16_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        let logical_imm = LogicalImmediate::create32(imm.0 as u32);
        if logical_imm.is_valid() {
            let d = self.get_cached_data_temp_register_id_and_invalidate();
            self.load_abs::<16>(address.ptr, d);
            self.assembler.orr_imm::<32>(d, d, logical_imm);
            self.store_abs::<16>(d, address.ptr);
        } else {
            let m = self.get_cached_memory_temp_register_id_and_invalidate();
            self.load_abs::<16>(address.ptr, m);
            let d = self.get_cached_data_temp_register_id_and_invalidate();
            self.or32_irr(imm, m, d);
            self.store_abs::<16>(d, address.ptr);
        }
    }

    pub fn or16_ra(&mut self, mask: R, address: AbsoluteAddress) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<16>(address.ptr, d);
        self.assembler.orr::<32>(d, d, mask);
        self.store_abs::<16>(d, address.ptr);
    }

    pub fn or32_rr(&mut self, src: R, dest: R) {
        self.or32_rrr(dest, src, dest);
    }

    pub fn or32_rrr(&mut self, op1: R, op2: R, dest: R) {
        self.assembler.orr::<32>(dest, op1, op2);
    }

    pub fn or32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.or32_irr(imm, dest, dest);
    }

    pub fn or32_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if imm.0 == 0 {
            return self.zero_extend32_to_word_rr(src, dest);
        }
        if imm.0 == -1 {
            return self.move_ir(imm, dest);
        }
        let logical_imm = LogicalImmediate::create32(imm.0 as u32);
        if logical_imm.is_valid() {
            self.assembler.orr_imm::<32>(dest, src, logical_imm);
            return;
        }
        debug_assert!(src != M::dataTempRegister);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, t);
        self.assembler.orr::<32>(dest, src, t);
    }

    pub fn or32_mr(&mut self, src: Address, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(src, d);
        self.assembler.orr::<32>(dest, dest, d);
    }

    pub fn or32_ra(&mut self, src: R, address: AbsoluteAddress) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<32>(address.ptr, d);
        self.assembler.orr::<32>(d, d, src);
        self.store_abs::<32>(d, address.ptr);
    }

    pub fn or32_rm(&mut self, src: R, dest: Address) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(dest, d);
        self.assembler.orr::<32>(d, d, src);
        self.store32_rm(d, dest);
    }

    pub fn or32_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        let logical_imm = LogicalImmediate::create32(imm.0 as u32);
        if logical_imm.is_valid() {
            let d = self.get_cached_data_temp_register_id_and_invalidate();
            self.load_abs::<32>(address.ptr, d);
            self.assembler.orr_imm::<32>(d, d, logical_imm);
            self.store_abs::<32>(d, address.ptr);
        } else {
            let m = self.get_cached_memory_temp_register_id_and_invalidate();
            self.load_abs::<32>(address.ptr, m);
            let d = self.get_cached_data_temp_register_id_and_invalidate();
            self.or32_irr(imm, m, d);
            self.store_abs::<32>(d, address.ptr);
        }
    }

    pub fn or32_im(&mut self, imm: TrustedImm32, address: Address) {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load32_mr(address, m);
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.or32_irr(imm, m, d);
        self.store32_rm(d, address);
    }

    pub fn or8_ra(&mut self, src: R, address: AbsoluteAddress) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<8>(address.ptr, d);
        self.or32_rrr(src, d, d);
        self.store_abs::<8>(d, address.ptr);
    }

    pub fn or8_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        let logical_imm = LogicalImmediate::create32(imm.0 as u32);
        if logical_imm.is_valid() {
            let d = self.get_cached_data_temp_register_id_and_invalidate();
            self.load_abs::<8>(address.ptr, d);
            self.assembler.orr_imm::<32>(d, d, logical_imm);
            self.store_abs::<8>(d, address.ptr);
        } else {
            let m = self.get_cached_memory_temp_register_id_and_invalidate();
            self.load_abs::<8>(address.ptr, m);
            let d = self.get_cached_data_temp_register_id_and_invalidate();
            self.or32_irr(imm, m, d);
            self.store_abs::<8>(d, address.ptr);
        }
    }

    pub fn or64_rr(&mut self, src: R, dest: R) {
        self.or64_rrr(dest, src, dest);
    }

    pub fn or64_rrr(&mut self, op1: R, op2: R, dest: R) {
        self.assembler.orr::<64>(dest, op1, op2);
    }

    pub fn or64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.or64_irr(imm, dest, dest);
    }

    pub fn or64_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if imm.0 == 0 {
            return self.move_rr(src, dest);
        }
        if imm.0 == -1 {
            return self.move_qr(TrustedImm64(-1), dest);
        }
        let logical_imm = LogicalImmediate::create64(imm.0 as i64 as u64);
        if logical_imm.is_valid() {
            self.assembler.orr_imm::<64>(dest, src, logical_imm);
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(imm, t);
        self.assembler.orr::<64>(dest, src, t);
    }

    pub fn or64_qrr(&mut self, imm: TrustedImm64, src: R, dest: R) {
        if imm.0 == 0 {
            return self.move_rr(src, dest);
        }
        if imm.0 == -1 {
            return self.move_qr(imm, dest);
        }
        let logical_imm = LogicalImmediate::create64(imm.0 as u64);
        if logical_imm.is_valid() {
            self.assembler.orr_imm::<64>(dest, src, logical_imm);
            return;
        }
        debug_assert!(src != M::dataTempRegister);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_qr(imm, t);
        self.assembler.orr::<64>(dest, src, t);
    }

    pub fn or64_qr(&mut self, imm: TrustedImm64, dest: R) {
        self.or64_qrr(imm, dest, dest);
    }

    pub fn rotate_right32_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        if imm.0 & 31 == 0 {
            return self.zero_extend32_to_word_rr(src, dest);
        }
        self.assembler.ror_imm::<32>(dest, src, imm.0 & 31);
    }

    pub fn rotate_right32_ir(&mut self, imm: TrustedImm32, src_dst: R) {
        self.rotate_right32_rir(src_dst, imm, src_dst);
    }

    pub fn rotate_right64_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        if imm.0 & 63 == 0 {
            return self.move_rr(src, dest);
        }
        self.assembler.ror_imm::<64>(dest, src, imm.0 & 63);
    }

    pub fn rotate_right64_ir(&mut self, imm: TrustedImm32, src_dst: R) {
        self.rotate_right64_rir(src_dst, imm, src_dst);
    }

    pub fn rshift32_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        if imm.0 & 0x1f == 0 {
            return self.zero_extend32_to_word_rr(src, dest);
        }
        self.assembler.asr_imm::<32>(dest, src, imm.0 & 0x1f);
    }

    pub fn rshift32_irr(&mut self, imm: TrustedImm32, shift_amount: R, dest: R) {
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, t);
        self.assembler.asr::<32>(dest, t, shift_amount);
    }

    pub fn rshift32_rr(&mut self, shift_amount: R, dest: R) {
        self.rshift32_rrr(dest, shift_amount, dest);
    }

    pub fn rshift32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.rshift32_rir(dest, imm, dest);
    }

    pub fn rshift64_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        if imm.0 & 0x3f == 0 {
            return self.move_rr(src, dest);
        }
        self.assembler.asr_imm::<64>(dest, src, imm.0 & 0x3f);
    }

    pub fn rshift64_rr(&mut self, shift_amount: R, dest: R) {
        self.rshift64_rrr(dest, shift_amount, dest);
    }

    pub fn rshift64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.rshift64_rir(dest, imm, dest);
    }

    pub fn sub32_rr(&mut self, src: R, dest: R) {
        self.assembler.sub::<32, false>(dest, dest, src);
    }

    pub fn sub32_rrr(&mut self, left: R, right: R, dest: R) {
        self.assembler.sub::<32, false>(dest, left, right);
    }

    pub fn sub32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.sub32_rir(dest, imm, dest);
    }

    pub fn sub32_rir(&mut self, left: R, imm: TrustedImm32, dest: R) {
        if imm.0 == 0 {
            self.zero_extend32_to_word_rr(left, dest);
            return;
        }
        if self.try_sub_add_imm::<32, false>(dest, left, imm.0 as i64) {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, t);
        self.assembler.sub::<32, false>(dest, left, t);
    }

    fn sub_imm_from_data_temp32(&mut self, imm: TrustedImm32) {
        let d = M::dataTempRegister;
        if self.try_sub_add_imm::<32, false>(d, d, imm.0 as i64) {
            return;
        }
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.move_ir(imm, m);
        self.assembler.sub::<32, false>(d, d, m);
    }

    pub fn sub32_im(&mut self, imm: TrustedImm32, address: Address) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(address, d);
        self.sub_imm_from_data_temp32(imm);
        self.store32_rm(d, address);
    }

    pub fn sub32_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<32>(address.ptr, d);
        self.sub_imm_from_data_temp32(imm);
        self.store_abs::<32>(d, address.ptr);
    }

    pub fn sub32_mr(&mut self, src: Address, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(src, d);
        self.sub32_rr(d, dest);
    }

    pub fn sub64_rr(&mut self, src: R, dest: R) {
        self.assembler.sub::<64, false>(dest, dest, src);
    }

    pub fn sub64_rrr(&mut self, left: R, right: R, dest: R) {
        self.assembler.sub::<64, false>(dest, left, right);
    }

    pub fn sub64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.sub64_rir(dest, imm, dest);
    }

    pub fn sub64_rir(&mut self, left: R, imm: TrustedImm32, dest: R) {
        if imm.0 == 0 {
            self.move_rr(left, dest);
            return;
        }
        if self.try_sub_add_imm::<64, false>(dest, left, imm.0 as i64) {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(imm, t);
        self.assembler.sub::<64, false>(dest, left, t);
    }

    pub fn sub64_qr(&mut self, imm: TrustedImm64, dest: R) {
        self.sub64_rqr(dest, imm, dest);
    }

    pub fn sub64_rqr(&mut self, left: R, imm: TrustedImm64, dest: R) {
        if imm.0 == 0 {
            self.move_rr(left, dest);
            return;
        }
        if self.try_sub_add_imm::<64, false>(dest, left, imm.0) {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_qr(imm, t);
        self.assembler.sub::<64, false>(dest, left, t);
    }

    pub fn sub64_and_set_flags_rrr(&mut self, a: R, b: R, dest: R) {
        self.assembler.sub::<64, true>(dest, a, b);
    }

    pub fn sub_borrow64_rrr(&mut self, a: R, b: R, dest: R) {
        self.assembler.sbc::<64, false>(dest, a, b);
    }

    pub fn urshift32_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        if imm.0 & 0x1f == 0 {
            return self.zero_extend32_to_word_rr(src, dest);
        }
        self.assembler.lsr_imm::<32>(dest, src, imm.0 & 0x1f);
    }

    pub fn urshift32_irr(&mut self, imm: TrustedImm32, shift_amount: R, dest: R) {
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, t);
        self.assembler.lsr::<32>(dest, t, shift_amount);
    }

    pub fn urshift32_rr(&mut self, shift_amount: R, dest: R) {
        self.urshift32_rrr(dest, shift_amount, dest);
    }

    pub fn urshift32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.urshift32_rir(dest, imm, dest);
    }

    pub fn urshift64_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        if imm.0 & 0x3f == 0 {
            return self.move_rr(src, dest);
        }
        self.assembler.lsr_imm::<64>(dest, src, imm.0 & 0x3f);
    }

    pub fn urshift64_rr(&mut self, shift_amount: R, dest: R) {
        self.urshift64_rrr(dest, shift_amount, dest);
    }

    pub fn urshift64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.urshift64_rir(dest, imm, dest);
    }

    pub fn xor32_rr(&mut self, src: R, dest: R) {
        self.xor32_rrr(dest, src, dest);
    }

    pub fn xor32_mr(&mut self, src: Address, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(src, d);
        self.xor32_rr(d, dest);
    }

    pub fn xor32_rrr(&mut self, op1: R, op2: R, dest: R) {
        self.assembler.eor::<32>(dest, op1, op2);
    }

    pub fn xor32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.xor32_irr(imm, dest, dest);
    }

    pub fn xor32_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if imm.0 == 0 {
            self.zero_extend32_to_word_rr(src, dest);
        } else if imm.0 == -1 {
            self.assembler.mvn::<32>(dest, src);
        } else {
            let logical_imm = LogicalImmediate::create32(imm.0 as u32);
            if logical_imm.is_valid() {
                self.assembler.eor_imm::<32>(dest, src, logical_imm);
                return;
            }
            debug_assert!(src != M::dataTempRegister);
            let t = self.get_cached_data_temp_register_id_and_invalidate();
            self.move_ir(imm, t);
            self.assembler.eor::<32>(dest, src, t);
        }
    }

    pub fn xor64_rm(&mut self, src: R, address: Address) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(address, d);
        self.assembler.eor::<64>(d, d, src);
        self.store64_rm(d, address);
    }

    pub fn xor64_rr(&mut self, src: R, dest: R) {
        self.xor64_rrr(dest, src, dest);
    }

    pub fn xor64_rrr(&mut self, op1: R, op2: R, dest: R) {
        self.assembler.eor::<64>(dest, op1, op2);
    }

    pub fn xor64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.xor64_irr(imm, dest, dest);
    }

    pub fn xor64_qrr(&mut self, imm: TrustedImm64, src: R, dest: R) {
        if imm.0 == 0 {
            self.move_rr(src, dest);
        } else if imm.0 == -1 {
            self.assembler.mvn::<64>(dest, src);
        } else {
            let logical_imm = LogicalImmediate::create64(imm.0 as u64);
            if logical_imm.is_valid() {
                self.assembler.eor_imm::<64>(dest, src, logical_imm);
                return;
            }
            debug_assert!(src != M::dataTempRegister);
            let t = self.get_cached_data_temp_register_id_and_invalidate();
            self.move_qr(imm, t);
            self.assembler.eor::<64>(dest, src, t);
        }
    }

    pub fn xor64_qr(&mut self, imm: TrustedImm64, src_dest: R) {
        self.xor64_qrr(imm, src_dest, src_dest);
    }

    pub fn xor64_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if imm.0 == 0 {
            self.move_rr(src, dest);
        } else if imm.0 == -1 {
            self.assembler.mvn::<64>(dest, src);
        } else {
            let logical_imm = LogicalImmediate::create64(imm.0 as i64 as u64);
            if logical_imm.is_valid() {
                self.assembler.eor_imm::<64>(dest, src, logical_imm);
                return;
            }
            debug_assert!(src != M::dataTempRegister);
            let t = self.get_cached_data_temp_register_id_and_invalidate();
            self.sign_extend32_to_ptr_ir(imm, t);
            self.assembler.eor::<64>(dest, src, t);
        }
    }

    pub fn xor64_mr(&mut self, src: Address, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(src, d);
        self.xor64_rr(d, dest);
    }

    pub fn not32_r(&mut self, src_dest: R) {
        self.assembler.mvn::<32>(src_dest, src_dest);
    }

    pub fn not32_rr(&mut self, src: R, dest: R) {
        self.assembler.mvn::<32>(dest, src);
    }

    pub fn not64_rr(&mut self, src: R, dest: R) {
        self.assembler.mvn::<64>(dest, src);
    }

    pub fn not64_r(&mut self, src_dst: R) {
        self.assembler.mvn::<64>(src_dst, src_dst);
    }

    pub fn index_extend_type(address: BaseIndex) -> ExtendType {
        match address.extend {
            Extend::ZExt32 => ExtendType::UXTW,
            Extend::SExt32 => ExtendType::SXTW,
            Extend::None => ExtendType::UXTX,
        }
    }
}
