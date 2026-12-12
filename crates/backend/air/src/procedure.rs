// Ported from JavaScriptCore b3/B3Policy.h, BSD-2-Clause, Copyright Oven, Inc.

use crate::inst::Origin;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum MoveOmittedByRegisterAllocator {
    #[default]
    None,
    StoreAfterCluster,
    LoadBeforeCluster,
    StoreBeforeClobber,
    LoadAfterClobber,
    StoreAfterSpilledDefinition,
}

#[derive(Clone, Debug, Default)]
pub struct ValidationPolicy {
    pub keeps_origins_of_trapping_accesses: bool,
    pub checks_spill_slots: bool,
    pub checks_allocated_registers: bool,
    pub ignores_writes_between_paired_loads: bool,
    pub sets_up_frame_after_writes: bool,
    pub ignores_cold_uses_of_cross_block_clusters: bool,
    pub move_omitted_by_register_allocator: MoveOmittedByRegisterAllocator,
}

#[derive(Clone, Debug, Default)]
pub struct SelectionPolicy {
    pub extends_instruction_selection: bool,
}

#[derive(Clone, Debug, Default)]
pub struct AllocationPolicy {
    pub uses_arena: bool,
    pub keeps_values_after_lowering: bool,
}

#[derive(Clone, Debug, Default)]
pub struct UpstreamPolicy {
    pub allows_simd: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ProcPolicy {
    pub validation: ValidationPolicy,
    pub selection: SelectionPolicy,
    pub allocation: AllocationPolicy,
    pub upstream: UpstreamPolicy,
}

pub trait Procedure {
    fn name(&self) -> String {
        String::new()
    }
    fn policy(&self) -> &ProcPolicy;
    fn num_entrypoints(&self) -> usize {
        1
    }
    fn uses_entry_switch(&self) -> bool {
        false
    }
    fn uses_shuffle(&self) -> bool {
        true
    }
    fn set_uses_shuffle(&mut self, _value: bool) {}
    fn uses_cold_ccall(&self) -> bool {
        true
    }
    fn releases_dead_values(&self) -> bool {
        false
    }
    fn failed(&self) -> bool {
        false
    }
    fn fail(&mut self, message: String) {
        panic!("{message}")
    }
    fn count(&mut self, _name: &'static str) -> bool {
        true
    }
    fn did_reach_limit(&self, _name: &'static str) -> bool {
        false
    }
    fn note_reached_limit(&mut self, _name: &'static str) {}
    fn is_stackmap(&self, _origin: Origin) -> bool {
        false
    }
    fn is_patchpoint(&self, _origin: Origin) -> bool {
        false
    }
    fn is_ccall_value(&self, _origin: Origin) -> bool {
        false
    }
    fn value_type(&self, _value: Origin) -> Type {
        Type::VOID
    }
    fn num_children(&self, _value: Origin) -> usize {
        0
    }
    fn child_type(&self, _value: Origin, _index: usize) -> Type {
        Type::VOID
    }
    fn type_at_offset(&self, _tuple: Type, _index: usize) -> Type {
        Type::VOID
    }
    fn result_count(&self, ty: Type) -> usize {
        if ty.is_tuple() {
            0
        } else if ty.kind() == TypeKind::Void {
            0
        } else {
            1
        }
    }
    fn origin_of_value(&self, value: Origin) -> Origin {
        value
    }
    fn needs_pc_to_origin_map(&self) -> bool {
        false
    }
    fn append_pc_to_origin_item(&mut self, _label: crate::masm::Label, _origin: Origin) {}
    fn should_validate_ir(&self) -> bool {
        cfg!(debug_assertions)
    }
    fn should_validate_ir_at_each_phase(&self) -> bool {
        false
    }
    fn should_dump_ir(&self) -> bool {
        false
    }
    fn log_air_register_pressure(&self) -> bool {
        false
    }
    fn constrained_child_rep_kind(&self, _value: Origin, _index: usize) -> ValueRepKind {
        ValueRepKind::WarmAny
    }
    fn zero_flag_reflects_first_result(&self, _value: Origin) -> bool {
        false
    }
    fn count_by(&mut self, _name: &'static str, _amount: u32) {}
    fn limit_or(&self, _name: &'static str, default: u64) -> u64 {
        default
    }
    fn is_suspension(&self, _stackmap: Origin) -> bool {
        false
    }
    fn frame_words_dead_across_suspension(&self, _stackmap: Origin) -> Option<crate::cfg::BitVector> {
        None
    }
    fn set_frame_words_dead_across_suspension(&mut self, _stackmap: Origin, _words: crate::cfg::BitVector) {}
    fn number_of_frame_words_to_clear_at_first_suspension(&self, _stackmap: Origin) -> u32 {
        0
    }
    fn set_number_of_frame_words_to_clear_at_first_suspension(&mut self, _stackmap: Origin, _number: u32) {}
    fn is_rematerializable_patch(&self, _patch: Origin) -> bool {
        false
    }
    fn needs_frame_record(&self, _stackmap: Origin) -> bool {
        false
    }
    fn follows_frame_setup(&self, _stackmap: Origin) -> bool {
        false
    }
    fn stackmap_releases_dead_values(&self, _stackmap: Origin) -> bool {
        false
    }
    fn runs_without_frame(&self, _stackmap: Origin) -> bool {
        false
    }
    fn set_registers_to_release(&mut self, _stackmap: Origin, _registers: crate::reg::RegisterSet) {}
    fn clobber_late(&mut self, _stackmap: Origin, _registers: crate::reg::RegisterSet) {}
    fn children_let_go_by_callee(&self, _patchpoint: Origin) -> Vec<u32> {
        Vec::new()
    }
    fn effects_write_or_fence(&self, _value: Origin) -> bool {
        true
    }
    fn traps(&self, _value: Origin) -> bool {
        false
    }
    fn is_memory_value_load(&self, _value: Origin) -> bool {
        false
    }
    fn effects_control_dependent(&self, _value: Origin) -> bool {
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum ValueRepKind {
    #[default]
    WarmAny,
    ColdAny,
    LateColdAny,
    SomeRegister,
    SomeRegisterWithClobber,
    SomeEarlyRegister,
    SomeLateRegister,
    Register,
    LateRegister,
    Stack,
    StackArgument,
    Constant,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum TypeKind {
    #[default]
    Void,
    Int32,
    Int64,
    Float,
    Double,
    V128,
    Tuple,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Type {
    kind: TypeKind,
    tuple_index: u32,
}

impl Type {
    pub const VOID: Type = Type { kind: TypeKind::Void, tuple_index: 0 };
    pub const INT32: Type = Type { kind: TypeKind::Int32, tuple_index: 0 };
    pub const INT64: Type = Type { kind: TypeKind::Int64, tuple_index: 0 };
    pub const FLOAT: Type = Type { kind: TypeKind::Float, tuple_index: 0 };
    pub const DOUBLE: Type = Type { kind: TypeKind::Double, tuple_index: 0 };
    pub const V128: Type = Type { kind: TypeKind::V128, tuple_index: 0 };

    pub const fn tuple_from_index(index: u32) -> Type {
        Type { kind: TypeKind::Tuple, tuple_index: index }
    }

    pub fn kind(self) -> TypeKind {
        self.kind
    }

    pub fn tuple_index(self) -> u32 {
        self.tuple_index
    }

    pub fn is_tuple(self) -> bool {
        self.kind == TypeKind::Tuple
    }

    pub fn is_int(self) -> bool {
        matches!(self.kind, TypeKind::Int32 | TypeKind::Int64)
    }

    pub fn is_float(self) -> bool {
        matches!(self.kind, TypeKind::Float | TypeKind::Double)
    }

    pub fn is_vector(self) -> bool {
        self.kind == TypeKind::V128
    }

    pub fn is_numeric(self) -> bool {
        self.is_int() || self.is_float() || self.is_vector()
    }
}

pub fn pointer_type() -> Type {
    Type::INT64
}

pub fn register_type() -> Type {
    Type::INT64
}

pub fn bank_for_type(ty: Type) -> crate::width::Bank {
    match ty.kind() {
        TypeKind::Void | TypeKind::Tuple => {
            debug_assert!(false, "bank_for_type of {ty:?}");
            crate::width::GP
        }
        TypeKind::Int32 | TypeKind::Int64 => crate::width::GP,
        TypeKind::Float | TypeKind::Double | TypeKind::V128 => crate::width::FP,
    }
}

pub fn width_for_type(ty: Type) -> crate::width::Width {
    match ty.kind() {
        TypeKind::Void | TypeKind::Tuple => crate::width::Width::W8,
        TypeKind::Int32 | TypeKind::Float => crate::width::Width::W32,
        TypeKind::Int64 | TypeKind::Double => crate::width::Width::W64,
        TypeKind::V128 => crate::width::Width::W128,
    }
}

pub fn sizeof_type(ty: Type) -> u32 {
    match ty.kind() {
        TypeKind::Void | TypeKind::Tuple => 0,
        TypeKind::Int32 | TypeKind::Float => 4,
        TypeKind::Int64 | TypeKind::Double => 8,
        TypeKind::V128 => 16,
    }
}

#[derive(Default)]
pub struct DefaultProcedure {
    pub policy: ProcPolicy,
}

impl Procedure for DefaultProcedure {
    fn policy(&self) -> &ProcPolicy {
        &self.policy
    }
}
