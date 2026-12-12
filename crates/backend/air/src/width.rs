// Ported from JavaScriptCore b3/B3Bank.h and B3Width.h, BSD-2-Clause, Copyright Apple Inc.

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
#[repr(u8)]
pub enum Bank {
    #[default]
    GP = 0,
    FP = 1,
}

pub const NUM_BANKS: usize = 2;

pub use Bank::{FP, GP};

pub fn for_each_bank(mut f: impl FnMut(Bank)) {
    f(GP);
    f(FP);
}

impl Bank {
    pub fn from_u8(v: u8) -> Bank {
        if v == 0 {
            GP
        } else {
            FP
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
#[repr(u8)]
pub enum Width {
    #[default]
    W8 = 0,
    W16 = 1,
    W32 = 2,
    W64 = 3,
    W128 = 4,
}

pub fn pointer_width() -> Width {
    Width::W64
}

pub fn bytes_for_width(width: Width) -> u32 {
    match width {
        Width::W8 => 1,
        Width::W16 => 2,
        Width::W32 => 4,
        Width::W64 => 8,
        Width::W128 => 16,
    }
}

pub fn width_for_bytes(bytes: u64) -> Width {
    match bytes {
        0 | 1 => Width::W8,
        2 => Width::W16,
        3 | 4 => Width::W32,
        5..=8 => Width::W64,
        _ => Width::W128,
    }
}

pub fn conservative_width(bank: Bank) -> Width {
    match bank {
        GP => Width::W64,
        FP => Width::W128,
    }
}

pub fn conservative_width_without_vectors(bank: Bank) -> Width {
    match bank {
        GP | FP => Width::W64,
    }
}

pub fn conservative_register_bytes(bank: Bank) -> u32 {
    bytes_for_width(conservative_width(bank))
}

pub fn conservative_register_bytes_without_vectors(bank: Bank) -> u32 {
    bytes_for_width(conservative_width_without_vectors(bank))
}
