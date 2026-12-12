// Ported from JavaScriptCore b3/air/AirTmp.h, AirTmpInlines.h and AirTmp.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::reg::{first_fp_register, first_register, last_fp_register, last_register, FPRReg, GPRReg, Reg};
use crate::width::{Bank, FP, GP};

impl Tmp {
    pub fn index_end(code: &crate::code::Code, bank: Bank) -> u32 {
        code.num_tmps(bank)
    }

    pub fn linear_index_end(code: &crate::code::Code) -> u32 {
        code.absolute_index_end(GP) + code.absolute_index_end(FP)
    }

    pub fn linear_index(self, code: &crate::code::Code) -> u32 {
        if self.is_gp() {
            return self.absolute_index();
        }
        code.absolute_index_end(GP) + self.absolute_index()
    }

    pub fn tmp_for_linear_index(code: &crate::code::Code, index: u32) -> Tmp {
        let gp_end = code.absolute_index_end(GP);
        if index < gp_end {
            return Tmp::tmp_for_absolute_index(GP, index);
        }
        Tmp::tmp_for_absolute_index(FP, index - gp_end)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct Tmp(i32);

impl std::fmt::Debug for Tmp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.is_set() {
            return write!(f, "<none>");
        }
        if self.is_reg() {
            return write!(f, "{:?}", self.reg());
        }
        if self.is_gp() {
            write!(f, "%tmp{}", self.gp_tmp_index())
        } else {
            write!(f, "%ftmp{}", self.fp_tmp_index())
        }
    }
}

impl From<Reg> for Tmp {
    fn from(reg: Reg) -> Self {
        Tmp::from_reg(reg)
    }
}

impl From<GPRReg> for Tmp {
    fn from(reg: GPRReg) -> Self {
        Tmp::from_reg(reg.into())
    }
}

impl From<FPRReg> for Tmp {
    fn from(reg: FPRReg) -> Self {
        Tmp::from_reg(reg.into())
    }
}

impl Tmp {
    pub const fn none() -> Tmp {
        Tmp(0)
    }

    pub fn from_reg(reg: Reg) -> Tmp {
        if !reg.is_set() {
            return Tmp(0);
        }
        if reg.is_gpr() {
            Tmp(Self::encode_gpr(reg.gpr()))
        } else {
            Tmp(Self::encode_fpr(reg.fpr()))
        }
    }

    pub fn gp_tmp_for_index(index: u32) -> Tmp {
        Tmp(Self::encode_gp_tmp(index))
    }

    pub fn fp_tmp_for_index(index: u32) -> Tmp {
        Tmp(Self::encode_fp_tmp(index))
    }

    pub fn tmp_for_index(bank: Bank, index: u32) -> Tmp {
        match bank {
            GP => Self::gp_tmp_for_index(index),
            FP => Self::fp_tmp_for_index(index),
        }
    }

    pub fn is_set(self) -> bool {
        self.0 != 0
    }

    pub fn is_gp(self) -> bool {
        self.0 > 0
    }

    pub fn is_fp(self) -> bool {
        self.0 < 0
    }

    pub fn bank(self) -> Bank {
        if self.is_fp() {
            FP
        } else {
            GP
        }
    }

    pub fn is_gpr(self) -> bool {
        self.is_gp() && self.0 <= Self::encode_gpr(last_register())
    }

    pub fn is_fpr(self) -> bool {
        self.is_fp() && self.0 >= Self::encode_fpr(last_fp_register())
    }

    pub fn is_reg(self) -> bool {
        self.is_gpr() || self.is_fpr()
    }

    pub fn gpr(self) -> GPRReg {
        debug_assert!(self.is_gpr(), "{self:?} is not a GPR");
        GPRReg(((self.0 - Self::encode_gpr(first_register())) + first_register().0 as i32) as u8)
    }

    pub fn fpr(self) -> FPRReg {
        debug_assert!(self.is_fpr(), "{self:?} is not an FPR");
        FPRReg(((Self::encode_fpr(first_fp_register()) - self.0) + first_fp_register().0 as i32) as u8)
    }

    pub fn reg(self) -> Reg {
        if self.is_gp() {
            self.gpr().into()
        } else {
            self.fpr().into()
        }
    }

    pub fn has_tmp_index(self) -> bool {
        !self.is_reg()
    }

    pub fn gp_tmp_index(self) -> u32 {
        debug_assert!(self.is_gp() && !self.is_gpr());
        (self.0 - (Self::encode_gpr(last_register()) + 1)) as u32
    }

    pub fn fp_tmp_index(self) -> u32 {
        debug_assert!(self.is_fp() && !self.is_fpr());
        ((Self::encode_fpr(last_fp_register()) - 1) - self.0) as u32
    }

    pub fn tmp_index_for_bank(self, bank: Bank) -> u32 {
        match bank {
            GP => self.gp_tmp_index(),
            FP => self.fp_tmp_index(),
        }
    }

    pub fn tmp_index(self) -> u32 {
        if self.is_gp() {
            self.gp_tmp_index()
        } else {
            self.fp_tmp_index()
        }
    }

    pub fn is_alive(self) -> bool {
        self.is_set()
    }

    pub fn internal_value(self) -> u32 {
        self.0 as u32
    }

    pub fn tmp_for_internal_value(value: u32) -> Tmp {
        Tmp(value as i32)
    }

    pub fn absolute_index(self) -> u32 {
        if self.is_gp() {
            self.0 as u32
        } else {
            (-self.0) as u32
        }
    }

    pub fn absolute_index_for_tmp_index(bank: Bank, index: u32) -> u32 {
        Self::tmp_for_index(bank, index).absolute_index()
    }

    pub fn last_machine_register_absolute_index(bank: Bank) -> u32 {
        match bank {
            GP => Tmp::from(last_register()).absolute_index(),
            FP => Tmp::from(last_fp_register()).absolute_index(),
        }
    }

    pub fn tmp_for_absolute_index(bank: Bank, index: u32) -> Tmp {
        match bank {
            GP => Tmp(index as i32),
            FP => Tmp(-(index as i32)),
        }
    }

    pub fn absolute_index_end(num_tmps: u32, bank: Bank) -> u32 {
        Self::absolute_index_for_tmp_index(bank, num_tmps)
    }

    fn encode_gp(index: u32) -> i32 {
        1 + index as i32
    }

    fn encode_fp(index: u32) -> i32 {
        -1 - index as i32
    }

    fn encode_gpr(gpr: GPRReg) -> i32 {
        Self::encode_gp((gpr.0 - first_register().0) as u32)
    }

    fn encode_fpr(fpr: FPRReg) -> i32 {
        Self::encode_fp((fpr.0 - first_fp_register().0) as u32)
    }

    fn encode_gp_tmp(index: u32) -> i32 {
        Self::encode_gpr(last_register()) + 1 + index as i32
    }

    fn encode_fp_tmp(index: u32) -> i32 {
        Self::encode_fpr(last_fp_register()) - 1 - index as i32
    }
}
