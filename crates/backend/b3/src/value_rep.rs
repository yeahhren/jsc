// Ported from JavaScriptCore b3/B3ValueRep.h, B3ValueRep.cpp, jit/Reg.h, jit/RegisterSet.h, BSD-2-Clause, Copyright Apple Inc.

use crate::types::{Bank, Width};
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Reg(u8);

pub const NUMBER_OF_GPRS: u8 = 32;
pub const NUMBER_OF_FPRS: u8 = 32;

impl Reg {
    pub const fn gpr(index: u8) -> Reg {
        Reg(index)
    }
    pub const fn fpr(index: u8) -> Reg {
        Reg(NUMBER_OF_GPRS + index)
    }
    pub const fn from_index(index: u8) -> Reg {
        Reg(index)
    }
    pub fn index(self) -> u8 {
        self.0
    }
    pub fn is_gpr(self) -> bool {
        self.0 < NUMBER_OF_GPRS
    }
    pub fn is_fpr(self) -> bool {
        !self.is_gpr()
    }
    pub fn gpr_index(self) -> u8 {
        self.0
    }
    pub fn fpr_index(self) -> u8 {
        self.0 - NUMBER_OF_GPRS
    }
    pub fn bank(self) -> Bank {
        if self.is_gpr() { Bank::GP } else { Bank::FP }
    }
    pub fn to_air(self) -> overture_air::reg::Reg {
        if self.is_gpr() {
            overture_air::reg::GPRReg(self.gpr_index()).into()
        } else {
            overture_air::reg::FPRReg(self.fpr_index()).into()
        }
    }
    pub fn from_air(reg: overture_air::reg::Reg) -> Reg {
        if reg.is_gpr() { Reg::gpr(reg.gpr().0) } else { Reg::fpr(reg.fpr().0) }
    }
}

impl fmt::Display for Reg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_gpr() { write!(f, "r{}", self.gpr_index()) } else { write!(f, "f{}", self.fpr_index()) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct RegisterSet {
    bits: u64,
    upper_half: u64,
}

impl RegisterSet {
    pub fn new() -> RegisterSet {
        RegisterSet::default()
    }
    pub fn add(&mut self, reg: Reg, width: Width) {
        self.bits |= 1 << reg.index();
        if width == Width::W128 {
            self.upper_half |= 1 << reg.index();
        }
    }
    pub fn remove(&mut self, reg: Reg) {
        self.bits &= !(1 << reg.index());
        self.upper_half &= !(1 << reg.index());
    }
    pub fn contains(&self, reg: Reg) -> bool {
        self.bits & (1 << reg.index()) != 0
    }
    pub fn includes_upper_half(&self, reg: Reg) -> bool {
        self.upper_half & (1 << reg.index()) != 0
    }
    pub fn merge(&mut self, other: &RegisterSet) {
        self.bits |= other.bits;
        self.upper_half |= other.upper_half;
    }
    pub fn is_empty(&self) -> bool {
        self.bits == 0
    }
    pub fn len(&self) -> usize {
        self.bits.count_ones() as usize
    }
    pub fn iter(&self) -> impl Iterator<Item = Reg> + '_ {
        (0..64u8).filter(move |i| self.bits & (1 << i) != 0).map(Reg)
    }
    pub fn to_air(&self) -> overture_air::reg::RegisterSet {
        let mut result = overture_air::reg::RegisterSet::new();
        for reg in self.iter() {
            let width = if self.includes_upper_half(reg) { overture_air::width::Width::W128 } else { overture_air::width::Width::W64 };
            result.add(reg.to_air(), width);
        }
        result
    }
    pub fn from_air(set: &overture_air::reg::RegisterSet) -> RegisterSet {
        let mut result = RegisterSet::new();
        set.for_each_with_width(|reg, width| {
            result.add(Reg::from_air(reg), if width == overture_air::width::Width::W128 { Width::W128 } else { Width::W64 });
        });
        result
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ValueRepKind {
    WarmAny,
    ColdAny,
    LateColdAny,
    SomeRegister,
    SomeRegisterWithClobber,
    SomeEarlyRegister,
    SomeLateRegister,
    Register,
    LateRegister,
    Stack,
    StackArgument,
    Constant,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ValueRep {
    kind: ValueRepKind,
    reg: Option<Reg>,
    value: i64,
}

impl Default for ValueRep {
    fn default() -> ValueRep {
        ValueRep::new(ValueRepKind::WarmAny)
    }
}

impl ValueRep {
    pub fn new(kind: ValueRepKind) -> ValueRep {
        debug_assert!(!matches!(kind, ValueRepKind::Register | ValueRepKind::LateRegister | ValueRepKind::Stack | ValueRepKind::StackArgument | ValueRepKind::Constant));
        ValueRep { kind, reg: None, value: 0 }
    }
    pub fn reg(reg: Reg) -> ValueRep {
        ValueRep { kind: ValueRepKind::Register, reg: Some(reg), value: 0 }
    }
    pub fn late_reg(reg: Reg) -> ValueRep {
        ValueRep { kind: ValueRepKind::LateRegister, reg: Some(reg), value: 0 }
    }
    pub fn stack(offset_from_fp: i64) -> ValueRep {
        ValueRep { kind: ValueRepKind::Stack, reg: None, value: offset_from_fp }
    }
    pub fn stack_argument(offset_from_sp: i64) -> ValueRep {
        ValueRep { kind: ValueRepKind::StackArgument, reg: None, value: offset_from_sp }
    }
    pub fn constant(value: i64) -> ValueRep {
        ValueRep { kind: ValueRepKind::Constant, reg: None, value }
    }
    pub fn constant_double(value: f64) -> ValueRep {
        ValueRep::constant(value.to_bits() as i64)
    }
    pub fn kind(&self) -> ValueRepKind {
        self.kind
    }
    pub fn is_any(&self) -> bool {
        matches!(self.kind, ValueRepKind::WarmAny | ValueRepKind::ColdAny | ValueRepKind::LateColdAny)
    }
    pub fn is_reg(&self) -> bool {
        matches!(self.kind, ValueRepKind::Register | ValueRepKind::LateRegister | ValueRepKind::SomeLateRegister)
    }
    pub fn get_reg(&self) -> Reg {
        self.reg.expect("ValueRep has no register")
    }
    pub fn is_gpr(&self) -> bool {
        self.reg.map_or(false, |r| r.is_gpr())
    }
    pub fn is_fpr(&self) -> bool {
        self.reg.map_or(false, |r| r.is_fpr())
    }
    pub fn is_stack(&self) -> bool {
        self.kind == ValueRepKind::Stack
    }
    pub fn offset_from_fp(&self) -> i64 {
        self.value
    }
    pub fn offset_from_sp(&self) -> i64 {
        self.value
    }
    pub fn is_constant(&self) -> bool {
        self.kind == ValueRepKind::Constant
    }
    pub fn value(&self) -> i64 {
        self.value
    }
    pub fn double_value(&self) -> f64 {
        f64::from_bits(self.value as u64)
    }
    pub fn is_set(&self) -> bool {
        self.kind != ValueRepKind::WarmAny
    }
    pub fn is_late_use(&self) -> bool {
        matches!(self.kind, ValueRepKind::LateColdAny | ValueRepKind::SomeLateRegister | ValueRepKind::LateRegister)
    }
    pub fn is_cold(&self) -> bool {
        matches!(self.kind, ValueRepKind::ColdAny | ValueRepKind::LateColdAny)
    }
}

impl fmt::Display for ValueRep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.kind)?;
        match self.kind {
            ValueRepKind::Register | ValueRepKind::LateRegister => write!(f, "({})", self.get_reg()),
            ValueRepKind::Stack | ValueRepKind::StackArgument | ValueRepKind::Constant => write!(f, "({})", self.value),
            _ => Ok(()),
        }
    }
}
