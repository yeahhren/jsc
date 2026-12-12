// Ported from JavaScriptCore assembler/MacroAssemblerARM64.h, assembler/MacroAssembler.h and jit/AssemblyHelpers.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::masm::{
    Address, BaseIndex, Call, DataLabelPtr, DoubleCondition, FPRegisterID, Jump, Label, LinkTask, MacroAssembler, MacroAssemblerOps, PostIndexAddress, PreIndexAddress, RegisterID, RelationalCondition,
    ResultCondition, SimdInfo, StatusCondition, TrustedImm32, TrustedImm64, TrustedImmPtr, V128,
};
use crate::masm_impl::{label_to_air, To};
use crate::reg::{Reg, RegisterAtOffsetList};
use crate::width::Width;
use overture_assembler as asm;
use overture_assembler::arm64::macro_assembler::{self as m, MacroAssemblerARM64 as M};
use overture_assembler::arm64::macro_assembler_fp::BranchTruncateType;
use overture_assembler::arm64::registers::{FPRegisterID as F, RegisterID as G};
use overture_assembler::relocation::PCRelativeReach;

impl To<G> for RegisterID {
    fn to(self) -> G {
        G::from_index(self.0)
    }
}

impl To<F> for FPRegisterID {
    fn to(self) -> F {
        F::from_index(self.0)
    }
}

impl To<m::Address> for Address {
    fn to(self) -> m::Address {
        m::Address { base: self.base.to(), offset: self.offset }
    }
}

impl To<m::BaseIndex> for BaseIndex {
    fn to(self) -> m::BaseIndex {
        m::BaseIndex { base: self.base.to(), index: self.index.to(), scale: self.scale.to(), offset: self.offset, extend: self.extend.to() }
    }
}

impl To<m::PreIndexAddress> for PreIndexAddress {
    fn to(self) -> m::PreIndexAddress {
        m::PreIndexAddress { base: self.base.to(), index: self.index }
    }
}

impl To<m::PostIndexAddress> for PostIndexAddress {
    fn to(self) -> m::PostIndexAddress {
        m::PostIndexAddress { base: self.base.to(), index: self.index }
    }
}

impl To<asm::arm64::macro_assembler_fp::V128> for V128 {
    fn to(self) -> asm::arm64::macro_assembler_fp::V128 {
        asm::arm64::macro_assembler_fp::V128 { u64x2: self.u64x2 }
    }
}

impl To<m::RelationalCondition> for RelationalCondition {
    fn to(self) -> m::RelationalCondition {
        match self {
            RelationalCondition::Equal => m::RelationalCondition::Equal,
            RelationalCondition::NotEqual => m::RelationalCondition::NotEqual,
            RelationalCondition::Above => m::RelationalCondition::Above,
            RelationalCondition::AboveOrEqual => m::RelationalCondition::AboveOrEqual,
            RelationalCondition::Below => m::RelationalCondition::Below,
            RelationalCondition::BelowOrEqual => m::RelationalCondition::BelowOrEqual,
            RelationalCondition::GreaterThan => m::RelationalCondition::GreaterThan,
            RelationalCondition::GreaterThanOrEqual => m::RelationalCondition::GreaterThanOrEqual,
            RelationalCondition::LessThan => m::RelationalCondition::LessThan,
            RelationalCondition::LessThanOrEqual => m::RelationalCondition::LessThanOrEqual,
        }
    }
}

impl To<m::ResultCondition> for ResultCondition {
    fn to(self) -> m::ResultCondition {
        match self {
            ResultCondition::Overflow => m::ResultCondition::Overflow,
            ResultCondition::Signed => m::ResultCondition::Signed,
            ResultCondition::PositiveOrZero => m::ResultCondition::PositiveOrZero,
            ResultCondition::Zero => m::ResultCondition::Zero,
            ResultCondition::NonZero => m::ResultCondition::NonZero,
        }
    }
}

impl To<m::DoubleCondition> for DoubleCondition {
    fn to(self) -> m::DoubleCondition {
        match self {
            DoubleCondition::DoubleEqualAndOrdered => m::DoubleCondition::DoubleEqualAndOrdered,
            DoubleCondition::DoubleNotEqualAndOrdered => m::DoubleCondition::DoubleNotEqualAndOrdered,
            DoubleCondition::DoubleGreaterThanAndOrdered => m::DoubleCondition::DoubleGreaterThanAndOrdered,
            DoubleCondition::DoubleGreaterThanOrEqualAndOrdered => m::DoubleCondition::DoubleGreaterThanOrEqualAndOrdered,
            DoubleCondition::DoubleLessThanAndOrdered => m::DoubleCondition::DoubleLessThanAndOrdered,
            DoubleCondition::DoubleLessThanOrEqualAndOrdered => m::DoubleCondition::DoubleLessThanOrEqualAndOrdered,
            DoubleCondition::DoubleEqualOrUnordered => m::DoubleCondition::DoubleEqualOrUnordered,
            DoubleCondition::DoubleNotEqualOrUnordered => m::DoubleCondition::DoubleNotEqualOrUnordered,
            DoubleCondition::DoubleGreaterThanOrUnordered => m::DoubleCondition::DoubleGreaterThanOrUnordered,
            DoubleCondition::DoubleGreaterThanOrEqualOrUnordered => m::DoubleCondition::DoubleGreaterThanOrEqualOrUnordered,
            DoubleCondition::DoubleLessThanOrUnordered => m::DoubleCondition::DoubleLessThanOrUnordered,
            DoubleCondition::DoubleLessThanOrEqualOrUnordered => m::DoubleCondition::DoubleLessThanOrEqualOrUnordered,
        }
    }
}

impl To<m::StatusCondition> for StatusCondition {
    fn to(self) -> m::StatusCondition {
        match self {
            StatusCondition::Success => m::StatusCondition::Success,
            StatusCondition::Failure => m::StatusCondition::Failure,
        }
    }
}

fn g(r: RegisterID) -> G {
    r.to()
}

fn f(r: FPRegisterID) -> F {
    r.to()
}

pub fn jump(masm: &mut M, jump: asm::Jump) -> Jump {
    let id = masm.jump_table.len() as u32;
    masm.jump_table.push(jump);
    Jump { id }
}

pub fn jump_from_air(masm: &M, jump: Jump) -> asm::Jump {
    masm.jump_table[jump.id as usize]
}

fn call_to_air(call: asm::Call) -> Call {
    Call { offset: call.label.offset(), flags: call.flags }
}

fn store_reg_at(masm: &mut M, reg: Reg, width: Width, address: m::Address) {
    if reg.is_gpr() {
        masm.store64_rm(g(reg.gpr()), address);
    } else if width == Width::W128 {
        masm.store_vector_fm(f(reg.fpr()), address);
    } else {
        masm.store_double_fm(f(reg.fpr()), address);
    }
}

fn load_reg_at(masm: &mut M, reg: Reg, width: Width, address: m::Address) {
    if reg.is_gpr() {
        masm.load64_mr(address, g(reg.gpr()));
    } else if width == Width::W128 {
        masm.load_vector_mf(address, f(reg.fpr()));
    } else {
        masm.load_double_mf(address, f(reg.fpr()));
    }
}

impl MacroAssembler for M {
    fn label(&mut self) -> Label {
        label_to_air(M::label(self))
    }

    fn link_jump(&mut self, jump: Jump) {
        let here = M::label(self);
        let jump = jump_from_air(self, jump);
        self.link_jump_at(&jump, here.label);
    }

    fn link_jump_to(&mut self, jump: Jump, label: Label) {
        let jump = jump_from_air(self, jump);
        self.link_jump_at(&jump, asm::buffer::AssemblerLabel::new(label.offset));
    }

    fn ret(&mut self) {
        M::ret(self);
    }

    fn emit_function_prologue(&mut self) {
        self.tag_return_address();
        self.push_pair_rr(G::Fp, G::Lr);
        self.move_rr(G::Sp, G::Fp);
    }

    fn push_frame_record(&mut self) {
        self.tag_return_address();
        self.push_pair_rr(G::Fp, G::Lr);
    }

    fn emit_function_epilogue(&mut self) {
        self.move_rr(G::Fp, G::Sp);
        self.pop_pair_rr(G::Fp, G::Lr);
    }

    fn emit_function_epilogue_with_empty_frame(&mut self) {
        self.pop_pair_rr(G::Fp, G::Lr);
    }

    fn add_ptr_imm(&mut self, imm: TrustedImm32, dest: RegisterID) {
        self.add64_ir(imm.to(), g(dest));
    }

    fn sub_ptr_imm(&mut self, imm: TrustedImm32, dest: RegisterID) {
        self.sub64_ir(imm.to(), g(dest));
    }

    fn add_ptr_imm_rr(&mut self, imm: TrustedImm32, src: RegisterID, dest: RegisterID) {
        self.add64_irr(imm.to(), g(src), g(dest));
    }

    fn emit_save(&mut self, list: &RegisterAtOffsetList) {
        for entry in list.iter() {
            let address = m::Address::new(G::Fp, entry.offset() as i32);
            store_reg_at(self, entry.reg(), entry.width(), address);
        }
    }

    fn emit_restore(&mut self, list: &RegisterAtOffsetList) {
        for entry in list.iter() {
            let address = m::Address::new(G::Fp, entry.offset() as i32);
            load_reg_at(self, entry.reg(), entry.width(), address);
        }
    }

    fn call_reg(&mut self, target: RegisterID) {
        self.call_r(g(target));
    }

    fn call_address(&mut self, target: Address) {
        self.call_m(target.to());
    }

    fn move_imm_ptr(&mut self, imm: TrustedImmPtr, dest: RegisterID) {
        self.move_pr(imm.to(), g(dest));
    }

    fn move_reg(&mut self, src: RegisterID, dest: RegisterID) {
        self.move_rr(g(src), g(dest));
    }

    fn move_double_reg(&mut self, src: FPRegisterID, dest: FPRegisterID) {
        self.move_double_ff(f(src), f(dest));
    }

    fn move_vector_reg(&mut self, src: FPRegisterID, dest: FPRegisterID) {
        self.move_vector_ff(f(src), f(dest));
    }

    fn swap_reg(&mut self, a: RegisterID, b: RegisterID) {
        self.swap_rr(g(a), g(b));
    }

    fn swap_double_reg(&mut self, a: FPRegisterID, b: FPRegisterID) {
        self.swap_double_ff(f(a), f(b));
    }

    fn load_width(&mut self, width: Width, src: Address, dest: Reg) {
        let src = src.to();
        if dest.is_gpr() {
            let d = g(dest.gpr());
            match width {
                Width::W8 => self.load8_mr(src, d),
                Width::W16 => self.load16_mr(src, d),
                Width::W32 => self.load32_mr(src, d),
                Width::W64 => self.load64_mr(src, d),
                Width::W128 => panic!("cannot load 128 bits into a GPR"),
            }
        } else {
            let d = f(dest.fpr());
            match width {
                Width::W32 => self.load_float_mf(src, d),
                Width::W64 => self.load_double_mf(src, d),
                Width::W128 => self.load_vector_mf(src, d),
                Width::W8 | Width::W16 => panic!("cannot load a narrow width into an FPR"),
            }
        }
    }

    fn store_width(&mut self, width: Width, src: Reg, dest: Address) {
        let dest = dest.to();
        if src.is_gpr() {
            let s = g(src.gpr());
            match width {
                Width::W8 => self.store8_rm(s, dest),
                Width::W16 => self.store16_rm(s, dest),
                Width::W32 => self.store32_rm(s, dest),
                Width::W64 => self.store64_rm(s, dest),
                Width::W128 => panic!("cannot store 128 bits from a GPR"),
            }
        } else {
            let s = f(src.fpr());
            match width {
                Width::W32 => self.store_float_fm(s, dest),
                Width::W64 => self.store_double_fm(s, dest),
                Width::W128 => self.store_vector_fm(s, dest),
                Width::W8 | Width::W16 => panic!("cannot store a narrow width from an FPR"),
            }
        }
    }

    fn store_imm_width(&mut self, width: Width, imm: TrustedImm64, dest: Address) {
        let dest = dest.to();
        let low = asm::TrustedImm32(imm.0 as i32);
        match width {
            Width::W8 => self.store8_im(low, dest),
            Width::W16 => self.store16_im(low, dest),
            Width::W32 => self.store32_im(low, dest),
            Width::W64 => self.store64_qm(imm.to(), dest),
            Width::W128 => panic!("cannot store a 128-bit immediate"),
        }
    }

    fn load_ptr(&mut self, src: Address, dest: RegisterID) {
        self.load64_mr(src.to(), g(dest));
    }

    fn store_ptr(&mut self, src: RegisterID, dest: Address) {
        self.store64_rm(g(src), dest.to());
    }

    fn push_reg(&mut self, reg: RegisterID) {
        self.push_to_save_r(g(reg));
    }

    fn pop_reg(&mut self, reg: RegisterID) {
        self.pop_to_restore_r(g(reg));
    }

    fn breakpoint(&mut self) {
        M::breakpoint(self, 0xc471);
    }

    fn move_with_patch_ptr(&mut self, initial: TrustedImmPtr, dest: RegisterID) -> DataLabelPtr {
        let label = self.move_with_patch_pr(initial.to(), g(dest));
        DataLabelPtr { offset: label.label.offset() }
    }

    fn move_pc_relative_address(&mut self, dest: RegisterID) -> Label {
        label_to_air(M::move_pc_relative_address(self, g(dest), PCRelativeReach::Near))
    }

    fn move_pc_relative_address_far(&mut self, dest: RegisterID) -> Label {
        label_to_air(M::move_pc_relative_address(self, g(dest), PCRelativeReach::Far))
    }

    fn near_call(&mut self) -> Call {
        call_to_air(M::near_call(self))
    }

    fn near_tail_call(&mut self) -> Call {
        call_to_air(M::near_tail_call(self))
    }

    fn far_jump_reg(&mut self, target: RegisterID) {
        self.far_jump_r(g(target));
    }

    fn far_jump_base_index(&mut self, target: BaseIndex) {
        self.far_jump_b(target.to());
    }

    fn add_link_task(&mut self, task: LinkTask) {
        M::add_link_task(self, task);
    }

    fn truncate_double_to_int32(&mut self, src: FPRegisterID, dest: RegisterID) {
        self.truncate_double_to_int32_fr(f(src), g(dest));
    }

    fn truncate_double_to_int64(&mut self, src: FPRegisterID, dest: RegisterID) {
        self.truncate_double_to_int64_fr(f(src), g(dest));
    }

    fn truncate_float_to_int32(&mut self, src: FPRegisterID, dest: RegisterID) {
        self.truncate_float_to_int32_fr(f(src), g(dest));
    }

    fn truncate_float_to_int64(&mut self, src: FPRegisterID, dest: RegisterID) {
        self.truncate_float_to_int64_fr(f(src), g(dest));
    }

    fn branch_truncate_double_to_int32(&mut self, src: FPRegisterID, dest: RegisterID, branch_if_failed: bool) -> Jump {
        let kind = if branch_if_failed { BranchTruncateType::BranchIfTruncateFailed } else { BranchTruncateType::BranchIfTruncateSuccessful };
        let j = M::branch_truncate_double_to_int32(self, f(src), g(dest), kind);
        jump(self, j)
    }
}

impl MacroAssemblerOps for M {
    fn abs_double(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.abs_double_ff(a0.to(), a1.to());
    }

    fn abs_float(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.abs_float_ff(a0.to(), a1.to());
    }

    fn add32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.add32_ir(a0.to(), a1.to());
    }

    fn add32_i32_r_r(&mut self, a0: TrustedImm32, a1: RegisterID, a2: RegisterID) {
        self.add32_irr(a0.to(), a1.to(), a2.to());
    }

    fn add32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.add32_rr(a0.to(), a1.to());
    }

    fn add32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.add32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn add64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.add64_ir(a0.to(), a1.to());
    }

    fn add64_i32_r_r(&mut self, a0: TrustedImm32, a1: RegisterID, a2: RegisterID) {
        self.add64_irr(a0.to(), a1.to(), a2.to());
    }

    fn add64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.add64_rr(a0.to(), a1.to());
    }

    fn add64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.add64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn add_double(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.add_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn add_float(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.add_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn add_left_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.add_left_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn add_left_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.add_left_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn add_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.add_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn add_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.add_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn add_sign_extend64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.add_sign_extend64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn add_unsigned_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.add_unsigned_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn add_unsigned_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.add_unsigned_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn add_zero_extend64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.add_zero_extend64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn and32_i32_r_r(&mut self, a0: TrustedImm32, a1: RegisterID, a2: RegisterID) {
        self.and32_irr(a0.to(), a1.to(), a2.to());
    }

    fn and32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.and32_rr(a0.to(), a1.to());
    }

    fn and32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.and32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn and64_i64_r_r(&mut self, a0: TrustedImm64, a1: RegisterID, a2: RegisterID) {
        self.and64_qrr(a0.to(), a1.to(), a2.to());
    }

    fn and64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.and64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn and_double(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.and_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn and_float(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.and_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn and_left_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.and_left_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn and_left_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.and_left_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn and_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.and_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn and_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.and_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn and_unsigned_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.and_unsigned_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn and_unsigned_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.and_unsigned_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn atomic_strong_cas16(&mut self, a0: RegisterID, a1: RegisterID, a2: Address) {
        self.atomic_strong_cas16_rrm(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas32(&mut self, a0: RegisterID, a1: RegisterID, a2: Address) {
        self.atomic_strong_cas32_rrm(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas64(&mut self, a0: RegisterID, a1: RegisterID, a2: Address) {
        self.atomic_strong_cas64_rrm(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas8(&mut self, a0: RegisterID, a1: RegisterID, a2: Address) {
        self.atomic_strong_cas8_rrm(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg16(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg16_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg32(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg64(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg64_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg8(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg8_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_add16(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_add16_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_add32(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_add32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_add64(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_add64_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_add8(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_add8_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_clear16(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_clear16_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_clear32(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_clear32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_clear64(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_clear64_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_clear8(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_clear8_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_or16(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_or16_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_or32(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_or32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_or64(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_or64_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_or8(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_or8_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_xor16(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_xor16_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_xor32(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_xor32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_xor64(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_xor64_rmr(a0.to(), a1.to(), a2.to());
    }

    fn atomic_xchg_xor8(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.atomic_xchg_xor8_rmr(a0.to(), a1.to(), a2.to());
    }

    fn branch32_rc_r_i32(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32) -> Jump {
        let j = self.branch32_ri(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch32_rc_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch32_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch64_rc_r_i32(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32) -> Jump {
        let j = self.branch64_ri(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch64_rc_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch64_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add32_res_i32_r(&mut self, a0: ResultCondition, a1: TrustedImm32, a2: RegisterID) -> Jump {
        let j = self.branch_add32_ir(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add32_res_r_i32_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) -> Jump {
        let j = self.branch_add32_rir(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_add32_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_add32_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add32_res_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) -> Jump {
        let j = self.branch_add32_rrr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_add64_res_i32_r(&mut self, a0: ResultCondition, a1: TrustedImm32, a2: RegisterID) -> Jump {
        let j = self.branch_add64_ir(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add64_res_r_i32_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) -> Jump {
        let j = self.branch_add64_rir(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_add64_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_add64_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add64_res_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) -> Jump {
        let j = self.branch_add64_rrr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_double(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID) -> Jump {
        let j = self.branch_double(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_double_with_zero(&mut self, a0: DoubleCondition, a1: FPRegisterID) -> Jump {
        let j = self.branch_double_with_zero(a0.to(), a1.to());
        jump(self, j)
    }

    fn branch_float(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID) -> Jump {
        let j = self.branch_float(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_float_with_zero(&mut self, a0: DoubleCondition, a1: FPRegisterID) -> Jump {
        let j = self.branch_float_with_zero(a0.to(), a1.to());
        jump(self, j)
    }

    fn branch_mul32(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) -> Jump {
        let j = self.branch_mul32_rrr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_mul64(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) -> Jump {
        let j = self.branch_mul64_rrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
        jump(self, j)
    }

    fn branch_neg32(&mut self, a0: ResultCondition, a1: RegisterID) -> Jump {
        let j = self.branch_neg32_r(a0.to(), a1.to());
        jump(self, j)
    }

    fn branch_neg64(&mut self, a0: ResultCondition, a1: RegisterID) -> Jump {
        let j = self.branch_neg64_r(a0.to(), a1.to());
        jump(self, j)
    }

    fn branch_on_flags(&mut self, a0: RelationalCondition) -> Jump {
        let j = self.branch_on_flags(a0.to());
        jump(self, j)
    }

    fn branch_sub32_res_i32_r(&mut self, a0: ResultCondition, a1: TrustedImm32, a2: RegisterID) -> Jump {
        let j = self.branch_sub32_ir(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_sub32_res_r_i32_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) -> Jump {
        let j = self.branch_sub32_rir(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_sub32_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_sub32_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_sub32_res_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) -> Jump {
        let j = self.branch_sub32_rrr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_sub64_res_i32_r(&mut self, a0: ResultCondition, a1: TrustedImm32, a2: RegisterID) -> Jump {
        let j = self.branch_sub64_ir(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_sub64_res_r_i32_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) -> Jump {
        let j = self.branch_sub64_rir(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_sub64_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_sub64_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_sub64_res_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) -> Jump {
        let j = self.branch_sub64_rrr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_test32_res_r_i32(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32) -> Jump {
        let j = self.branch_test32_ri(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test32_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_test32_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test64_res_r_i64(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm64) -> Jump {
        let j = self.branch_test64_rq(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test64_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_test64_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn ceil_double(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.ceil_double_ff(a0.to(), a1.to());
    }

    fn ceil_float(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.ceil_float_ff(a0.to(), a1.to());
    }

    fn clear_bit_field32(&mut self, a0: TrustedImm32, a1: TrustedImm32, a2: RegisterID) {
        self.clear_bit_field32_iir(a0.to(), a1.to(), a2.to());
    }

    fn clear_bit_field64(&mut self, a0: TrustedImm32, a1: TrustedImm32, a2: RegisterID) {
        self.clear_bit_field64_iir(a0.to(), a1.to(), a2.to());
    }

    fn clear_bits_with_mask32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.clear_bits_with_mask32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn clear_bits_with_mask64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.clear_bits_with_mask64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn compare32_rc_r_i32_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.compare32_rir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare32_rc_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.compare32_rrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare64_rc_r_i32_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.compare64_rir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare64_rc_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.compare64_rrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_conditionally_on_flags32_r_i32_i32_rc(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RelationalCondition) {
        self.compare_conditionally_on_flags32_rii(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_conditionally_on_flags32_r_r_i32_rc(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RelationalCondition) {
        self.compare_conditionally_on_flags32_rri(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_conditionally_on_flags64_r_i32_i32_rc(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RelationalCondition) {
        self.compare_conditionally_on_flags64_rii(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_conditionally_on_flags64_r_r_i32_rc(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RelationalCondition) {
        self.compare_conditionally_on_flags64_rri(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_conditionally_on_flags_double(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: TrustedImm32, a3: RelationalCondition) {
        self.compare_conditionally_on_flags_double_ffi(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_conditionally_on_flags_float(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: TrustedImm32, a3: RelationalCondition) {
        self.compare_conditionally_on_flags_float_ffi(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_double(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID) {
        self.compare_double_ffr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_double_with_zero(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: RegisterID) {
        self.compare_double_with_zero_fr(a0.to(), a1.to(), a2.to());
    }

    fn compare_float(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID) {
        self.compare_float_ffr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_float_with_zero(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: RegisterID) {
        self.compare_float_with_zero_fr(a0.to(), a1.to(), a2.to());
    }

    fn compare_floating_point_vector(&mut self, a0: DoubleCondition, a1: SimdInfo, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.compare_floating_point_vector_fff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn compare_integer_vector(&mut self, a0: RelationalCondition, a1: SimdInfo, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.compare_integer_vector_fff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn compare_integer_vector_with_zero(&mut self, a0: RelationalCondition, a1: SimdInfo, a2: FPRegisterID, a3: FPRegisterID) {
        self.compare_integer_vector_with_zero_ff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_on_flags32_r_i32(&mut self, a0: RegisterID, a1: TrustedImm32) {
        self.compare_on_flags32_ri(a0.to(), a1.to());
    }

    fn compare_on_flags32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.compare_on_flags32_rr(a0.to(), a1.to());
    }

    fn compare_on_flags64_r_i32(&mut self, a0: RegisterID, a1: TrustedImm32) {
        self.compare_on_flags64_ri(a0.to(), a1.to());
    }

    fn compare_on_flags64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.compare_on_flags64_rr(a0.to(), a1.to());
    }

    fn compare_on_flags_double(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.compare_on_flags_double_ff(a0.to(), a1.to());
    }

    fn compare_on_flags_float(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.compare_on_flags_float_ff(a0.to(), a1.to());
    }

    fn convert_double_to_float(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.convert_double_to_float_ff(a0.to(), a1.to());
    }

    fn convert_float_to_double(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.convert_float_to_double_ff(a0.to(), a1.to());
    }

    fn convert_int32_to_double(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.convert_int32_to_double_rf(a0.to(), a1.to());
    }

    fn convert_int32_to_float(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.convert_int32_to_float_rf(a0.to(), a1.to());
    }

    fn convert_int64_to_double(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.convert_int64_to_double_rf(a0.to(), a1.to());
    }

    fn convert_int64_to_float(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.convert_int64_to_float_rf(a0.to(), a1.to());
    }

    fn convert_u_int32_to_double(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.convert_uint32_to_double_rf(a0.to(), a1.to());
    }

    fn convert_u_int32_to_float(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.convert_uint32_to_float_rf(a0.to(), a1.to());
    }

    fn count_leading_zeros32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.count_leading_zeros32_rr(a0.to(), a1.to());
    }

    fn count_leading_zeros64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.count_leading_zeros64_rr(a0.to(), a1.to());
    }

    fn count_population32(&mut self, a0: RegisterID, a1: RegisterID, a2: FPRegisterID) {
        self.count_population32_rrf(a0.to(), a1.to(), a2.to());
    }

    fn count_population64(&mut self, a0: RegisterID, a1: RegisterID, a2: FPRegisterID) {
        self.count_population64_rrf(a0.to(), a1.to(), a2.to());
    }

    fn depend32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.depend32_rr(a0.to(), a1.to());
    }

    fn depend64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.depend64_rr(a0.to(), a1.to());
    }

    fn div32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.div32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn div64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.div64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn div_double(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.div_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn div_float(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.div_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn double_max(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.double_max_fff(a0.to(), a1.to(), a2.to());
    }

    fn double_min(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.double_min_fff(a0.to(), a1.to(), a2.to());
    }

    fn extract_insert_bitfield_at_low_end32(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.extract_insert_bitfield_at_low_end32_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn extract_insert_bitfield_at_low_end64(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.extract_insert_bitfield_at_low_end64_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn extract_register32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.extract_register32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn extract_register64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.extract_register64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn extract_signed_bitfield32(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.extract_signed_bitfield32_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn extract_signed_bitfield64(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.extract_signed_bitfield64_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn extract_unsigned_bitfield32(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.extract_unsigned_bitfield32_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn extract_unsigned_bitfield64(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.extract_unsigned_bitfield64_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn float_max(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.float_max_fff(a0.to(), a1.to(), a2.to());
    }

    fn float_min(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.float_min_fff(a0.to(), a1.to(), a2.to());
    }

    fn floor_double(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.floor_double_ff(a0.to(), a1.to());
    }

    fn floor_float(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.floor_float_ff(a0.to(), a1.to());
    }

    fn insert_bit_field32(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.insert_bit_field32_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn insert_bit_field64(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.insert_bit_field64_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn insert_signed_bitfield_in_zero32(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.insert_signed_bitfield_in_zero32_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn insert_signed_bitfield_in_zero64(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.insert_signed_bitfield_in_zero64_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn insert_unsigned_bitfield_in_zero32(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.insert_unsigned_bitfield_in_zero32_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn insert_unsigned_bitfield_in_zero64(&mut self, a0: RegisterID, a1: TrustedImm32, a2: TrustedImm32, a3: RegisterID) {
        self.insert_unsigned_bitfield_in_zero64_riir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn jump(&mut self) -> Jump {
        let j = self.jump();
        jump(self, j)
    }

    fn lea32(&mut self, a0: Address, a1: RegisterID) {
        self.lea32_mr(a0.to(), a1.to());
    }

    fn lea64(&mut self, a0: Address, a1: RegisterID) {
        self.lea64_mr(a0.to(), a1.to());
    }

    fn load16_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load16_mr(a0.to(), a1.to());
    }

    fn load16_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load16_br(a0.to(), a1.to());
    }

    fn load16_signed_extend_to32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load16_signed_extend_to32_mr(a0.to(), a1.to());
    }

    fn load16_signed_extend_to32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load16_signed_extend_to32_br(a0.to(), a1.to());
    }

    fn load32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load32_mr(a0.to(), a1.to());
    }

    fn load32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load32_br(a0.to(), a1.to());
    }

    fn load32_post_r(&mut self, a0: PostIndexAddress, a1: RegisterID) {
        self.load32_post_r(a0.to(), a1.to());
    }

    fn load32_pre_r(&mut self, a0: PreIndexAddress, a1: RegisterID) {
        self.load32_pre_r(a0.to(), a1.to());
    }

    fn load32_signed_extend_to64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load32_signed_extend_to64_mr(a0.to(), a1.to());
    }

    fn load32_signed_extend_to64_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load32_signed_extend_to64_br(a0.to(), a1.to());
    }

    fn load64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load64_mr(a0.to(), a1.to());
    }

    fn load64_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load64_br(a0.to(), a1.to());
    }

    fn load64_post_r(&mut self, a0: PostIndexAddress, a1: RegisterID) {
        self.load64_post_r(a0.to(), a1.to());
    }

    fn load64_pre_r(&mut self, a0: PreIndexAddress, a1: RegisterID) {
        self.load64_pre_r(a0.to(), a1.to());
    }

    fn load8_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load8_mr(a0.to(), a1.to());
    }

    fn load8_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load8_br(a0.to(), a1.to());
    }

    fn load8_signed_extend_to32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load8_signed_extend_to32_mr(a0.to(), a1.to());
    }

    fn load8_signed_extend_to32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load8_signed_extend_to32_br(a0.to(), a1.to());
    }

    fn load_acq16(&mut self, a0: Address, a1: RegisterID) {
        self.load_acq16_mr(a0.to(), a1.to());
    }

    fn load_acq16_signed_extend_to32(&mut self, a0: Address, a1: RegisterID) {
        self.load_acq16_signed_extend_to32_mr(a0.to(), a1.to());
    }

    fn load_acq32(&mut self, a0: Address, a1: RegisterID) {
        self.load_acq32_mr(a0.to(), a1.to());
    }

    fn load_acq64(&mut self, a0: Address, a1: RegisterID) {
        self.load_acq64_mr(a0.to(), a1.to());
    }

    fn load_acq8(&mut self, a0: Address, a1: RegisterID) {
        self.load_acq8_mr(a0.to(), a1.to());
    }

    fn load_acq8_signed_extend_to32(&mut self, a0: Address, a1: RegisterID) {
        self.load_acq8_signed_extend_to32_mr(a0.to(), a1.to());
    }

    fn load_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.load_double_mf(a0.to(), a1.to());
    }

    fn load_double_bi_f(&mut self, a0: BaseIndex, a1: FPRegisterID) {
        self.load_double_bf(a0.to(), a1.to());
    }

    fn load_fence(&mut self) {
        self.load_fence();
    }

    fn load_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.load_float_mf(a0.to(), a1.to());
    }

    fn load_float_bi_f(&mut self, a0: BaseIndex, a1: FPRegisterID) {
        self.load_float_bf(a0.to(), a1.to());
    }

    fn load_link16(&mut self, a0: Address, a1: RegisterID) {
        self.load_link16_mr(a0.to(), a1.to());
    }

    fn load_link32(&mut self, a0: Address, a1: RegisterID) {
        self.load_link32_mr(a0.to(), a1.to());
    }

    fn load_link64(&mut self, a0: Address, a1: RegisterID) {
        self.load_link64_mr(a0.to(), a1.to());
    }

    fn load_link8(&mut self, a0: Address, a1: RegisterID) {
        self.load_link8_mr(a0.to(), a1.to());
    }

    fn load_link_acq16(&mut self, a0: Address, a1: RegisterID) {
        self.load_link_acq16_mr(a0.to(), a1.to());
    }

    fn load_link_acq32(&mut self, a0: Address, a1: RegisterID) {
        self.load_link_acq32_mr(a0.to(), a1.to());
    }

    fn load_link_acq64(&mut self, a0: Address, a1: RegisterID) {
        self.load_link_acq64_mr(a0.to(), a1.to());
    }

    fn load_link_acq8(&mut self, a0: Address, a1: RegisterID) {
        self.load_link_acq8_mr(a0.to(), a1.to());
    }

    fn load_pair32(&mut self, a0: Address, a1: RegisterID, a2: RegisterID) {
        self.load_pair32_mrr(a0.to(), a1.to(), a2.to());
    }

    fn load_pair64(&mut self, a0: Address, a1: RegisterID, a2: RegisterID) {
        self.load_pair64_mrr(a0.to(), a1.to(), a2.to());
    }

    fn load_pair_double(&mut self, a0: Address, a1: FPRegisterID, a2: FPRegisterID) {
        self.load_pair_double_mff(a0.to(), a1.to(), a2.to());
    }

    fn load_pair_float(&mut self, a0: Address, a1: FPRegisterID, a2: FPRegisterID) {
        self.load_pair_float_mff(a0.to(), a1.to(), a2.to());
    }

    fn load_ptr_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load_ptr_mr(a0.to(), a1.to());
    }

    fn load_ptr_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load_ptr_br(a0.to(), a1.to());
    }

    fn load_vector_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.load_vector_mf(a0.to(), a1.to());
    }

    fn load_vector_bi_f(&mut self, a0: BaseIndex, a1: FPRegisterID) {
        self.load_vector_bf(a0.to(), a1.to());
    }

    fn lshift32_r_i32_r(&mut self, a0: RegisterID, a1: TrustedImm32, a2: RegisterID) {
        self.lshift32_rir(a0.to(), a1.to(), a2.to());
    }

    fn lshift32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.lshift32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn lshift64_r_i32_r(&mut self, a0: RegisterID, a1: TrustedImm32, a2: RegisterID) {
        self.lshift64_rir(a0.to(), a1.to(), a2.to());
    }

    fn lshift64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.lshift64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn memory_fence(&mut self) {
        self.memory_fence();
    }

    fn move128_to_vector(&mut self, a0: V128, a1: FPRegisterID) {
        self.move128_to_vector_f(a0.to(), a1.to());
    }

    fn move32(&mut self, a0: Address, a1: Address, a2: RegisterID) {
        self.move32_mmr(a0.to(), a1.to(), a2.to());
    }

    fn move32_to_float_i32_f(&mut self, a0: TrustedImm32, a1: FPRegisterID) {
        self.move32_to_float_if(a0.to(), a1.to());
    }

    fn move32_to_float_r_f(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.move32_to_float_rf(a0.to(), a1.to());
    }

    fn move64_to_double_i64_f(&mut self, a0: TrustedImm64, a1: FPRegisterID) {
        self.move64_to_double_qf(a0.to(), a1.to());
    }

    fn move64_to_double_r_f(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.move64_to_double_rf(a0.to(), a1.to());
    }

    fn move_a_a_r(&mut self, a0: Address, a1: Address, a2: RegisterID) {
        self.move_mmr(a0.to(), a1.to(), a2.to());
    }

    fn move_conditionally32_rc_r_i32_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally32_rirrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally32_rc_r_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally32_rrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally32_rc_r_r_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally32_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally64_rc_r_i32_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally64_rirrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally64_rc_r_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally64_rrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally64_rc_r_r_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally64_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_double_dc_f_f_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_double_ffrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_double_dc_f_f_r_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_double_ffrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_double_with_zero_dc_f_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: RegisterID, a3: RegisterID) {
        self.move_conditionally_double_with_zero_frr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn move_conditionally_double_with_zero_dc_f_r_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_double_with_zero_frrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_float_dc_f_f_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_float_ffrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_float_dc_f_f_r_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_float_ffrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_float_with_zero_dc_f_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: RegisterID, a3: RegisterID) {
        self.move_conditionally_float_with_zero_frr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn move_conditionally_float_with_zero_dc_f_r_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_float_with_zero_frrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_incremented32_rc_r_i32_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_incremented32_rirrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_incremented32_rc_r_r_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_incremented32_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_incremented64_rc_r_i32_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_incremented64_rirrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_incremented64_rc_r_r_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_incremented64_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_incremented_test32(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_incremented_test32_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_incremented_test64(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_incremented_test64_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_on_flags64_rc_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID) {
        self.move_conditionally_on_flags64_rr(a0.to(), a1.to(), a2.to());
    }

    fn move_conditionally_on_flags64_rc_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.move_conditionally_on_flags64_rrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn move_conditionally_test32_res_r_i32_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_test32_rirrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_test32_res_r_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_test32_rrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_test32_res_r_r_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_test32_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_test64_res_r_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_test64_rrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_test64_res_r_r_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_test64_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_a_a_f(&mut self, a0: Address, a1: Address, a2: FPRegisterID) {
        self.move_double_mmf(a0.to(), a1.to(), a2.to());
    }

    fn move_double_conditionally32_rc_r_i32_f_f_f(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally32_rifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally32_rc_r_r_f_f_f(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally32_rrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally64_rc_r_i32_f_f_f(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally64_rifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally64_rc_r_r_f_f_f(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally64_rrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_double(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_double_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_double_with_zero(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.move_double_conditionally_double_with_zero_ffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_double_conditionally_float(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_float_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_float_with_zero(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.move_double_conditionally_float_with_zero_ffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_double_conditionally_test32_res_r_i32_f_f_f(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test32_rifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test32_res_r_r_f_f_f(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test32_rrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test64(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test64_rrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.move_double_ff(a0.to(), a1.to());
    }

    fn move_double_to64(&mut self, a0: FPRegisterID, a1: RegisterID) {
        self.move_double_to64_fr(a0.to(), a1.to());
    }

    fn move_float(&mut self, a0: Address, a1: Address, a2: FPRegisterID) {
        self.move_float_mmf(a0.to(), a1.to(), a2.to());
    }

    fn move_float_to32(&mut self, a0: FPRegisterID, a1: RegisterID) {
        self.move_float_to32_fr(a0.to(), a1.to());
    }

    fn move_i64_r(&mut self, a0: TrustedImm64, a1: RegisterID) {
        self.move_qr(a0.to(), a1.to());
    }

    fn move_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.move_rr(a0.to(), a1.to());
    }

    fn move_vector_a_a_f(&mut self, a0: Address, a1: Address, a2: FPRegisterID) {
        self.move_vector_mmf(a0.to(), a1.to(), a2.to());
    }

    fn move_vector_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.move_vector_ff(a0.to(), a1.to());
    }

    fn mul32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.mul32_rr(a0.to(), a1.to());
    }

    fn mul32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.mul32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn mul64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.mul64_rr(a0.to(), a1.to());
    }

    fn mul64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.mul64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn mul_double(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.mul_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn mul_float(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.mul_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn mul_high32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.mul_high32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn mul_high64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.mul_high64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn multiply_add32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.multiply_add32_rrrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn multiply_add64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.multiply_add64_rrrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn multiply_add_sign_extend32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.multiply_add_sign_extend32_rrrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn multiply_add_zero_extend32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.multiply_add_zero_extend32_rrrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn multiply_neg32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.multiply_neg32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn multiply_neg64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.multiply_neg64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn multiply_neg_double(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.multiply_neg_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn multiply_neg_float(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.multiply_neg_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn multiply_neg_sign_extend32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.multiply_neg_sign_extend32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn multiply_neg_zero_extend32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.multiply_neg_zero_extend32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn multiply_sign_extend32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.multiply_sign_extend32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn multiply_sub32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.multiply_sub32_rrrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn multiply_sub64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.multiply_sub64_rrrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn multiply_sub_sign_extend32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.multiply_sub_sign_extend32_rrrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn multiply_sub_zero_extend32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.multiply_sub_zero_extend32_rrrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn multiply_zero_extend32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.multiply_zero_extend32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn neg32(&mut self, a0: RegisterID) {
        self.neg32_r(a0.to());
    }

    fn neg64(&mut self, a0: RegisterID) {
        self.neg64_r(a0.to());
    }

    fn negate_double(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.negate_double_ff(a0.to(), a1.to());
    }

    fn negate_float(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.negate_float_ff(a0.to(), a1.to());
    }

    fn nop(&mut self) {
        self.nop();
    }

    fn not32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.not32_rr(a0.to(), a1.to());
    }

    fn not64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.not64_rr(a0.to(), a1.to());
    }

    fn oops(&mut self) {
        self.oops();
    }

    fn or32_i32_r_r(&mut self, a0: TrustedImm32, a1: RegisterID, a2: RegisterID) {
        self.or32_irr(a0.to(), a1.to(), a2.to());
    }

    fn or32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.or32_rr(a0.to(), a1.to());
    }

    fn or32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.or32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn or64_i64_r_r(&mut self, a0: TrustedImm64, a1: RegisterID, a2: RegisterID) {
        self.or64_qrr(a0.to(), a1.to(), a2.to());
    }

    fn or64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.or64_rr(a0.to(), a1.to());
    }

    fn or64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.or64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn or_double(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.or_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn or_float(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.or_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn or_left_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.or_left_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn or_left_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.or_left_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn or_not32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.or_not32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn or_not64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.or_not64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn or_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.or_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn or_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.or_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn or_unsigned_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.or_unsigned_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn or_unsigned_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.or_unsigned_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn ret32(&mut self, a0: RegisterID) {
        self.ret32_r(a0.to());
    }

    fn ret64(&mut self, a0: RegisterID) {
        self.ret64_r(a0.to());
    }

    fn ret_double(&mut self, a0: FPRegisterID) {
        self.ret_double_f(a0.to());
    }

    fn ret_float(&mut self, a0: FPRegisterID) {
        self.ret_float_f(a0.to());
    }

    fn ret_void(&mut self) {
        self.ret_void();
    }

    fn reverse_bits32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.reverse_bits32_rr(a0.to(), a1.to());
    }

    fn reverse_bits64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.reverse_bits64_rr(a0.to(), a1.to());
    }

    fn rotate_right32_r_i32_r(&mut self, a0: RegisterID, a1: TrustedImm32, a2: RegisterID) {
        self.rotate_right32_rir(a0.to(), a1.to(), a2.to());
    }

    fn rotate_right32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.rotate_right32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn rotate_right64_r_i32_r(&mut self, a0: RegisterID, a1: TrustedImm32, a2: RegisterID) {
        self.rotate_right64_rir(a0.to(), a1.to(), a2.to());
    }

    fn rotate_right64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.rotate_right64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn rshift32_r_i32_r(&mut self, a0: RegisterID, a1: TrustedImm32, a2: RegisterID) {
        self.rshift32_rir(a0.to(), a1.to(), a2.to());
    }

    fn rshift32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.rshift32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn rshift64_r_i32_r(&mut self, a0: RegisterID, a1: TrustedImm32, a2: RegisterID) {
        self.rshift64_rir(a0.to(), a1.to(), a2.to());
    }

    fn rshift64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.rshift64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn set_on_flags(&mut self, a0: RelationalCondition, a1: RegisterID) {
        self.set_on_flags(a0.to(), a1.to());
    }

    fn sign_extend16_to32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sign_extend16_to32_rr(a0.to(), a1.to());
    }

    fn sign_extend16_to64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sign_extend16_to64_rr(a0.to(), a1.to());
    }

    fn sign_extend32_to64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sign_extend32_to64_rr(a0.to(), a1.to());
    }

    fn sign_extend32_to_ptr(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.sign_extend32_to_ptr_ir(a0.to(), a1.to());
    }

    fn sign_extend8_to32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sign_extend8_to32_rr(a0.to(), a1.to());
    }

    fn sign_extend8_to64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sign_extend8_to64_rr(a0.to(), a1.to());
    }

    fn sqrt_double(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.sqrt_double_ff(a0.to(), a1.to());
    }

    fn sqrt_float(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.sqrt_float_ff(a0.to(), a1.to());
    }

    fn store16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.store16_rm(a0.to(), a1.to());
    }

    fn store16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.store16_rb(a0.to(), a1.to());
    }

    fn store32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.store32_rm(a0.to(), a1.to());
    }

    fn store32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.store32_rb(a0.to(), a1.to());
    }

    fn store32_r_post(&mut self, a0: RegisterID, a1: PostIndexAddress) {
        self.store32_r_post(a0.to(), a1.to());
    }

    fn store32_r_pre(&mut self, a0: RegisterID, a1: PreIndexAddress) {
        self.store32_r_pre(a0.to(), a1.to());
    }

    fn store64_r_post(&mut self, a0: RegisterID, a1: PostIndexAddress) {
        self.store64_r_post(a0.to(), a1.to());
    }

    fn store64_r_pre(&mut self, a0: RegisterID, a1: PreIndexAddress) {
        self.store64_r_pre(a0.to(), a1.to());
    }

    fn store8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.store8_rm(a0.to(), a1.to());
    }

    fn store8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.store8_rb(a0.to(), a1.to());
    }

    fn store_cond16(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.store_cond16_rmr(a0.to(), a1.to(), a2.to());
    }

    fn store_cond32(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.store_cond32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn store_cond64(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.store_cond64_rmr(a0.to(), a1.to(), a2.to());
    }

    fn store_cond8(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.store_cond8_rmr(a0.to(), a1.to(), a2.to());
    }

    fn store_cond_rel16(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.store_cond_rel16_rmr(a0.to(), a1.to(), a2.to());
    }

    fn store_cond_rel32(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.store_cond_rel32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn store_cond_rel64(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.store_cond_rel64_rmr(a0.to(), a1.to(), a2.to());
    }

    fn store_cond_rel8(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.store_cond_rel8_rmr(a0.to(), a1.to(), a2.to());
    }

    fn store_double_f_a(&mut self, a0: FPRegisterID, a1: Address) {
        self.store_double_fm(a0.to(), a1.to());
    }

    fn store_double_f_bi(&mut self, a0: FPRegisterID, a1: BaseIndex) {
        self.store_double_fb(a0.to(), a1.to());
    }

    fn store_fence(&mut self) {
        self.store_fence();
    }

    fn store_float_f_a(&mut self, a0: FPRegisterID, a1: Address) {
        self.store_float_fm(a0.to(), a1.to());
    }

    fn store_float_f_bi(&mut self, a0: FPRegisterID, a1: BaseIndex) {
        self.store_float_fb(a0.to(), a1.to());
    }

    fn store_pair32(&mut self, a0: RegisterID, a1: RegisterID, a2: Address) {
        self.store_pair32_rrm(a0.to(), a1.to(), a2.to());
    }

    fn store_pair64(&mut self, a0: RegisterID, a1: RegisterID, a2: Address) {
        self.store_pair64_rrm(a0.to(), a1.to(), a2.to());
    }

    fn store_pair_double(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: Address) {
        self.store_pair_double_ffm(a0.to(), a1.to(), a2.to());
    }

    fn store_pair_float(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: Address) {
        self.store_pair_float_ffm(a0.to(), a1.to(), a2.to());
    }

    fn store_ptr_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.store_ptr_rm(a0.to(), a1.to());
    }

    fn store_ptr_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.store_ptr_rb(a0.to(), a1.to());
    }

    fn store_rel16(&mut self, a0: RegisterID, a1: Address) {
        self.store_rel16_rm(a0.to(), a1.to());
    }

    fn store_rel32(&mut self, a0: RegisterID, a1: Address) {
        self.store_rel32_rm(a0.to(), a1.to());
    }

    fn store_rel64(&mut self, a0: RegisterID, a1: Address) {
        self.store_rel64_rm(a0.to(), a1.to());
    }

    fn store_rel8(&mut self, a0: RegisterID, a1: Address) {
        self.store_rel8_rm(a0.to(), a1.to());
    }

    fn store_vector_f_a(&mut self, a0: FPRegisterID, a1: Address) {
        self.store_vector_fm(a0.to(), a1.to());
    }

    fn store_vector_f_bi(&mut self, a0: FPRegisterID, a1: BaseIndex) {
        self.store_vector_fb(a0.to(), a1.to());
    }

    fn sub32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.sub32_ir(a0.to(), a1.to());
    }

    fn sub32_r_i32_r(&mut self, a0: RegisterID, a1: TrustedImm32, a2: RegisterID) {
        self.sub32_rir(a0.to(), a1.to(), a2.to());
    }

    fn sub32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sub32_rr(a0.to(), a1.to());
    }

    fn sub32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.sub32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn sub64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.sub64_ir(a0.to(), a1.to());
    }

    fn sub64_r_i32_r(&mut self, a0: RegisterID, a1: TrustedImm32, a2: RegisterID) {
        self.sub64_rir(a0.to(), a1.to(), a2.to());
    }

    fn sub64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sub64_rr(a0.to(), a1.to());
    }

    fn sub64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.sub64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn sub_double(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.sub_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn sub_float(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.sub_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn sub_left_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.sub_left_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn sub_left_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.sub_left_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn sub_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.sub_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn sub_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.sub_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn sub_unsigned_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.sub_unsigned_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn sub_unsigned_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.sub_unsigned_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn test32_res_r_i32_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.test32_rir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn test32_res_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.test32_rrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn test64(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.test64_rrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn test_on_flags32_r_i32(&mut self, a0: RegisterID, a1: TrustedImm32) {
        self.test_on_flags32_ri(a0.to(), a1.to());
    }

    fn test_on_flags32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.test_on_flags32_rr(a0.to(), a1.to());
    }

    fn test_on_flags64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.test_on_flags64_rr(a0.to(), a1.to());
    }

    fn trunc_double(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.trunc_double_ff(a0.to(), a1.to());
    }

    fn trunc_float(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.trunc_float_ff(a0.to(), a1.to());
    }

    fn u_div32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.u_div32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn u_div64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.u_div64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn u_mul_high32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.u_mul_high32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn u_mul_high64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.u_mul_high64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn urshift32_r_i32_r(&mut self, a0: RegisterID, a1: TrustedImm32, a2: RegisterID) {
        self.urshift32_rir(a0.to(), a1.to(), a2.to());
    }

    fn urshift32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.urshift32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn urshift64_r_i32_r(&mut self, a0: RegisterID, a1: TrustedImm32, a2: RegisterID) {
        self.urshift64_rir(a0.to(), a1.to(), a2.to());
    }

    fn urshift64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.urshift64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn vector_abs(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_abs_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_add(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_add_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_add_pairwise(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_add_pairwise_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_add_sat(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_add_sat_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_all_true(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: RegisterID) {
        self.vector_all_true_fr(a0.to(), a1.to(), a2.to());
    }

    fn vector_and(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_and_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_andnot(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_andnot_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_any_true(&mut self, a0: FPRegisterID, a1: RegisterID) {
        self.vector_any_true_fr(a0.to(), a1.to());
    }

    fn vector_avg_round(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_avg_round_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_bitmask(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: RegisterID) {
        self.vector_bitmask_fr(a0.to(), a1.to(), a2.to());
    }

    fn vector_bitwise_select(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_bitwise_select_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_ceil(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_ceil_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_convert(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_convert_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_convert_low(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_convert_low_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_demote(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_demote_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_div(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_div_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_dot_product(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_dot_product_ffff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_dup_element_float32(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::F32x4, a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_float64(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::F64x2, a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_int16(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::I16x8, a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_int32(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::I32x4, a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_int64(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::I64x2, a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_int8(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::I8x16, a0.to(), a1.to(), a2.to());
    }

    fn vector_extadd_pairwise(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_extadd_pairwise_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_extend_high(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_extend_high_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_extend_low(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_extend_low_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_float32(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_extract_lane_float32_iff(a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_float64(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_extract_lane_float64_iff(a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_int32(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_int32_ifr(a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_int64(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_int64_ifr(a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_signed_int16(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_int16_ifr(asm::simd::SIMDSignMode::Signed, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_signed_int8(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_int8_ifr(asm::simd::SIMDSignMode::Signed, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_unsigned_int16(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_int16_ifr(asm::simd::SIMDSignMode::Unsigned, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_unsigned_int8(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_int8_ifr(asm::simd::SIMDSignMode::Unsigned, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_pair(&mut self, a0: SimdInfo, a1: TrustedImm32, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_extract_pair_iff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_floor(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_floor_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_fused_mul_add(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.vector_fused_mul_add_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn vector_fused_neg_mul_add(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.vector_fused_neg_mul_add_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn vector_horizontal_add(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_horizontal_add_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_load16_lane(&mut self, a0: Address, a1: TrustedImm32, a2: FPRegisterID) {
        self.vector_load16_lane_mif(a0.to(), a1.to(), a2.to());
    }

    fn vector_load16_splat(&mut self, a0: Address, a1: FPRegisterID) {
        self.vector_load16_splat_mf(a0.to(), a1.to());
    }

    fn vector_load32_lane(&mut self, a0: Address, a1: TrustedImm32, a2: FPRegisterID) {
        self.vector_load32_lane_mif(a0.to(), a1.to(), a2.to());
    }

    fn vector_load32_splat(&mut self, a0: Address, a1: FPRegisterID) {
        self.vector_load32_splat_mf(a0.to(), a1.to());
    }

    fn vector_load64_lane(&mut self, a0: Address, a1: TrustedImm32, a2: FPRegisterID) {
        self.vector_load64_lane_mif(a0.to(), a1.to(), a2.to());
    }

    fn vector_load64_splat(&mut self, a0: Address, a1: FPRegisterID) {
        self.vector_load64_splat_mf(a0.to(), a1.to());
    }

    fn vector_load8_lane(&mut self, a0: Address, a1: TrustedImm32, a2: FPRegisterID) {
        self.vector_load8_lane_mif(a0.to(), a1.to(), a2.to());
    }

    fn vector_load8_splat(&mut self, a0: Address, a1: FPRegisterID) {
        self.vector_load8_splat_mf(a0.to(), a1.to());
    }

    fn vector_max(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_max_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_min(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_min_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_mul(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_mul_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_mul_add_high(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_mul_add_high_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_mul_add_low(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_mul_add_low_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_mul_by_element_float32(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: TrustedImm32, a3: FPRegisterID) {
        self.vector_mul_by_element_float32_ffif(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_mul_by_element_float64(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: TrustedImm32, a3: FPRegisterID) {
        self.vector_mul_by_element_float64_ffif(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_mul_high(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_mul_high_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_mul_low(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_mul_low_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_mul_sat(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_mul_sat_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_narrow(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_narrow_ffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_nearest(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_nearest_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_neg(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_neg_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_not(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_not_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_or(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_or_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_pmax(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_pmax_ffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_pmin(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_pmin_ffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_popcnt(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_popcnt_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_promote(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_promote_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_relaxed_dot_i8x16_i7x16(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_relaxed_dot_i8x16_i7x16_ffff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_relaxed_dot_i8x16_i7x16_add(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.vector_relaxed_dot_i8x16_i7x16_add_ffffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn vector_relaxed_max(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_relaxed_max_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_relaxed_min(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_relaxed_min_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_relaxed_q15_mulr(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_relaxed_q15_mulr_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_float32(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_float32_iff(a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_float64(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_float64_iff(a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_int16(&mut self, a0: TrustedImm32, a1: RegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_int16_irf(a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_int32(&mut self, a0: TrustedImm32, a1: RegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_int32_irf(a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_int64(&mut self, a0: TrustedImm32, a1: RegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_int64_irf(a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_int8(&mut self, a0: TrustedImm32, a1: RegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_int8_irf(a0.to(), a1.to(), a2.to());
    }

    fn vector_reverse(&mut self, a0: SimdInfo, a1: TrustedImm32, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_reverse_iff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_shl8(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: TrustedImm32, a3: FPRegisterID) {
        self.vector_shl8_fif(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_splat_float32(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.vector_splat_float32_ff(a0.to(), a1.to());
    }

    fn vector_splat_float64(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.vector_splat_float64_ff(a0.to(), a1.to());
    }

    fn vector_splat_int16(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.vector_splat_int16_rf(a0.to(), a1.to());
    }

    fn vector_splat_int32(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.vector_splat_int32_rf(a0.to(), a1.to());
    }

    fn vector_splat_int64(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.vector_splat_int64_rf(a0.to(), a1.to());
    }

    fn vector_splat_int8(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.vector_splat_int8_rf(a0.to(), a1.to());
    }

    fn vector_sqrt(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_sqrt_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_sshl(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_sshl_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_sshr8(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: TrustedImm32, a3: FPRegisterID) {
        self.vector_sshr8_fif(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_store16_lane(&mut self, a0: FPRegisterID, a1: Address, a2: TrustedImm32) {
        self.vector_store16_lane_fmi(a0.to(), a1.to(), a2.to());
    }

    fn vector_store32_lane(&mut self, a0: FPRegisterID, a1: Address, a2: TrustedImm32) {
        self.vector_store32_lane_fmi(a0.to(), a1.to(), a2.to());
    }

    fn vector_store64_lane(&mut self, a0: FPRegisterID, a1: Address, a2: TrustedImm32) {
        self.vector_store64_lane_fmi(a0.to(), a1.to(), a2.to());
    }

    fn vector_store8_lane(&mut self, a0: FPRegisterID, a1: Address, a2: TrustedImm32) {
        self.vector_store8_lane_fmi(a0.to(), a1.to(), a2.to());
    }

    fn vector_sub(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_sub_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_sub_sat(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_sub_sat_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_swizzle(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_swizzle_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_swizzle2(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_swizzle2_ffff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_transpose_even(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_transpose_even_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_transpose_odd(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_transpose_odd_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_trunc(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_trunc_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_trunc_sat(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_trunc_sat_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_unsigned_max(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_unsigned_max_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_unsigned_min(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_unsigned_min_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_unzip_even(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_unzip_even_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_unzip_odd(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_unzip_odd_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_ushl(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_ushl_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_ushr8(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: TrustedImm32, a3: FPRegisterID) {
        self.vector_ushr8_fif(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_xor(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_xor_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_xor3(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_xor3_ffff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_xor_rotate_right64(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: TrustedImm32, a3: FPRegisterID) {
        self.vector_xor_rotate_right64_ffif(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_zip_higher(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_zip_higher_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_zip_lower(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_zip_lower_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor32_i32_r_r(&mut self, a0: TrustedImm32, a1: RegisterID, a2: RegisterID) {
        self.xor32_irr(a0.to(), a1.to(), a2.to());
    }

    fn xor32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.xor32_rr(a0.to(), a1.to());
    }

    fn xor32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.xor32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn xor64_i64_r_r(&mut self, a0: TrustedImm64, a1: RegisterID, a2: RegisterID) {
        self.xor64_qrr(a0.to(), a1.to(), a2.to());
    }

    fn xor64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.xor64_rr(a0.to(), a1.to());
    }

    fn xor64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.xor64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn xor_left_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_left_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_left_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_left_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_not32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.xor_not32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn xor_not64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.xor_not64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn xor_not_left_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_not_left_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_not_left_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_not_left_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_not_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_not_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_not_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_not_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_not_unsigned_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_not_unsigned_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_not_unsigned_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_not_unsigned_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_unsigned_right_shift32(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_unsigned_right_shift32_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn xor_unsigned_right_shift64(&mut self, a0: RegisterID, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.xor_unsigned_right_shift64_rrir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn zero_extend16_to32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.zero_extend16_to32_rr(a0.to(), a1.to());
    }

    fn zero_extend32_to_word(&mut self, a0: RegisterID, a1: RegisterID) {
        self.zero_extend32_to_word_rr(a0.to(), a1.to());
    }

    fn zero_extend8_to32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.zero_extend8_to32_rr(a0.to(), a1.to());
    }
}
