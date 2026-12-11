// Ported from JavaScriptCore assembler/MacroAssembler.h and MacroAssemblerARM64.h, BSD-2-Clause, Copyright Apple Inc.
use super::macro_assembler::{Address, BaseIndex, MacroAssemblerARM64};
use super::registers::{FPRegisterID, RegisterID};
use crate::abstract_masm::TrustedImm32;

type R = RegisterID;
type F = FPRegisterID;

impl MacroAssemblerARM64 {
    pub fn oops(&mut self) {
        self.breakpoint(0xc471);
    }

    pub fn ret_void(&mut self) {
        self.ret();
    }

    pub fn ret32_r(&mut self, _: R) {
        self.ret();
    }

    pub fn ret64_r(&mut self, _: R) {
        self.ret();
    }

    pub fn ret_float_f(&mut self, _: F) {
        self.ret();
    }

    pub fn ret_double_f(&mut self, _: F) {
        self.ret();
    }

    pub fn load_ptr_mr(&mut self, address: Address, dest: R) {
        self.load64_mr(address, dest);
    }

    pub fn load_ptr_br(&mut self, address: BaseIndex, dest: R) {
        self.load64_br(address, dest);
    }

    pub fn store_ptr_rm(&mut self, src: R, address: Address) {
        self.store64_rm(src, address);
    }

    pub fn store_ptr_rb(&mut self, src: R, address: BaseIndex) {
        self.store64_rb(src, address);
    }

    pub fn move_mmr(&mut self, src: Address, dest: Address, scratch: R) {
        self.load_ptr_mr(src, scratch);
        self.store_ptr_rm(scratch, dest);
    }

    pub fn move32_mmr(&mut self, src: Address, dest: Address, scratch: R) {
        self.load32_mr(src, scratch);
        self.store32_rm(scratch, dest);
    }

    pub fn move_float_mmf(&mut self, src: Address, dest: Address, scratch: F) {
        self.load_float_mf(src, scratch);
        self.store_float_fm(scratch, dest);
    }

    pub fn move_double_mmf(&mut self, src: Address, dest: Address, scratch: F) {
        if src == dest {
            return;
        }
        self.load_double_mf(src, scratch);
        self.store_double_fm(scratch, dest);
    }

    pub fn move_vector_mmf(&mut self, src: Address, dest: Address, scratch: F) {
        self.load_vector_mf(src, scratch);
        self.store_vector_fm(scratch, dest);
    }

    pub fn lea32_mr(&mut self, address: Address, dest: R) {
        self.add32_irr(TrustedImm32(address.offset), address.base, dest);
    }

    pub fn lea64_mr(&mut self, address: Address, dest: R) {
        self.add64_irr(TrustedImm32(address.offset), address.base, dest);
    }

    pub fn atomic_strong_cas8_rrm(&mut self, expected_and_result: R, new_value: R, address: Address) {
        debug_assert!(self.supports_lse());
        self.atomic_strong_cas_lse_rrm::<8>(expected_and_result, new_value, address);
    }

    pub fn atomic_strong_cas16_rrm(&mut self, expected_and_result: R, new_value: R, address: Address) {
        debug_assert!(self.supports_lse());
        self.atomic_strong_cas_lse_rrm::<16>(expected_and_result, new_value, address);
    }

    pub fn atomic_strong_cas32_rrm(&mut self, expected_and_result: R, new_value: R, address: Address) {
        debug_assert!(self.supports_lse());
        self.atomic_strong_cas_lse_rrm::<32>(expected_and_result, new_value, address);
    }

    pub fn atomic_strong_cas64_rrm(&mut self, expected_and_result: R, new_value: R, address: Address) {
        debug_assert!(self.supports_lse());
        self.atomic_strong_cas_lse_rrm::<64>(expected_and_result, new_value, address);
    }
}
