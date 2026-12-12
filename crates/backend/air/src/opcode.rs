// Ported from JavaScriptCore b3/air/AirOpcode.h, AirOpcodeUtils.h and AirKind.h, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::ArgKind;
use crate::custom::*;
use crate::masm::CpuFeatureSet;

include!(concat!(env!("OUT_DIR"), "/air_opcode.rs"));

impl Opcode {
    pub fn name(self) -> &'static str {
        OPCODE_NAMES[self as usize]
    }

    pub fn from_index(index: usize) -> Opcode {
        ALL_OPCODES[index]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Kind {
    pub opcode: Opcode,
    pub effects: bool,
    pub spill: bool,
}

impl From<Opcode> for Kind {
    fn from(opcode: Opcode) -> Self {
        Kind { opcode, effects: false, spill: false }
    }
}

impl Kind {
    pub fn new(opcode: Opcode) -> Kind {
        opcode.into()
    }

    pub fn is_set(&self) -> bool {
        self.opcode != Opcode::Padding || self.effects || self.spill
    }

    pub fn hash(&self) -> u32 {
        self.opcode as u32 + if self.effects { 1 << 14 } else { 0 }
    }
}

impl std::fmt::Debug for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.opcode.name())?;
        if self.effects {
            write!(f, "<Effects>")?;
        }
        Ok(())
    }
}
