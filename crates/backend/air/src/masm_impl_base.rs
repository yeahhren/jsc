// Ported from JavaScriptCore assembler/MacroAssemblerX86_64.h, assembler/MacroAssemblerX86Common.h and jit/AssemblyHelpers.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::masm::{
    Address, BaseIndex, Call, DataLabelPtr, FPRegisterID, Jump, Label, LinkTask, MacroAssembler, RegisterID, TrustedImm32, TrustedImm64, TrustedImmPtr,
};
use crate::masm_impl::{jump_from_air, jump_to_air, label_to_air, To};
use crate::reg::{Reg, RegisterAtOffsetList, FRAME_POINTER_REGISTER, STACK_POINTER_REGISTER};
use crate::width::Width;
use overture_assembler as asm;
use overture_assembler::relocation::PCRelativeReach;
use overture_assembler::x86::macro_assembler::{BranchTruncateType, MacroAssemblerX86_64 as X};
use overture_assembler::x86::registers::{RegisterID as G, XMMRegisterID as F};

fn g(r: RegisterID) -> G {
    r.to()
}

fn f(r: FPRegisterID) -> F {
    r.to()
}

fn call_to_air(call: asm::Call) -> Call {
    Call { offset: call.label.offset(), flags: call.flags }
}

fn store_reg_at(masm: &mut X, reg: Reg, width: Width, address: asm::x86::macro_assembler::Address) {
    if reg.is_gpr() {
        masm.store64_rm(g(reg.gpr()), address);
    } else if width == Width::W128 {
        masm.store_vector_fm(f(reg.fpr()), address);
    } else {
        masm.store_double_fm(f(reg.fpr()), address);
    }
}

fn load_reg_at(masm: &mut X, reg: Reg, width: Width, address: asm::x86::macro_assembler::Address) {
    if reg.is_gpr() {
        masm.load64_mr(address, g(reg.gpr()));
    } else if width == Width::W128 {
        masm.load_vector_mf(address, f(reg.fpr()));
    } else {
        masm.load_double_mf(address, f(reg.fpr()));
    }
}

impl MacroAssembler for X {
    fn label(&mut self) -> Label {
        label_to_air(X::label(self))
    }

    fn link_jump(&mut self, jump: Jump) {
        let here = X::label(self);
        self.assembler.link_jump(jump_from_air(jump).label, here.label);
    }

    fn link_jump_to(&mut self, jump: Jump, label: Label) {
        self.assembler.link_jump(jump_from_air(jump).label, asm::buffer::AssemblerLabel::new(label.offset));
    }

    fn ret(&mut self) {
        X::ret(self);
    }

    fn emit_function_prologue(&mut self) {
        self.push_r(g(FRAME_POINTER_REGISTER));
        self.move_rr(g(STACK_POINTER_REGISTER), g(FRAME_POINTER_REGISTER));
    }

    fn push_frame_record(&mut self) {
        self.push_r(g(FRAME_POINTER_REGISTER));
    }

    fn emit_function_epilogue(&mut self) {
        self.move_rr(g(FRAME_POINTER_REGISTER), g(STACK_POINTER_REGISTER));
        self.pop_r(g(FRAME_POINTER_REGISTER));
    }

    fn emit_function_epilogue_with_empty_frame(&mut self) {
        self.pop_r(g(FRAME_POINTER_REGISTER));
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
            let address = asm::x86::macro_assembler::Address::new(g(FRAME_POINTER_REGISTER), entry.offset() as i32);
            store_reg_at(self, entry.reg(), entry.width(), address);
        }
    }

    fn emit_restore(&mut self, list: &RegisterAtOffsetList) {
        for entry in list.iter() {
            let address = asm::x86::macro_assembler::Address::new(g(FRAME_POINTER_REGISTER), entry.offset() as i32);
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
        self.swap64_rr(g(a), g(b));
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
            Width::W64 => {
                if imm.0 == imm.0 as i32 as i64 {
                    self.store64_im(low, dest);
                } else {
                    self.store64_qm(imm.to(), dest);
                }
            }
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
        self.push_r(g(reg));
    }

    fn pop_reg(&mut self, reg: RegisterID) {
        self.pop_r(g(reg));
    }

    fn breakpoint(&mut self) {
        X::breakpoint(self, 0);
    }

    fn move_with_patch_ptr(&mut self, initial: TrustedImmPtr, dest: RegisterID) -> DataLabelPtr {
        let label = self.move_with_patch_pr(initial.to(), g(dest));
        DataLabelPtr { offset: label.label.offset() }
    }

    fn move_pc_relative_address(&mut self, dest: RegisterID) -> Label {
        label_to_air(X::move_pc_relative_address(self, g(dest), PCRelativeReach::Near))
    }

    fn move_pc_relative_address_far(&mut self, dest: RegisterID) -> Label {
        label_to_air(X::move_pc_relative_address(self, g(dest), PCRelativeReach::Far))
    }

    fn near_call(&mut self) -> Call {
        call_to_air(X::near_call(self))
    }

    fn near_tail_call(&mut self) -> Call {
        call_to_air(X::near_tail_call(self))
    }

    fn far_jump_reg(&mut self, target: RegisterID) {
        self.far_jump_r(g(target));
    }

    fn far_jump_base_index(&mut self, target: BaseIndex) {
        self.far_jump_b(target.to());
    }

    fn add_link_task(&mut self, task: LinkTask) {
        X::add_link_task(self, task);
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
        jump_to_air(self.branch_truncate_double_to_int32_fr(f(src), g(dest), kind))
    }
}
