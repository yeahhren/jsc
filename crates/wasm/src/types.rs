use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValType {
    I32,
    I64,
    F32,
    F64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
}

impl Val {
    pub fn ty(&self) -> ValType {
        match self {
            Val::I32(_) => ValType::I32,
            Val::I64(_) => ValType::I64,
            Val::F32(_) => ValType::F32,
            Val::F64(_) => ValType::F64,
        }
    }

    pub fn zero(ty: ValType) -> Val {
        match ty {
            ValType::I32 => Val::I32(0),
            ValType::I64 => Val::I64(0),
            ValType::F32 => Val::F32(0.0),
            ValType::F64 => Val::F64(0.0),
        }
    }

    pub fn to_bits(&self) -> u64 {
        match *self {
            Val::I32(v) => v as u32 as u64,
            Val::I64(v) => v as u64,
            Val::F32(v) => v.to_bits() as u64,
            Val::F64(v) => v.to_bits(),
        }
    }

    pub fn from_bits(ty: ValType, bits: u64) -> Val {
        match ty {
            ValType::I32 => Val::I32(bits as u32 as i32),
            ValType::I64 => Val::I64(bits as i64),
            ValType::F32 => Val::F32(f32::from_bits(bits as u32)),
            ValType::F64 => Val::F64(f64::from_bits(bits)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FuncType {
    pub params: Vec<ValType>,
    pub results: Vec<ValType>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExternType {
    Func(FuncType),
    Table { elem_funcref: bool, min: u32, max: Option<u32> },
    Memory { min: u32, max: Option<u32> },
    Global { ty: ValType, mutable: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportDesc {
    pub module: String,
    pub name: String,
    pub ty: ExternType,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportDesc {
    pub name: String,
    pub ty: ExternType,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Trap {
    Unreachable,
    MemoryOutOfBounds,
    DivideByZero,
    IntegerOverflow,
    InvalidConversionToInteger,
    IndirectCallToNull,
    IndirectCallTypeMismatch,
    TableOutOfBounds,
    StackOverflow,
    Host(String),
}

impl Trap {
    pub(crate) fn from_code(code: u32, host: Option<String>) -> Trap {
        match code {
            TRAP_UNREACHABLE => Trap::Unreachable,
            TRAP_MEMORY_OOB => Trap::MemoryOutOfBounds,
            TRAP_DIV_ZERO => Trap::DivideByZero,
            TRAP_INT_OVERFLOW => Trap::IntegerOverflow,
            TRAP_BAD_CONVERSION => Trap::InvalidConversionToInteger,
            TRAP_CALL_NULL => Trap::IndirectCallToNull,
            TRAP_CALL_MISMATCH => Trap::IndirectCallTypeMismatch,
            TRAP_TABLE_OOB => Trap::TableOutOfBounds,
            TRAP_STACK_OVERFLOW => Trap::StackOverflow,
            _ => Trap::Host(host.unwrap_or_else(|| "host error".to_string())),
        }
    }
}

pub(crate) const TRAP_UNREACHABLE: u32 = 1;
pub(crate) const TRAP_MEMORY_OOB: u32 = 2;
pub(crate) const TRAP_DIV_ZERO: u32 = 3;
pub(crate) const TRAP_INT_OVERFLOW: u32 = 4;
pub(crate) const TRAP_BAD_CONVERSION: u32 = 5;
pub(crate) const TRAP_CALL_NULL: u32 = 6;
pub(crate) const TRAP_CALL_MISMATCH: u32 = 7;
pub(crate) const TRAP_TABLE_OOB: u32 = 8;
pub(crate) const TRAP_STACK_OVERFLOW: u32 = 9;
pub(crate) const TRAP_HOST: u32 = 10;

impl fmt::Display for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trap::Unreachable => f.write_str("unreachable"),
            Trap::MemoryOutOfBounds => f.write_str("out of bounds memory access"),
            Trap::DivideByZero => f.write_str("integer divide by zero"),
            Trap::IntegerOverflow => f.write_str("integer overflow"),
            Trap::InvalidConversionToInteger => f.write_str("invalid conversion to integer"),
            Trap::IndirectCallToNull => f.write_str("uninitialized element"),
            Trap::IndirectCallTypeMismatch => f.write_str("indirect call type mismatch"),
            Trap::TableOutOfBounds => f.write_str("undefined element: table index out of bounds"),
            Trap::StackOverflow => f.write_str("call stack exhausted"),
            Trap::Host(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Trap {}

#[derive(Clone, Debug, PartialEq)]
pub struct CompileError(pub String);

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CompileError {}

#[derive(Clone, Debug, PartialEq)]
pub enum InstantiateError {
    Link(String),
    Trap(Trap),
}

impl fmt::Display for InstantiateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstantiateError::Link(m) => write!(f, "link error: {m}"),
            InstantiateError::Trap(t) => write!(f, "trap: {t}"),
        }
    }
}

impl std::error::Error for InstantiateError {}
