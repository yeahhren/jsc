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
| crates/backend/assembler/src/x86/macro_assembler.rs, crates/backend/assembler/src/x86/macro_assembler_fp.rs, crates/backend/assembler/src/x86/macro_assembler_simd.rs | Source/JavaScriptCore/assembler/MacroAssemblerX86_64.h, MacroAssemblerX86_64.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/link_buffer.rs | Source/JavaScriptCore/assembler/LinkBuffer.h, LinkBuffer.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/relocation.rs | Source/JavaScriptCore/assembler/RelocationKind.h, aot/image/AOTRelocation.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/assembler/src/x86/macro_assembler_forms.rs | Source/JavaScriptCore/assembler/MacroAssemblerX86_64.h, MacroAssembler.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/arm64/macro_assembler.rs, macro_assembler_int.rs, macro_assembler_mem.rs, macro_assembler_fp.rs, macro_assembler_branch.rs, macro_assembler_misc.rs, macro_assembler_simd.rs | Source/JavaScriptCore/assembler/MacroAssemblerARM64.h, MacroAssemblerARM64.cpp, AbstractMacroAssembler.h, AssemblerCommon.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/arm64/macro_assembler_forms.rs | Source/JavaScriptCore/assembler/MacroAssembler.h, MacroAssemblerARM64.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/arm64/macro_assembler_link.rs | Source/JavaScriptCore/assembler/MacroAssemblerARM64.h, MacroAssemblerARM64.cpp, LinkBuffer.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/x86/jump_shortening.rs | Source/JavaScriptCore/assembler/X86JumpShortening.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/assembler/src/simd.rs | Source/JavaScriptCore/jit/SIMDInfo.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/arm64/registers.rs | Source/JavaScriptCore/assembler/ARM64Registers.h | Apple Inc. | BSD-2-Clause |
| crates/backend/assembler/src/arm64/mod.rs, crates/backend/assembler/src/arm64/assembler.rs, crates/backend/assembler/src/arm64/insn_int.rs, crates/backend/assembler/src/arm64/insn_fp.rs, crates/backend/assembler/src/arm64/insn_simd.rs, crates/backend/assembler/src/arm64/link.rs | Source/JavaScriptCore/assembler/ARM64Assembler.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/masm_impl.rs | Source/JavaScriptCore/assembler/MacroAssembler.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/masm_impl_arm64.rs | Source/JavaScriptCore/assembler/MacroAssemblerARM64.h, Source/JavaScriptCore/assembler/MacroAssembler.h, Source/JavaScriptCore/jit/AssemblyHelpers.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/masm_impl_base.rs | Source/JavaScriptCore/assembler/MacroAssemblerX86_64.h, Source/JavaScriptCore/assembler/MacroAssemblerX86Common.h, Source/JavaScriptCore/jit/AssemblyHelpers.cpp | Apple Inc. | BSD-2-Clause |
| crates/engine/src/shape.rs | Source/JavaScriptCore/runtime/Structure.cpp, Structure.h, StructureTransitionTable.h | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/exit_profile.rs | Source/JavaScriptCore/bytecode/ExitKind.h, ExitKind.cpp, DFGExitProfile.h, DFGExitProfile.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/reopt.rs | Source/JavaScriptCore/bytecode/CodeBlock.cpp, ExecutionCounter.cpp, dfg/DFGOSRExitCompilerCommon.cpp, dfg/DFGOperations.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/r6emit/osr_exit.rs | Source/JavaScriptCore/ftl/FTLExitValue.h, FTLExitArgument.h, FTLOSRExit.cpp, FTLOSRExitHandle.cpp, FTLOSRExitCompiler.cpp, dfg/DFGOSRExitBase.cpp, dfg/DFGOSRExitCompilerCommon.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/r6emit/ic_patch.rs | Source/JavaScriptCore/ftl/FTLLowerDFGToB3.cpp, ftl/FTLLazySlowPath.cpp, ftl/FTLPatchpointExceptionHandle.cpp, jit/JITInlineCacheGenerator.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/r6emit/access.rs | Source/JavaScriptCore/bytecode/AccessCase.cpp, bytecode/InlineCacheCompiler.cpp, bytecode/InlineAccess.cpp, bytecode/InstanceOfAccessCase.cpp, ftl/FTLLowerDFGToB3.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/r6lower/mod.rs | Source/JavaScriptCore/ftl/FTLLowerDFGToB3.cpp, ftl/FTLCompile.cpp, ftl/FTLState.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/r6lower/lower.rs | Source/JavaScriptCore/ftl/FTLLowerDFGToB3.cpp, ftl/FTLLoweredNodeValue.h, ftl/FTLCommonValues.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/r6lower/heap_ops.rs | Source/JavaScriptCore/ftl/FTLLowerDFGToB3.cpp, ftl/FTLPatchpointExceptionHandle.cpp, ftl/FTLLazySlowPath.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/r6lower/output.rs | Source/JavaScriptCore/ftl/FTLOutput.h, ftl/FTLOutput.cpp, ftl/FTLWeight.h, ftl/FTLWeightedTarget.h | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/r6lower/abstract_heap.rs | Source/JavaScriptCore/b3/B3AbstractHeap.h, b3/B3AbstractHeap.cpp, b3/B3AbstractHeapRepository.h, b3/B3AbstractHeapRepository.cpp, b3/B3TypedPointer.h | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/r6lower/exit.rs | Source/JavaScriptCore/ftl/FTLOSRExit.h, ftl/FTLOSRExit.cpp, ftl/FTLExitTimeObjectMaterialization.h, ftl/FTLExitTimeObjectMaterialization.cpp, ftl/FTLOSRExitCompiler.cpp, ftl/FTLOperations.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/r6lower/value_range.rs | Source/JavaScriptCore/ftl/FTLValueRange.h, ftl/FTLValueRange.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/r6lower/call_ops.rs | Source/JavaScriptCore/ftl/FTLLowerDFGToB3.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/dfg/integer_range_optimization.rs | Source/JavaScriptCore/dfg/DFGIntegerRangeOptimizationPhase.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/dfg/constant_folding.rs | Source/JavaScriptCore/dfg/DFGConstantFoldingPhase.cpp, DFGAbstractValue.cpp, DFGAbstractInterpreterInlines.h | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/dfg/cfg_simplification.rs | Source/JavaScriptCore/dfg/DFGCFGSimplificationPhase.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/dfg/strength_reduction.rs | Source/JavaScriptCore/dfg/DFGStrengthReductionPhase.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/dfg/integer_check_combining.rs | Source/JavaScriptCore/dfg/DFGIntegerCheckCombiningPhase.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/dfg/backwards_propagation.rs | Source/JavaScriptCore/dfg/DFGBackwardsPropagationPhase.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/dfg/licm.rs | Source/JavaScriptCore/dfg/DFGLICMPhase.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/dfg/cse.rs | Source/JavaScriptCore/dfg/DFGCSEPhase.cpp, DFGClobberize.h, DFGAbstractHeap.h | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/dfg/object_allocation_sinking.rs | Source/JavaScriptCore/dfg/DFGObjectAllocationSinkingPhase.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/dfg/type_check_hoisting.rs | Source/JavaScriptCore/dfg/DFGTypeCheckHoistingPhase.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/build.rs, crates/backend/air/AirOpcode.opcodes | Source/JavaScriptCore/b3/air/opcode_generator.rb, Source/JavaScriptCore/b3/air/AirOpcode.opcodes | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/masm.rs | Source/JavaScriptCore/assembler/MacroAssembler.h, Source/JavaScriptCore/assembler/AbstractMacroAssembler.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/width.rs | Source/JavaScriptCore/b3/B3Bank.h, Source/JavaScriptCore/b3/B3Width.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/reg.rs | Source/JavaScriptCore/jit/Reg.h, Source/JavaScriptCore/jit/RegisterSet.h, Source/JavaScriptCore/jit/GPRInfo.h, Source/JavaScriptCore/jit/FPRInfo.h, Source/JavaScriptCore/jit/RegisterAtOffsetList.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/reg.rs | Source/JavaScriptCore/assembler/ARM64Registers.h | Metrological Group B.V., Igalia S.L. | BSD-2-Clause |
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
| crates/backend/air/src/fix_obvious_spills.rs | Source/JavaScriptCore/b3/air/AirFixObviousSpills.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/shrink_wrap_frame.rs | Source/JavaScriptCore/b3/air/AirShrinkWrapFrame.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/plan_frame.rs | Source/JavaScriptCore/b3/air/AirPlanFrame.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/optimize_paired_load_store.rs | Source/JavaScriptCore/b3/air/AirOptimizePairedLoadStore.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/split_live_ranges_around_frame.rs | Source/JavaScriptCore/b3/air/AirSplitLiveRangesAroundFrame.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/release_dead_values.rs | Source/JavaScriptCore/b3/air/AirReleaseDeadValues.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/log_register_pressure.rs | Source/JavaScriptCore/b3/air/AirLogRegisterPressure.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/reuse_condition_flags.rs | Source/JavaScriptCore/b3/air/AirReuseConditionFlags.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/lower_stack_args.rs | Source/JavaScriptCore/b3/air/AirLowerStackArgs.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/optimize_block_order.rs | Source/JavaScriptCore/b3/air/AirOptimizeBlockOrder.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/generate.rs | Source/JavaScriptCore/b3/air/AirGenerate.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/block.rs | Source/JavaScriptCore/b3/B3BasicBlock.h, B3BasicBlock.cpp, B3FrequencyClass.h, B3FrequentedBlock.h | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/dominators.rs | Source/JavaScriptCore/b3/B3Dominators.h, B3NaturalLoops.h, B3BackwardsDominators.h, B3BackwardsCFG.h, Source/WTF/wtf/Dominators.h, wtf/NaturalLoops.h, wtf/BackwardsGraph.h | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/effects.rs | Source/JavaScriptCore/b3/B3Effects.h, B3Effects.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/heap.rs | Source/JavaScriptCore/b3/B3HeapRange.h, B3HeapSet.h, B3HeapSet.cpp, Source/WTF/wtf/Range.h | Apple Inc. and Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/insertion_set.rs | Source/JavaScriptCore/b3/B3InsertionSet.h, B3InsertionSet.cpp, B3BlockInsertionSet.h, B3BlockInsertionSet.cpp, B3GenericBlockInsertionSet.h | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/int_range.rs | Source/JavaScriptCore/b3/B3IntRange.h, B3IntRange.cpp, B3ComputeDivisionMagic.h | Apple Inc., the V8 project authors and University of Illinois at Urbana-Champaign | BSD-2-Clause and NCSA |
| crates/backend/r6/src/lib.rs | Source/JavaScriptCore/b3/B3ValueKey.cpp, B3UseCounts.cpp, B3PhiChildren.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/opcode.rs | Source/JavaScriptCore/b3/B3Opcode.h, B3Opcode.cpp, B3Kind.h, B3Kind.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/origin.rs | Source/JavaScriptCore/b3/B3Origin.h, B3Origin.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/break_critical_edges.rs | Source/JavaScriptCore/b3/B3BreakCriticalEdges.cpp, B3EstimateStaticExecutionCounts.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/duplicate_tails.rs | Source/JavaScriptCore/b3/B3DuplicateTails.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/eliminate_dead_code.rs | Source/JavaScriptCore/b3/B3EliminateDeadCode.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/fix_ssa.rs | Source/JavaScriptCore/b3/B3FixSSA.cpp, B3SSACalculator.h, B3VariableLiveness.h, Source/JavaScriptCore/dfg/DFGSSACalculator.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/hoist_loop_invariant_values.rs | Source/JavaScriptCore/b3/B3HoistLoopInvariantValues.cpp, B3EnsureLoopPreHeaders.cpp | Apple Inc. and Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/infer_switches.rs | Source/JavaScriptCore/b3/B3InferSwitches.cpp | Apple Inc. and Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/lower_relocatable_values.rs | Source/JavaScriptCore/b3/B3LowerRelocatableValues.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/optimize_associative_expression_trees.rs | Source/JavaScriptCore/b3/B3OptimizeAssociativeExpressionTrees.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/mod.rs | Source/JavaScriptCore/b3/B3Generate.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/move_constants.rs | Source/JavaScriptCore/b3/B3MoveConstants.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/pure_cse.rs | Source/JavaScriptCore/b3/B3PureCSE.cpp, B3PureCSE.h | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/legalize_memory_offsets.rs | Source/JavaScriptCore/b3/B3LegalizeMemoryOffsets.cpp, B3MemoryValue.cpp, B3MemoryValueInlines.h | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/lower_macros.rs | Source/JavaScriptCore/b3/B3LowerMacros.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/lower_macros_after_optimizations.rs | Source/JavaScriptCore/b3/B3LowerMacrosAfterOptimizations.cpp, B3BulkMemoryValue.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/eliminate_common_subexpressions.rs | Source/JavaScriptCore/b3/B3EliminateCommonSubexpressions.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/fold_path_constants.rs | Source/JavaScriptCore/b3/B3FoldPathConstants.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/canonicalize_pre_post_increments.rs | Source/JavaScriptCore/b3/B3CanonicalizePrePostIncrements.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/ssa_calculator.rs | Source/JavaScriptCore/b3/B3SSACalculator.h, Source/WTF/wtf/SSACalculator.h | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/limits.rs | Source/JavaScriptCore/b3/B3Limits.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/range_reductions.rs | Source/JavaScriptCore/b3/B3RangeReductions.cpp, B3RangeReductions.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/phases/reduce_strength.rs | Source/JavaScriptCore/b3/B3ReduceStrength.cpp, B3ReduceStrength.h | Apple Inc. and Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/lower_to_air/mod.rs | Source/JavaScriptCore/b3/B3LowerToAir.cpp, B3ImmediateForms.h, b3/air/AirExtendedForms.h | Apple Inc., the V8 project authors and Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/lower_to_air/compare.rs | Source/JavaScriptCore/b3/B3LowerToAir.cpp | Apple Inc. and the V8 project authors | BSD-2-Clause |
| crates/backend/r6/src/lower_to_air/lower.rs | Source/JavaScriptCore/b3/B3LowerToAir.cpp | Apple Inc. and the V8 project authors | BSD-2-Clause |
| crates/backend/r6/src/lower_to_air/specials.rs | Source/JavaScriptCore/b3/B3StackmapSpecial.cpp, B3PatchpointSpecial.cpp, B3CheckSpecial.cpp, B3StackmapGenerationParams.cpp, b3/air/AirBlockEntryClobberSpecial.cpp | Apple Inc. and Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/generate.rs | Source/JavaScriptCore/b3/B3Generate.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/procedure.rs | Source/JavaScriptCore/b3/B3Procedure.h, B3Procedure.cpp, B3ProcedureInlines.h, B3BasicBlockInlines.h, B3BasicBlockUtils.h, B3Variable.h, B3SlotBaseValue.h | Apple Inc. and Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/relocatable.rs | Source/JavaScriptCore/b3/B3RelocatableValue.h, B3RelocatableValue.cpp, B3RelocationLowering.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/stackmap.rs | Source/JavaScriptCore/b3/B3StackmapValue.h, B3StackmapValue.cpp, B3PatchpointValue.h, B3CheckValue.h, B3StackmapGenerationParams.h, B3ConstrainedValue.h | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/tests.rs | Source/JavaScriptCore/b3/testb3_1.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/types.rs | Source/JavaScriptCore/b3/B3Type.h, B3Bank.h, B3Width.h | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/validate.rs | Source/JavaScriptCore/b3/B3Validate.cpp, B3Validate.h | Apple Inc. | BSD-2-Clause |
| crates/backend/r6/src/value.rs | Source/JavaScriptCore/b3/B3Value.h, B3Value.cpp, B3ValueInlines.h, B3*Value.h | Apple Inc. and Oven, Inc. | BSD-2-Clause |
| crates/backend/r6/src/value_rep.rs | Source/JavaScriptCore/b3/B3ValueRep.h, B3ValueRep.cpp, Source/JavaScriptCore/jit/Reg.h, Source/JavaScriptCore/jit/RegisterSet.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/allocate_registers_and_stack_and_generate_code.rs | Source/JavaScriptCore/b3/air/AirAllocateRegistersAndStackAndGenerateCode.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/allocate_registers_by_greedy.rs | Source/JavaScriptCore/b3/air/AirAllocateRegistersByGreedy.cpp, Source/JavaScriptCore/b3/air/AirAllocateRegistersByGreedy.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/bit_matrix_liveness.rs | Source/JavaScriptCore/b3/air/AirBitMatrixLiveness.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/block_entry_clobber_special.rs | Source/JavaScriptCore/b3/air/AirBlockEntryClobberSpecial.h, Source/JavaScriptCore/b3/air/AirBlockEntryClobberSpecial.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/break_critical_edges.rs | Source/JavaScriptCore/b3/air/AirBreakCriticalEdges.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/ccalling_convention.rs | Source/JavaScriptCore/b3/air/AirCCallingConvention.h, Source/JavaScriptCore/b3/air/AirCCallingConvention.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/cfg.rs | Source/JavaScriptCore/b3/air/AirCFG.h, Source/JavaScriptCore/b3/air/AirBlockWorklist.h, Source/JavaScriptCore/b3/B3Procedure.cpp (appendBlocksInOrder) | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/check_spill_slots.rs | Source/JavaScriptCore/b3/air/AirCheckSpillSlots.h, Source/JavaScriptCore/b3/air/AirCheckSpillSlots.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/dominators.rs | Source/JavaScriptCore/b3/air/AirDominators.h, Source/WTF/wtf/Dominators.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/duplicate_returns.rs | Source/JavaScriptCore/b3/air/AirDuplicateReturns.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/emit_shuffle.rs | Source/JavaScriptCore/b3/air/AirEmitShuffle.h, Source/JavaScriptCore/b3/air/AirEmitShuffle.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/ensure_dedicated_loop_entry_exit_blocks.rs | Source/JavaScriptCore/b3/air/AirEnsureDedicatedLoopEntryExitBlocks.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/fix_spills_after_terminals.rs | Source/JavaScriptCore/b3/air/AirFixSpillsAfterTerminals.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/fold_traps_into_accesses.rs | Source/JavaScriptCore/b3/air/AirFoldTrapsIntoAccesses.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/form_traits.rs | Source/JavaScriptCore/b3/air/AirFormTraits.h, Source/JavaScriptCore/b3/air/AirExtendedForms.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/forward_register_copies.rs | Source/JavaScriptCore/b3/air/AirForwardRegisterCopies.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/frame_emission.rs | Source/JavaScriptCore/b3/air/AirFrameEmission.h, Source/JavaScriptCore/b3/air/AirFrameEmission.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/frame_layout.rs | Source/JavaScriptCore/b3/air/AirFrameLayout.h, Source/JavaScriptCore/b3/air/AirFrameLayout.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/frame_states.rs | Source/JavaScriptCore/b3/air/AirFrameStates.h, Source/JavaScriptCore/b3/air/AirFrameStates.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/handle_callee_saves.rs | Source/JavaScriptCore/b3/air/AirHandleCalleeSaves.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/hoist_common_moves.rs | Source/JavaScriptCore/b3/air/AirHoistCommonMoves.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/limits.rs | Source/JavaScriptCore/b3/air/AirLimits.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/lower_after_reg_alloc.rs | Source/JavaScriptCore/b3/air/AirLowerAfterRegAlloc.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/merge_identical_blocks.rs | Source/JavaScriptCore/b3/air/AirMergeIdenticalBlocks.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/natural_loops.rs | Source/JavaScriptCore/b3/air/AirNaturalLoops.h, Source/WTF/wtf/NaturalLoops.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/phase_insertion_set.rs | Source/JavaScriptCore/b3/air/AirPhaseInsertionSet.h, Source/JavaScriptCore/b3/air/AirPhaseInsertionSet.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/policy.rs | Source/JavaScriptCore/b3/air/AirPolicy.h, Source/JavaScriptCore/b3/air/AirPolicy.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/procedure.rs | Source/JavaScriptCore/b3/B3Policy.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/register_allocator_stats.rs | Source/JavaScriptCore/b3/air/AirRegisterAllocatorStats.h, Source/JavaScriptCore/b3/air/AirPhaseStats.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/resequence_moves_before_patches.rs | Source/JavaScriptCore/b3/air/AirResequenceMovesBeforePatches.cpp | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/stack_allocator_stats.rs | Source/JavaScriptCore/b3/air/AirStackAllocatorStats.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/stack_coloring.rs | Source/JavaScriptCore/b3/air/AirStackColoring.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/tmp_boundary_rows.rs | Source/JavaScriptCore/b3/air/AirTmpBoundaryRows.h | Oven, Inc. | BSD-2-Clause |
| crates/backend/air/src/tmp_map.rs | Source/JavaScriptCore/b3/air/AirTmpMap.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/tmp_set.rs | Source/JavaScriptCore/b3/air/AirTmpSet.h | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/tmp_width.rs | Source/JavaScriptCore/b3/air/AirTmpWidth.h, Source/JavaScriptCore/b3/air/AirTmpWidthInlines.h, Source/JavaScriptCore/b3/air/AirTmpWidth.cpp | Apple Inc. | BSD-2-Clause |
| crates/backend/air/src/use_counts.rs | Source/JavaScriptCore/b3/air/AirUseCounts.h, Source/JavaScriptCore/b3/air/AirInstAnalyzer.h | Apple Inc. | BSD-2-Clause |

## BSD-2-Clause

Copyright (C) Apple Inc. All rights reserved.
Copyright (C) Oven, Inc. All rights reserved.
Copyright (C) the V8 project authors. All rights reserved.

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## NCSA

Copyright (c) 2003-2014 University of Illinois at Urbana-Champaign. All rights reserved.

Developed by: LLVM Team, University of Illinois at Urbana-Champaign, http://llvm.org

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal with the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

* Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimers.
* Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimers in the documentation and/or other materials provided with the distribution.
* Neither the names of the LLVM Team, University of Illinois at Urbana-Champaign, nor the names of its contributors may be used to endorse or promote products derived from this Software without specific prior written permission.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE CONTRIBUTORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS WITH THE SOFTWARE.

## LGPL-2.0-or-later

Upstream files under the GNU Library General Public License version 2 or later are used only in build-time crates, as stated above. The full licence text is at https://www.gnu.org/licenses/old-licenses/lgpl-2.0.html.

## MMTk

`crates/mmtk` is mmtk-core 0.33.0 (https://github.com/mmtk/mmtk-core), vendored unchanged apart from a Windows memory backend (`src/util/os/imp/windows`), Windows shims in `src/util/malloc/library.rs` and `src/util/test_util/mod.rs`, and removal of the optional `mimalloc-sys` dependency. Copyright the MMTk contributors, licensed under MIT OR Apache-2.0; the licence texts and COPYRIGHT file are kept in `crates/mmtk`.
