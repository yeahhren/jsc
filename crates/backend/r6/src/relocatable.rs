// Ported from JavaScriptCore b3/B3RelocatableValue.h, B3RelocatableValue.cpp, B3RelocationLowering.h, BSD-2-Clause, Copyright Oven, Inc.

use crate::insertion_set::InsertionSet;
use crate::origin::Origin;
use crate::procedure::Procedure;
use crate::value::ValueId;
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RelocationSymbol {
    pub space: u32,
    pub index: u32,
}

pub const RUNTIME_FUNCTION_SPACE: u32 = 0;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u32)]
pub enum RuntimeFunction {
    FmodDouble,
    CeilDouble,
    CeilFloat,
    FloorDouble,
    FloorFloat,
    TruncDouble,
    TruncFloat,
    MemoryMove,
    GCSafeMemoryMove,
    MemoryFill8,
    MemoryFill16,
    MemoryFill32,
    MemoryFill64,
    GCSafeMemoryFill64,
    MemoryFill128,
}

pub const NUMBER_OF_RUNTIME_FUNCTIONS: u32 = 15;

impl RuntimeFunction {
    pub fn from_index(index: u32) -> Option<RuntimeFunction> {
        use RuntimeFunction::*;
        const ALL: [RuntimeFunction; 15] = [
            FmodDouble, CeilDouble, CeilFloat, FloorDouble, FloorFloat, TruncDouble, TruncFloat, MemoryMove, GCSafeMemoryMove, MemoryFill8,
            MemoryFill16, MemoryFill32, MemoryFill64, GCSafeMemoryFill64, MemoryFill128,
        ];
        ALL.get(index as usize).copied()
    }
}

impl fmt::Display for RelocationSymbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.space == RUNTIME_FUNCTION_SPACE {
            if let Some(function) = RuntimeFunction::from_index(self.index) {
                return write!(f, "{:?}", function);
            }
        }
        write!(f, "space = {}, index = {}", self.space, self.index)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectCallee {
    pub symbol: overture_assembler::relocation::Symbol,
    pub addend: i64,
}

pub trait RelocationLowering: Send + Sync {
    fn lower(&self, proc: &mut Procedure, insertion_set: &mut InsertionSet, index: usize, relocatable: ValueId) -> Option<ValueId>;
    fn direct_callee(&self, _proc: &Procedure, _relocatable: ValueId) -> Option<DirectCallee> {
        None
    }
}

pub trait RuntimeFunctionAddresses: Send + Sync {
    fn address_of(&self, function: RuntimeFunction) -> u64;
}

pub fn address_of(proc: &mut Procedure, function: RuntimeFunction, origin: Origin) -> ValueId {
    if proc.policy().addressing.is_position_independent {
        return proc.add_relocatable(origin, RelocationSymbol { space: RUNTIME_FUNCTION_SPACE, index: function as u32 }, 0);
    }
    let address = proc
        .policy()
        .addressing
        .runtime_functions
        .as_ref()
        .map(|table| table.address_of(function))
        .expect("absolute addressing needs a runtime function table");
    proc.add_const_ptr(origin, address)
}
