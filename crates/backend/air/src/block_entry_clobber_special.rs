// Ported from JavaScriptCore b3/air/AirBlockEntryClobberSpecial.h and AirBlockEntryClobberSpecial.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::Role;
use crate::generation_context::GenerationContext;
use crate::inst::Inst;
use crate::masm::{Jump, MacroAssembler};
use crate::reg::RegisterSet;
use crate::special::Special;
use crate::width::{Bank, Width};
use std::any::Any;

pub struct BlockEntryClobberSpecial {
    clobbered_registers: RegisterSet,
}

impl BlockEntryClobberSpecial {
    pub fn new(clobbered_registers: &RegisterSet) -> Self {
        BlockEntryClobberSpecial { clobbered_registers: *clobbered_registers }
    }

    pub fn clobbered_registers(&self) -> &RegisterSet {
        &self.clobbered_registers
    }

    pub fn deep_dump(&self) -> String {
        format!("Clobbers on entry: {:?}", self.clobbered_registers)
    }
}

impl Special for BlockEntryClobberSpecial {
    fn name(&self) -> String {
        "BlockEntryClobber".to_string()
    }

    fn for_each_arg(&self, _inst: &Inst, _f: &mut dyn FnMut(usize, Role, Bank, Width)) {}

    fn is_valid(&self, inst: &Inst) -> bool {
        inst.args.len() == 1
    }

    fn admits_stack(&self, _inst: &Inst, _arg_index: usize) -> bool {
        false
    }

    fn admits_extended_offset_addr(&self, _inst: &Inst, _arg_index: usize) -> bool {
        false
    }

    fn report_used_registers(&self, _inst: &Inst, _used: &RegisterSet) {}

    fn generate(&self, _inst: &Inst, _jit: &mut dyn MacroAssembler, _context: &mut GenerationContext) -> Jump {
        Jump::default()
    }

    fn extra_early_clobbered_regs(&self, _inst: &Inst) -> RegisterSet {
        self.clobbered_registers
    }

    fn extra_clobbered_regs(&self, _inst: &Inst) -> RegisterSet {
        RegisterSet::default()
    }

    fn has_fixed_forms(&self, _inst: &Inst) -> bool {
        true
    }

    fn needs_frame(&self, _inst: &Inst) -> bool {
        true
    }

    fn clobbers_at_block_entry(&self, _inst: &Inst) -> bool {
        true
    }

    fn has_non_arg_effects(&self, _inst: &Inst) -> bool {
        true
    }

    fn has_non_arg_non_control_effects(&self, _inst: &Inst) -> bool {
        true
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
