// Ported from JavaScriptCore jit/Reg.h, jit/RegisterSet.h, jit/GPRInfo.h, jit/FPRInfo.h and jit/RegisterAtOffsetList.h, BSD-2-Clause, Copyright Apple Inc. ARM64 register table from assembler/ARM64Registers.h, BSD-2-Clause, Copyright Metrological Group B.V. and Igalia S.L.

use crate::width::{conservative_width, Bank, Width, FP, GP};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct GPRReg(pub u8);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct FPRReg(pub u8);

pub mod x86 {
    use super::{FPRReg, GPRReg};
    pub const EAX: GPRReg = GPRReg(0);
    pub const ECX: GPRReg = GPRReg(1);
    pub const EDX: GPRReg = GPRReg(2);
    pub const EBX: GPRReg = GPRReg(3);
    pub const ESP: GPRReg = GPRReg(4);
    pub const EBP: GPRReg = GPRReg(5);
    pub const ESI: GPRReg = GPRReg(6);
    pub const EDI: GPRReg = GPRReg(7);
    pub const R8: GPRReg = GPRReg(8);
    pub const R9: GPRReg = GPRReg(9);
    pub const R10: GPRReg = GPRReg(10);
    pub const R11: GPRReg = GPRReg(11);
    pub const R12: GPRReg = GPRReg(12);
    pub const R13: GPRReg = GPRReg(13);
    pub const R14: GPRReg = GPRReg(14);
    pub const R15: GPRReg = GPRReg(15);
    pub const fn xmm(i: u8) -> FPRReg {
        FPRReg(i)
    }
}

pub mod arm64 {
    use super::{FPRReg, GPRReg};
    pub const fn x(i: u8) -> GPRReg {
        GPRReg(i)
    }
    pub const fn q(i: u8) -> FPRReg {
        FPRReg(i)
    }
    pub const IP0: GPRReg = GPRReg(16);
    pub const IP1: GPRReg = GPRReg(17);
    pub const X18: GPRReg = GPRReg(18);
    pub const FP: GPRReg = GPRReg(29);
    pub const LR: GPRReg = GPRReg(30);
    pub const SP: GPRReg = GPRReg(31);
    pub const ZR: GPRReg = GPRReg(0x3f);
    pub const DATA_TEMP_REGISTER: GPRReg = IP0;
    pub const MEMORY_TEMP_REGISTER: GPRReg = IP1;
    pub const FP_TEMP_REGISTER: FPRReg = FPRReg(31);
    pub const NUMBER_OF_GPRS: u8 = 32;
    pub const NUMBER_OF_FPRS: u8 = 32;
    pub const NAMES: [&str; 32] = [
        "x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9", "x10", "x11", "x12", "x13", "x14", "x15", "x16", "x17", "x18", "x19", "x20",
        "x21", "x22", "x23", "x24", "x25", "x26", "x27", "x28", "fp", "lr", "sp",
    ];
    pub const CALLEE_SAVE_GPRS: [GPRReg; 11] =
        [x(19), x(20), x(21), x(22), x(23), x(24), x(25), x(26), x(27), x(28), FP];
    pub const CALLEE_SAVE_FPRS: [FPRReg; 8] = [q(8), q(9), q(10), q(11), q(12), q(13), q(14), q(15)];
    pub const RESERVES_PLATFORM_REGISTER: bool = !cfg!(any(target_os = "linux", target_os = "freebsd"));
    pub const ARGUMENT_GPRS: &[GPRReg] = &[x(0), x(1), x(2), x(3), x(4), x(5), x(6), x(7)];
    pub const ARGUMENT_FPRS: &[FPRReg] = &[q(0), q(1), q(2), q(3), q(4), q(5), q(6), q(7)];
}

#[cfg(not(target_arch = "aarch64"))]
pub const NUMBER_OF_GPRS: u8 = 16;
#[cfg(not(target_arch = "aarch64"))]
pub const NUMBER_OF_FPRS: u8 = 16;
#[cfg(target_arch = "aarch64")]
pub const NUMBER_OF_GPRS: u8 = arm64::NUMBER_OF_GPRS;
#[cfg(target_arch = "aarch64")]
pub const NUMBER_OF_FPRS: u8 = arm64::NUMBER_OF_FPRS;

pub fn extended_offset_addr_register() -> GPRReg {
    if cfg!(target_arch = "aarch64") {
        return arm64::LR;
    }
    panic!("extendedOffsetAddrRegister is only available on ARM64 and RISCV64")
}

pub fn zero_register() -> GPRReg {
    if cfg!(target_arch = "aarch64") {
        return arm64::ZR;
    }
    panic!("ZeroReg is only valid on ARM64")
}

pub fn first_register() -> GPRReg {
    GPRReg(0)
}

pub fn last_register() -> GPRReg {
    GPRReg(NUMBER_OF_GPRS - 1)
}

pub fn first_fp_register() -> FPRReg {
    FPRReg(0)
}

pub fn last_fp_register() -> FPRReg {
    FPRReg(NUMBER_OF_FPRS - 1)
}

#[cfg(not(target_arch = "aarch64"))]
pub const FRAME_POINTER_REGISTER: GPRReg = x86::EBP;
#[cfg(not(target_arch = "aarch64"))]
pub const STACK_POINTER_REGISTER: GPRReg = x86::ESP;
#[cfg(target_arch = "aarch64")]
pub const FRAME_POINTER_REGISTER: GPRReg = arm64::FP;
#[cfg(target_arch = "aarch64")]
pub const STACK_POINTER_REGISTER: GPRReg = arm64::SP;
#[cfg(target_arch = "aarch64")]
pub const LINK_REGISTER: GPRReg = arm64::LR;

pub struct GPRInfo;

#[cfg(target_arch = "aarch64")]
impl GPRInfo {
    pub const RETURN_VALUE_GPR: GPRReg = arm64::x(0);
    pub const RETURN_VALUE_GPR2: GPRReg = arm64::x(1);
    pub const NON_PRESERVED_NON_ARGUMENT_GPR0: GPRReg = arm64::x(8);
    pub const NON_PRESERVED_NON_ARGUMENT_GPR1: GPRReg = arm64::x(9);
    pub const CALL_FRAME_REGISTER: GPRReg = arm64::FP;
    pub const ARGUMENT_GPRS: &'static [GPRReg] = arm64::ARGUMENT_GPRS;
}

#[cfg(target_arch = "aarch64")]
pub struct FPRInfo;

#[cfg(target_arch = "aarch64")]
impl FPRInfo {
    pub const RETURN_VALUE_FPR: FPRReg = arm64::q(0);
    pub const ARGUMENT_FPRS: &'static [FPRReg] = arm64::ARGUMENT_FPRS;
}

#[cfg(not(target_arch = "aarch64"))]
impl GPRInfo {
    pub const RETURN_VALUE_GPR: GPRReg = x86::EAX;
    pub const RETURN_VALUE_GPR2: GPRReg = x86::EDX;
    pub const NON_PRESERVED_NON_ARGUMENT_GPR0: GPRReg = x86::R10;
    pub const NON_PRESERVED_NON_ARGUMENT_GPR1: GPRReg = x86::EAX;
    pub const CALL_FRAME_REGISTER: GPRReg = x86::EBP;
    #[cfg(windows)]
    pub const ARGUMENT_GPRS: &'static [GPRReg] = &[x86::ECX, x86::EDX, x86::R8, x86::R9];
    #[cfg(not(windows))]
    pub const ARGUMENT_GPRS: &'static [GPRReg] = &[x86::EDI, x86::ESI, x86::EDX, x86::ECX, x86::R8, x86::R9];
}

#[cfg(not(target_arch = "aarch64"))]
pub struct FPRInfo;

#[cfg(not(target_arch = "aarch64"))]
impl FPRInfo {
    pub const RETURN_VALUE_FPR: FPRReg = FPRReg(0);
    #[cfg(windows)]
    pub const ARGUMENT_FPRS: &'static [FPRReg] = &[FPRReg(0), FPRReg(1), FPRReg(2), FPRReg(3)];
    #[cfg(not(windows))]
    pub const ARGUMENT_FPRS: &'static [FPRReg] =
        &[FPRReg(0), FPRReg(1), FPRReg(2), FPRReg(3), FPRReg(4), FPRReg(5), FPRReg(6), FPRReg(7)];
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reg(u8);

impl Default for Reg {
    fn default() -> Self {
        Reg(u8::MAX)
    }
}

impl std::fmt::Debug for Reg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.is_set() {
            write!(f, "<none>")
        } else if cfg!(target_arch = "aarch64") {
            if self.is_gpr() {
                write!(f, "%{}", arm64::NAMES[self.0 as usize])
            } else {
                write!(f, "%q{}", self.0 - NUMBER_OF_GPRS)
            }
        } else if self.is_gpr() {
            const NAMES: [&str; 16] =
                ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];
            write!(f, "%{}", NAMES[self.0 as usize])
        } else {
            write!(f, "%xmm{}", self.0 - NUMBER_OF_GPRS)
        }
    }
}

impl From<GPRReg> for Reg {
    fn from(r: GPRReg) -> Self {
        Reg(r.0)
    }
}

impl From<FPRReg> for Reg {
    fn from(r: FPRReg) -> Self {
        Reg(r.0 + NUMBER_OF_GPRS)
    }
}

impl Reg {
    pub const fn invalid() -> Reg {
        Reg(u8::MAX)
    }

    pub fn from_index(index: u32) -> Reg {
        Reg(index as u8)
    }

    pub fn first() -> Reg {
        Reg(0)
    }

    pub fn last() -> Reg {
        Reg(NUMBER_OF_GPRS + NUMBER_OF_FPRS - 1)
    }

    pub fn max_index() -> u32 {
        (NUMBER_OF_GPRS + NUMBER_OF_FPRS - 1) as u32
    }

    pub fn is_set(self) -> bool {
        self.0 != u8::MAX
    }

    pub fn index(self) -> u32 {
        self.0 as u32
    }

    pub fn is_gpr(self) -> bool {
        self.0 < NUMBER_OF_GPRS
    }

    pub fn is_fpr(self) -> bool {
        self.is_set() && self.0 >= NUMBER_OF_GPRS
    }

    pub fn gpr(self) -> GPRReg {
        debug_assert!(self.is_gpr());
        GPRReg(self.0)
    }

    pub fn fpr(self) -> FPRReg {
        debug_assert!(self.is_fpr());
        FPRReg(self.0 - NUMBER_OF_GPRS)
    }

    pub fn bank(self) -> Bank {
        if self.is_gpr() {
            GP
        } else {
            FP
        }
    }

    pub fn next(self) -> Reg {
        Reg(self.0 + 1)
    }
}

pub fn conservative_width_for_reg(reg: Reg) -> Width {
    conservative_width(reg.bank())
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RegisterSet {
    bits: u64,
    upper: u64,
}

pub const IGNORE_VECTORS: Width = Width::W64;

impl std::fmt::Debug for RegisterSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut list = f.debug_list();
        self.for_each(|r| {
            list.entry(&r);
        });
        list.finish()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PreservedWidth {
    PreservesNothing,
    Preserves64,
}

impl RegisterSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_regs(regs: &[Reg]) -> Self {
        let mut s = Self::default();
        for &r in regs {
            s.add(r, conservative_width_for_reg(r));
        }
        s
    }

    pub fn all_gprs() -> Self {
        let mut s = Self::default();
        for i in 0..NUMBER_OF_GPRS {
            s.add(Reg(i), Width::W64);
        }
        s
    }

    pub fn all_fprs() -> Self {
        let mut s = Self::default();
        for i in 0..NUMBER_OF_FPRS {
            s.add(Reg(NUMBER_OF_GPRS + i), Width::W128);
        }
        s
    }

    pub fn all_registers() -> Self {
        let mut s = Self::all_gprs();
        s.merge(&Self::all_fprs());
        s
    }

    pub fn all_scalar_registers() -> Self {
        let mut s = Self::all_gprs();
        for i in 0..NUMBER_OF_FPRS {
            s.add(Reg(NUMBER_OF_GPRS + i), Width::W64);
        }
        s
    }

    pub fn stack_registers() -> Self {
        Self::from_regs(&[STACK_POINTER_REGISTER.into(), FRAME_POINTER_REGISTER.into()])
    }

    pub fn reserved_hardware_registers() -> Self {
        let mut s = Self::default();
        if cfg!(target_arch = "aarch64") {
            s.add(arm64::LR.into(), IGNORE_VECTORS);
            if arm64::RESERVES_PLATFORM_REGISTER {
                s.add(arm64::X18.into(), IGNORE_VECTORS);
            }
        }
        s
    }

    pub fn macro_clobbered_gprs() -> Self {
        if cfg!(target_arch = "aarch64") {
            return Self::from_regs(&[arm64::DATA_TEMP_REGISTER.into(), arm64::MEMORY_TEMP_REGISTER.into()]);
        }
        Self::from_regs(&[x86::R11.into()])
    }

    pub fn callee_save_registers() -> Self {
        let mut s = Self::default();
        if cfg!(target_arch = "aarch64") {
            for r in arm64::CALLEE_SAVE_GPRS {
                s.add(r.into(), IGNORE_VECTORS);
            }
            for r in arm64::CALLEE_SAVE_FPRS {
                s.add(r.into(), Width::W64);
            }
            return s;
        }
        for r in [x86::EBX, x86::EBP, x86::R12, x86::R13, x86::R14, x86::R15] {
            s.add(r.into(), Width::W64);
        }
        #[cfg(windows)]
        {
            s.add(x86::ESI.into(), Width::W64);
            s.add(x86::EDI.into(), Width::W64);
            for i in 6..16 {
                s.add(FPRReg(i).into(), Width::W64);
            }
        }
        s
    }

    pub fn vm_callee_save_registers() -> Self {
        Self::callee_save_registers()
    }

    pub fn argument_gprs() -> Self {
        let mut s = Self::default();
        for &r in GPRInfo::ARGUMENT_GPRS {
            s.add(r.into(), Width::W64);
        }
        s
    }

    pub fn registers_to_save_for_c_call(of: RegisterSet) -> Self {
        let mut s = of;
        let callee = Self::callee_save_registers();
        callee.for_each(|r| s.remove(r));
        s
    }

    pub fn add(&mut self, reg: Reg, width: Width) {
        debug_assert!(reg.is_set());
        self.bits |= 1u64 << reg.index();
        if width > Width::W64 {
            self.upper |= 1u64 << reg.index();
        }
    }

    pub fn add_reg(&mut self, reg: Reg) {
        self.add(reg, conservative_width_for_reg(reg));
    }

    pub fn remove(&mut self, reg: Reg) {
        self.bits &= !(1u64 << reg.index());
        self.upper &= !(1u64 << reg.index());
    }

    pub fn contains(&self, reg: Reg, width: Width) -> bool {
        if !reg.is_set() {
            return false;
        }
        let bit = 1u64 << reg.index();
        if self.bits & bit == 0 {
            return false;
        }
        width <= Width::W64 || self.upper & bit != 0
    }

    pub fn includes_lower(&self, reg: Reg) -> bool {
        self.contains(reg, IGNORE_VECTORS)
    }

    pub fn merge(&mut self, other: &RegisterSet) {
        self.bits |= other.bits;
        self.upper |= other.upper;
    }

    pub fn exclude(&mut self, other: &RegisterSet) {
        self.bits &= !other.bits;
        self.upper &= !other.upper;
    }

    pub fn filter(&mut self, other: &RegisterSet) {
        self.bits &= other.bits;
        self.upper &= other.upper;
    }

    pub fn normalize_widths(mut self) -> Self {
        self.bits |= self.upper;
        self
    }

    pub fn include_whole_register_width(mut self) -> Self {
        self.upper = self.bits & !((1u64 << NUMBER_OF_GPRS) - 1);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.bits == 0
    }

    pub fn number_of_set_registers(&self) -> u32 {
        self.bits.count_ones()
    }

    pub fn number_of_set_gprs(&self) -> u32 {
        (self.bits & ((1u64 << NUMBER_OF_GPRS) - 1)).count_ones()
    }

    pub fn number_of_set_fprs(&self) -> u32 {
        (self.bits >> NUMBER_OF_GPRS).count_ones()
    }

    pub fn for_each(&self, mut f: impl FnMut(Reg)) {
        let mut b = self.bits;
        while b != 0 {
            let i = b.trailing_zeros();
            f(Reg(i as u8));
            b &= b - 1;
        }
    }

    pub fn for_each_with_width(&self, mut f: impl FnMut(Reg, Width)) {
        self.for_each(|r| {
            let w = if r.is_fpr() && self.upper & (1u64 << r.index()) != 0 { Width::W128 } else { Width::W64 };
            f(r, w)
        });
    }

    pub fn for_each_with_width_and_preserved(&self, mut f: impl FnMut(Reg, Width, PreservedWidth)) {
        self.for_each_with_width(|r, w| f(r, w, PreservedWidth::PreservesNothing));
    }

    pub fn to_vec(&self) -> Vec<Reg> {
        let mut v = Vec::new();
        self.for_each(|r| v.push(r));
        v
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RegisterAtOffset {
    reg: Reg,
    offset: isize,
    width: Width,
}

impl RegisterAtOffset {
    pub fn new(reg: Reg, offset: isize, width: Width) -> Self {
        RegisterAtOffset { reg, offset, width }
    }

    pub fn reg(&self) -> Reg {
        self.reg
    }

    pub fn offset(&self) -> isize {
        self.offset
    }

    pub fn width(&self) -> Width {
        self.width
    }
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct RegisterAtOffsetList {
    registers: Vec<RegisterAtOffset>,
}

impl RegisterAtOffsetList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_set_below(set: &RegisterSet) -> Self {
        let mut list = Self::default();
        let mut offset = 0isize;
        set.for_each_with_width(|r, w| {
            let w = if r.is_gpr() { Width::W64 } else { w.min(Width::W64) };
            offset -= crate::width::bytes_for_width(w) as isize;
            list.registers.push(RegisterAtOffset::new(r, offset, w));
        });
        list
    }

    pub fn append(&mut self, r: RegisterAtOffset) {
        self.registers.push(r);
    }

    pub fn register_count(&self) -> usize {
        self.registers.len()
    }

    pub fn size_of_area_in_bytes(&self) -> usize {
        self.registers.iter().map(|r| crate::width::bytes_for_width(r.width) as usize).sum::<usize>()
    }

    pub fn adjust_offsets(&mut self, by: isize) {
        for r in &mut self.registers {
            r.offset += by;
        }
    }

    pub fn iter(&self) -> std::slice::Iter<'_, RegisterAtOffset> {
        self.registers.iter()
    }

    pub fn find(&self, reg: Reg) -> Option<&RegisterAtOffset> {
        self.registers.iter().find(|r| r.reg == reg)
    }
}
