// Ported from JavaScriptCore jit/Reg.h, jit/RegisterSet.h and jit/RegisterSet.cpp, BSD-2-Clause, Copyright Apple Inc.

#[cfg(not(target_arch = "aarch64"))]
mod host {
    pub use crate::x86::registers::{RegisterID as GPRReg, XMMRegisterID as FPRReg};
    pub const NUMBER_OF_GPRS: u8 = 16;
    pub const NUMBER_OF_FPRS: u8 = 16;

    pub fn gpr(i: u8) -> GPRReg {
        GPRReg::from_index(i)
    }

    pub fn fpr(i: u8) -> FPRReg {
        FPRReg::from_index(i)
    }
}

#[cfg(target_arch = "aarch64")]
mod host {
    pub use crate::arm64::registers::{FPRegisterID as FPRReg, RegisterID as GPRReg};
    pub const NUMBER_OF_GPRS: u8 = 32;
    pub const NUMBER_OF_FPRS: u8 = 32;

    pub fn gpr(i: u8) -> GPRReg {
        GPRReg::from_index(i)
    }

    pub fn fpr(i: u8) -> FPRReg {
        FPRReg::from_index(i)
    }
}

pub use host::{FPRReg, GPRReg, NUMBER_OF_FPRS, NUMBER_OF_GPRS};

pub const INVALID_GPR_REG: Option<GPRReg> = None;
pub const INVALID_FPR_REG: Option<FPRReg> = None;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reg(u8);

impl Reg {
    pub const INVALID_INDEX: u8 = u8::MAX;

    pub const fn invalid() -> Reg {
        Reg(Self::INVALID_INDEX)
    }

    pub const fn from_index(index: u8) -> Reg {
        Reg(index)
    }

    pub fn from_gpr(r: GPRReg) -> Reg {
        Reg(r as u8)
    }

    pub fn from_fpr(r: FPRReg) -> Reg {
        Reg(NUMBER_OF_GPRS + r as u8)
    }

    pub const fn first() -> Reg {
        Reg(0)
    }

    pub const fn last() -> Reg {
        Reg(NUMBER_OF_GPRS + NUMBER_OF_FPRS - 1)
    }

    pub const fn max_index() -> u8 {
        NUMBER_OF_GPRS + NUMBER_OF_FPRS - 1
    }

    pub fn next(self) -> Reg {
        Reg(self.0 + 1)
    }

    pub const fn index(self) -> u8 {
        self.0
    }

    pub const fn is_set(self) -> bool {
        self.0 != Self::INVALID_INDEX
    }

    pub const fn is_gpr(self) -> bool {
        self.0 < NUMBER_OF_GPRS
    }

    pub const fn is_fpr(self) -> bool {
        self.0 >= NUMBER_OF_GPRS && self.0 < NUMBER_OF_GPRS + NUMBER_OF_FPRS
    }

    pub fn gpr(self) -> GPRReg {
        debug_assert!(self.is_gpr());
        host::gpr(self.0)
    }

    pub fn fpr(self) -> FPRReg {
        debug_assert!(self.is_fpr());
        host::fpr(self.0 - NUMBER_OF_GPRS)
    }
}

impl From<GPRReg> for Reg {
    fn from(r: GPRReg) -> Reg {
        Reg::from_gpr(r)
    }
}

impl From<FPRReg> for Reg {
    fn from(r: FPRReg) -> Reg {
        Reg::from_fpr(r)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Width {
    Width8,
    Width16,
    Width32,
    Width64,
    Width128,
}

pub const CONSERVATIVE_WIDTH: Width = Width::Width128;
pub const CONSERVATIVE_WIDTH_WITHOUT_VECTORS: Width = Width::Width64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RegisterSet {
    bits: u64,
    upper_bits: u64,
}

impl RegisterSet {
    pub const fn new() -> Self {
        RegisterSet { bits: 0, upper_bits: 0 }
    }

    pub fn from_regs(regs: &[Reg]) -> Self {
        let mut s = RegisterSet::new();
        for &r in regs {
            s.add(r, CONSERVATIVE_WIDTH_WITHOUT_VECTORS);
        }
        s
    }

    pub fn add(&mut self, reg: Reg, width: Width) -> &mut Self {
        debug_assert!(reg.is_set());
        self.bits |= 1u64 << reg.index();
        if width > Width::Width64 {
            self.upper_bits |= 1u64 << reg.index();
        }
        self
    }

    pub fn add_gpr(&mut self, reg: GPRReg) -> &mut Self {
        self.add(Reg::from_gpr(reg), Width::Width64)
    }

    pub fn add_fpr(&mut self, reg: FPRReg, width: Width) -> &mut Self {
        self.add(Reg::from_fpr(reg), width)
    }

    pub fn remove(&mut self, reg: Reg) -> &mut Self {
        self.bits &= !(1u64 << reg.index());
        self.upper_bits &= !(1u64 << reg.index());
        self
    }

    pub fn contains(&self, reg: Reg, width: Width) -> bool {
        if width <= Width::Width64 {
            self.bits & (1u64 << reg.index()) != 0
        } else {
            self.upper_bits & (1u64 << reg.index()) != 0
        }
    }

    pub fn includes_register(&self, reg: Reg) -> bool {
        self.bits & (1u64 << reg.index()) != 0
    }

    pub fn merge(&mut self, other: &RegisterSet) -> &mut Self {
        self.bits |= other.bits;
        self.upper_bits |= other.upper_bits;
        self
    }

    pub fn filter(&mut self, other: &RegisterSet) -> &mut Self {
        self.bits &= other.bits;
        self.upper_bits &= other.upper_bits;
        self
    }

    pub fn exclude(&mut self, other: &RegisterSet) -> &mut Self {
        self.bits &= !other.bits;
        self.upper_bits &= !other.upper_bits;
        self
    }

    pub fn subsumes(&self, other: &RegisterSet) -> bool {
        other.bits & !self.bits == 0 && other.upper_bits & !self.upper_bits == 0
    }

    pub fn is_empty(&self) -> bool {
        self.bits == 0
    }

    pub fn number_of_set_registers(&self) -> u32 {
        self.bits.count_ones()
    }

    pub fn number_of_set_gprs(&self) -> u32 {
        (self.bits & Self::gpr_mask()).count_ones()
    }

    pub fn number_of_set_fprs(&self) -> u32 {
        (self.bits & !Self::gpr_mask()).count_ones()
    }

    fn gpr_mask() -> u64 {
        (1u64 << NUMBER_OF_GPRS) - 1
    }

    pub fn iter(&self) -> impl Iterator<Item = Reg> + '_ {
        let bits = self.bits;
        (0..=Reg::max_index()).filter(move |i| bits & (1u64 << i) != 0).map(Reg::from_index)
    }

    pub fn for_each<F: FnMut(Reg)>(&self, mut f: F) {
        for r in self.iter() {
            f(r);
        }
    }

    pub fn all_gprs() -> Self {
        RegisterSet { bits: Self::gpr_mask(), upper_bits: 0 }
    }

    pub fn all_fprs() -> Self {
        let mask = ((1u64 << NUMBER_OF_FPRS) - 1) << NUMBER_OF_GPRS;
        RegisterSet { bits: mask, upper_bits: mask }
    }

    pub fn all_registers() -> Self {
        let mut s = Self::all_gprs();
        s.merge(&Self::all_fprs());
        s
    }

    pub fn stack_registers() -> Self {
        let mut s = RegisterSet::new();
        for r in host_abi::STACK_REGISTERS {
            s.add_gpr(*r);
        }
        s
    }

    pub fn reserved_hardware_registers() -> Self {
        let mut s = RegisterSet::new();
        for r in host_abi::RESERVED_REGISTERS {
            s.add_gpr(*r);
        }
        s
    }

    pub fn macro_scratch_registers() -> Self {
        let mut s = RegisterSet::new();
        for r in host_abi::MACRO_SCRATCH_REGISTERS {
            s.add_gpr(*r);
        }
        s
    }

    pub fn callee_save_registers() -> Self {
        let mut s = RegisterSet::new();
        for r in host_abi::CALLEE_SAVE_GPRS {
            s.add_gpr(*r);
        }
        for r in host_abi::CALLEE_SAVE_FPRS {
            s.add_fpr(*r, Width::Width64);
        }
        s
    }

    pub fn volatile_registers_for_c_call() -> Self {
        let mut s = Self::all_registers();
        s.exclude(&Self::callee_save_registers());
        s.exclude(&Self::stack_registers());
        s.exclude(&Self::reserved_hardware_registers());
        s
    }

    pub fn registers_to_save_for_c_call(live: &RegisterSet) -> Self {
        let mut s = *live;
        s.filter(&Self::volatile_registers_for_c_call());
        s
    }

    pub fn argument_gprs() -> &'static [GPRReg] {
        host_abi::ARGUMENT_GPRS
    }

    pub fn argument_fprs() -> &'static [FPRReg] {
        host_abi::ARGUMENT_FPRS
    }

    pub fn return_value_gpr() -> GPRReg {
        host_abi::RETURN_VALUE_GPR
    }

    pub fn return_value_fpr() -> FPRReg {
        host_abi::RETURN_VALUE_FPR
    }
}

#[cfg(not(target_arch = "aarch64"))]
pub mod host_abi {
    use crate::x86::registers::{RegisterID as G, XMMRegisterID as F};

    pub const STACK_REGISTERS: &[G] = &[G::Esp, G::Ebp];
    pub const RESERVED_REGISTERS: &[G] = &[];
    pub const MACRO_SCRATCH_REGISTERS: &[G] = &[G::R11];
    pub const RETURN_VALUE_GPR: G = G::Eax;
    pub const RETURN_VALUE_GPR2: G = G::Edx;
    pub const RETURN_VALUE_FPR: F = F::Xmm0;

    #[cfg(windows)]
    pub const CALLEE_SAVE_GPRS: &[G] = &[G::Ebx, G::Esi, G::Edi, G::R12, G::R13, G::R14, G::R15];
    #[cfg(windows)]
    pub const CALLEE_SAVE_FPRS: &[F] =
        &[F::Xmm6, F::Xmm7, F::Xmm8, F::Xmm9, F::Xmm10, F::Xmm11, F::Xmm12, F::Xmm13, F::Xmm14, F::Xmm15];
    #[cfg(windows)]
    pub const ARGUMENT_GPRS: &[G] = &[G::Ecx, G::Edx, G::R8, G::R9];
    #[cfg(windows)]
    pub const ARGUMENT_FPRS: &[F] = &[F::Xmm0, F::Xmm1, F::Xmm2, F::Xmm3];

    #[cfg(not(windows))]
    pub const CALLEE_SAVE_GPRS: &[G] = &[G::Ebx, G::R12, G::R13, G::R14, G::R15];
    #[cfg(not(windows))]
    pub const CALLEE_SAVE_FPRS: &[F] = &[];
    #[cfg(not(windows))]
    pub const ARGUMENT_GPRS: &[G] = &[G::Edi, G::Esi, G::Edx, G::Ecx, G::R8, G::R9];
    #[cfg(not(windows))]
    pub const ARGUMENT_FPRS: &[F] = &[F::Xmm0, F::Xmm1, F::Xmm2, F::Xmm3, F::Xmm4, F::Xmm5, F::Xmm6, F::Xmm7];
}

#[cfg(target_arch = "aarch64")]
pub mod host_abi {
    use crate::arm64::registers::{FPRegisterID as F, RegisterID as G};

    pub const STACK_REGISTERS: &[G] = &[G::Sp, G::Fp, G::Lr];
    #[cfg(target_os = "macos")]
    pub const RESERVED_REGISTERS: &[G] = &[G::X18];
    #[cfg(not(target_os = "macos"))]
    pub const RESERVED_REGISTERS: &[G] = &[G::X18];
    pub const MACRO_SCRATCH_REGISTERS: &[G] = &[G::X16, G::X17];
    pub const RETURN_VALUE_GPR: G = G::X0;
    pub const RETURN_VALUE_GPR2: G = G::X1;
    pub const RETURN_VALUE_FPR: F = F::Q0;
    pub const CALLEE_SAVE_GPRS: &[G] = &[G::X19, G::X20, G::X21, G::X22, G::X23, G::X24, G::X25, G::X26, G::X27, G::X28];
    pub const CALLEE_SAVE_FPRS: &[F] = &[F::Q8, F::Q9, F::Q10, F::Q11, F::Q12, F::Q13, F::Q14, F::Q15];
    pub const ARGUMENT_GPRS: &[G] = &[G::X0, G::X1, G::X2, G::X3, G::X4, G::X5, G::X6, G::X7];
    pub const ARGUMENT_FPRS: &[F] = &[F::Q0, F::Q1, F::Q2, F::Q3, F::Q4, F::Q5, F::Q6, F::Q7];
}
