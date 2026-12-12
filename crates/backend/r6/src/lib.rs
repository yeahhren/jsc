// Ported from JavaScriptCore b3/B3ValueKey.cpp, B3UseCounts.cpp, B3PhiChildren.cpp, BSD-2-Clause, Copyright Apple Inc.

pub mod block;
pub mod dominators;
pub mod effects;
pub mod heap;
pub mod insertion_set;
pub mod int_range;
pub mod limits;
pub mod opcode;
pub mod origin;
pub mod phases;
pub mod procedure;
pub mod range_reductions;
pub mod relocatable;
pub mod ssa_calculator;
pub mod stackmap;
pub mod types;
pub mod validate;
pub mod value;
pub mod value_rep;

#[cfg(feature = "air")]
pub mod lower_to_air;
#[cfg(feature = "air")]
pub mod generate;
pub mod air_procedure;

#[cfg(test)]
mod tests;

pub use block::{BasicBlock, FrequencyClass, FrequentedBlock};
pub use effects::{Effects, Mutability};
pub use heap::{HeapRange, HeapSet};
pub use insertion_set::{BlockInsertionSet, InsertionSet};
pub use opcode::{Kind, Opcode};
pub use origin::Origin;
pub use procedure::Procedure;
pub use types::{Bank, Type, Width};
pub use value::{BlockId, Konst, StackSlotId, TriState, Value, ValueData, ValueId, ValueKey, VariableId};
pub use value_rep::{Reg, RegisterSet, ValueRep};

use opcode::*;

pub(crate) fn value_key_materialize(proc: &mut Procedure, key: &ValueKey, origin: Origin) -> Option<ValueId> {
    match key.opcode() {
        FramePointer => Some(proc.add_frame_pointer(origin)),
        Const32 => Some(proc.add_const32(origin, key.data[0] as i32)),
        Const64 => Some(proc.add_const64(origin, key.data[0] as i64)),
        ConstDouble => Some(proc.add_const_double(origin, f64::from_bits(key.data[0]))),
        ConstFloat => Some(proc.add_const_float(origin, f32::from_bits(key.data[0] as u32))),
        Const128 => Some(proc.add_const128(origin, key.data[0] as u128 | ((key.data[1] as u128) << 64))),
        ArgumentReg => Some(proc.add_argument_reg(origin, Reg::from_index(key.data[0] as u8))),
        SlotBase => Some(proc.add_slot_base(origin, StackSlotId(key.data[0] as u32))),
        Identity | Opaque | Abs | Floor | Ceil | FTrunc | Sqrt | Neg | Depend | SExt8 | SExt16 | SExt8To64 | SExt16To64 | SExt32 | ZExt32
        | Clz | PopCount | Trunc | IToD | IToF | FloatToDouble | DoubleToFloat | BitwiseCast | PurifyNaN => {
            Some(proc.new_typed_value(key.kind, key.ty, origin, &[key.child(0)]))
        }
        Add | Sub | Mul | MulHigh | UMulHigh | Div | UDiv | Mod | UMod | FMax | FMin | BitAnd | BitOr | BitXor | Shl | SShr | ZShr | RotR | RotL
        | Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual | EqualOrUnordered => {
            Some(proc.new_typed_value(key.kind, key.ty, origin, &[key.child(0), key.child(1)]))
        }
        Select => Some(proc.new_typed_value(key.kind, key.ty, origin, &[key.child(0), key.child(1), key.child(2)])),
        _ => None,
    }
}

pub struct UseCounts {
    counts: Vec<(u32, u32)>,
}

impl UseCounts {
    pub fn new(proc: &Procedure) -> UseCounts {
        let mut counts = vec![(0u32, 0u32); proc.num_value_slots()];
        for b in proc.block_order() {
            for &v in &proc.block(*b).values {
                let value = proc.value(v);
                let mut seen: Vec<ValueId> = Vec::new();
                for &c in value.children.iter() {
                    counts[c.index()].0 += 1;
                    if !seen.contains(&c) {
                        seen.push(c);
                        counts[c.index()].1 += 1;
                    }
                }
            }
        }
        UseCounts { counts }
    }
    pub fn num_uses(&self, v: ValueId) -> u32 {
        self.counts.get(v.index()).map_or(0, |c| c.0)
    }
    pub fn num_using_instructions(&self, v: ValueId) -> u32 {
        self.counts.get(v.index()).map_or(0, |c| c.1)
    }
}

pub struct PhiChildren {
    upsilons: Vec<Vec<ValueId>>,
    phis: Vec<ValueId>,
}

impl PhiChildren {
    pub fn new(proc: &Procedure) -> PhiChildren {
        let mut upsilons: Vec<Vec<ValueId>> = vec![Vec::new(); proc.num_value_slots()];
        let mut phis = Vec::new();
        for b in proc.block_order() {
            for &v in &proc.block(*b).values {
                let value = proc.value(v);
                if value.opcode() == Upsilon {
                    if let Some(phi) = value.phi() {
                        if upsilons[phi.index()].is_empty() {
                            phis.push(phi);
                        }
                        upsilons[phi.index()].push(v);
                    }
                }
            }
        }
        PhiChildren { upsilons, phis }
    }
    pub fn upsilons(&self, phi: ValueId) -> &[ValueId] {
        self.upsilons.get(phi.index()).map_or(&[], |v| v.as_slice())
    }
    pub fn values(&self, proc: &Procedure, phi: ValueId) -> Vec<ValueId> {
        self.upsilons(phi).iter().map(|&u| proc.child(u, 0)).collect()
    }
    pub fn phis(&self) -> &[ValueId] {
        &self.phis
    }
}
