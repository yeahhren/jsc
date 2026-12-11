// Ported from JavaScriptCore b3/B3StackmapValue.h, B3StackmapValue.cpp, B3PatchpointValue.h, B3CheckValue.h, B3StackmapGenerationParams.h, B3ConstrainedValue.h, BSD-2-Clause, Copyright Apple Inc.

use crate::effects::Effects;
use crate::origin::Origin;
use crate::value::ValueId;
use crate::value_rep::{Reg, RegisterSet, ValueRep, ValueRepKind};
use overture_air::generation_context::GenerationContext;
use overture_air::masm::{Label, MacroAssembler};
use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

pub type StackmapGenerator = Arc<dyn Fn(&mut dyn MacroAssembler, &mut StackmapGenerationParams<'_>) + Send + Sync>;

#[derive(Clone, Debug)]
pub struct PatchpointData {
    pub result_constraints: Vec<ValueRep>,
    pub effects: Effects,
    pub num_gp_scratch_registers: u8,
    pub num_fp_scratch_registers: u8,
    pub late_clobbered_on_successor: Vec<RegisterSet>,
    pub rematerializable: bool,
}

impl PatchpointData {
    pub fn clobber_late_on_successor(&mut self, successor_index: usize, registers: &RegisterSet) {
        if self.late_clobbered_on_successor.len() <= successor_index {
            self.late_clobbered_on_successor.resize(successor_index + 1, RegisterSet::default());
        }
        self.late_clobbered_on_successor[successor_index].merge(registers);
    }
    pub fn late_clobbered_on_successor(&self, successor_index: usize) -> RegisterSet {
        self.late_clobbered_on_successor.get(successor_index).copied().unwrap_or_default()
    }
    pub fn number_of_successor_clobbers(&self) -> usize {
        self.late_clobbered_on_successor.len()
    }
}

impl Default for PatchpointData {
    fn default() -> PatchpointData {
        PatchpointData {
            result_constraints: vec![ValueRep::new(ValueRepKind::WarmAny)],
            effects: Effects::for_call(),
            num_gp_scratch_registers: 0,
            num_fp_scratch_registers: 0,
            late_clobbered_on_successor: Vec::new(),
            rematerializable: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct StackmapData {
    pub reps: Vec<ValueRep>,
    pub generator: Option<StackmapGenerator>,
    pub early_clobbered: RegisterSet,
    pub late_clobbered: RegisterSet,
    pub used_registers: RegisterSet,
    pub registers_to_release: RegisterSet,
    pub constraints_frozen: bool,
    pub runs_without_frame: bool,
    pub follows_frame_setup: bool,
    pub needs_frame_record: bool,
    pub is_suspension: bool,
    pub shares_late_path: bool,
    pub releases_dead_values: bool,
    pub patchpoint: Option<PatchpointData>,
}

impl fmt::Debug for StackmapData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StackmapData")
            .field("reps", &self.reps)
            .field("early_clobbered", &self.early_clobbered)
            .field("late_clobbered", &self.late_clobbered)
            .field("patchpoint", &self.patchpoint)
            .finish()
    }
}

impl StackmapData {
    pub fn new_patchpoint() -> StackmapData {
        StackmapData { patchpoint: Some(PatchpointData::default()), ..StackmapData::default() }
    }
    pub fn rep(&self, child_index: usize) -> ValueRep {
        self.reps.get(child_index).copied().unwrap_or_default()
    }
    pub fn set_constraint(&mut self, child_index: usize, rep: ValueRep) {
        if rep == ValueRep::new(ValueRepKind::WarmAny) && child_index >= self.reps.len() {
            return;
        }
        while self.reps.len() <= child_index {
            self.reps.push(ValueRep::default());
        }
        self.reps[child_index] = rep;
    }
    pub fn clobber_early(&mut self, set: &RegisterSet) {
        self.early_clobbered.merge(set);
    }
    pub fn clobber_late(&mut self, set: &RegisterSet) {
        self.late_clobbered.merge(set);
    }
    pub fn clobber(&mut self, set: &RegisterSet) {
        self.clobber_early(set);
        self.clobber_late(set);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ConstrainedValue {
    pub value: ValueId,
    pub rep: ValueRep,
}

impl ConstrainedValue {
    pub fn new(value: ValueId, rep: ValueRep) -> ConstrainedValue {
        ConstrainedValue { value, rep }
    }
    pub fn any(value: ValueId) -> ConstrainedValue {
        ConstrainedValue { value, rep: ValueRep::default() }
    }
}

impl fmt::Display for ConstrainedValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "@{}:{}", self.value.0, self.rep)
    }
}

pub struct StackmapGenerationParams<'a> {
    pub value: ValueId,
    pub origin: Origin,
    pub reps: Vec<ValueRep>,
    pub gp_scratch: Vec<Reg>,
    pub fp_scratch: Vec<Reg>,
    pub used_registers: RegisterSet,
    pub is_terminal: bool,
    pub context: &'a mut GenerationContext,
}

impl<'a> StackmapGenerationParams<'a> {
    pub fn size(&self) -> usize {
        self.reps.len()
    }
    pub fn get(&self, index: usize) -> ValueRep {
        self.reps[index]
    }
    pub fn gp_scratch(&self, index: usize) -> Reg {
        self.gp_scratch[index]
    }
    pub fn fp_scratch(&self, index: usize) -> Reg {
        self.fp_scratch[index]
    }
    pub fn used_registers(&self) -> RegisterSet {
        self.used_registers
    }
    pub fn unavailable_registers(&self) -> RegisterSet {
        let mut result = self.used_registers;
        let code = self.context.code();
        let mut unsaved = overture_air::reg::RegisterSet::callee_save_registers();
        unsaved.merge(&code.policy().registers.saved_by_callee);
        unsaved.exclude(&code.callee_save_registers());
        unsaved.for_each(|reg| result.add(Reg::from_air(reg), crate::types::Width::W64));
        for reg in &self.gp_scratch {
            result.remove(*reg);
        }
        for reg in &self.fp_scratch {
            result.remove(*reg);
        }
        result
    }
    pub fn successor_labels(&self) -> Vec<Rc<Cell<Label>>> {
        assert!(self.is_terminal);
        let code = self.context.code();
        let block = self.context.current_block.expect("no current block");
        assert_eq!(self.context.index_in_block, code.block(block).size() - 1);
        let successors: Vec<_> = code.block(block).successor_blocks().collect();
        successors
            .into_iter()
            .map(|s| self.context.block_labels[code.block(s).index() as usize].clone().expect("successor has no label"))
            .collect()
    }
    pub fn falls_through_to_successor(&self, successor_index: usize) -> bool {
        assert!(self.is_terminal);
        let code = self.context.code();
        let block = self.context.current_block.expect("no current block");
        assert_eq!(self.context.index_in_block, code.block(block).size() - 1);
        Some(code.block(block).successor_block(successor_index)) == code.find_next_block(block)
    }
    pub fn add_late_path(&mut self, f: impl FnOnce(&mut dyn MacroAssembler, &mut GenerationContext) + 'static) {
        self.context.add_late_path(overture_air::inst::Origin(self.value.0 as usize + 1), f);
    }
}
