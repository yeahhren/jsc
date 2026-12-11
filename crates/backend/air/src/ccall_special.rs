// Ported from JavaScriptCore b3/air/AirCCallSpecial.h and AirCCallSpecial.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{ArgKind, Role};
use crate::generation_context::GenerationContext;
use crate::inst::Inst;
use crate::masm::{call_to_asm, Jump, Linker, MacroAssembler, Symbol};
use std::sync::Arc;
use crate::procedure::Procedure;
use crate::reg::{FPRInfo, GPRInfo, GPRReg, RegisterSet};
use crate::special::Special;
use crate::tmp::Tmp;
use crate::width::{conservative_width, conservative_width_without_vectors, pointer_width, Bank, FP, GP};
use std::any::Any;

pub struct CCallSpecial {
    clobbered_regs: RegisterSet,
    is_simd_context: bool,
    proc: Option<*const dyn Procedure>,
    direct_callee: Option<(Symbol, i64)>,
}

impl CCallSpecial {
    pub const SCRATCH_REGISTER: GPRReg = GPRInfo::NON_PRESERVED_NON_ARGUMENT_GPR0;
    pub const SPECIAL_ARG_OFFSET: usize = 0;
    pub const NUM_SPECIAL_ARGS: usize = 1;
    pub const CALLEE_ARG_OFFSET: usize = Self::NUM_SPECIAL_ARGS;
    pub const NUM_CALLEE_ARGS: usize = 1;
    pub const RETURN_GP_ARG_OFFSET: usize = Self::NUM_SPECIAL_ARGS + Self::NUM_CALLEE_ARGS;
    pub const NUM_RETURN_GP_ARGS: usize = 2;
    pub const RETURN_FP_ARG_OFFSET: usize = Self::NUM_SPECIAL_ARGS + Self::NUM_CALLEE_ARGS + Self::NUM_RETURN_GP_ARGS;
    pub const NUM_RETURN_FP_ARGS: usize = 1;
    pub const ARG_ARG_OFFSET: usize =
        Self::NUM_SPECIAL_ARGS + Self::NUM_CALLEE_ARGS + Self::NUM_RETURN_GP_ARGS + Self::NUM_RETURN_FP_ARGS;

    pub fn new(is_simd_context: bool) -> Self {
        let mut clobbered_regs = RegisterSet::registers_to_save_for_c_call(if is_simd_context {
            RegisterSet::all_registers()
        } else {
            RegisterSet::all_scalar_registers()
        });
        clobbered_regs.remove(GPRInfo::RETURN_VALUE_GPR.into());
        clobbered_regs.remove(GPRInfo::RETURN_VALUE_GPR2.into());
        clobbered_regs.remove(FPRInfo::RETURN_VALUE_FPR.into());
        CCallSpecial { clobbered_regs, is_simd_context, proc: None, direct_callee: None }
    }

    pub fn with_procedure(is_simd_context: bool, proc: *const dyn Procedure) -> Self {
        let mut special = Self::new(is_simd_context);
        special.proc = Some(proc);
        special
    }

    pub fn with_direct_callee(mut self, symbol: Symbol, addend: i64) -> Self {
        self.direct_callee = Some((symbol, addend));
        self
    }

    pub fn direct_callee(&self) -> Option<(Symbol, i64)> {
        self.direct_callee
    }

    pub fn proc(&self) -> &dyn Procedure {
        unsafe { &*self.proc.expect("CCallSpecial is not attached to a Code") }
    }
}

impl Special for CCallSpecial {
    fn name(&self) -> String {
        if self.direct_callee.is_some() {
            return "DirectCCall".to_string();
        }
        "CCall".to_string()
    }

    fn for_each_arg(&self, inst: &Inst, f: &mut dyn FnMut(usize, Role, Bank, crate::width::Width)) {
        for i in 0..Self::NUM_CALLEE_ARGS {
            f(Self::CALLEE_ARG_OFFSET + i, Role::Use, GP, pointer_width());
        }
        for i in 0..Self::NUM_RETURN_GP_ARGS {
            f(Self::RETURN_GP_ARG_OFFSET + i, Role::Def, GP, pointer_width());
        }
        for i in 0..Self::NUM_RETURN_FP_ARGS {
            f(
                Self::RETURN_FP_ARG_OFFSET + i,
                Role::Def,
                FP,
                if self.is_simd_context { conservative_width(FP) } else { conservative_width_without_vectors(FP) },
            );
        }
        for i in Self::ARG_ARG_OFFSET..inst.args.len() {
            let bank = inst.args[i].bank();
            f(
                i,
                Role::Use,
                bank,
                if self.is_simd_context { conservative_width(bank) } else { conservative_width_without_vectors(bank) },
            );
        }
    }

    fn is_valid(&self, inst: &Inst) -> bool {
        if inst.args.len() < Self::ARG_ARG_OFFSET {
            return false;
        }
        for i in 0..Self::NUM_CALLEE_ARGS {
            let arg = &inst.args[i + Self::CALLEE_ARG_OFFSET];
            if !arg.is_gp() {
                return false;
            }
            match arg.kind() {
                ArgKind::Imm => return false,
                ArgKind::BigImm | ArgKind::Tmp | ArgKind::Addr | ArgKind::ExtendedOffsetAddr | ArgKind::Stack | ArgKind::CallArg => {}
                _ => return false,
            }
        }
        if inst.args[Self::RETURN_GP_ARG_OFFSET] != Tmp::from(GPRInfo::RETURN_VALUE_GPR).into() {
            return false;
        }
        if inst.args[Self::RETURN_GP_ARG_OFFSET + 1] != Tmp::from(GPRInfo::RETURN_VALUE_GPR2).into() {
            return false;
        }
        if inst.args[Self::RETURN_FP_ARG_OFFSET] != Tmp::from(FPRInfo::RETURN_VALUE_FPR).into() {
            return false;
        }
        for i in Self::ARG_ARG_OFFSET..inst.args.len() {
            if !inst.args[i].is_reg() {
                return false;
            }
            if inst.args[i] == Tmp::from(Self::SCRATCH_REGISTER).into() {
                return false;
            }
        }
        true
    }

    fn admits_stack(&self, _inst: &Inst, arg_index: usize) -> bool {
        if arg_index == Self::CALLEE_ARG_OFFSET {
            return !cfg!(target_arch = "aarch64");
        }
        false
    }

    fn admits_extended_offset_addr(&self, inst: &Inst, arg_index: usize) -> bool {
        self.admits_stack(inst, arg_index)
    }

    fn report_used_registers(&self, _inst: &Inst, _used: &RegisterSet) {}

    fn generate(&self, inst: &Inst, jit: &mut dyn MacroAssembler, _context: &mut GenerationContext) -> Jump {
        if let Some((symbol, addend)) = self.direct_callee {
            let call = call_to_asm(jit.near_call());
            jit.add_link_task(Arc::new(move |linker: &mut dyn Linker| {
                linker.link_call_to_symbol(call, symbol, addend);
            }));
            return Jump::default();
        }
        let callee = &inst.args[Self::CALLEE_ARG_OFFSET];
        match callee.kind() {
            ArgKind::Imm | ArgKind::BigImm => {
                jit.move_imm_ptr(callee.as_trusted_imm_ptr(), Self::SCRATCH_REGISTER);
                jit.call_reg(Self::SCRATCH_REGISTER);
            }
            ArgKind::Tmp => jit.call_reg(callee.gpr()),
            ArgKind::Addr | ArgKind::ExtendedOffsetAddr => jit.call_address(callee.as_address()),
            _ => unreachable!(),
        }
        Jump::default()
    }

    fn extra_early_clobbered_regs(&self, _inst: &Inst) -> RegisterSet {
        RegisterSet::default()
    }

    fn extra_clobbered_regs(&self, _inst: &Inst) -> RegisterSet {
        self.clobbered_regs
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
