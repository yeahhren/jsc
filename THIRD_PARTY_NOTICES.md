# Third-party notices

Parts of Overture are derived from WebKit's JavaScriptCore, as published in Bun's fork (https://github.com/oven-sh/WebKit). Each Rust file containing derived code starts with a one-line notice naming its upstream source. That file and its upstream files are listed below with their copyright holders and licences.

Overture itself is licensed under MIT OR Apache-2.0. Code derived from LGPL-licensed upstream files appears only in build-time crates (compiler, bundler, cli, pm) and is never linked into executables that Overture produces.

## Ported files

| Overture file | Upstream file(s) | Copyright | Licence |
|---|---|---|---|
| crates/backend/assembler/src/buffer.rs | Source/JavaScriptCore/assembler/AssemblerBuffer.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/common.rs | Source/JavaScriptCore/assembler/AssemblerCommon.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/abstract_masm.rs | Source/JavaScriptCore/assembler/AbstractMacroAssembler.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/code_location.rs | Source/JavaScriptCore/assembler/CodeLocation.h, MacroAssemblerCodeRef.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/cpu.rs | Source/JavaScriptCore/assembler/CPU.h, MacroAssemblerX86Common.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/executable.rs | Source/JavaScriptCore/jit/ExecutableAllocator.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/reg.rs | Source/JavaScriptCore/jit/Reg.h, RegisterSet.h, RegisterSet.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/x86/registers.rs | Source/JavaScriptCore/assembler/X86Registers.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/x86/assembler.rs | Source/JavaScriptCore/assembler/X86Assembler.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/x86/macro_assembler.rs, crates/backend/assembler/src/x86/macro_assembler_fp.rs | Source/JavaScriptCore/assembler/MacroAssemblerX86_64.h, MacroAssemblerX86_64.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/link_buffer.rs | Source/JavaScriptCore/assembler/LinkBuffer.h, LinkBuffer.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/relocation.rs | Source/JavaScriptCore/assembler/RelocationKind.h, aot/image/AOTRelocation.h | Oven, Inc. | BSD-2-Clause |
| crates/engine/src/shape.rs | Source/JavaScriptCore/runtime/Structure.cpp, Structure.h, StructureTransitionTable.h | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/exit_profile.rs | Source/JavaScriptCore/bytecode/ExitKind.h, ExitKind.cpp, DFGExitProfile.h, DFGExitProfile.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/reopt.rs | Source/JavaScriptCore/bytecode/CodeBlock.cpp, ExecutionCounter.cpp, dfg/DFGOSRExitCompilerCommon.cpp, dfg/DFGOperations.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/build.rs, crates/backend/air/AirOpcode.opcodes | Source/JavaScriptCore/b3/air/opcode_generator.rb, Source/JavaScriptCore/b3/air/AirOpcode.opcodes | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/masm.rs | Source/JavaScriptCore/assembler/MacroAssembler.h, Source/JavaScriptCore/assembler/AbstractMacroAssembler.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/width.rs | Source/JavaScriptCore/b3/B3Bank.h, Source/JavaScriptCore/b3/B3Width.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/reg.rs | Source/JavaScriptCore/jit/Reg.h, Source/JavaScriptCore/jit/RegisterSet.h, Source/JavaScriptCore/jit/GPRInfo.h, Source/JavaScriptCore/jit/FPRInfo.h, Source/JavaScriptCore/jit/RegisterAtOffsetList.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/arg.rs | Source/JavaScriptCore/b3/air/AirArg.h, Source/JavaScriptCore/b3/air/AirArg.cpp, Source/JavaScriptCore/b3/air/AirArgInlines.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/tmp.rs | Source/JavaScriptCore/b3/air/AirTmp.h, Source/JavaScriptCore/b3/air/AirTmpInlines.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/inst.rs, crates/backend/air/src/opcode.rs | Source/JavaScriptCore/b3/air/AirInst.h, Source/JavaScriptCore/b3/air/AirInst.cpp, Source/JavaScriptCore/b3/air/AirInstInlines.h, Source/JavaScriptCore/b3/air/AirKind.h, Source/JavaScriptCore/b3/air/AirFormTable.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/basic_block.rs | Source/JavaScriptCore/b3/air/AirBasicBlock.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/code.rs | Source/JavaScriptCore/b3/air/AirCode.h, Source/JavaScriptCore/b3/air/AirCode.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/stack_slot.rs | Source/JavaScriptCore/b3/air/AirStackSlot.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/special.rs | Source/JavaScriptCore/b3/air/AirSpecial.h, Source/JavaScriptCore/b3/air/AirSpecial.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/ccall_special.rs | Source/JavaScriptCore/b3/air/AirCCallSpecial.h, Source/JavaScriptCore/b3/air/AirCCallSpecial.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/custom.rs | Source/JavaScriptCore/b3/air/AirCustom.h, Source/JavaScriptCore/b3/air/AirCustom.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/generation_context.rs | Source/JavaScriptCore/b3/air/AirGenerationContext.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/insertion_set.rs | Source/JavaScriptCore/b3/air/AirInsertionSet.h, Source/JavaScriptCore/b3/air/AirInsertionSet.cpp, Source/JavaScriptCore/b3/air/AirBlockInsertionSet.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/liveness.rs | Source/JavaScriptCore/b3/air/AirLivenessAdapter.h, Source/JavaScriptCore/b3/air/AirLiveness.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/reg_liveness.rs | Source/JavaScriptCore/b3/air/AirRegLiveness.h, Source/JavaScriptCore/b3/air/AirRegLiveness.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/validate.rs | Source/JavaScriptCore/b3/air/AirValidate.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/simplify_cfg.rs | Source/JavaScriptCore/b3/air/AirSimplifyCFG.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/eliminate_dead_code.rs | Source/JavaScriptCore/b3/air/AirEliminateDeadCode.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/fix_partial_register_stalls.rs | Source/JavaScriptCore/b3/air/AirFixPartialRegisterStalls.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/pad_interference.rs | Source/JavaScriptCore/b3/air/AirPadInterference.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/report_used_registers.rs | Source/JavaScriptCore/b3/air/AirReportUsedRegisters.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/lower_entry_switch.rs | Source/JavaScriptCore/b3/air/AirLowerEntrySwitch.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/stack_allocation.rs | Source/JavaScriptCore/b3/air/AirStackAllocation.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/allocate_stack_by_graph_coloring.rs | Source/JavaScriptCore/b3/air/AirAllocateStackByGraphColoring.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/lower_stack_args.rs | Source/JavaScriptCore/b3/air/AirLowerStackArgs.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/optimize_block_order.rs | Source/JavaScriptCore/b3/air/AirOptimizeBlockOrder.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/generate.rs | Source/JavaScriptCore/b3/air/AirGenerate.cpp | Apple Inc. | BSD-2-Clause |

## BSD-2-Clause

Copyright (C) Apple Inc. All rights reserved.
Copyright (C) Oven, Inc. All rights reserved.

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## LGPL-2.0-or-later

Upstream files under the GNU Library General Public License version 2 or later are used only in build-time crates, as stated above. The full licence text is at https://www.gnu.org/licenses/old-licenses/lgpl-2.0.html.
