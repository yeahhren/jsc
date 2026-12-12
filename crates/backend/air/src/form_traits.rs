// Ported from JavaScriptCore b3/air/AirFormTraits.h and AirExtendedForms.h, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{Arg, ArgKind, Role};
use crate::inst::Inst;
use crate::opcode::Opcode;
use crate::tmp::Tmp;
use crate::width::{pointer_width, Bank, Width, FP};

pub const FORM_ROLE_SHIFT: u32 = 0;
pub const FORM_ROLE_MASK: u32 = 15;
pub const FORM_BANK_SHIFT: u32 = 4;
pub const FORM_BANK_MASK: u32 = 1;
pub const FORM_WIDTH_SHIFT: u32 = 5;
pub const FORM_WIDTH_MASK: u32 = 7;

#[derive(Clone, Debug, Default)]
pub struct Mentions {
    pub tmps: Vec<u32>,
    pub traits: Vec<u16>,
    pub inst_first_mention: Vec<u32>,
    pub inst_timings: Vec<u8>,
    pub number_of_insts: u32,
}

impl Mentions {
    pub const EARLY_USE: u32 = 1;
    pub const LATE_USE: u32 = 2;
    pub const EARLY_DEF: u32 = 4;
    pub const LATE_DEF: u32 = 8;
    pub const TIMING_MASK: u32 = 15;
    pub const WAS_DECODED_SLOWLY: u32 = 16;
    pub const ANY_USE: u32 = 16;
    pub const Z_DEF: u32 = 32;
    pub const ANY_DEF: u32 = 64;
    pub const WARM_USE_OR_DEF: u32 = 128;
    pub const COLD_USE: u32 = 256;
    pub const WIDTH_SHIFT: u32 = 9;
    pub const WIDTH_MASK: u32 = 7;
    pub const IS_FP: u32 = 1 << 12;
    pub const HAS_NO_WIDTH_INFORMATION: u32 = 1 << 13;
    pub const IS_DEF_BY_CONSTANT: u32 = 1 << 14;
    pub const NUMBER_OF_ROLES: u32 = 12;

    pub const fn traits_of_role(role: Role) -> u32 {
        match role {
            Role::Use => Self::EARLY_USE | Self::ANY_USE | Self::WARM_USE_OR_DEF,
            Role::ColdUse => Self::EARLY_USE | Self::ANY_USE | Self::COLD_USE,
            Role::LateUse => Self::LATE_USE | Self::ANY_USE | Self::WARM_USE_OR_DEF,
            Role::LateColdUse => Self::LATE_USE | Self::ANY_USE | Self::COLD_USE,
            Role::Def => Self::LATE_DEF | Self::ANY_DEF | Self::WARM_USE_OR_DEF,
            Role::ZDef => Self::LATE_DEF | Self::ANY_DEF | Self::Z_DEF | Self::WARM_USE_OR_DEF,
            Role::UseDef => Self::EARLY_USE | Self::LATE_DEF | Self::ANY_USE | Self::ANY_DEF | Self::WARM_USE_OR_DEF,
            Role::UseZDef => {
                Self::EARLY_USE | Self::LATE_DEF | Self::ANY_USE | Self::ANY_DEF | Self::Z_DEF | Self::WARM_USE_OR_DEF
            }
            Role::EarlyDef => Self::EARLY_DEF | Self::ANY_DEF | Self::WARM_USE_OR_DEF,
            Role::EarlyZDef => Self::EARLY_DEF | Self::ANY_DEF | Self::Z_DEF | Self::WARM_USE_OR_DEF,
            Role::Scratch => Self::EARLY_DEF | Self::LATE_USE | Self::ANY_USE | Self::ANY_DEF | Self::WARM_USE_OR_DEF,
            Role::UseAddr => 0,
        }
    }

    pub const fn traits_of(role: Role, bank: Bank, width: Width) -> u32 {
        Self::traits_of_role(role) | (width as u32) << Self::WIDTH_SHIFT | if matches!(bank, FP) { Self::IS_FP } else { 0 }
    }

    const fn role_from_u32(v: u32) -> Role {
        match v {
            0 => Role::Use,
            1 => Role::ColdUse,
            2 => Role::LateUse,
            3 => Role::LateColdUse,
            4 => Role::Def,
            5 => Role::ZDef,
            6 => Role::UseDef,
            7 => Role::UseZDef,
            8 => Role::EarlyDef,
            9 => Role::EarlyZDef,
            10 => Role::Scratch,
            _ => Role::UseAddr,
        }
    }

    pub const fn width_from_u32(v: u32) -> Width {
        match v {
            0 => Width::W8,
            1 => Width::W16,
            2 => Width::W32,
            3 => Width::W64,
            _ => Width::W128,
        }
    }

    pub const fn compute_form_traits() -> [u16; 256] {
        let mut result = [0u16; 256];
        let mut form = 0u32;
        while form < 256 {
            let role = (form >> FORM_ROLE_SHIFT) & FORM_ROLE_MASK;
            let width = (form >> FORM_WIDTH_SHIFT) & FORM_WIDTH_MASK;
            if !(role >= Self::NUMBER_OF_ROLES || width == 0 || width > 5) {
                let bank = if (form >> FORM_BANK_SHIFT) & FORM_BANK_MASK == 0 { Bank::GP } else { Bank::FP };
                result[form as usize] = Self::traits_of(Self::role_from_u32(role), bank, Self::width_from_u32(width - 1)) as u16;
            }
            form += 1;
        }
        result
    }
}

pub static FORM_TRAITS: [u16; 256] = Mentions::compute_form_traits();

pub fn for_each_tmp_with_traits(arg: &Arg, arg_traits: u32, mut functor: impl FnMut(Tmp, u32)) {
    let traits_in_address = |role: Role| -> u32 {
        let is_use_addr = arg_traits & (Mentions::ANY_USE | Mentions::ANY_DEF) == 0;
        let width = if is_use_addr { (arg_traits >> Mentions::WIDTH_SHIFT) & Mentions::WIDTH_MASK } else { pointer_width() as u32 };
        Mentions::traits_of_role(role) | width << Mentions::WIDTH_SHIFT
    };
    match arg.kind() {
        ArgKind::Tmp => functor(arg.tmp(), arg_traits),
        ArgKind::SimpleAddr | ArgKind::Addr | ArgKind::ExtendedOffsetAddr => functor(arg.base(), traits_in_address(Role::Use)),
        ArgKind::PreIndex | ArgKind::PostIndex => functor(arg.base(), traits_in_address(Role::UseDef)),
        ArgKind::Index => {
            functor(arg.base(), traits_in_address(Role::Use));
            functor(arg.index_tmp(), traits_in_address(Role::Use));
        }
        _ => {}
    }
}

pub fn is_extended_form(opcode: Opcode, arguments: &[ArgKind]) -> bool {
    let size = arguments.len();
    let kind = |i: usize| -> ArgKind { arguments.get(i).copied().unwrap_or(ArgKind::Invalid) };
    match opcode {
        Opcode::Mul64 => size == 3 && kind(0) == ArgKind::Imm,
        Opcode::SignExtend32To64 => size == 2 && kind(0) != ArgKind::Tmp,
        Opcode::Move => size == 2 && kind(0) == ArgKind::Imm && kind(1) == ArgKind::Index,
        Opcode::Test64 | Opcode::MoveConditionallyTest64 => kind(1) == ArgKind::Addr,
        Opcode::Branch32 => kind(2) == ArgKind::Index || (kind(1) == ArgKind::Index && kind(2) == ArgKind::Tmp),
        Opcode::Branch64 => kind(2) == ArgKind::Index || (kind(1) == ArgKind::Index && kind(2) == ArgKind::Imm),
        _ => false,
    }
}

pub fn admits_stack_only_in_extended_form(inst: &Inst, arg_index: usize) -> bool {
    match inst.kind.opcode {
        Opcode::SignExtend32To64 => arg_index == 0,
        Opcode::Test64 | Opcode::MoveConditionallyTest64 => arg_index == 1,
        _ => false,
    }
}
