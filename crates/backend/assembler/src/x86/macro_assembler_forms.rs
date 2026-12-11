// Ported from JavaScriptCore assembler/MacroAssemblerX86_64.h and MacroAssembler.h, BSD-2-Clause, Copyright Apple Inc.

use super::macro_assembler::{Address, BaseIndex, MacroAssemblerX86_64, RelationalCondition, ResultCondition};
use super::registers::{RegisterID, XMMRegisterID};
use crate::abstract_masm::{Jump, TrustedImm32};

type R = RegisterID;
type F = XMMRegisterID;

macro_rules! three_operand_with_address {
    ($mrr:ident, $rmr:ident, $mr:ident, $rr:ident, $load:ident, $zext:ident) => {
        pub fn $mrr(&mut self, op1: Address, op2: R, dest: R) {
            if op2 == dest {
                self.$mr(op1, dest);
            } else if op1.base == dest {
                self.$load(op1, dest);
                self.$rr(op2, dest);
            } else {
                self.$zext(op2, dest);
                self.$mr(op1, dest);
            }
        }

        pub fn $rmr(&mut self, op1: R, op2: Address, dest: R) {
            self.$mrr(op2, op1, dest);
        }
    };
}

macro_rules! move_double_conditionally {
    ($name:ident, $branch:ident, $invert:ident, $cond:ty, $lt:ty, $rt:ty) => {
        pub fn $name(&mut self, cond: $cond, left: $lt, right: $rt, then_case: F, else_case: F, dest: F) {
            let mut else_case = else_case;
            if then_case != dest && else_case != dest {
                self.move_double_ff(else_case, dest);
                else_case = dest;
            }
            if else_case == dest {
                let false_case = self.$branch(Self::$invert(cond), left, right);
                self.move_double_ff(then_case, dest);
                false_case.link(self);
            } else {
                let true_case = self.$branch(cond, left, right);
                self.move_double_ff(else_case, dest);
                true_case.link(self);
            }
        }
    };
}

impl MacroAssemblerX86_64 {
    pub fn add16_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        self.assembler.addw_im_bi(imm.0, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn add8_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.addb_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn add16_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.addw_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn and32_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.andl_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn and32_br(&mut self, src: BaseIndex, dest: R) {
        self.assembler.andl_mr_bi(src.offset, src.base, src.index, src.scale as i32, dest);
    }

    pub fn and32_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        if imm.0 == -1 {
            return;
        }
        self.assembler.andl_im_bi(imm.0, address.offset, address.base, address.index, address.scale as i32);
    }

    three_operand_with_address!(and32_mrr, and32_rmr, and32_mr, and32_rr, load32_mr, zero_extend32_to_word_rr);
    three_operand_with_address!(mul32_mrr, mul32_rmr, mul32_mr, mul32_rr, load32_mr, zero_extend32_to_word_rr);
    three_operand_with_address!(or32_mrr, or32_rmr, or32_mr, or32_rr, load32_mr, zero_extend32_to_word_rr);
    three_operand_with_address!(xor32_mrr, xor32_rmr, xor32_mr, xor32_rr, load32_mr, zero_extend32_to_word_rr);

    pub fn neg32_b(&mut self, src_dest: BaseIndex) {
        self.assembler.negl_m_bi(src_dest.offset, src_dest.base, src_dest.index, src_dest.scale as i32);
    }

    pub fn neg16_b(&mut self, src_dest: BaseIndex) {
        self.assembler.negw_m_bi(src_dest.offset, src_dest.base, src_dest.index, src_dest.scale as i32);
    }

    pub fn neg8_b(&mut self, src_dest: BaseIndex) {
        self.assembler.negb_m_bi(src_dest.offset, src_dest.base, src_dest.index, src_dest.scale as i32);
    }

    pub fn or32_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.orl_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn or32_br(&mut self, src: BaseIndex, dest: R) {
        self.assembler.orl_mr_bi(src.offset, src.base, src.index, src.scale as i32, dest);
    }

    pub fn or32_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        self.assembler.orl_im_bi(imm.0, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn sub32_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        self.assembler.subl_im_bi(imm.0, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn sub32_br(&mut self, src: BaseIndex, dest: R) {
        self.assembler.subl_mr_bi(src.offset, src.base, src.index, src.scale as i32, dest);
    }

    pub fn sub32_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.subl_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn xor32_ib(&mut self, imm: TrustedImm32, dest: BaseIndex) {
        if imm.0 == -1 {
            self.assembler.notl_m_bi(dest.offset, dest.base, dest.index, dest.scale as i32);
        } else {
            self.assembler.xorl_im_bi(imm.0, dest.offset, dest.base, dest.index, dest.scale as i32);
        }
    }

    pub fn xor32_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.xorl_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn xor32_br(&mut self, src: BaseIndex, dest: R) {
        self.assembler.xorl_mr_bi(src.offset, src.base, src.index, src.scale as i32, dest);
    }

    pub fn not32_b(&mut self, dest: BaseIndex) {
        self.assembler.notl_m_bi(dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn not16_b(&mut self, dest: BaseIndex) {
        self.assembler.notw_m_bi(dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn not8_b(&mut self, dest: BaseIndex) {
        self.assembler.notb_m_bi(dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn trunc_double_mf(&mut self, src: Address, dst: F) {
        self.round_toward_zero_double_mf(src, dst);
    }

    pub fn trunc_float_mf(&mut self, src: Address, dst: F) {
        self.round_toward_zero_float_mf(src, dst);
    }

    pub fn add_double_bff(&mut self, op1: BaseIndex, op2: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vaddsd_mrr_bi(op1.offset, op1.base, op1.index, op1.scale as i32, op2, dest);
        } else {
            if op2 == dest {
                self.assembler.addsd_mr_bi(op1.offset, op1.base, op1.index, op1.scale as i32, dest);
                return;
            }
            self.load_double_bf(op1, dest);
            self.add_double_ff(op2, dest);
        }
    }

    pub fn add_float_mff(&mut self, op1: Address, op2: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vaddss_mrr(op1.offset, op1.base, op2, dest);
        } else {
            if op2 == dest {
                self.assembler.addss_mr(op1.offset, op1.base, dest);
                return;
            }
            self.load_float_mf(op1, dest);
            self.add_float_ff(op2, dest);
        }
    }

    pub fn add_float_fmf(&mut self, op1: F, op2: Address, dest: F) {
        self.add_float_mff(op2, op1, dest);
    }

    pub fn add_float_bff(&mut self, op1: BaseIndex, op2: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vaddss_mrr_bi(op1.offset, op1.base, op1.index, op1.scale as i32, op2, dest);
        } else {
            if op2 == dest {
                self.assembler.addss_mr_bi(op1.offset, op1.base, op1.index, op1.scale as i32, dest);
                return;
            }
            self.load_float_bf(op1, dest);
            self.add_float_ff(op2, dest);
        }
    }

    pub fn sub_double_fbf(&mut self, op1: F, op2: BaseIndex, dest: F) {
        if self.supports_avx() {
            self.assembler.vsubsd_mrr_bi(op2.offset, op2.base, op2.index, op2.scale as i32, op1, dest);
        } else {
            self.move_double_ff(op1, dest);
            self.assembler.subsd_mr_bi(op2.offset, op2.base, op2.index, op2.scale as i32, dest);
        }
    }

    pub fn sub_float_fmf(&mut self, op1: F, op2: Address, dest: F) {
        if self.supports_avx() {
            self.assembler.vsubss_mrr(op2.offset, op2.base, op1, dest);
        } else {
            self.move_double_ff(op1, dest);
            self.assembler.subss_mr(op2.offset, op2.base, dest);
        }
    }

    pub fn sub_float_fbf(&mut self, op1: F, op2: BaseIndex, dest: F) {
        if self.supports_avx() {
            self.assembler.vsubss_mrr_bi(op2.offset, op2.base, op2.index, op2.scale as i32, op1, dest);
        } else {
            self.move_double_ff(op1, dest);
            self.assembler.subss_mr_bi(op2.offset, op2.base, op2.index, op2.scale as i32, dest);
        }
    }

    pub fn mul_double_fmf(&mut self, op1: F, op2: Address, dest: F) {
        self.mul_double_mff(op2, op1, dest);
    }

    pub fn mul_double_bff(&mut self, op1: BaseIndex, op2: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vmulsd_mrr_bi(op1.offset, op1.base, op1.index, op1.scale as i32, op2, dest);
        } else {
            if op2 == dest {
                self.assembler.mulsd_mr_bi(op1.offset, op1.base, op1.index, op1.scale as i32, dest);
                return;
            }
            self.load_double_bf(op1, dest);
            self.mul_double_ff(op2, dest);
        }
    }

    pub fn mul_float_mff(&mut self, op1: Address, op2: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vmulss_mrr(op1.offset, op1.base, op2, dest);
        } else {
            if op2 == dest {
                self.assembler.mulss_mr(op1.offset, op1.base, dest);
                return;
            }
            self.load_float_mf(op1, dest);
            self.mul_float_ff(op2, dest);
        }
    }

    pub fn mul_float_fmf(&mut self, op1: F, op2: Address, dest: F) {
        self.mul_float_mff(op2, op1, dest);
    }

    pub fn mul_float_bff(&mut self, op1: BaseIndex, op2: F, dest: F) {
        if self.supports_avx() {
            self.assembler.vmulss_mrr_bi(op1.offset, op1.base, op1.index, op1.scale as i32, op2, dest);
        } else {
            if op2 == dest {
                self.assembler.mulss_mr_bi(op1.offset, op1.base, op1.index, op1.scale as i32, dest);
                return;
            }
            self.load_float_bf(op1, dest);
            self.mul_float_ff(op2, dest);
        }
    }

    pub fn sign_extend32_to_ptr_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.sign_extend32_to64_ir(imm, dest);
    }

    pub fn swap32_rm(&mut self, src: R, dest: Address) {
        self.assembler.xchgl_rm(src, dest.offset, dest.base);
    }

    pub fn swap64_rm(&mut self, src: R, dest: Address) {
        self.assembler.xchgq_rm(src, dest.offset, dest.base);
    }

    pub fn branch32_rb(&mut self, cond: RelationalCondition, left: R, right: BaseIndex) -> Jump {
        self.assembler.cmpl_mr_bi(right.offset, right.base, right.index, right.scale as i32, left);
        self.jcc(Self::x86_condition(cond))
    }

    pub fn xchg8_rb(&mut self, reg: R, address: BaseIndex) {
        self.assembler.xchgb_rm_bi(reg, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn xchg16_rb(&mut self, reg: R, address: BaseIndex) {
        self.assembler.xchgw_rm_bi(reg, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn xchg32_rb(&mut self, reg: R, address: BaseIndex) {
        self.assembler.xchgl_rm_bi(reg, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn xchg64_rb(&mut self, reg: R, address: BaseIndex) {
        self.assembler.xchgq_rm_bi(reg, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn atomic_neg8_b(&mut self, address: BaseIndex) {
        self.assembler.lock();
        self.neg8_b(address);
    }

    pub fn atomic_neg16_b(&mut self, address: BaseIndex) {
        self.assembler.lock();
        self.neg16_b(address);
    }

    pub fn atomic_neg32_b(&mut self, address: BaseIndex) {
        self.assembler.lock();
        self.neg32_b(address);
    }

    pub fn atomic_neg64_b(&mut self, address: BaseIndex) {
        self.assembler.lock();
        self.neg64_b(address);
    }

    pub fn atomic_not8_b(&mut self, address: BaseIndex) {
        self.assembler.lock();
        self.not8_b(address);
    }

    pub fn atomic_not16_b(&mut self, address: BaseIndex) {
        self.assembler.lock();
        self.not16_b(address);
    }

    pub fn atomic_not32_b(&mut self, address: BaseIndex) {
        self.assembler.lock();
        self.not32_b(address);
    }

    pub fn atomic_not64_b(&mut self, address: BaseIndex) {
        self.assembler.lock();
        self.not64_b(address);
    }

    pub fn and64_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.andq_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn and64_br(&mut self, src: BaseIndex, dest: R) {
        self.assembler.andq_mr_bi(src.offset, src.base, src.index, src.scale as i32, dest);
    }

    pub fn and64_ib(&mut self, imm: TrustedImm32, dest: BaseIndex) {
        if imm.0 == -1 {
            return;
        }
        self.assembler.andq_im_bi(imm.0, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn neg64_b(&mut self, dest: BaseIndex) {
        self.assembler.negq_m_bi(dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn or64_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.orq_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn or64_br(&mut self, src: BaseIndex, dest: R) {
        self.assembler.orq_mr_bi(src.offset, src.base, src.index, src.scale as i32, dest);
    }

    pub fn or64_ib(&mut self, imm: TrustedImm32, dest: BaseIndex) {
        self.assembler.orq_im_bi(imm.0, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn sub64_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        self.assembler.subq_im_bi(imm.0, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn sub64_br(&mut self, src: BaseIndex, dest: R) {
        self.assembler.subq_mr_bi(src.offset, src.base, src.index, src.scale as i32, dest);
    }

    pub fn sub64_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.subq_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn xor64_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.xorq_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn xor64_br(&mut self, src: BaseIndex, dest: R) {
        self.assembler.xorq_mr_bi(src.offset, src.base, src.index, src.scale as i32, dest);
    }

    pub fn xor64_ib(&mut self, imm: TrustedImm32, dest: BaseIndex) {
        self.assembler.xorq_im_bi(imm.0, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn not64_b(&mut self, dest: BaseIndex) {
        self.assembler.notq_m_bi(dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn branch64_rb(&mut self, cond: RelationalCondition, left: R, right: BaseIndex) -> Jump {
        self.assembler.cmpq_mr_bi(right.offset, right.base, right.index, right.scale as i32, left);
        self.jcc(Self::x86_condition(cond))
    }

    pub fn branch64_bi(&mut self, cond: RelationalCondition, left: BaseIndex, right: TrustedImm32) -> Jump {
        self.assembler.cmpq_im_bi(right.0, left.offset, left.base, left.index, left.scale as i32);
        self.jcc(Self::x86_condition(cond))
    }

    pub fn branch_test_bit64_mi(&mut self, cond: ResultCondition, test_value: Address, bit: TrustedImm32) -> Jump {
        self.assembler.btw_im((bit.0 as u32 % 64) as i32, test_value.offset, test_value.base);
        if cond == ResultCondition::NonZero {
            return Jump::new(self.assembler.jb());
        }
        if cond == ResultCondition::Zero {
            return Jump::new(self.assembler.jae());
        }
        unreachable!()
    }

    pub fn test64_mrr(&mut self, cond: ResultCondition, address: Address, mask: R, dest: R) {
        self.assembler.testq_rm(mask, address.offset, address.base);
        self.set32(cond.0, dest);
    }

    pub fn branch_add64_mrr(&mut self, cond: ResultCondition, op1: Address, op2: R, dest: R) -> Jump {
        if op2 == dest {
            return self.branch_add64_mr(cond, op1, dest);
        }
        if op1.base == dest {
            self.load64_mr(op1, dest);
            return self.branch_add64_rr(cond, op2, dest);
        }
        self.move_rr(op2, dest);
        self.branch_add64_mr(cond, op1, dest)
    }

    pub fn branch_add64_rmr(&mut self, cond: ResultCondition, src1: R, src2: Address, dest: R) -> Jump {
        self.branch_add64_mrr(cond, src2, src1, dest)
    }

    pub fn move_conditionally_test64_mrrr(&mut self, cond: ResultCondition, address: Address, mask: R, src: R, dest: R) {
        self.assembler.testq_rm(mask, address.offset, address.base);
        self.cmov(cond.0, src, dest);
    }

    pub fn move_conditionally_test64_mrrrr(&mut self, cond: ResultCondition, address: Address, mask: R, then_case: R, else_case: R, dest: R) {
        debug_assert!(cond != ResultCondition::Overflow);
        self.assembler.testq_rm(mask, address.offset, address.base);
        let mut else_case = else_case;
        if then_case != dest && else_case != dest {
            self.move_rr(else_case, dest);
            else_case = dest;
        }
        if else_case == dest {
            self.cmov(cond.0, then_case, dest);
        } else {
            self.cmov(Self::invert_result(cond).0, else_case, dest);
        }
    }

    pub fn compare_on_flags32_rm(&mut self, left: R, right: Address) {
        self.assembler.cmpl_mr(right.offset, right.base, left);
    }

    pub fn compare_on_flags32_mr(&mut self, left: Address, right: R) {
        self.assembler.cmpl_rm(right, left.offset, left.base);
    }

    pub fn compare_on_flags32_mi(&mut self, left: Address, right: TrustedImm32) {
        self.assembler.cmpl_im(right.0, left.offset, left.base);
    }

    pub fn compare_on_flags32_bi(&mut self, left: BaseIndex, right: TrustedImm32) {
        self.assembler.cmpl_im_bi(right.0, left.offset, left.base, left.index, left.scale as i32);
    }

    pub fn compare_on_flags64_rm(&mut self, left: R, right: Address) {
        self.assembler.cmpq_mr(right.offset, right.base, left);
    }

    pub fn compare_on_flags64_mr(&mut self, left: Address, right: R) {
        self.assembler.cmpq_rm(right, left.offset, left.base);
    }

    pub fn compare_on_flags64_mi(&mut self, left: Address, right: TrustedImm32) {
        self.assembler.cmpq_im(right.0, left.offset, left.base);
    }

    pub fn compare_on_flags64_br(&mut self, left: BaseIndex, right: R) {
        self.assembler.cmpq_rm_bi(right, left.offset, left.base, left.index, left.scale as i32);
    }

    pub fn test_on_flags32_ri(&mut self, value: R, mask: TrustedImm32) {
        if mask.0 == -1 {
            self.assembler.testl_rr(value, value);
        } else if mask.0 & !0x7f == 0 {
            self.assembler.testb_i8r(mask.0, value);
        } else {
            self.assembler.testl_i32r(mask.0, value);
        }
    }

    pub fn test_on_flags64_mr(&mut self, value: Address, mask: R) {
        self.assembler.testq_rm(mask, value.offset, value.base);
    }

    pub fn test_on_flags64_ri(&mut self, value: R, mask: TrustedImm32) {
        if mask.0 == -1 {
            self.assembler.testq_rr(value, value);
        } else if mask.0 & !0x7f == 0 {
            self.assembler.testb_i8r(mask.0, value);
        } else {
            self.assembler.testq_i32r(mask.0, value);
        }
    }

    pub fn move_conditionally_on_flags64_rrr(&mut self, cond: RelationalCondition, then_case: R, else_case: R, dest: R) {
        let mut else_case = else_case;
        if then_case != dest && else_case != dest {
            self.move_rr(else_case, dest);
            else_case = dest;
        }
        if else_case == dest {
            self.cmov(Self::x86_condition(cond), then_case, dest);
        } else {
            self.cmov(Self::x86_condition(Self::invert(cond)), else_case, dest);
        }
    }

    pub fn branch_on_flags_relational(&mut self, cond: RelationalCondition) -> Jump {
        self.jcc(Self::x86_condition(cond))
    }

    pub fn branch_on_flags_result(&mut self, cond: ResultCondition) -> Jump {
        self.jcc(cond.0)
    }

    pub fn oops(&mut self) {
        self.breakpoint(0);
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

    pub fn store_ptr_rb(&mut self, src: R, address: BaseIndex) {
        self.store64_rb(src, address);
    }

    pub fn store_ptr_im(&mut self, imm: TrustedImm32, address: Address) {
        self.store64_im(imm, address);
    }

    pub fn store_ptr_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        self.store64_ib(imm, address);
    }

    pub fn lea32_mr(&mut self, address: Address, dest: R) {
        self.add32_irr(TrustedImm32(address.offset), address.base, dest);
    }

    move_double_conditionally!(move_double_conditionally32_rifff, branch32_ri, invert, RelationalCondition, R, TrustedImm32);
    move_double_conditionally!(move_double_conditionally32_rmfff, branch32_rm, invert, RelationalCondition, R, Address);
    move_double_conditionally!(move_double_conditionally32_mrfff, branch32_mr, invert, RelationalCondition, Address, R);
    move_double_conditionally!(move_double_conditionally32_mifff, branch32_mi, invert, RelationalCondition, Address, TrustedImm32);
    move_double_conditionally!(move_double_conditionally32_bifff, branch32_bi, invert, RelationalCondition, BaseIndex, TrustedImm32);
    move_double_conditionally!(move_double_conditionally64_rifff, branch64_ri, invert, RelationalCondition, R, TrustedImm32);
    move_double_conditionally!(move_double_conditionally64_rmfff, branch64_rm, invert, RelationalCondition, R, Address);
    move_double_conditionally!(move_double_conditionally64_mrfff, branch64_mr, invert, RelationalCondition, Address, R);
    move_double_conditionally!(move_double_conditionally64_mifff, branch64_mi, invert, RelationalCondition, Address, TrustedImm32);
    move_double_conditionally!(move_double_conditionally64_brfff, branch64_br, invert, RelationalCondition, BaseIndex, R);
    move_double_conditionally!(move_double_conditionally_test32_rifff, branch_test32_ri, invert_result, ResultCondition, R, TrustedImm32);
    move_double_conditionally!(move_double_conditionally_test32_mifff, branch_test32_mi, invert_result, ResultCondition, Address, TrustedImm32);
    move_double_conditionally!(move_double_conditionally_test32_bifff, branch_test32_bi, invert_result, ResultCondition, BaseIndex, TrustedImm32);
    move_double_conditionally!(move_double_conditionally_test64_rifff, branch_test64_ri, invert_result, ResultCondition, R, TrustedImm32);
    move_double_conditionally!(move_double_conditionally_test64_mrfff, branch_test64_mr, invert_result, ResultCondition, Address, R);
    move_double_conditionally!(move_double_conditionally_test64_mifff, branch_test64_mi, invert_result, ResultCondition, Address, TrustedImm32);
    move_double_conditionally!(move_double_conditionally_test64_bifff, branch_test64_bi, invert_result, ResultCondition, BaseIndex, TrustedImm32);
}
