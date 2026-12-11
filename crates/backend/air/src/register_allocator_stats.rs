// Ported from JavaScriptCore b3/air/AirRegisterAllocatorStats.h and AirPhaseStats.h, BSD-2-Clause, Copyright Apple Inc.

use crate::width::{Bank, GP};

macro_rules! phase_stats {
    ($name:ident { $($field:ident),* $(,)? }) => {
        #[derive(Clone, Debug, Default)]
        pub struct $name {
            label: String,
            $(pub $field: u64,)*
        }

        impl $name {
            pub fn set_label(&mut self, label: &str) {
                self.label = label.to_string();
            }

            pub fn label(&self) -> &str {
                &self.label
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                $(
                    if self.$field != 0 {
                        write!(out, "\n   {}: {}", stringify!($field), self.$field)?;
                    }
                )*
                Ok(())
            }
        }
    };
}

pub(crate) use phase_stats;

phase_stats!(AirAllocateRegistersStatsCounters {
    num_tmps_in,
    num_fast_tmps,
    num_unspillable_tmps,
    num_spill_tmps,
    num_tmps_out,
    num_coalesced_register_moves,
    num_coalesced_stack_slot_moves,
    num_coalesced_pinned,
    num_spilled_tmps,
    num_spill_stack_slots,
    num_load_spill,
    num_store_spill,
    num_in_place_spill,
    num_in_place_spill_give_up_spill_width,
    num_move_spill_spill_insts,
    num_rematerialize_const,
    num_rematerialize_inst,
    max_live_range_size,
    max_live_range_intervals,
    did_spill,
    num_split_around_clobbers,
    num_split_around_clobber_spilled,
    num_split_intra_block_no_cluster,
    num_split_intra_block,
    num_split_intra_block_cluster_tmps,
    num_split_intra_block_cluster_tmps_spilled,
    num_split_intra_block_load,
    num_split_intra_block_store,
    num_split_around_loop,
    num_split_around_loop_both_spilled,
    num_split_around_loop_loop_spilled,
    num_split_around_loop_non_loop_spilled,
    num_split_around_loop_zero_cost_spilled,
    num_group_tmps_coalesced,
    num_groups_created,
    num_group_moves_coalesced,
    num_group_const_def_merged,
    max_group_size,
    num_insts,
    num_split_around_clobber_register_moves,
    num_split_around_clobber_stack_moves,
    num_split_around_clobber_stretches,
    num_split_around_clobber_sites_in_stretches,
    num_cold_uses_kept_through_second_split,
    num_cold_uses_kept_through_second_split_between_defs,
});

#[derive(Clone, Debug)]
pub struct AirAllocateRegistersStats {
    bank: Bank,
    pub counters: AirAllocateRegistersStatsCounters,
}

impl AirAllocateRegistersStats {
    pub fn new(bank: Bank, label: &str) -> Self {
        let mut counters = AirAllocateRegistersStatsCounters::default();
        counters.set_label(label);
        AirAllocateRegistersStats { bank, counters }
    }

    pub fn name(&self) -> &'static str {
        if self.bank == GP {
            "RegAlloc<GP>"
        } else {
            "RegAlloc<FP>"
        }
    }
}

impl std::ops::Deref for AirAllocateRegistersStats {
    type Target = AirAllocateRegistersStatsCounters;
    fn deref(&self) -> &Self::Target {
        &self.counters
    }
}

impl std::ops::DerefMut for AirAllocateRegistersStats {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.counters
    }
}
