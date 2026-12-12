// Ported from JavaScriptCore assembler/X86_64Registers.h, BSD-2-Clause, Copyright Apple Inc.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum RegisterID {
    Eax = 0,
    Ecx,
    Edx,
    Ebx,
    Esp,
    Ebp,
    Esi,
    Edi,
    R8,
    R9,
    R10,
    R11,
    R12,
    R13,
    R14,
    R15,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum XMMRegisterID {
    Xmm0 = 0,
    Xmm1,
    Xmm2,
    Xmm3,
    Xmm4,
    Xmm5,
    Xmm6,
    Xmm7,
    Xmm8,
    Xmm9,
    Xmm10,
    Xmm11,
    Xmm12,
    Xmm13,
    Xmm14,
    Xmm15,
}

pub type FPRegisterID = XMMRegisterID;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SPRegisterID {
    Eip,
    Eflags,
}

pub const GPR_NAMES: [&str; 16] =
    ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];

pub const FPR_NAMES: [&str; 16] = [
    "xmm0", "xmm1", "xmm2", "xmm3", "xmm4", "xmm5", "xmm6", "xmm7", "xmm8", "xmm9", "xmm10", "xmm11", "xmm12", "xmm13",
    "xmm14", "xmm15",
];

impl RegisterID {
    pub const ALL: [RegisterID; 16] = [
        RegisterID::Eax,
        RegisterID::Ecx,
        RegisterID::Edx,
        RegisterID::Ebx,
        RegisterID::Esp,
        RegisterID::Ebp,
        RegisterID::Esi,
        RegisterID::Edi,
        RegisterID::R8,
        RegisterID::R9,
        RegisterID::R10,
        RegisterID::R11,
        RegisterID::R12,
        RegisterID::R13,
        RegisterID::R14,
        RegisterID::R15,
    ];

    pub const fn from_index(i: u8) -> RegisterID {
        Self::ALL[(i & 15) as usize]
    }

    pub const fn index(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        GPR_NAMES[self as usize]
    }
}

impl XMMRegisterID {
    pub const fn from_index(i: u8) -> XMMRegisterID {
        unsafe { std::mem::transmute(i & 15) }
    }

    pub const fn index(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        FPR_NAMES[self as usize]
    }
}

pub const FIRST_REGISTER: RegisterID = RegisterID::Eax;
pub const LAST_REGISTER: RegisterID = RegisterID::R15;
pub const NUMBER_OF_REGISTERS: u32 = 16;
pub const FIRST_FP_REGISTER: XMMRegisterID = XMMRegisterID::Xmm0;
pub const LAST_FP_REGISTER: XMMRegisterID = XMMRegisterID::Xmm15;
pub const NUMBER_OF_FP_REGISTERS: u32 = 16;

pub const fn is_callee_save_gpr(r: RegisterID, windows_abi: bool) -> bool {
    match r {
        RegisterID::Ebx | RegisterID::Ebp | RegisterID::R12 | RegisterID::R13 | RegisterID::R14 | RegisterID::R15 => true,
        RegisterID::Esi | RegisterID::Edi => windows_abi,
        _ => false,
    }
}

pub const fn is_callee_save_fpr(r: XMMRegisterID, windows_abi: bool) -> bool {
    windows_abi && (r as u8) >= 6
}
