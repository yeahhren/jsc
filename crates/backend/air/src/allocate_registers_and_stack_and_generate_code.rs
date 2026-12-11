use crate::code::Code;
use crate::masm::MacroAssembler;

pub struct GenerateAndAllocateRegisters;

impl GenerateAndAllocateRegisters {
    pub fn new(_code: &Code) -> Self {
        GenerateAndAllocateRegisters
    }

    pub fn prepare_for_generation(&mut self, _code: &mut Code) {
        unimplemented!("AirAllocateRegistersAndStackAndGenerateCode is not ported yet")
    }

    pub fn generate(&mut self, _code: &mut Code, _jit: &mut dyn MacroAssembler) {
        unimplemented!("AirAllocateRegistersAndStackAndGenerateCode is not ported yet")
    }
}
