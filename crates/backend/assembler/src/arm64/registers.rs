// Ported from JavaScriptCore assembler/ARM64Registers.h, BSD-2-Clause, Copyright Apple Inc.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum RegisterID {
    X0 = 0,
    X1,
    X2,
    X3,
    X4,
    X5,
    X6,
    X7,
    X8,
    X9,
    X10,
    X11,
    X12,
    X13,
    X14,
    X15,
    X16,
    X17,
    X18,
    X19,
    X20,
    X21,
    X22,
    X23,
    X24,
    X25,
    X26,
    X27,
    X28,
    Fp,
    Lr,
    Sp,
    Zr = 0x3f,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum FPRegisterID {
    Q0 = 0,
    Q1,
    Q2,
    Q3,
    Q4,
    Q5,
    Q6,
    Q7,
    Q8,
    Q9,
    Q10,
    Q11,
    Q12,
    Q13,
    Q14,
    Q15,
    Q16,
    Q17,
    Q18,
    Q19,
    Q20,
    Q21,
    Q22,
    Q23,
    Q24,
    Q25,
    Q26,
    Q27,
    Q28,
    Q29,
    Q30,
    Q31,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SPRegisterID {
    Pc,
    Nzcv,
    Fpsr,
}

pub const GPR_NAMES: [&str; 32] = [
    "x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9", "x10", "x11", "x12", "x13", "x14", "x15", "x16", "x17", "x18",
    "x19", "x20", "x21", "x22", "x23", "x24", "x25", "x26", "x27", "x28", "fp", "lr", "sp",
];

pub const FPR_NAMES: [&str; 32] = [
    "q0", "q1", "q2", "q3", "q4", "q5", "q6", "q7", "q8", "q9", "q10", "q11", "q12", "q13", "q14", "q15", "q16", "q17", "q18",
    "q19", "q20", "q21", "q22", "q23", "q24", "q25", "q26", "q27", "q28", "q29", "q30", "q31",
];

#[allow(non_upper_case_globals)]
impl RegisterID {
    pub const Ip0: RegisterID = RegisterID::X16;
    pub const Ip1: RegisterID = RegisterID::X17;
    pub const X29: RegisterID = RegisterID::Fp;
    pub const X30: RegisterID = RegisterID::Lr;

    pub const ALL: [RegisterID; 32] = [
        RegisterID::X0,
        RegisterID::X1,
        RegisterID::X2,
        RegisterID::X3,
        RegisterID::X4,
        RegisterID::X5,
        RegisterID::X6,
        RegisterID::X7,
        RegisterID::X8,
        RegisterID::X9,
        RegisterID::X10,
        RegisterID::X11,
        RegisterID::X12,
        RegisterID::X13,
        RegisterID::X14,
        RegisterID::X15,
        RegisterID::X16,
        RegisterID::X17,
        RegisterID::X18,
        RegisterID::X19,
        RegisterID::X20,
        RegisterID::X21,
        RegisterID::X22,
        RegisterID::X23,
        RegisterID::X24,
        RegisterID::X25,
        RegisterID::X26,
        RegisterID::X27,
        RegisterID::X28,
        RegisterID::Fp,
        RegisterID::Lr,
        RegisterID::Sp,
    ];

    pub const fn from_index(i: u8) -> RegisterID {
        if i == 0x3f {
            return RegisterID::Zr;
        }
        Self::ALL[(i & 31) as usize]
    }

    pub const fn index(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        if self as u8 == 0x3f {
            return "zr";
        }
        GPR_NAMES[self as usize]
    }
}

impl FPRegisterID {
    pub const fn from_index(i: u8) -> FPRegisterID {
        unsafe { std::mem::transmute(i & 31) }
    }

    pub const fn index(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        FPR_NAMES[self as usize]
    }
}

pub const FIRST_REGISTER: RegisterID = RegisterID::X0;
pub const LAST_REGISTER: RegisterID = RegisterID::Sp;
pub const NUMBER_OF_REGISTERS: u32 = 32;
pub const FIRST_FP_REGISTER: FPRegisterID = FPRegisterID::Q0;
pub const LAST_FP_REGISTER: FPRegisterID = FPRegisterID::Q31;
pub const NUMBER_OF_FP_REGISTERS: u32 = 32;
pub const FIRST_SP_REGISTER: SPRegisterID = SPRegisterID::Pc;
pub const LAST_SP_REGISTER: SPRegisterID = SPRegisterID::Fpsr;
pub const NUMBER_OF_SP_REGISTERS: u32 = 3;

pub const fn is_callee_save_gpr(r: RegisterID) -> bool {
    let i = r as u8;
    i >= 19 && i <= 29
}

pub const fn is_callee_save_fpr(r: FPRegisterID) -> bool {
    let i = r as u8;
    i >= 8 && i <= 15
}

pub const fn is_special_gpr(r: RegisterID, linux: bool) -> bool {
    match r {
        RegisterID::Lr => true,
        RegisterID::X18 => !linux,
        _ => false,
    }
}
