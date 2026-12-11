// Ported from JavaScriptCore b3/B3Opcode.h, B3Opcode.cpp, B3Kind.h, B3Kind.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::types::{Bank, Type, Width};
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
#[repr(u8)]
pub enum Opcode {
    Nop,
    Identity,
    Opaque,
    Const32,
    Const64,
    ConstDouble,
    ConstFloat,
    Const128,
    BottomTuple,
    Set,
    Get,
    SlotBase,
    ArgumentReg,
    FramePointer,
    Relocatable,
    Add,
    Sub,
    Mul,
    Div,
    UDiv,
    Mod,
    UMod,
    MulHigh,
    UMulHigh,
    Neg,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    SShr,
    ZShr,
    RotR,
    RotL,
    Clz,
    PopCount,
    Abs,
    Ceil,
    Floor,
    FTrunc,
    Sqrt,
    FMax,
    FMin,
    BitwiseCast,
    SExt8,
    SExt16,
    SExt8To64,
    SExt16To64,
    SExt32,
    ZExt32,
    Trunc,
    IToD,
    IToF,
    FloatToDouble,
    DoubleToFloat,
    PurifyNaN,
    Equal,
    NotEqual,
    LessThan,
    GreaterThan,
    LessEqual,
    GreaterEqual,
    Above,
    Below,
    AboveEqual,
    BelowEqual,
    EqualOrUnordered,
    Select,
    Load8Z,
    Load8S,
    Load16Z,
    Load16S,
    Load,
    Store8,
    Store16,
    Store,
    AtomicWeakCAS,
    AtomicStrongCAS,
    AtomicXchgAdd,
    AtomicXchgAnd,
    AtomicXchgOr,
    AtomicXchgSub,
    AtomicXchgXor,
    AtomicXchg,
    Depend,
    WasmAddress,
    MemoryMove,
    MemoryFill8,
    MemoryFill16,
    MemoryFill32,
    MemoryFill64,
    MemoryFill128,
    Fence,
    CCall,
    Patchpoint,
    Extract,
    CheckAdd,
    CheckSub,
    CheckMul,
    Check,
    WasmBoundsCheck,
    Upsilon,
    Phi,
    Jump,
    Branch,
    Switch,
    EntrySwitch,
    Return,
    Oops,
}

pub use Opcode::*;

pub const NUMBER_OF_OPCODES: usize = Oops as usize + 1;

pub fn opcode_from_index(index: usize) -> Opcode {
    assert!(index < NUMBER_OF_OPCODES);
    unsafe { std::mem::transmute::<u8, Opcode>(index as u8) }
}

impl fmt::Display for Opcode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

pub fn is_check_math(opcode: Opcode) -> bool {
    matches!(opcode, CheckAdd | CheckSub | CheckMul)
}

pub fn inverted_compare(opcode: Opcode, ty: Type) -> Option<Opcode> {
    match opcode {
        Equal => Some(NotEqual),
        NotEqual => Some(Equal),
        LessThan => ty.is_int().then_some(GreaterEqual),
        GreaterThan => ty.is_int().then_some(LessEqual),
        LessEqual => ty.is_int().then_some(GreaterThan),
        GreaterEqual => ty.is_int().then_some(LessThan),
        Above => Some(BelowEqual),
        Below => Some(AboveEqual),
        AboveEqual => Some(Below),
        BelowEqual => Some(Above),
        _ => None,
    }
}

pub fn is_relation(opcode: Opcode) -> bool {
    matches!(opcode, LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual)
}

pub fn inverted_relation(relation: Opcode) -> Option<Opcode> {
    if !is_relation(relation) {
        return None;
    }
    inverted_compare(relation, Type::Int64)
}

pub fn flipped_relation(relation: Opcode) -> Opcode {
    match relation {
        LessThan => GreaterThan,
        LessEqual => GreaterEqual,
        GreaterThan => LessThan,
        GreaterEqual => LessEqual,
        Below => Above,
        BelowEqual => AboveEqual,
        Above => Below,
        AboveEqual => BelowEqual,
        other => other,
    }
}

pub fn is_less_relation(relation: Opcode) -> bool {
    matches!(relation, LessThan | LessEqual | Below | BelowEqual)
}

pub fn is_unsigned_relation(relation: Opcode) -> bool {
    matches!(relation, Below | BelowEqual | Above | AboveEqual)
}

pub fn const_ptr_opcode() -> Opcode {
    Const64
}

pub fn is_constant(opcode: Opcode) -> bool {
    matches!(opcode, Const32 | Const64 | ConstDouble | ConstFloat | Const128)
}

pub fn opcode_for_constant(ty: Type) -> Opcode {
    match ty {
        Type::Int32 => Const32,
        Type::Int64 => Const64,
        Type::Float => ConstFloat,
        Type::Double => ConstDouble,
        Type::V128 => Const128,
        _ => panic!("no constant opcode for {}", ty),
    }
}

pub fn is_definitely_terminal(opcode: Opcode) -> bool {
    matches!(opcode, Jump | Branch | Switch | Oops | Return)
}

pub fn is_load(opcode: Opcode) -> bool {
    matches!(opcode, Load8Z | Load8S | Load16Z | Load16S | Load)
}

pub fn is_store(opcode: Opcode) -> bool {
    matches!(opcode, Store8 | Store16 | Store)
}

pub fn is_load_store(opcode: Opcode) -> bool {
    is_load(opcode) || is_store(opcode)
}

pub fn is_atom(opcode: Opcode) -> bool {
    matches!(opcode, AtomicWeakCAS | AtomicStrongCAS | AtomicXchgAdd | AtomicXchgAnd | AtomicXchgOr | AtomicXchgSub | AtomicXchgXor | AtomicXchg)
}

pub fn is_atomic_cas(opcode: Opcode) -> bool {
    matches!(opcode, AtomicWeakCAS | AtomicStrongCAS)
}

pub fn is_atomic_xchg(opcode: Opcode) -> bool {
    matches!(opcode, AtomicXchgAdd | AtomicXchgAnd | AtomicXchgOr | AtomicXchgSub | AtomicXchgXor | AtomicXchg)
}

pub fn is_memory_access(opcode: Opcode) -> bool {
    is_atom(opcode) || is_load_store(opcode)
}

pub fn is_memory_fill(opcode: Opcode) -> bool {
    matches!(opcode, MemoryFill8 | MemoryFill16 | MemoryFill32 | MemoryFill64 | MemoryFill128)
}

pub fn memory_fill_width(opcode: Opcode) -> Width {
    match opcode {
        MemoryFill8 => Width::W8,
        MemoryFill16 => Width::W16,
        MemoryFill32 => Width::W32,
        MemoryFill64 => Width::W64,
        MemoryFill128 => Width::W128,
        _ => panic!("not a memory fill"),
    }
}

pub fn memory_fill_opcode(width: Width) -> Opcode {
    match width {
        Width::W8 => MemoryFill8,
        Width::W16 => MemoryFill16,
        Width::W32 => MemoryFill32,
        Width::W64 => MemoryFill64,
        Width::W128 => MemoryFill128,
    }
}

pub fn memory_fill_pattern_type(opcode: Opcode) -> Type {
    match opcode {
        MemoryFill64 => Type::Int64,
        MemoryFill128 => Type::V128,
        _ => Type::Int32,
    }
}

pub fn sign_extend_opcode(width: Width) -> Opcode {
    match width {
        Width::W8 => SExt8,
        Width::W16 => SExt16,
        _ => panic!("bad sign extend width"),
    }
}

pub fn store_opcode(bank: Bank, width: Width) -> Opcode {
    match bank {
        Bank::GP => match width {
            Width::W8 => Store8,
            Width::W16 => Store16,
            _ => Store,
        },
        Bank::FP => Store,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Kind {
    opcode: Opcode,
    is_chill: bool,
    traps: bool,
    cloning_forbidden: bool,
}

impl Kind {
    pub const fn new(opcode: Opcode) -> Kind {
        Kind { opcode, is_chill: false, traps: false, cloning_forbidden: false }
    }
    pub fn opcode(self) -> Opcode {
        self.opcode
    }
    pub fn set_opcode(&mut self, opcode: Opcode) {
        self.opcode = opcode;
    }
    pub fn has_extra_bits(self) -> bool {
        self.is_chill || self.traps
    }
    pub fn has_is_chill(self) -> bool {
        matches!(self.opcode, Div | Mod)
    }
    pub fn is_chill(self) -> bool {
        self.is_chill
    }
    pub fn set_is_chill(&mut self, is_chill: bool) {
        debug_assert!(self.has_is_chill());
        self.is_chill = is_chill;
    }
    pub fn has_traps(self) -> bool {
        is_memory_access(self.opcode)
    }
    pub fn traps(self) -> bool {
        self.traps
    }
    pub fn set_traps(&mut self, traps: bool) {
        debug_assert!(self.has_traps());
        self.traps = traps;
    }
    pub fn has_cloning_forbidden(self) -> bool {
        matches!(self.opcode, Patchpoint)
    }
    pub fn is_cloning_forbidden(self) -> bool {
        self.cloning_forbidden
    }
    pub fn set_is_cloning_forbidden(&mut self, value: bool) {
        debug_assert!(self.has_cloning_forbidden());
        self.cloning_forbidden = value;
    }
    pub fn is_sensitive_to_nan(self) -> bool {
        false
    }
}

impl From<Opcode> for Kind {
    fn from(opcode: Opcode) -> Kind {
        Kind::new(opcode)
    }
}

pub fn chill(opcode: Opcode) -> Kind {
    let mut kind = Kind::new(opcode);
    kind.set_is_chill(true);
    kind
}

pub fn trapping(opcode: Opcode) -> Kind {
    let mut kind = Kind::new(opcode);
    kind.set_traps(true);
    kind
}

pub fn cloning_forbidden(opcode: Opcode) -> Kind {
    let mut kind = Kind::new(opcode);
    kind.set_is_cloning_forbidden(true);
    kind
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.opcode)?;
        let mut parts = Vec::new();
        if self.is_chill {
            parts.push("Chill");
        }
        if self.traps {
            parts.push("Traps");
        }
        if self.cloning_forbidden {
            parts.push("CloningForbidden");
        }
        if !parts.is_empty() {
            write!(f, "<{}>", parts.join("|"))?;
        }
        Ok(())
    }
}
