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
    fn is_stackmap(&self, _origin: Origin) -> bool {
        false
    }
    fn is_patchpoint(&self, _origin: Origin) -> bool {
        false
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
