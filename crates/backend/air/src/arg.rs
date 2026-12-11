// Ported from JavaScriptCore b3/air/AirArg.h, AirArgInlines.h and AirArg.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::masm::*;
use crate::opcode::Opcode;
use crate::reg::{GPRInfo, Reg, FRAME_POINTER_REGISTER, STACK_POINTER_REGISTER};
use crate::special::Special;
use crate::stack_slot::{StackSlot, StackSlotId};
use crate::tmp::Tmp;
use crate::width::{bytes_for_width, pointer_width, width_for_bytes, Bank, Width, FP, GP};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
#[repr(i8)]
pub enum ArgKind {
    #[default]
    Invalid,
    Tmp,
    Imm,
    BigImm,
    BitImm,
    BitImm64,
    FPImm32,
    FPImm64,
    FPImm128,
    SimpleAddr,
    Addr,
    ExtendedOffsetAddr,
    Stack,
    CallArg,
    Index,
    PreIndex,
    PostIndex,
    RelCond,
    ResCond,
    DoubleCond,
    StatusCond,
    Special,
    WidthArg,
    ZeroReg,
    SIMDInfo,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Temperature {
    Cold,
    Warm,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Phase {
    Early,
    Late,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Timing {
    OnlyEarly,
    OnlyLate,
    EarlyAndLate,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum Role {
    Use = 0,
    ColdUse = 1,
    LateUse = 2,
    LateColdUse = 3,
    Def = 4,
    ZDef = 5,
    UseDef = 6,
    UseZDef = 7,
    EarlyDef = 8,
    EarlyZDef = 9,
    Scratch = 10,
    UseAddr = 11,
}

impl Role {
    pub fn from_u8(v: u8) -> Role {
        use Role::*;
        [Use, ColdUse, LateUse, LateColdUse, Def, ZDef, UseDef, UseZDef, EarlyDef, EarlyZDef, Scratch, UseAddr][v as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Signedness {
    Signed,
    Unsigned,
}

pub fn is_any_use(role: Role) -> bool {
    use Role::*;
    matches!(role, Use | ColdUse | UseDef | UseZDef | LateUse | LateColdUse | Scratch)
}

pub fn is_cold_use(role: Role) -> bool {
    matches!(role, Role::ColdUse | Role::LateColdUse)
}

pub fn is_warm_use(role: Role) -> bool {
    is_any_use(role) && !is_cold_use(role)
}

pub fn cooled(role: Role) -> Role {
    match role {
        Role::Use => Role::ColdUse,
        Role::LateUse => Role::LateColdUse,
        r => r,
    }
}

pub fn temperature(role: Role) -> Temperature {
    if is_cold_use(role) {
        Temperature::Cold
    } else {
        Temperature::Warm
    }
}

pub fn active_at(role: Role, phase: Phase) -> bool {
    use Role::*;
    match role {
        Use | ColdUse | EarlyDef | EarlyZDef | UseAddr => phase == Phase::Early,
        LateUse | LateColdUse | Def | ZDef => phase == Phase::Late,
        UseDef | UseZDef | Scratch => true,
    }
}

pub fn timing_active_at(timing: Timing, phase: Phase) -> bool {
    match timing {
        Timing::OnlyEarly => phase == Phase::Early,
        Timing::OnlyLate => phase == Phase::Late,
        Timing::EarlyAndLate => true,
    }
}

pub fn timing(role: Role) -> Timing {
    use Role::*;
    match role {
        Use | ColdUse | EarlyDef | EarlyZDef | UseAddr => Timing::OnlyEarly,
        LateUse | LateColdUse | Def | ZDef => Timing::OnlyLate,
        UseDef | UseZDef | Scratch => Timing::EarlyAndLate,
    }
}

pub fn for_each_phase(role: Role, mut f: impl FnMut(Phase)) {
    if active_at(role, Phase::Early) {
        f(Phase::Early);
    }
    if active_at(role, Phase::Late) {
        f(Phase::Late);
    }
}

pub fn is_early_use(role: Role) -> bool {
    matches!(role, Role::Use | Role::ColdUse | Role::UseDef | Role::UseZDef)
}

pub fn is_late_use(role: Role) -> bool {
    matches!(role, Role::LateUse | Role::LateColdUse | Role::Scratch)
}

pub fn is_any_def(role: Role) -> bool {
    use Role::*;
    matches!(role, Def | UseDef | ZDef | UseZDef | EarlyDef | EarlyZDef | Scratch)
}

pub fn is_early_def(role: Role) -> bool {
    matches!(role, Role::EarlyDef | Role::EarlyZDef | Role::Scratch)
}

pub fn is_late_def(role: Role) -> bool {
    matches!(role, Role::Def | Role::UseDef | Role::ZDef | Role::UseZDef)
}

pub fn is_zdef(role: Role) -> bool {
    matches!(role, Role::ZDef | Role::UseZDef | Role::EarlyZDef)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Arg {
    value: i64,
    base: Tmp,
    index: Tmp,
    offset: i32,
    kind: ArgKind,
    log_scale: u8,
    extend: Extend,
}

impl Arg {
    pub fn sort_key(&self) -> (ArgKind, i64, Tmp, Tmp, i32, u8, u8) {
        (self.kind, self.value, self.base, self.index, self.offset, self.log_scale, self.extend as u8)
    }
}

impl From<Tmp> for Arg {
    fn from(tmp: Tmp) -> Self {
        Arg { kind: ArgKind::Tmp, base: tmp, ..Default::default() }
    }
}

impl From<Reg> for Arg {
    fn from(reg: Reg) -> Self {
        Arg::from(Tmp::from(reg))
    }
}

fn is_int9(v: i64) -> bool {
    (-256..=255).contains(&v)
}

impl Arg {
    pub fn tmp_arg(tmp: Tmp) -> Arg {
        Arg::from(tmp)
    }

    pub fn simd_info_arg(info: SimdInfo) -> Arg {
        Arg { kind: ArgKind::SIMDInfo, offset: (info.lane as i32) | ((info.sign_mode as i32) << 8), ..Default::default() }
    }

    fn with_value(kind: ArgKind, value: i64) -> Arg {
        Arg { kind, value, ..Default::default() }
    }

    pub fn imm(value: i64) -> Arg {
        Self::with_value(ArgKind::Imm, value)
    }

    pub fn big_imm(value: i64) -> Arg {
        Self::with_value(ArgKind::BigImm, value)
    }

    pub fn big_imm_lo32(value: i64) -> Arg {
        Self::big_imm(value & 0xffffffff)
    }

    pub fn big_imm_hi32(value: i64) -> Arg {
        Self::big_imm(value >> 32)
    }

    pub fn bit_imm(value: i64) -> Arg {
        Self::with_value(ArgKind::BitImm, value)
    }

    pub fn bit_imm64(value: i64) -> Arg {
        Self::with_value(ArgKind::BitImm64, value)
    }

    pub fn fp_imm32(value: i64) -> Arg {
        Self::with_value(ArgKind::FPImm32, value)
    }

    pub fn fp_imm64(value: i64) -> Arg {
        Self::with_value(ArgKind::FPImm64, value)
    }

    pub fn fp_imm128(value: V128) -> Arg {
        debug_assert_eq!(value.u64x2[0], value.u64x2[1]);
        Self::with_value(ArgKind::FPImm128, value.u64x2[0] as i64)
    }

    pub fn imm_ptr(address: usize) -> Arg {
        Self::big_imm(address as i64)
    }

    pub fn simple_addr(ptr: Tmp) -> Arg {
        debug_assert!(ptr.is_gp());
        Arg { kind: ArgKind::SimpleAddr, base: ptr, ..Default::default() }
    }

    pub fn addr(base: Tmp, offset: i32) -> Arg {
        debug_assert!(base.is_gp());
        Arg { kind: ArgKind::Addr, base, offset, ..Default::default() }
    }

    pub fn extended_offset_addr(offset_from_fp: i32) -> Arg {
        Arg { kind: ArgKind::ExtendedOffsetAddr, base: Tmp::from(FRAME_POINTER_REGISTER), offset: offset_from_fp, ..Default::default() }
    }

    pub fn stack(slot: &StackSlot, offset: i32) -> Arg {
        Self::stack_id(slot.id(), slot.is_spill(), offset)
    }

    pub fn stack_id(slot: StackSlotId, is_spill: bool, offset: i32) -> Arg {
        Arg { kind: ArgKind::Stack, value: slot.0 as i64, offset, log_scale: is_spill as u8, ..Default::default() }
    }

    pub fn call_arg(offset: i32) -> Arg {
        Arg { kind: ArgKind::CallArg, offset, ..Default::default() }
    }

    pub fn is_valid_scale(scale: u32, _width: Option<Width>) -> bool {
        matches!(scale, 1 | 2 | 4 | 8)
    }

    pub fn log_scale_of(scale: u32) -> u32 {
        match scale {
            1 => 0,
            2 => 1,
            4 => 2,
            8 => 3,
            16 => 4,
            _ => panic!("bad scale"),
        }
    }

    pub fn index(base: Tmp, index: Tmp, scale: u32, offset: i32) -> Arg {
        Self::index_with_extend(base, index, scale, offset, Extend::None)
    }

    pub fn index_with_extend(base: Tmp, index: Tmp, scale: u32, offset: i32, extend: Extend) -> Arg {
        debug_assert!(base.is_gp());
        debug_assert!(index.is_gp());
        debug_assert!(Self::is_valid_scale(scale, None));
        Arg { kind: ArgKind::Index, base, index, log_scale: Self::log_scale_of(scale) as u8, offset, extend, ..Default::default() }
    }

    pub fn pre_index(base: Tmp, index: i32) -> Arg {
        debug_assert!(base.is_gp() && is_int9(index as i64));
        Arg { kind: ArgKind::PreIndex, base, offset: index, ..Default::default() }
    }

    pub fn post_index(base: Tmp, index: i32) -> Arg {
        debug_assert!(base.is_gp() && is_int9(index as i64));
        Arg { kind: ArgKind::PostIndex, base, offset: index, ..Default::default() }
    }

    pub fn rel_cond(c: RelationalCondition) -> Arg {
        Self::with_value(ArgKind::RelCond, c as i64)
    }

    pub fn res_cond(c: ResultCondition) -> Arg {
        Self::with_value(ArgKind::ResCond, c as i64)
    }

    pub fn double_cond(c: DoubleCondition) -> Arg {
        Self::with_value(ArgKind::DoubleCond, c as i64)
    }

    pub fn status_cond(c: StatusCondition) -> Arg {
        Self::with_value(ArgKind::StatusCond, c as i64)
    }

    pub fn special(special: *const Box<dyn Special>) -> Arg {
        Self::with_value(ArgKind::Special, special as usize as i64)
    }

    pub fn width_arg(width: Width) -> Arg {
        Self::with_value(ArgKind::WidthArg, bytes_for_width(width) as i64)
    }

    pub fn zero_reg() -> Arg {
        Self::with_value(ArgKind::ZeroReg, 0)
    }

    pub fn is_set(&self) -> bool {
        *self != Arg::default()
    }

    pub fn kind(&self) -> ArgKind {
        self.kind
    }

    pub fn is_tmp(&self) -> bool {
        self.kind == ArgKind::Tmp
    }
    pub fn is_imm(&self) -> bool {
        self.kind == ArgKind::Imm
    }
    pub fn is_big_imm(&self) -> bool {
        self.kind == ArgKind::BigImm
    }
    pub fn is_bit_imm(&self) -> bool {
        self.kind == ArgKind::BitImm
    }
    pub fn is_bit_imm64(&self) -> bool {
        self.kind == ArgKind::BitImm64
    }
    pub fn is_fp_imm32(&self) -> bool {
        self.kind == ArgKind::FPImm32
    }
    pub fn is_fp_imm64(&self) -> bool {
        self.kind == ArgKind::FPImm64
    }
    pub fn is_fp_imm128(&self) -> bool {
        self.kind == ArgKind::FPImm128
    }
    pub fn is_zero_reg(&self) -> bool {
        self.kind == ArgKind::ZeroReg
    }
    pub fn is_simple_addr(&self) -> bool {
        self.kind == ArgKind::SimpleAddr
    }
    pub fn is_addr(&self) -> bool {
        self.kind == ArgKind::Addr
    }
    pub fn is_extended_offset_addr(&self) -> bool {
        self.kind == ArgKind::ExtendedOffsetAddr
    }
    pub fn is_stack(&self) -> bool {
        self.kind == ArgKind::Stack
    }
    pub fn is_call_arg(&self) -> bool {
        self.kind == ArgKind::CallArg
    }
    pub fn is_index(&self) -> bool {
        self.kind == ArgKind::Index
    }
    pub fn is_pre_index(&self) -> bool {
        self.kind == ArgKind::PreIndex
    }
    pub fn is_post_index(&self) -> bool {
        self.kind == ArgKind::PostIndex
    }
    pub fn is_rel_cond(&self) -> bool {
        self.kind == ArgKind::RelCond
    }
    pub fn is_res_cond(&self) -> bool {
        self.kind == ArgKind::ResCond
    }
    pub fn is_double_cond(&self) -> bool {
        self.kind == ArgKind::DoubleCond
    }
    pub fn is_status_cond(&self) -> bool {
        self.kind == ArgKind::StatusCond
    }
    pub fn is_special(&self) -> bool {
        self.kind == ArgKind::Special
    }
    pub fn is_width_arg(&self) -> bool {
        self.kind == ArgKind::WidthArg
    }
    pub fn is_simd_info(&self) -> bool {
        self.kind == ArgKind::SIMDInfo
    }

    pub fn is_fp_imm_zero(&self) -> bool {
        match self.kind {
            ArgKind::FPImm32 | ArgKind::FPImm64 | ArgKind::FPImm128 => self.value == 0,
            _ => false,
        }
    }

    pub fn is_some_imm(&self) -> bool {
        matches!(
            self.kind,
            ArgKind::Imm | ArgKind::BigImm | ArgKind::BitImm | ArgKind::BitImm64 | ArgKind::FPImm32 | ArgKind::FPImm64 | ArgKind::FPImm128
        )
    }

    pub fn is_memory(&self) -> bool {
        matches!(
            self.kind,
            ArgKind::SimpleAddr
                | ArgKind::Addr
                | ArgKind::ExtendedOffsetAddr
                | ArgKind::Stack
                | ArgKind::CallArg
                | ArgKind::Index
                | ArgKind::PreIndex
                | ArgKind::PostIndex
        )
    }

    pub fn is_stack_memory(&self) -> bool {
        match self.kind {
            ArgKind::Addr => self.base == Tmp::from(GPRInfo::CALL_FRAME_REGISTER) || self.base == Tmp::from(STACK_POINTER_REGISTER),
            ArgKind::ExtendedOffsetAddr | ArgKind::Stack | ArgKind::CallArg => true,
            _ => false,
        }
    }

    pub fn is_condition(&self) -> bool {
        matches!(self.kind, ArgKind::RelCond | ArgKind::ResCond | ArgKind::DoubleCond | ArgKind::StatusCond)
    }

    pub fn is_alive(&self) -> bool {
        self.is_tmp() || self.is_stack()
    }

    pub fn tmp(&self) -> Tmp {
        debug_assert!(self.kind == ArgKind::Tmp);
        self.base
    }

    pub fn value(&self) -> i64 {
        debug_assert!(self.is_some_imm());
        self.value
    }

    pub fn raw_value(&self) -> i64 {
        self.value
    }

    pub fn is_representable_as_width(width: Width, signedness: Signedness, value: i64) -> bool {
        match signedness {
            Signedness::Signed => match width {
                Width::W8 => i8::try_from(value).is_ok(),
                Width::W16 => i16::try_from(value).is_ok(),
                Width::W32 => i32::try_from(value).is_ok(),
                Width::W64 => true,
                Width::W128 => panic!(),
            },
            Signedness::Unsigned => match width {
                Width::W8 => u8::try_from(value).is_ok(),
                Width::W16 => u16::try_from(value).is_ok(),
                Width::W32 => u32::try_from(value).is_ok(),
                Width::W64 => value >= 0,
                Width::W128 => panic!(),
            },
        }
    }

    pub fn is_representable_as(&self, width: Width, signedness: Signedness) -> bool {
        Self::is_representable_as_width(width, signedness, self.value())
    }

    pub fn cast_to_type(width: Width, signedness: Signedness, value: i64) -> i64 {
        match signedness {
            Signedness::Signed => match width {
                Width::W8 => value as i8 as i64,
                Width::W16 => value as i16 as i64,
                Width::W32 => value as i32 as i64,
                Width::W64 => value,
                Width::W128 => panic!(),
            },
            Signedness::Unsigned => match width {
                Width::W8 => value as u8 as i64,
                Width::W16 => value as u16 as i64,
                Width::W32 => value as u32 as i64,
                Width::W64 => value,
                Width::W128 => panic!(),
            },
        }
    }

    pub fn pointer_value(&self) -> usize {
        debug_assert!(self.kind == ArgKind::BigImm);
        self.value as usize
    }

    pub fn ptr(&self) -> Tmp {
        debug_assert!(self.kind == ArgKind::SimpleAddr);
        self.base
    }

    pub fn base(&self) -> Tmp {
        self.base
    }

    pub fn has_offset(&self) -> bool {
        self.is_memory()
    }

    pub fn offset(&self) -> i32 {
        self.offset
    }

    pub fn stack_slot(&self) -> StackSlotId {
        debug_assert!(self.kind == ArgKind::Stack);
        StackSlotId(self.value as u32)
    }

    pub fn stack_slot_is_spill(&self) -> bool {
        debug_assert!(self.kind == ArgKind::Stack);
        self.log_scale != 0
    }

    pub fn index_tmp(&self) -> Tmp {
        debug_assert!(self.kind == ArgKind::Index);
        self.index
    }

    pub fn scale(&self) -> u32 {
        debug_assert!(self.kind == ArgKind::Index);
        1u32 << self.log_scale
    }

    pub fn log_scale(&self) -> u32 {
        self.log_scale as u32
    }

    pub fn extend(&self) -> Extend {
        self.extend
    }

    pub fn special_ptr(&self) -> *const Box<dyn Special> {
        debug_assert!(self.kind == ArgKind::Special);
        self.value as usize as *const Box<dyn Special>
    }

    pub fn special_ref<'a>(&self) -> &'a dyn Special {
        unsafe { &**self.special_ptr() }
    }

    pub fn width(&self) -> Width {
        debug_assert!(self.kind == ArgKind::WidthArg);
        width_for_bytes(self.value as u64)
    }

    pub fn is_gp_tmp(&self) -> bool {
        self.is_tmp() && self.tmp().is_gp()
    }

    pub fn is_fp_tmp(&self) -> bool {
        self.is_tmp() && self.tmp().is_fp()
    }

    pub fn is_gp(&self) -> bool {
        use ArgKind::*;
        match self.kind {
            Imm | BigImm | BitImm | BitImm64 | FPImm32 | FPImm64 | FPImm128 | ZeroReg | SimpleAddr | Addr | ExtendedOffsetAddr
            | Index | PreIndex | PostIndex | Stack | CallArg | RelCond | ResCond | DoubleCond | StatusCond | Special
            | WidthArg => true,
            Tmp => self.is_gp_tmp(),
            SIMDInfo | Invalid => false,
        }
    }

    pub fn is_fp(&self) -> bool {
        use ArgKind::*;
        match self.kind {
            Imm | BitImm | BitImm64 | FPImm32 | FPImm64 | FPImm128 | RelCond | ResCond | DoubleCond | StatusCond | Special
            | WidthArg | Invalid | ZeroReg | SIMDInfo => false,
            SimpleAddr | Addr | ExtendedOffsetAddr | Index | PreIndex | PostIndex | Stack | CallArg | BigImm => true,
            Tmp => self.is_fp_tmp(),
        }
    }

    pub fn has_bank(&self) -> bool {
        matches!(self.kind, ArgKind::Imm | ArgKind::BitImm | ArgKind::BitImm64 | ArgKind::Special | ArgKind::Tmp)
    }

    pub fn bank(&self) -> Bank {
        if self.is_gp() {
            GP
        } else {
            FP
        }
    }

    pub fn is_bank(&self, bank: Bank) -> bool {
        match bank {
            GP => self.is_gp(),
            FP => self.is_fp(),
        }
    }

    pub fn is_compatible_bank(&self, other: &Arg) -> bool {
        if self.has_bank() {
            return other.is_bank(self.bank());
        }
        if other.has_bank() {
            return self.is_bank(other.bank());
        }
        true
    }

    pub fn is_gpr(&self) -> bool {
        self.is_tmp() && self.tmp().is_gpr()
    }

    pub fn gpr(&self) -> RegisterID {
        self.tmp().gpr()
    }

    pub fn is_fpr(&self) -> bool {
        self.is_tmp() && self.tmp().is_fpr()
    }

    pub fn fpr(&self) -> FPRegisterID {
        self.tmp().fpr()
    }

    pub fn is_reg(&self) -> bool {
        self.is_tmp() && self.tmp().is_reg()
    }

    pub fn reg(&self) -> Reg {
        self.tmp().reg()
    }

    pub fn is_valid_imm_form(value: i64) -> bool {
        i32::try_from(value).is_ok()
    }

    pub fn is_valid_bit_imm_form(value: i64) -> bool {
        i32::try_from(value).is_ok()
    }

    pub fn is_valid_bit_imm64_form(value: i64) -> bool {
        i32::try_from(value).is_ok()
    }

    fn is_contiguous_bit_pattern32(u: u32) -> bool {
        if u == 0 {
            return false;
        }
        let shifted = u >> u.trailing_zeros();
        shifted & shifted.wrapping_add(1) == 0
    }

    fn is_contiguous_bit_pattern64(u: u64) -> bool {
        if u == 0 {
            return false;
        }
        let shifted = u >> u.trailing_zeros();
        shifted & shifted.wrapping_add(1) == 0
    }

    pub fn is_valid_fp_imm32_form(value: i64) -> bool {
        if value == 0 {
            return true;
        }
        let u32v = value as u32;
        if u32v == 0xFFFF_FFFF {
            return true;
        }
        Self::is_contiguous_bit_pattern32(u32v)
    }

    pub fn is_valid_fp_imm64_form(value: i64) -> bool {
        if value == 0 {
            return true;
        }
        let u64v = value as u64;
        if u64v == u64::MAX {
            return true;
        }
        if Self::is_contiguous_bit_pattern64(u64v) {
            return true;
        }
        let low32 = u64v as u32;
        let high32 = (u64v >> 32) as u32;
        if low32 == high32 {
            return Self::is_valid_fp_imm32_form(low32 as i32 as i64);
        }
        false
    }

    pub fn is_valid_fp_imm128_form(value: V128) -> bool {
        if value.u64x2 == [0, 0] {
            return true;
        }
        if value.u64x2[0] == value.u64x2[1] {
            return Self::is_valid_fp_imm64_form(value.u64x2[0] as i64);
        }
        false
    }

    pub fn is_valid_addr_form(_opcode: Opcode, _offset: i64, _width: Option<Width>) -> bool {
        true
    }

    pub fn is_valid_index_form(scale: u32, _offset: i64, width: Option<Width>) -> bool {
        Self::is_valid_scale(scale, width)
    }

    pub fn is_valid_increment_index_form(_offset: i64) -> bool {
        false
    }

    pub fn is_valid_form(&self, opcode: Opcode, width: Option<Width>) -> bool {
        use ArgKind::*;
        match self.kind {
            Invalid => false,
            Tmp => true,
            Imm => Self::is_valid_imm_form(self.value),
            BigImm => true,
            BitImm => Self::is_valid_bit_imm_form(self.value),
            BitImm64 => Self::is_valid_bit_imm64_form(self.value),
            FPImm32 => Self::is_valid_fp_imm32_form(self.value),
            FPImm64 => Self::is_valid_fp_imm64_form(self.value),
            FPImm128 => Self::is_valid_fp_imm128_form(self.as_v128()),
            ZeroReg | SimpleAddr | ExtendedOffsetAddr | SIMDInfo => true,
            Addr | Stack | CallArg => Self::is_valid_addr_form(opcode, self.offset as i64, width),
            Index => Self::is_valid_index_form(self.scale(), self.offset as i64, width),
            PreIndex | PostIndex => Self::is_valid_increment_index_form(self.offset as i64),
            RelCond | ResCond | DoubleCond | StatusCond | Special | WidthArg => true,
        }
    }

    pub fn for_each_tmp_fast(&mut self, mut f: impl FnMut(&mut Tmp)) {
        use ArgKind::*;
        match self.kind {
            Tmp | SimpleAddr | Addr | ExtendedOffsetAddr | PreIndex | PostIndex => f(&mut self.base),
            Index => {
                f(&mut self.base);
                f(&mut self.index);
            }
            _ => {}
        }
    }

    pub fn for_each_tmp_fast_ref(&self, mut f: impl FnMut(Tmp)) {
        use ArgKind::*;
        match self.kind {
            Tmp | SimpleAddr | Addr | ExtendedOffsetAddr | PreIndex | PostIndex => f(self.base),
            Index => {
                f(self.base);
                f(self.index);
            }
            _ => {}
        }
    }

    pub fn uses_tmp(&self, tmp: Tmp) -> bool {
        let mut uses = false;
        self.for_each_tmp_fast_ref(|t| {
            if t == tmp {
                uses = true;
            }
        });
        uses
    }

    pub fn for_each_tmp(&mut self, role: Role, bank: Bank, width: Width, mut f: impl FnMut(&mut Tmp, Role, Bank, Width)) {
        use ArgKind::*;
        let addr_width = if role == Role::UseAddr { width } else { pointer_width() };
        match self.kind {
            Tmp => {
                debug_assert!(is_any_use(role) || is_any_def(role));
                f(&mut self.base, role, bank, width);
            }
            SimpleAddr | Addr | ExtendedOffsetAddr => f(&mut self.base, Role::Use, GP, addr_width),
            PreIndex | PostIndex => f(&mut self.base, Role::UseDef, GP, addr_width),
            Index => {
                f(&mut self.base, Role::Use, GP, addr_width);
                f(&mut self.index, Role::Use, GP, addr_width);
            }
            _ => {}
        }
    }

    pub fn for_each_reg(&mut self, role: Role, bank: Bank, width: Width, mut f: impl FnMut(Reg, Role, Bank, Width)) {
        self.for_each_tmp(role, bank, width, |tmp, r, b, w| {
            if tmp.is_reg() {
                f(tmp.reg(), r, b, w);
            }
        });
    }

    pub fn as_trusted_imm32(&self) -> TrustedImm32 {
        TrustedImm32(self.value as i32)
    }

    pub fn as_trusted_imm64(&self) -> TrustedImm64 {
        TrustedImm64(self.value)
    }

    pub fn as_trusted_big_imm(&self) -> TrustedImm64 {
        debug_assert!(self.is_big_imm());
        TrustedImm64(self.value)
    }

    pub fn as_trusted_imm_ptr(&self) -> TrustedImmPtr {
        TrustedImmPtr(self.value as usize)
    }

    pub fn as_v128(&self) -> V128 {
        V128 { u64x2: [self.value as u64, self.value as u64] }
    }

    pub fn as_zero_reg(&self) -> RegisterID {
        crate::reg::zero_register()
    }

    pub fn as_address(&self) -> Address {
        if self.is_simple_addr() {
            return Address::new(self.base.gpr(), 0);
        }
        debug_assert!(self.is_addr() || self.is_extended_offset_addr());
        Address::new(self.base.gpr(), self.offset)
    }

    pub fn as_base_index(&self) -> BaseIndex {
        debug_assert!(self.is_index());
        BaseIndex {
            base: self.base.gpr(),
            index: self.index.gpr(),
            scale: Scale::from_log(self.log_scale as u32),
            offset: self.offset,
            extend: self.extend,
        }
    }

    pub fn as_pre_index_address(&self) -> PreIndexAddress {
        PreIndexAddress { base: self.base.gpr(), index: self.offset }
    }

    pub fn as_post_index_address(&self) -> PostIndexAddress {
        PostIndexAddress { base: self.base.gpr(), index: self.offset }
    }

    pub fn as_relational_condition(&self) -> RelationalCondition {
        RelationalCondition::from_u8(self.value as u8)
    }

    pub fn as_result_condition(&self) -> ResultCondition {
        ResultCondition::from_u8(self.value as u8)
    }

    pub fn as_double_condition(&self) -> DoubleCondition {
        DoubleCondition::from_u8(self.value as u8)
    }

    pub fn as_status_condition(&self) -> StatusCondition {
        StatusCondition::from_u8(self.value as u8)
    }

    pub fn simd_info(&self) -> SimdInfo {
        let lane = match self.offset & 0xff {
            0 => SimdLane::V128,
            1 => SimdLane::I8x16,
            2 => SimdLane::I16x8,
            3 => SimdLane::I32x4,
            4 => SimdLane::I64x2,
            5 => SimdLane::F32x4,
            _ => SimdLane::F64x2,
        };
        let sign_mode = match (self.offset >> 8) & 0xff {
            0 => SimdSignMode::None,
            1 => SimdSignMode::Signed,
            _ => SimdSignMode::Unsigned,
        };
        SimdInfo { lane, sign_mode }
    }

    pub fn is_invertible(&self) -> bool {
        match self.kind {
            ArgKind::RelCond | ArgKind::DoubleCond | ArgKind::StatusCond => true,
            ArgKind::ResCond => is_invertible(self.as_result_condition()),
            _ => false,
        }
    }

    pub fn inverted(&self, inverted: bool) -> Arg {
        if !inverted {
            return *self;
        }
        match self.kind {
            ArgKind::RelCond => Self::rel_cond(invert_relational(self.as_relational_condition())),
            ArgKind::ResCond => Self::res_cond(invert_result(self.as_result_condition())),
            ArgKind::DoubleCond => Self::double_cond(invert_double(self.as_double_condition())),
            ArgKind::StatusCond => Self::status_cond(invert_status(self.as_status_condition())),
            _ => panic!("not invertible"),
        }
    }

    pub fn flipped(&self, flipped: bool) -> Arg {
        if !flipped {
            return Arg::default();
        }
        Self::rel_cond(flip_relational(self.as_relational_condition()))
    }

    pub fn is_signed_cond(&self) -> bool {
        self.is_rel_cond() && is_signed(self.as_relational_condition())
    }

    pub fn is_unsigned_cond(&self) -> bool {
        self.is_rel_cond() && is_unsigned(self.as_relational_condition())
    }

    pub fn js_hash(&self) -> u32 {
        use ArgKind::*;
        let mut result = self.kind as u32;
        match self.kind {
            Invalid | Special | SIMDInfo => {}
            Tmp => result = result.wrapping_add(self.base.internal_value()),
            Imm | BitImm | FPImm32 | ZeroReg | RelCond | ResCond | DoubleCond | StatusCond | WidthArg => {
                result = result.wrapping_add(self.value as u32)
            }
            CallArg => result = result.wrapping_add(self.offset as u32),
            BigImm | BitImm64 | FPImm64 | FPImm128 => {
                result = result.wrapping_add(self.value as u32).wrapping_add((self.value >> 32) as u32)
            }
            SimpleAddr => result = result.wrapping_add(self.base.internal_value()),
            Addr | ExtendedOffsetAddr | PreIndex | PostIndex => {
                result = result.wrapping_add(self.offset as u32).wrapping_add(self.base.internal_value())
            }
            Index => {
                result = result
                    .wrapping_add(self.offset as u32)
                    .wrapping_add(self.log_scale as u32)
                    .wrapping_add(self.base.internal_value())
                    .wrapping_add(self.index.internal_value())
            }
            Stack => result = result.wrapping_add(self.offset as u32).wrapping_add(self.value as u32),
        }
        result
    }
}

impl std::fmt::Debug for Arg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use ArgKind::*;
        match self.kind {
            Invalid => write!(f, "<invalid>"),
            Tmp => write!(f, "{:?}", self.base),
            Imm | BitImm | FPImm32 => write!(f, "${}", self.value),
            BigImm | BitImm64 | FPImm64 => write!(f, "$0x{:x}", self.value as u64),
            FPImm128 => write!(f, "v128(0x{:x})", self.value as u64),
            ZeroReg => write!(f, "%xzr"),
            SimpleAddr => write!(f, "({:?})", self.base),
            Addr | ExtendedOffsetAddr => {
                if self.offset != 0 {
                    write!(f, "{}", self.offset)?;
                }
                write!(f, "({:?})", self.base)
            }
            Index => {
                if self.offset != 0 {
                    write!(f, "{}", self.offset)?;
                }
                write!(f, "({:?},{:?}", self.base, self.index)?;
                if self.extend != Extend::None {
                    write!(f, ",{:?}", self.extend)?;
                }
                if self.scale() != 1 {
                    write!(f, ",{}", self.scale())?;
                }
                write!(f, ")")
            }
            PreIndex => write!(f, "({:?},Pre(${}))", self.base, self.offset),
            PostIndex => write!(f, "({:?},Post(${}))", self.base, self.offset),
            Stack => {
                if self.offset != 0 {
                    write!(f, "{}", self.offset)?;
                }
                write!(f, "(stack{})", self.value)
            }
            CallArg => {
                if self.offset != 0 {
                    write!(f, "{}", self.offset)?;
                }
                write!(f, "(callArg)")
            }
            RelCond => write!(f, "{:?}", self.as_relational_condition()),
            ResCond => write!(f, "{:?}", self.as_result_condition()),
            DoubleCond => write!(f, "{:?}", self.as_double_condition()),
            StatusCond => write!(f, "{:?}", self.as_status_condition()),
            Special => write!(f, "{}", self.special_ref().name()),
            WidthArg => write!(f, "{:?}", self.width()),
            SIMDInfo => write!(f, "{{ {:?}, {:?} }}", self.simd_info().lane, self.simd_info().sign_mode),
        }
    }
}
