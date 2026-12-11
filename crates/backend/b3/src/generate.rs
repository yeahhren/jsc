// Ported from JavaScriptCore b3/B3Generate.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::lower_to_air::lower_to_air;
use crate::procedure::Procedure;
use overture_air::code::Code;
use overture_air::generate::PipelineOptions;
use overture_air::masm::MacroAssembler;

pub fn generate_to_air(proc: &mut Procedure, code: &mut Code) -> bool {
    if !crate::phases::optimize(proc) {
        return false;
    }
    if proc.policy().validates_after_each_phase {
        crate::validate::validate(proc);
    }
    lower_to_air(proc, code);
    true
}

pub fn prepare_for_generation(proc: &mut Procedure, options: &PipelineOptions) -> Option<Code> {
    let mut code = Code::with_procedure(options.opt_level, Default::default(), Default::default(), Box::new(crate::air_procedure::B3AirProcedure::new(proc)));
    if !generate_to_air(proc, &mut code) {
        return None;
    }
    overture_air::generate::prepare_for_generation(&mut code, options);
    Some(code)
}

pub fn generate(code: &mut Code, jit: &mut dyn MacroAssembler) {
    overture_air::generate::generate(code, jit);
}

pub fn compile(proc: &mut Procedure, options: &PipelineOptions, jit: &mut dyn MacroAssembler) -> Option<Code> {
    let mut code = prepare_for_generation(proc, options)?;
    generate(&mut code, jit);
    Some(code)
}
