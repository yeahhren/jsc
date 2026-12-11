// Ported from JavaScriptCore assembler/X86Assembler.h and MacroAssemblerX86_64.h, BSD-2-Clause, Copyright Apple Inc.

pub mod assembler;
pub mod jump_shortening;
pub mod macro_assembler;
pub mod macro_assembler_forms;
pub mod macro_assembler_fp;
pub mod macro_assembler_simd;
pub mod registers;

#[cfg(test)]
mod tests;
