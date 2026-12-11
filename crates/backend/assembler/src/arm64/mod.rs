// Ported from JavaScriptCore assembler/ARM64Assembler.h and ARM64Registers.h, BSD-2-Clause, Copyright Apple Inc.

pub mod assembler;
pub mod insn_fp;
pub mod insn_int;
pub mod insn_simd;
pub mod link;
pub mod macro_assembler;
pub mod macro_assembler_branch;
pub mod macro_assembler_forms;
pub mod macro_assembler_fp;
pub mod macro_assembler_int;
pub mod macro_assembler_link;
pub mod macro_assembler_mem;
pub mod macro_assembler_misc;
pub mod macro_assembler_simd;
pub mod registers;
#[cfg(test)]
mod tests;
