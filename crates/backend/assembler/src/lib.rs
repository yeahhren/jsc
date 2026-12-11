pub mod abstract_masm;
pub mod arm64;
pub mod buffer;
pub mod code_location;
pub mod common;
pub mod cpu;
pub mod executable;
pub mod link_buffer;
pub mod reg;
pub mod relocation;
pub mod simd;
pub mod x86;

pub use abstract_masm::{Call, DataLabel32, DataLabelCompact, DataLabelPtr, Jump, JumpList, Label, PatchableJump, Scale, TrustedImm32, TrustedImm64, TrustedImmPtr};
pub use link_buffer::{LinkBuffer, LinkableMacroAssembler};
pub use reg::{Reg, RegisterSet};
pub use relocation::{ObjectRelocationKind, RelocatableCode, Relocation, RelocationKind, Symbol};

#[cfg(target_arch = "x86_64")]
pub use x86::macro_assembler::{Address, BaseIndex, DoubleCondition, MacroAssemblerX86_64 as MacroAssembler, RelationalCondition, ResultCondition, StatusCondition};

#[cfg(target_arch = "aarch64")]
pub use arm64::macro_assembler::{Address, BaseIndex, DoubleCondition, MacroAssemblerARM64 as MacroAssembler, RelationalCondition, ResultCondition, StatusCondition};
