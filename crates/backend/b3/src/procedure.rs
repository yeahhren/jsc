// Ported from JavaScriptCore b3/B3Procedure.h, B3Procedure.cpp, B3ProcedureInlines.h, B3BasicBlockInlines.h, B3BasicBlockUtils.h, B3Variable.h, B3SlotBaseValue.h, BSD-2-Clause, Copyright Apple Inc. and Oven, Inc.

use crate::block::{BasicBlock, FrequentedBlock};
use crate::dominators::{BackwardsDominators, Dominators, NaturalLoops};
use crate::effects::Effects;
use crate::heap::{HeapRange, HeapSetTable};
use crate::opcode::*;
use crate::origin::Origin;
use crate::relocatable::{DirectCallee, RelocationLowering, RelocationSymbol, RuntimeFunctionAddresses, RUNTIME_FUNCTION_SPACE};
use crate::stackmap::{ConstrainedValue, StackmapData};
use crate::types::{pointer_type, Type, Width};
use crate::value::*;
use crate::value_key_materialize;
use crate::value_rep::{Reg, RegisterSet, ValueRep};
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Variable {
    pub index: u32,
    pub ty: Type,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StackSlot {
    pub index: u32,
    pub byte_size: u64,
    pub offset_from_fp: i64,
}

#[derive(Default)]
pub struct AddressingPolicy {
    pub is_position_independent: bool,
    pub allows_absolute_callees: bool,
    pub names_pinned_registers_directly: bool,
    pub data_section_space: u32,
    pub jump_table_space: u32,
    pub relocation_lowering: Option<Arc<dyn RelocationLowering>>,
    pub runtime_functions: Option<Arc<dyn RuntimeFunctionAddresses>>,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct SelectionPolicy {
    pub extends_instruction_selection: bool,
    pub attributes_traps_to_accesses: bool,
}

pub struct Policy {
    pub opt_level: u32,
    pub addressing: AddressingPolicy,
    pub selection: SelectionPolicy,
    pub allows_simd: bool,
    pub hoists_loop_invariant_values: bool,
    pub hoists_only_from_likely_paths: bool,
    pub hoists_immutable_loads_past_writes: bool,
    pub polls_between_stretches: bool,
    pub stops_switch_inference_at_rare_edges: bool,
    pub uses_bit_tests: bool,
    pub reduces_with_ranges: bool,
    pub max_tail_duplication_block_size: usize,
    pub max_tail_duplication_block_successors: usize,
    pub duplicates_tails: bool,
    pub canonicalizes_increments: bool,
    pub validates_after_each_phase: bool,
    pub chains_associative_operations: bool,
    pub max_leaves_to_rebalance: usize,
    pub uses_value_tables: bool,
    pub uses_jump_tables: bool,
    pub min_cases_for_jump_table: u32,
    pub estimates_frequencies: bool,
    pub supports_atomic_memory_operations: bool,
    pub supports_floating_point_rounding: bool,
    pub supports_count_population: bool,
    pub folds_implied_comparisons: bool,
    pub eliminates_common_subexpressions: bool,
    pub rewrites_with_egraph: bool,
    pub limits: crate::limits::LimitValues,
}

impl Default for Policy {
    fn default() -> Policy {
        Policy {
            opt_level: 2,
            addressing: AddressingPolicy { data_section_space: 1, jump_table_space: 2, ..AddressingPolicy::default() },
            selection: SelectionPolicy::default(),
            allows_simd: false,
            hoists_loop_invariant_values: true,
            hoists_only_from_likely_paths: false,
            hoists_immutable_loads_past_writes: false,
            polls_between_stretches: false,
            stops_switch_inference_at_rare_edges: false,
            uses_bit_tests: false,
            reduces_with_ranges: false,
            max_tail_duplication_block_size: 3,
            max_tail_duplication_block_successors: 3,
            duplicates_tails: true,
            canonicalizes_increments: true,
            validates_after_each_phase: cfg!(debug_assertions),
            chains_associative_operations: false,
            max_leaves_to_rebalance: usize::MAX,
            uses_value_tables: false,
            uses_jump_tables: false,
            min_cases_for_jump_table: 7,
            estimates_frequencies: false,
            supports_atomic_memory_operations: false,
            supports_floating_point_rounding: true,
            supports_count_population: true,
            folds_implied_comparisons: false,
            eliminates_common_subexpressions: true,
            rewrites_with_egraph: true,
            limits: crate::limits::LimitValues::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FailureKind {
    RelocationNotLowered,
    AbsoluteAddress,
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct CompilationReport {
    pub failure: Option<(FailureKind, Origin, String)>,
    pub limit_hits: Vec<(crate::limits::Limit, crate::limits::LimitHit)>,
}

#[derive(Clone, Debug)]
pub struct DataSectionRecord {
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct JumpTableRecord {
    pub target_offsets: Arc<std::sync::Mutex<Vec<u32>>>,
}

pub struct Procedure {
    values: Vec<Option<Value>>,
    free_values: Vec<u32>,
    blocks: Vec<Option<BasicBlock>>,
    block_order: Vec<BlockId>,
    variables: Vec<Option<Variable>>,
    stack_slots: Vec<Option<StackSlot>>,
    tuples: Vec<Vec<Type>>,
    policy: Policy,
    opt_level: u32,
    num_entrypoints: u32,
    has_quirks: bool,
    pinned_regs: RegisterSet,
    opcodes_ever_added: [bool; NUMBER_OF_OPCODES],
    report: CompilationReport,
    data_sections: Vec<DataSectionRecord>,
    jump_tables: Vec<JumpTableRecord>,
    heap_set_table: HeapSetTable,
    heap_that_loads_stay_in_front_of: HeapRange,
    heap_of_stack_slots: HeapRange,
    dominators: Option<Arc<Dominators>>,
    natural_loops: Option<Arc<NaturalLoops>>,
    backwards_dominators: Option<Arc<BackwardsDominators>>,
    fast_constants: std::collections::HashSet<ValueKey>,
    last_phase_name: &'static str,
    is_wasm: bool,
    name: String,
    needs_used_registers: bool,
    direct_callees: std::collections::HashMap<ValueId, DirectCallee>,
}

impl Default for Procedure {
    fn default() -> Procedure {
        Procedure::new()
    }
}

impl Procedure {
    pub fn new() -> Procedure {
        Procedure::with_policy(Policy::default())
    }

    pub fn with_policy(policy: Policy) -> Procedure {
        let addressing = &policy.addressing;
        assert!(
            !addressing.is_position_independent
                || (addressing.data_section_space != RUNTIME_FUNCTION_SPACE
                    && addressing.jump_table_space != RUNTIME_FUNCTION_SPACE
                    && addressing.data_section_space != addressing.jump_table_space)
        );
        let opt_level = policy.opt_level;
        Procedure {
            values: Vec::new(),
            free_values: Vec::new(),
            blocks: Vec::new(),
            block_order: Vec::new(),
            variables: Vec::new(),
            stack_slots: Vec::new(),
            tuples: Vec::new(),
            policy,
            opt_level,
            num_entrypoints: 1,
            has_quirks: false,
            pinned_regs: RegisterSet::new(),
            direct_callees: std::collections::HashMap::new(),
            opcodes_ever_added: [false; NUMBER_OF_OPCODES],
            report: CompilationReport::default(),
            data_sections: Vec::new(),
            jump_tables: Vec::new(),
            heap_set_table: HeapSetTable::new(),
            heap_that_loads_stay_in_front_of: HeapRange::empty(),
            heap_of_stack_slots: HeapRange::empty(),
            dominators: None,
            natural_loops: None,
            backwards_dominators: None,
            fast_constants: Default::default(),
            last_phase_name: "initial",
            is_wasm: false,
            name: String::new(),
            needs_used_registers: false,
        }
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }
    pub fn opt_level(&self) -> u32 {
        self.opt_level
    }
    pub fn set_opt_level(&mut self, level: u32) {
        self.opt_level = level;
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }
    pub fn needs_used_registers(&self) -> bool {
        self.needs_used_registers
    }
    pub fn set_needs_used_registers(&mut self, value: bool) {
        self.needs_used_registers = value;
    }
    pub fn is_wasm(&self) -> bool {
        self.is_wasm
    }
    pub fn set_is_wasm(&mut self, flag: bool) {
        self.is_wasm = flag;
    }
    pub fn has_quirks(&self) -> bool {
        self.has_quirks
    }
    pub fn set_has_quirks(&mut self, value: bool) {
        self.has_quirks = value;
    }
    pub fn num_entrypoints(&self) -> u32 {
        self.num_entrypoints
    }
    pub fn set_num_entrypoints(&mut self, n: u32) {
        self.num_entrypoints = n;
    }
    pub fn pin_register(&mut self, reg: Reg) {
        self.pinned_regs.add(reg, Width::W64);
    }
    pub fn pinned_registers(&self) -> &RegisterSet {
        &self.pinned_regs
    }
    pub fn heap_set_table(&mut self) -> &mut HeapSetTable {
        &mut self.heap_set_table
    }
    pub fn heap_that_loads_stay_in_front_of(&self) -> HeapRange {
        self.heap_that_loads_stay_in_front_of
    }
    pub fn set_heap_that_loads_stay_in_front_of(&mut self, range: HeapRange) {
        self.heap_that_loads_stay_in_front_of = range;
    }
    pub fn heap_of_stack_slots(&self) -> HeapRange {
        self.heap_of_stack_slots
    }
    pub fn set_heap_of_stack_slots(&mut self, range: HeapRange) {
        self.heap_of_stack_slots = range;
    }
    pub fn has_ever_added(&self, opcode: Opcode) -> bool {
        self.opcodes_ever_added[opcode as usize]
    }
    pub fn fail(&mut self, kind: FailureKind, origin: Origin, detail: impl Into<String>) {
        if self.report.failure.is_none() {
            self.report.failure = Some((kind, origin, detail.into()));
        }
    }
    pub fn limit(&self, limit: crate::limits::Limit) -> u64 {
        self.policy.limits.get(limit)
    }
    pub fn did_reach_limit(&mut self, limit: crate::limits::Limit, origin: Origin) {
        if let Some(hit) = self.report.limit_hits.iter_mut().find(|(l, _)| *l == limit) {
            hit.1.count += 1;
            return;
        }
        self.report.limit_hits.push((limit, crate::limits::LimitHit { count: 1, first_origin: origin }));
    }
    pub fn did_add_opcode(&mut self, opcode: Opcode) {
        self.opcodes_ever_added[opcode as usize] = true;
    }
    pub fn has_ever_added_any(&self, predicate: impl Fn(Opcode) -> bool) -> bool {
        (0..NUMBER_OF_OPCODES).any(|i| self.opcodes_ever_added[i] && predicate(opcode_from_index(i)))
    }
    pub fn report(&self) -> &CompilationReport {
        &self.report
    }
    pub fn set_last_phase_name(&mut self, name: &'static str) {
        self.last_phase_name = name;
    }
    pub fn last_phase_name(&self) -> &'static str {
        self.last_phase_name
    }

    pub fn add_block(&mut self, frequency: f64) -> BlockId {
        let index = self.blocks.len() as u32;
        self.blocks.push(Some(BasicBlock::new(index, frequency)));
        self.block_order.push(BlockId(index));
        BlockId(index)
    }
    pub fn block(&self, id: BlockId) -> &BasicBlock {
        self.blocks[id.index()].as_ref().expect("deleted block")
    }
    pub fn block_mut(&mut self, id: BlockId) -> &mut BasicBlock {
        self.blocks[id.index()].as_mut().expect("deleted block")
    }
    pub fn block_exists(&self, id: BlockId) -> bool {
        self.blocks.get(id.index()).map_or(false, |b| b.is_some())
    }
    pub fn num_block_slots(&self) -> usize {
        self.blocks.len()
    }
    pub fn size(&self) -> usize {
        self.block_order.len()
    }
    pub fn block_ids(&self) -> Vec<BlockId> {
        self.block_order.clone()
    }
    pub fn block_order(&self) -> &[BlockId] {
        &self.block_order
    }
    pub fn root(&self) -> BlockId {
        self.block_order[0]
    }
    pub fn set_block_order(&mut self, order: Vec<BlockId>) {
        let mut keep = vec![false; self.blocks.len()];
        for b in &order {
            keep[b.index()] = true;
        }
        for (i, slot) in self.blocks.iter_mut().enumerate() {
            if !keep[i] && slot.is_some() {
                *slot = None;
            }
        }
        self.block_order = order;
        self.invalidate_cfg();
    }

    pub fn add_tuple(&mut self, types: Vec<Type>) -> Type {
        self.tuples.push(types);
        Type::Tuple(self.tuples.len() as u32 - 1)
    }
    pub fn is_valid_tuple(&self, tuple: Type) -> bool {
        matches!(tuple, Type::Tuple(i) if (i as usize) < self.tuples.len())
    }
    pub fn tuple_for_type(&self, tuple: Type) -> &[Type] {
        &self.tuples[tuple.tuple_index() as usize]
    }
    pub fn extract_from_tuple(&self, tuple: Type, index: usize) -> Type {
        self.tuple_for_type(tuple)[index]
    }
    pub fn result_count(&self, ty: Type) -> usize {
        if ty.is_tuple() {
            self.tuple_for_type(ty).len()
        } else if ty.is_numeric() {
            1
        } else {
            0
        }
    }
    pub fn type_at_offset(&self, ty: Type, index: usize) -> Type {
        if ty.is_tuple() { self.extract_from_tuple(ty, index) } else { ty }
    }

    pub fn add_variable(&mut self, ty: Type) -> VariableId {
        let index = self.variables.len() as u32;
        self.variables.push(Some(Variable { index, ty }));
        VariableId(index)
    }
    pub fn variable(&self, id: VariableId) -> Variable {
        self.variables[id.index()].expect("deleted variable")
    }
    pub fn variables(&self) -> impl Iterator<Item = Variable> + '_ {
        self.variables.iter().flatten().copied()
    }
    pub fn num_variable_slots(&self) -> usize {
        self.variables.len()
    }
    pub fn delete_variable(&mut self, id: VariableId) {
        self.variables[id.index()] = None;
    }
    pub fn delete_all_variables(&mut self) {
        for v in self.variables.iter_mut() {
            *v = None;
        }
    }

    pub fn add_stack_slot(&mut self, byte_size: u64) -> StackSlotId {
        let index = self.stack_slots.len() as u32;
        self.stack_slots.push(Some(StackSlot { index, byte_size, offset_from_fp: 0 }));
        StackSlotId(index)
    }
    pub fn stack_slot(&self, id: StackSlotId) -> &StackSlot {
        self.stack_slots[id.index()].as_ref().expect("deleted stack slot")
    }
    pub fn stack_slots(&self) -> impl Iterator<Item = &StackSlot> + '_ {
        self.stack_slots.iter().flatten()
    }
    pub fn delete_stack_slot(&mut self, id: StackSlotId) {
        self.stack_slots[id.index()] = None;
    }

    pub fn add_value(&mut self, mut value: Value) -> ValueId {
        debug_assert!(Value::num_children_is_valid(value.kind, value.children.len()), "bad children for {}", value.kind);
        self.opcodes_ever_added[value.opcode() as usize] = true;
        let index = match self.free_values.pop() {
            Some(index) => index,
            None => {
                self.values.push(None);
                self.values.len() as u32 - 1
            }
        };
        value.index = index;
        value.owner = None;
        self.values[index as usize] = Some(value);
        ValueId(index)
    }
    pub fn value(&self, id: ValueId) -> &Value {
        self.values[id.index()].as_ref().expect("deleted value")
    }
    pub fn value_mut(&mut self, id: ValueId) -> &mut Value {
        self.values[id.index()].as_mut().expect("deleted value")
    }
    pub fn try_value(&self, id: ValueId) -> Option<&Value> {
        self.values.get(id.index()).and_then(|v| v.as_ref())
    }
    pub fn value_exists(&self, id: ValueId) -> bool {
        self.try_value(id).is_some()
    }
    pub fn num_value_slots(&self) -> usize {
        self.values.len()
    }
    pub fn value_ids(&self) -> Vec<ValueId> {
        self.values.iter().enumerate().filter(|(_, v)| v.is_some()).map(|(i, _)| ValueId(i as u32)).collect()
    }
    pub fn delete_value(&mut self, id: ValueId) {
        if self.values[id.index()].take().is_some() {
            self.free_values.push(id.0);
        }
    }
    pub fn clone_value(&mut self, id: ValueId) -> ValueId {
        let value = self.value(id).clone();
        self.add_value(value)
    }

    pub fn opcode(&self, id: ValueId) -> Opcode {
        self.value(id).opcode()
    }
    pub fn ty(&self, id: ValueId) -> Type {
        self.value(id).ty()
    }
    pub fn child(&self, id: ValueId, index: usize) -> ValueId {
        self.value(id).child(index)
    }
    pub fn effects_of(&self, id: ValueId) -> Effects {
        self.value(id).effects()
    }

    pub fn new_value(&mut self, kind: impl Into<Kind>, origin: Origin, children: &[ValueId]) -> ValueId {
        let kind = kind.into();
        let first = children.first().map(|&c| self.ty(c));
        let second = children.get(1).map(|&c| self.ty(c));
        let ty = Value::type_for(kind, first, second);
        self.add_value(Value::new(kind, ty, origin, children, ValueData::None))
    }
    pub fn new_typed_value(&mut self, kind: impl Into<Kind>, ty: Type, origin: Origin, children: &[ValueId]) -> ValueId {
        self.add_value(Value::new(kind.into(), ty, origin, children, ValueData::None))
    }
    pub fn add_konst(&mut self, origin: Origin, konst: Konst) -> ValueId {
        let (op, data) = match konst {
            Konst::I32(v) => (Const32, ValueData::Const32(v)),
            Konst::I64(v) => (Const64, ValueData::Const64(v)),
            Konst::F64(v) => (ConstDouble, ValueData::ConstDouble(v)),
            Konst::F32(v) => (ConstFloat, ValueData::ConstFloat(v)),
        };
        self.add_value(Value::new(Kind::new(op), konst.ty(), origin, &[], data))
    }
    pub fn add_const32(&mut self, origin: Origin, v: i32) -> ValueId {
        self.add_konst(origin, Konst::I32(v))
    }
    pub fn add_const64(&mut self, origin: Origin, v: i64) -> ValueId {
        self.add_konst(origin, Konst::I64(v))
    }
    pub fn add_const_double(&mut self, origin: Origin, v: f64) -> ValueId {
        self.add_konst(origin, Konst::F64(v))
    }
    pub fn add_const_float(&mut self, origin: Origin, v: f32) -> ValueId {
        self.add_konst(origin, Konst::F32(v))
    }
    pub fn add_const128(&mut self, origin: Origin, v: u128) -> ValueId {
        self.add_value(Value::new(Kind::new(Const128), Type::V128, origin, &[], ValueData::Const128(v)))
    }
    pub fn add_const_ptr(&mut self, origin: Origin, v: u64) -> ValueId {
        self.add_const64(origin, v as i64)
    }
    pub fn add_int_constant(&mut self, origin: Origin, ty: Type, value: i64) -> ValueId {
        match ty {
            Type::Int32 => self.add_const32(origin, value as i32),
            Type::Int64 => self.add_const64(origin, value),
            Type::Double => self.add_const_double(origin, value as f64),
            Type::Float => self.add_const_float(origin, value as f32),
            _ => panic!("bad int constant type"),
        }
    }
    pub fn add_int_constant_like(&mut self, like: ValueId, value: i64) -> ValueId {
        let (origin, ty) = (self.value(like).origin, self.ty(like));
        self.add_int_constant(origin, ty, value)
    }
    pub fn add_constant(&mut self, origin: Origin, ty: Type, bits: u64) -> ValueId {
        match ty {
            Type::Int32 => self.add_const32(origin, bits as i32),
            Type::Int64 => self.add_const64(origin, bits as i64),
            Type::Float => self.add_const_float(origin, f32::from_bits(bits as u32)),
            Type::Double => self.add_const_double(origin, f64::from_bits(bits)),
            Type::V128 => self.add_const128(origin, bits as u128),
            _ => panic!("bad constant type"),
        }
    }
    pub fn add_bottom(&mut self, origin: Origin, ty: Type) -> ValueId {
        if ty.is_tuple() {
            return self.add_value(Value::new(Kind::new(BottomTuple), ty, origin, &[], ValueData::None));
        }
        self.add_int_constant(origin, ty, 0)
    }
    pub fn add_bottom_like(&mut self, like: ValueId) -> ValueId {
        let (origin, ty) = (self.value(like).origin, self.ty(like));
        self.add_bottom(origin, ty)
    }
    pub fn add_bool_constant(&mut self, origin: Origin, state: TriState) -> Option<ValueId> {
        match state {
            TriState::False => Some(self.add_const32(origin, 0)),
            TriState::True => Some(self.add_const32(origin, 1)),
            TriState::Indeterminate => None,
        }
    }
    pub fn add_argument_reg(&mut self, origin: Origin, reg: Reg) -> ValueId {
        let ty = if reg.is_gpr() { Type::Int64 } else { Type::Double };
        self.add_value(Value::new(Kind::new(ArgumentReg), ty, origin, &[], ValueData::ArgumentReg(reg)))
    }
    pub fn add_slot_base(&mut self, origin: Origin, slot: StackSlotId) -> ValueId {
        self.add_value(Value::new(Kind::new(SlotBase), pointer_type(), origin, &[], ValueData::SlotBase(slot)))
    }
    pub fn add_frame_pointer(&mut self, origin: Origin) -> ValueId {
        self.add_value(Value::new(Kind::new(FramePointer), pointer_type(), origin, &[], ValueData::None))
    }
    pub fn add_relocatable(&mut self, origin: Origin, symbol: RelocationSymbol, addend: i64) -> ValueId {
        self.add_value(Value::new(Kind::new(Relocatable), pointer_type(), origin, &[], ValueData::Relocatable { symbol, addend }))
    }
    pub fn add_load(&mut self, kind: impl Into<Kind>, ty: Type, origin: Origin, pointer: ValueId, offset: i32, range: HeapRange) -> ValueId {
        let kind = kind.into();
        let width = match kind.opcode() {
            Load8Z | Load8S => Width::W8,
            Load16Z | Load16S => Width::W16,
            _ => crate::types::width_for_type(ty),
        };
        let mut data = MemoryData::new(width, offset);
        data.range = range;
        self.add_value(Value::new(kind, ty, origin, &[pointer], ValueData::Memory(data)))
    }
    pub fn add_store(&mut self, kind: impl Into<Kind>, origin: Origin, value: ValueId, pointer: ValueId, offset: i32, range: HeapRange) -> ValueId {
        let kind = kind.into();
        let width = match kind.opcode() {
            Store8 => Width::W8,
            Store16 => Width::W16,
            _ => crate::types::width_for_type(self.ty(value)),
        };
        let mut data = MemoryData::new(width, offset);
        data.range = range;
        self.add_value(Value::new(kind, Type::Void, origin, &[value, pointer], ValueData::Memory(data)))
    }
    pub fn add_atomic(&mut self, kind: impl Into<Kind>, origin: Origin, width: Width, children: &[ValueId], offset: i32, range: HeapRange, fence_range: HeapRange) -> ValueId {
        let kind = kind.into();
        let mut data = MemoryData::new(width, offset);
        data.range = range;
        data.fence_range = fence_range;
        let operand_ty = self.ty(children[0]);
        let ty = if kind.opcode() == AtomicWeakCAS { Type::Int32 } else { operand_ty };
        self.add_value(Value::new(kind, ty, origin, children, ValueData::Memory(data)))
    }
    pub fn add_fence(&mut self, origin: Origin, read: HeapRange, write: HeapRange) -> ValueId {
        self.add_value(Value::new(Kind::new(Fence), Type::Void, origin, &[], ValueData::Fence { read, write }))
    }
    pub fn add_ccall(&mut self, ty: Type, origin: Origin, effects: Effects, children: &[ValueId]) -> ValueId {
        self.add_value(Value::new(Kind::new(CCall), ty, origin, children, ValueData::CCall(effects)))
    }
    pub fn add_patchpoint(&mut self, ty: Type, origin: Origin) -> ValueId {
        let mut data = StackmapData::new_patchpoint();
        if ty == Type::Void {
            data.patchpoint.as_mut().unwrap().result_constraints.clear();
        }
        self.add_value(Value::new(Kind::new(Patchpoint), ty, origin, &[], ValueData::Stackmap(Box::new(data))))
    }
    pub fn add_check(&mut self, kind: impl Into<Kind>, origin: Origin, children: &[ValueId]) -> ValueId {
        let kind = kind.into();
        let ty = if kind.opcode() == Check { Type::Void } else { self.ty(children[0]) };
        self.add_value(Value::new(kind, ty, origin, children, ValueData::Stackmap(Box::default())))
    }
    pub fn append_stackmap_child(&mut self, stackmap: ValueId, child: ConstrainedValue) {
        let value = self.value_mut(stackmap);
        let index = value.children.len();
        value.children.push(child.value);
        value.stackmap_mut().unwrap().set_constraint(index, child.rep);
    }
    pub fn append_stackmap_children(&mut self, stackmap: ValueId, children: &[ValueId], rep: ValueRep) {
        for &c in children {
            self.append_stackmap_child(stackmap, ConstrainedValue::new(c, rep));
        }
    }
    pub fn add_switch(&mut self, origin: Origin, child: ValueId) -> ValueId {
        self.add_value(Value::new(Kind::new(Switch), Type::Void, origin, &[child], ValueData::Switch(Vec::new())))
    }
    pub fn add_upsilon(&mut self, origin: Origin, child: ValueId, phi: Option<ValueId>) -> ValueId {
        self.add_value(Value::new(Kind::new(Upsilon), Type::Void, origin, &[child], ValueData::Upsilon(phi)))
    }
    pub fn add_phi(&mut self, ty: Type, origin: Origin) -> ValueId {
        self.add_value(Value::new(Kind::new(Phi), ty, origin, &[], ValueData::None))
    }
    pub fn add_get(&mut self, origin: Origin, variable: VariableId) -> ValueId {
        let ty = self.variable(variable).ty;
        self.add_value(Value::new(Kind::new(Get), ty, origin, &[], ValueData::Variable(variable)))
    }
    pub fn add_set(&mut self, origin: Origin, variable: VariableId, value: ValueId) -> ValueId {
        self.add_value(Value::new(Kind::new(Set), Type::Void, origin, &[value], ValueData::Variable(variable)))
    }
    pub fn add_extract(&mut self, origin: Origin, ty: Type, tuple: ValueId, index: i32) -> ValueId {
        self.add_value(Value::new(Kind::new(Extract), ty, origin, &[tuple], ValueData::Extract(index)))
    }
    pub fn add_wasm_address(&mut self, origin: Origin, pointer: ValueId, pinned: Reg) -> ValueId {
        self.add_value(Value::new(Kind::new(WasmAddress), pointer_type(), origin, &[pointer], ValueData::WasmAddress(pinned)))
    }
    pub fn add_wasm_bounds_check(&mut self, origin: Origin, pointer: ValueId, offset: u64, bounds: WasmBoundsType) -> ValueId {
        self.add_value(Value::new(Kind::new(WasmBoundsCheck), Type::Void, origin, &[pointer], ValueData::WasmBoundsCheck { offset, bounds }))
    }
    pub fn add_bulk_memory(&mut self, kind: impl Into<Kind>, origin: Origin, children: &[ValueId], is_gc_safe: bool) -> ValueId {
        self.add_value(Value::new(
            kind.into(),
            Type::Void,
            origin,
            children,
            ValueData::BulkMemory { read_range: HeapRange::top(), write_range: HeapRange::top(), is_gc_safe },
        ))
    }

    pub fn add_data_section(&mut self, size: usize) -> usize {
        self.data_sections.push(DataSectionRecord { data: vec![0; size] });
        self.data_sections.len() - 1
    }
    pub fn data_sections(&self) -> &[DataSectionRecord] {
        &self.data_sections
    }
    pub fn data_section_mut(&mut self, index: usize) -> &mut [u8] {
        &mut self.data_sections[index].data
    }
    pub fn add_data_section_address(&mut self, origin: Origin, data_section: usize) -> ValueId {
        assert!(data_section < self.data_sections.len());
        if !self.policy.addressing.is_position_independent {
            let address = self.data_sections[data_section].data.as_ptr() as u64;
            return self.add_const_ptr(origin, address);
        }
        let space = self.policy.addressing.data_section_space;
        self.add_relocatable(origin, RelocationSymbol { space, index: data_section as u32 }, 0)
    }
    pub fn add_jump_table(&mut self, number_of_entries: usize) -> u32 {
        assert!(self.policy.addressing.is_position_independent);
        self.jump_tables.push(JumpTableRecord { target_offsets: Arc::new(std::sync::Mutex::new(vec![0; number_of_entries])) });
        self.jump_tables.len() as u32 - 1
    }
    pub fn add_jump_table_address(&mut self, origin: Origin, jump_table: u32) -> ValueId {
        assert!((jump_table as usize) < self.jump_tables.len());
        let space = self.policy.addressing.jump_table_space;
        self.add_relocatable(origin, RelocationSymbol { space, index: jump_table }, 0)
    }
    pub fn number_of_jump_tables(&self) -> usize {
        self.jump_tables.len()
    }
    pub fn jump_table(&self, index: usize) -> &JumpTableRecord {
        &self.jump_tables[index]
    }
    pub fn jump_table_mut(&mut self, index: usize) -> &mut JumpTableRecord {
        &mut self.jump_tables[index]
    }

    pub fn add_fast_constant(&mut self, key: ValueKey) {
        self.fast_constants.insert(key);
    }
    pub fn is_fast_constant(&self, key: &ValueKey) -> bool {
        self.fast_constants.contains(key)
    }
    pub fn materialize_key(&mut self, key: &ValueKey, origin: Origin) -> Option<ValueId> {
        value_key_materialize(self, key, origin)
    }

    pub fn append(&mut self, block: BlockId, value: ValueId) -> ValueId {
        self.value_mut(value).owner = Some(block);
        self.block_mut(block).values.push(value);
        value
    }
    pub fn append_new(&mut self, block: BlockId, kind: impl Into<Kind>, origin: Origin, children: &[ValueId]) -> ValueId {
        let v = self.new_value(kind, origin, children);
        self.append(block, v)
    }
    pub fn append_typed(&mut self, block: BlockId, kind: impl Into<Kind>, ty: Type, origin: Origin, children: &[ValueId]) -> ValueId {
        let v = self.new_typed_value(kind, ty, origin, children);
        self.append(block, v)
    }
    pub fn append_int_constant(&mut self, block: BlockId, origin: Origin, ty: Type, value: i64) -> ValueId {
        let v = self.add_int_constant(origin, ty, value);
        self.append(block, v)
    }
    pub fn append_const32(&mut self, block: BlockId, origin: Origin, value: i32) -> ValueId {
        let v = self.add_const32(origin, value);
        self.append(block, v)
    }
    pub fn append_const64(&mut self, block: BlockId, origin: Origin, value: i64) -> ValueId {
        let v = self.add_const64(origin, value);
        self.append(block, v)
    }
    pub fn append_const_double(&mut self, block: BlockId, origin: Origin, value: f64) -> ValueId {
        let v = self.add_const_double(origin, value);
        self.append(block, v)
    }
    pub fn append_const_float(&mut self, block: BlockId, origin: Origin, value: f32) -> ValueId {
        let v = self.add_const_float(origin, value);
        self.append(block, v)
    }
    pub fn append_argument_reg(&mut self, block: BlockId, origin: Origin, reg: Reg) -> ValueId {
        let v = self.add_argument_reg(origin, reg);
        self.append(block, v)
    }
    pub fn append_load(&mut self, block: BlockId, kind: impl Into<Kind>, ty: Type, origin: Origin, pointer: ValueId, offset: i32) -> ValueId {
        let v = self.add_load(kind, ty, origin, pointer, offset, HeapRange::top());
        self.append(block, v)
    }
    pub fn append_store(&mut self, block: BlockId, kind: impl Into<Kind>, origin: Origin, value: ValueId, pointer: ValueId, offset: i32) -> ValueId {
        let v = self.add_store(kind, origin, value, pointer, offset, HeapRange::top());
        self.append(block, v)
    }
    pub fn append_return(&mut self, block: BlockId, origin: Origin, value: Option<ValueId>) -> ValueId {
        let children: Vec<ValueId> = value.into_iter().collect();
        self.append_typed(block, Return, Type::Void, origin, &children)
    }
    pub fn append_upsilon(&mut self, block: BlockId, origin: Origin, child: ValueId, phi: ValueId) -> ValueId {
        let v = self.add_upsilon(origin, child, Some(phi));
        self.append(block, v)
    }
    pub fn append_phi(&mut self, block: BlockId, ty: Type, origin: Origin) -> ValueId {
        let v = self.add_phi(ty, origin);
        self.append(block, v)
    }
    pub fn append_jump(&mut self, block: BlockId, origin: Origin, target: impl Into<FrequentedBlock>) -> ValueId {
        let v = self.append_typed(block, Jump, Type::Void, origin, &[]);
        self.set_successors(block, &[target.into()]);
        v
    }
    pub fn append_branch(&mut self, block: BlockId, origin: Origin, predicate: ValueId, taken: impl Into<FrequentedBlock>, not_taken: impl Into<FrequentedBlock>) -> ValueId {
        let v = self.append_typed(block, Branch, Type::Void, origin, &[predicate]);
        self.set_successors(block, &[taken.into(), not_taken.into()]);
        v
    }
    pub fn append_switch(&mut self, block: BlockId, origin: Origin, child: ValueId) -> ValueId {
        let v = self.add_switch(origin, child);
        self.append(block, v)
    }
    pub fn switch_append_case(&mut self, block: BlockId, case_value: i64, target: impl Into<FrequentedBlock>) {
        let last = self.block(block).last();
        let target = target.into();
        let cases_before = self.value(last).case_values().len();
        self.value_mut(last).case_values_mut().push(case_value);
        let succ = &mut self.block_mut(block).successors;
        if succ.len() == cases_before + 1 {
            let n = succ.len();
            succ.insert(n - 1, target);
        } else {
            succ.push(target);
        }
    }
    pub fn switch_set_fall_through(&mut self, block: BlockId, target: impl Into<FrequentedBlock>) {
        let last = self.block(block).last();
        let cases = self.value(last).case_values().len();
        let succ = &mut self.block_mut(block).successors;
        if succ.len() > cases {
            *succ.last_mut().unwrap() = target.into();
        } else {
            succ.push(target.into());
        }
    }
    pub fn append_int_constant_at(&mut self, block: BlockId, like: ValueId, value: i64) -> ValueId {
        let v = self.add_int_constant_like(like, value);
        self.append(block, v)
    }
    pub fn set_successors(&mut self, block: BlockId, successors: &[FrequentedBlock]) {
        self.block_mut(block).successors = successors.to_vec();
    }
    pub fn successor_blocks(&self, block: BlockId) -> Vec<BlockId> {
        self.block(block).successor_blocks().collect()
    }
    pub fn predecessors(&self, block: BlockId) -> Vec<BlockId> {
        self.block(block).predecessors.clone()
    }
    pub fn replace_last_with_new(&mut self, block: BlockId, value: ValueId) {
        let last = self.block(block).last();
        self.value_mut(value).owner = Some(block);
        let values = &mut self.block_mut(block).values;
        let n = values.len();
        values[n - 1] = value;
        self.delete_value(last);
    }
    pub fn remove_last(&mut self, block: BlockId) {
        let last = self.block_mut(block).values.pop().unwrap();
        self.delete_value(last);
    }

    pub fn set_direct_callee(&mut self, ccall: ValueId, callee: DirectCallee) {
        self.direct_callees.insert(ccall, callee);
    }
    pub fn direct_callee(&self, ccall: ValueId) -> Option<DirectCallee> {
        self.direct_callees.get(&ccall).copied()
    }
    pub fn fold_identity(&self, mut id: ValueId) -> ValueId {
        while self.opcode(id) == Identity {
            id = self.child(id, 0);
        }
        id
    }
    pub fn perform_substitution(&mut self, id: ValueId) -> bool {
        let mut result = false;
        let n = self.value(id).num_children();
        for i in 0..n {
            let c = self.value(id).child(i);
            if self.opcode(c) == Identity {
                let folded = self.fold_identity(c);
                self.value_mut(id).set_child(i, folded);
                result = true;
            }
        }
        result
    }

    pub fn replace_with(&mut self, id: ValueId, kind: Kind, ty: Type, owner: Option<BlockId>) {
        let value = self.value_mut(id);
        value.kind = kind;
        value.ty = ty;
        value.children.clear();
        value.data = ValueData::None;
        value.owner = owner;
    }
    pub fn replace_with_identity(&mut self, id: ValueId, other: ValueId) {
        if id == other {
            return;
        }
        let ty = self.ty(id);
        debug_assert_eq!(ty, self.ty(other));
        let owner = self.value(id).owner;
        self.replace_with(id, Kind::new(Identity), ty, owner);
        self.value_mut(id).children.push(other);
    }
    pub fn replace_with_nop(&mut self, id: ValueId) {
        let owner = self.value(id).owner;
        self.replace_with(id, Kind::new(Nop), Type::Void, owner);
    }
    pub fn replace_with_nop_ignoring_type(&mut self, id: ValueId) {
        self.replace_with_nop(id);
    }
    pub fn replace_with_phi(&mut self, id: ValueId) {
        let (ty, owner) = (self.ty(id), self.value(id).owner);
        if ty == Type::Void {
            self.replace_with_nop(id);
            return;
        }
        self.replace_with(id, Kind::new(Phi), ty, owner);
    }
    pub fn replace_with_jump(&mut self, owner: BlockId, id: ValueId, target: FrequentedBlock) {
        assert!(self.effects_of(id).terminal);
        self.replace_with(id, Kind::new(Jump), Type::Void, Some(owner));
        self.set_successors(owner, &[target]);
    }
    pub fn replace_with_oops(&mut self, owner: BlockId, id: ValueId) {
        assert!(self.effects_of(id).terminal);
        self.replace_with(id, Kind::new(Oops), Type::Void, Some(owner));
        self.set_successors(owner, &[]);
    }
    pub fn replace_with_bottom(&mut self, insertion_set: &mut crate::insertion_set::InsertionSet, index: usize, id: ValueId) {
        let (origin, ty) = (self.value(id).origin, self.ty(id));
        if ty == Type::Void {
            self.replace_with_nop(id);
            return;
        }
        let bottom = insertion_set.insert_bottom(self, index, origin, ty);
        self.replace_with_identity(id, bottom);
    }

    pub fn inverted_compare(&mut self, id: ValueId) -> Option<ValueId> {
        let v = self.value(id);
        if v.num_children() != 2 {
            return None;
        }
        let child_ty = self.ty(v.child(0));
        let op = inverted_compare(v.opcode(), child_ty)?;
        let (origin, a, b) = (v.origin, v.child(0), v.child(1));
        Some(self.new_value(op, origin, &[a, b]))
    }

    pub fn reset_value_owners(&mut self) {
        for b in self.block_order.clone() {
            for v in self.block(b).values.clone() {
                self.value_mut(v).owner = Some(b);
            }
        }
    }

    pub fn reset_reachability(&mut self) {
        let root = self.root();
        let mut reachable = vec![false; self.blocks.len()];
        let mut worklist = vec![root];
        reachable[root.index()] = true;
        while let Some(b) = worklist.pop() {
            for s in self.successor_blocks(b) {
                if !reachable[s.index()] {
                    reachable[s.index()] = true;
                    worklist.push(s);
                }
            }
        }
        self.recompute_predecessors();
        for b in self.block_order.clone() {
            if reachable[b.index()] {
                continue;
            }
            for v in self.block(b).values.clone() {
                self.delete_value(v);
            }
            self.blocks[b.index()] = None;
        }
        self.block_order.retain(|b| reachable[b.index()]);
        self.fix_dangling_upsilons();
        self.invalidate_cfg();
    }

    fn fix_dangling_upsilons(&mut self) {
        for b in self.block_order.clone() {
            for v in self.block(b).values.clone() {
                if self.opcode(v) == Upsilon {
                    if let Some(phi) = self.value(v).phi() {
                        if !self.value_exists(phi) {
                            self.replace_with_nop(v);
                        }
                    }
                }
            }
        }
    }

    pub fn invalidate_cfg(&mut self) {
        self.dominators = None;
        self.natural_loops = None;
        self.backwards_dominators = None;
    }

    pub fn recompute_predecessors(&mut self) {
        for b in self.block_order.clone() {
            self.block_mut(b).predecessors.clear();
        }
        let root = self.root();
        let mut seen = vec![false; self.blocks.len()];
        let mut worklist = vec![root];
        seen[root.index()] = true;
        while let Some(b) = worklist.pop() {
            for s in self.successor_blocks(b) {
                self.block_mut(s).add_predecessor(b);
                if !seen[s.index()] {
                    seen[s.index()] = true;
                    worklist.push(s);
                }
            }
        }
    }

    pub fn update_predecessors_after(&mut self, start: BlockId) {
        let mut seen = vec![false; self.blocks.len()];
        let mut worklist = vec![start];
        seen[start.index()] = true;
        while let Some(b) = worklist.pop() {
            for s in self.successor_blocks(b) {
                self.block_mut(s).add_predecessor(b);
                if !seen[s.index()] {
                    seen[s.index()] = true;
                    worklist.push(s);
                }
            }
        }
    }

    pub fn blocks_in_pre_order(&self) -> Vec<BlockId> {
        let mut result = Vec::new();
        if self.block_order.is_empty() {
            return result;
        }
        let mut seen = vec![false; self.blocks.len()];
        let mut stack = vec![self.root()];
        while let Some(b) = stack.pop() {
            if seen[b.index()] {
                continue;
            }
            seen[b.index()] = true;
            result.push(b);
            let succ: Vec<BlockId> = self.successor_blocks(b);
            for s in succ.into_iter().rev() {
                if !seen[s.index()] {
                    stack.push(s);
                }
            }
        }
        result
    }

    pub fn blocks_in_post_order(&self) -> Vec<BlockId> {
        let mut result = Vec::new();
        if self.block_order.is_empty() {
            return result;
        }
        let mut seen = vec![false; self.blocks.len()];
        let mut stack: Vec<(BlockId, usize)> = vec![(self.root(), 0)];
        seen[self.root().index()] = true;
        while let Some((b, i)) = stack.pop() {
            let succ = &self.block(b).successors;
            if i < succ.len() {
                stack.push((b, i + 1));
                let s = succ[i].block;
                if !seen[s.index()] {
                    seen[s.index()] = true;
                    stack.push((s, 0));
                }
            } else {
                result.push(b);
            }
        }
        result
    }

    pub fn has_cycle(&self) -> bool {
        let mut state = vec![0u8; self.blocks.len()];
        if self.block_order.is_empty() {
            return false;
        }
        let mut stack: Vec<(BlockId, usize)> = vec![(self.root(), 0)];
        state[self.root().index()] = 1;
        while let Some((b, i)) = stack.pop() {
            let succ = &self.block(b).successors;
            if i < succ.len() {
                stack.push((b, i + 1));
                let s = succ[i].block;
                match state[s.index()] {
                    0 => {
                        state[s.index()] = 1;
                        stack.push((s, 0));
                    }
                    1 => return true,
                    _ => {}
                }
            } else {
                state[b.index()] = 2;
            }
        }
        false
    }

    pub fn dominators(&mut self) -> Arc<Dominators> {
        if self.dominators.is_none() {
            self.dominators = Some(Arc::new(Dominators::compute(self)));
        }
        self.dominators.clone().unwrap()
    }
    pub fn natural_loops(&mut self) -> Arc<NaturalLoops> {
        if self.natural_loops.is_none() {
            let dominators = self.dominators();
            self.natural_loops = Some(Arc::new(NaturalLoops::compute(self, &dominators)));
        }
        self.natural_loops.clone().unwrap()
    }
    pub fn backwards_dominators(&mut self) -> Arc<BackwardsDominators> {
        if self.backwards_dominators.is_none() {
            self.backwards_dominators = Some(Arc::new(BackwardsDominators::compute(self)));
        }
        self.backwards_dominators.clone().unwrap()
    }

    pub fn delete_orphans(&mut self) {
        let mut in_block = vec![false; self.values.len()];
        for b in &self.block_order {
            for &v in &self.block(*b).values {
                in_block[v.index()] = true;
            }
        }
        let mut to_remove = Vec::new();
        for id in self.value_ids() {
            if !in_block[id.index()] {
                to_remove.push(id);
            } else if let ValueData::Upsilon(Some(phi)) = self.value(id).data {
                if phi.index() >= in_block.len() || !in_block[phi.index()] {
                    self.replace_with_nop(id);
                }
            }
        }
        for id in to_remove {
            self.delete_value(id);
        }
    }

    pub fn dump_value(&self, id: ValueId) -> String {
        let v = self.value(id);
        let mut s = String::new();
        if v.ty != Type::Void {
            s.push_str(&format!("{} @{} = ", v.ty, id.0));
        } else {
            s.push_str(&format!("Void @{} = ", id.0));
        }
        s.push_str(&format!("{}(", v.kind));
        let mut parts: Vec<String> = v.children.iter().map(|c| format!("@{}", c.0)).collect();
        match &v.data {
            ValueData::Const32(x) => parts.push(format!("${}", x)),
            ValueData::Const64(x) => parts.push(format!("${}", x)),
            ValueData::ConstDouble(x) => parts.push(format!("{:?}", x)),
            ValueData::ConstFloat(x) => parts.push(format!("{:?}", x)),
            ValueData::Const128(x) => parts.push(format!("{:#x}", x)),
            ValueData::ArgumentReg(r) => parts.push(format!("{}", r)),
            ValueData::SlotBase(s) => parts.push(format!("stack{}", s.0)),
            ValueData::Variable(var) => parts.push(format!("var{}", var.0)),
            ValueData::Upsilon(Some(phi)) => parts.push(format!("^{}", phi.0)),
            ValueData::Memory(m) => {
                if m.offset != 0 {
                    parts.push(format!("offset = {}", m.offset));
                }
                if m.range != HeapRange::top() {
                    parts.push(format!("range = {}", m.range));
                }
                if m.has_fence() {
                    parts.push(format!("fenceRange = {}", m.fence_range));
                }
            }
            ValueData::Switch(cases) => parts.push(format!("cases = {:?}", cases)),
            ValueData::Extract(i) => parts.push(format!("{}", i)),
            ValueData::Relocatable { symbol, addend } => {
                parts.push(format!("{}", symbol));
                if *addend != 0 {
                    parts.push(format!("addend = {}", addend));
                }
            }
            _ => {}
        }
        s.push_str(&parts.join(", "));
        s.push(')');
        s
    }
}

impl fmt::Display for Procedure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for &b in &self.block_order {
            let block = self.block(b);
            write!(f, "BB#{}: ; frequency = {}", b.0, block.frequency)?;
            if !block.predecessors.is_empty() {
                let preds: Vec<String> = block.predecessors.iter().map(|p| format!("#{}", p.0)).collect();
                write!(f, "\n  Predecessors: {}", preds.join(", "))?;
            }
            writeln!(f)?;
            for &v in &block.values {
                writeln!(f, "    {}", self.dump_value(v))?;
            }
            if !block.successors.is_empty() {
                let succ: Vec<String> = block.successors.iter().map(|s| format!("{}", s)).collect();
                writeln!(f, "  Successors: {}", succ.join(", "))?;
            }
        }
        for var in self.variables() {
            writeln!(f, "Variable var{}: {}", var.index, var.ty)?;
        }
        for slot in self.stack_slots() {
            writeln!(f, "Stack slot stack{}: {} bytes", slot.index, slot.byte_size)?;
        }
        Ok(())
    }
}
