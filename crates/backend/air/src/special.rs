// Ported from JavaScriptCore b3/air/AirSpecial.h and AirSpecial.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::Role;
use crate::generation_context::GenerationContext;
use crate::inst::Inst;
use crate::masm::{Jump, MacroAssembler};
use crate::reg::RegisterSet;
use crate::width::{Bank, Width};
use std::any::Any;

pub const DUMP_PREFIX: &str = "&";

pub trait Special: Any {
    fn name(&self) -> String;

    fn for_each_arg(&self, inst: &Inst, f: &mut dyn FnMut(usize, Role, Bank, Width));
    fn is_valid(&self, inst: &Inst) -> bool;
    fn admits_stack(&self, inst: &Inst, arg_index: usize) -> bool;
    fn admits_extended_offset_addr(&self, inst: &Inst, arg_index: usize) -> bool;

    fn should_try_aliasing_def(&self, _inst: &Inst) -> Option<usize> {
        None
    }

    fn report_used_registers(&self, inst: &Inst, used: &RegisterSet);

    fn generate(&self, inst: &Inst, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) -> Jump;

    fn extra_early_clobbered_regs(&self, inst: &Inst) -> RegisterSet;
    fn extra_clobbered_regs(&self, inst: &Inst) -> RegisterSet;

    fn is_terminal(&self, _inst: &Inst) -> bool {
        false
    }

    fn has_fixed_forms(&self, _inst: &Inst) -> bool {
        false
    }

    fn needs_frame(&self, _inst: &Inst) -> bool {
        true
    }

    fn clobbers_at_block_entry(&self, _inst: &Inst) -> bool {
        false
    }

    fn has_non_arg_effects(&self, _inst: &Inst) -> bool {
        true
    }

    fn has_non_arg_non_control_effects(&self, _inst: &Inst) -> bool {
        true
    }

    fn as_any(&self) -> &dyn Any;
}
