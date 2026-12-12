// Ported from JavaScriptCore b3/B3Type.h, B3Bank.h, B3Width.h, BSD-2-Clause, Copyright Apple Inc.

use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Type {
    Void,
    Int32,
    Int64,
    Float,
    Double,
    V128,
    Tuple(u32),
}

pub use Type::{Double, Float, Int32, Int64, Void, V128};

pub const fn pointer_type() -> Type {
    Type::Int64
}

impl Type {
    pub fn is_int(self) -> bool {
        matches!(self, Type::Int32 | Type::Int64)
    }
    pub fn is_float(self) -> bool {
        matches!(self, Type::Float | Type::Double)
    }
    pub fn is_vector(self) -> bool {
        matches!(self, Type::V128)
    }
    pub fn is_numeric(self) -> bool {
        self.is_int() || self.is_float() || self.is_vector()
    }
    pub fn is_tuple(self) -> bool {
        matches!(self, Type::Tuple(_))
    }
    pub fn tuple_index(self) -> u32 {
        match self {
            Type::Tuple(i) => i,
            _ => panic!("not a tuple"),
        }
    }
    pub fn bank(self) -> Bank {
        if self.is_float() || self.is_vector() { Bank::FP } else { Bank::GP }
    }
}

pub fn size_of_type(ty: Type) -> usize {
    match ty {
        Type::Void | Type::Tuple(_) => 0,
        Type::Int32 | Type::Float => 4,
        Type::Int64 | Type::Double => 8,
        Type::V128 => 16,
    }
}

pub fn best_type(bank: Bank, width: Width) -> Type {
    match width {
        Width::W8 | Width::W16 | Width::W32 => if bank == Bank::GP { Int32 } else { Float },
        Width::W64 => if bank == Bank::GP { Int64 } else { Double },
        Width::W128 => V128,
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Void => write!(f, "Void"),
            Type::Int32 => write!(f, "Int32"),
            Type::Int64 => write!(f, "Int64"),
            Type::Float => write!(f, "Float"),
            Type::Double => write!(f, "Double"),
            Type::V128 => write!(f, "V128"),
            Type::Tuple(i) => write!(f, "Tuple{}", i),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Bank {
    GP,
    FP,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Width {
    W8,
    W16,
    W32,
    W64,
    W128,
}

impl Width {
    pub fn bytes(self) -> u32 {
        match self {
            Width::W8 => 1,
            Width::W16 => 2,
            Width::W32 => 4,
            Width::W64 => 8,
            Width::W128 => 16,
        }
    }
    pub fn bits(self) -> u32 {
        self.bytes() * 8
    }
    pub fn mask(self) -> u64 {
        match self {
            Width::W8 => 0xff,
            Width::W16 => 0xffff,
            Width::W32 => 0xffff_ffff,
            _ => u64::MAX,
        }
    }
}

pub fn width_for_type(ty: Type) -> Width {
    match ty {
        Type::Int32 | Type::Float => Width::W32,
        Type::Int64 | Type::Double => Width::W64,
        Type::V128 => Width::W128,
        _ => Width::W8,
    }
}

pub fn width_for_bytes(bytes: u32) -> Width {
    match bytes {
        0 | 1 => Width::W8,
        2 => Width::W16,
        3 | 4 => Width::W32,
        5..=8 => Width::W64,
        _ => Width::W128,
    }
}

pub fn pointer_width() -> Width {
    Width::W64
}
