// Ported from JavaScriptCore b3/air/AirPolicy.h and AirPolicy.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::reg::RegisterSet;

#[derive(Clone, Debug)]
pub struct RegisterPolicy {
    pub randomizes_register_order: bool,
    pub register_order_seed: Option<u32>,
    pub rare_block_penalty: f64,
    pub spills_everything: bool,
    pub charges_for_callee_saves: bool,
    pub discounts_preferred_register_moves: bool,
    pub hints_two_address_operands: bool,
    pub uses_second_preferred_register: bool,
    pub evicts_holder_of_preferred_register: bool,
    pub patchpoints_keep_only_lower_halves_of_vectors: bool,
    pub unsaved_callee_saves: RegisterSet,
    pub saved_by_callee: RegisterSet,
    pub callee_saves_clobbered_at_suspensions: RegisterSet,
    pub pinned: RegisterSet,
    pub zero_extended: RegisterSet,
}

impl Default for RegisterPolicy {
    fn default() -> Self {
        RegisterPolicy {
            randomizes_register_order: false,
            register_order_seed: None,
            rare_block_penalty: 0.001,
            spills_everything: false,
            charges_for_callee_saves: false,
            discounts_preferred_register_moves: false,
            hints_two_address_operands: false,
            uses_second_preferred_register: false,
            evicts_holder_of_preferred_register: false,
            patchpoints_keep_only_lower_halves_of_vectors: false,
            unsaved_callee_saves: RegisterSet::default(),
            saved_by_callee: RegisterSet::default(),
            callee_saves_clobbered_at_suspensions: RegisterSet::default(),
            pinned: RegisterSet::default(),
            zero_extended: RegisterSet::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LiveRangeSplitPolicy {
    pub splits_around_loops: bool,
    pub split_multiplier: f64,
    pub max_loop_fraction_of_live_range: f64,
    pub splits_around_clobbers_early: bool,
    pub splits_around_clobbers_that_read: bool,
    pub keeps_unused_tmps_on_stack_through_loops: bool,
    pub spills_tmps_read_in_place_first: bool,
    pub spans_stretches_of_clobbers: bool,
    pub least_cost_of_split_around_clobber: f32,
    pub splits_into_clusters_over_blocks: bool,
    pub splits_around_frame: bool,
}

impl Default for LiveRangeSplitPolicy {
    fn default() -> Self {
        LiveRangeSplitPolicy {
            splits_around_loops: false,
            split_multiplier: 2.0,
            max_loop_fraction_of_live_range: 0.75,
            splits_around_clobbers_early: false,
            splits_around_clobbers_that_read: false,
            keeps_unused_tmps_on_stack_through_loops: false,
            spills_tmps_read_in_place_first: false,
            spans_stretches_of_clobbers: false,
            least_cost_of_split_around_clobber: 0.0,
            splits_into_clusters_over_blocks: false,
            splits_around_frame: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FramePolicy {
    pub coalesces_spill_slots: bool,
    pub emits_frame: bool,
    pub shrink_wraps: bool,
    pub sets_up_frame_at_entry: bool,
    pub needs_likely_frameless_path: bool,
    pub hoists_frame_above_switches: bool,
    pub sinks_frame_below_entry: bool,
    pub max_bytes_allocated_before_stack_check: u32,
    pub smallest_frame_tested_at_setup: u32,
    pub registers_clobbered_by_frame_setup: RegisterSet,
    pub may_place_slots_above_frame_record: bool,
    pub may_push_callee_saves: bool,
    pub may_push_spills_at_frame_setup: bool,
    pub orders_slots_by_use: bool,
    pub prefers_stack_pointer_addresses: bool,
    pub may_omit_frame_record: bool,
    pub max_bytes_added_without_frame_record: u32,
}

impl Default for FramePolicy {
    fn default() -> Self {
        FramePolicy {
            coalesces_spill_slots: true,
            emits_frame: false,
            shrink_wraps: false,
            sets_up_frame_at_entry: false,
            needs_likely_frameless_path: false,
            hoists_frame_above_switches: false,
            sinks_frame_below_entry: false,
            max_bytes_allocated_before_stack_check: 0,
            smallest_frame_tested_at_setup: u32::MAX,
            registers_clobbered_by_frame_setup: RegisterSet::default(),
            may_place_slots_above_frame_record: false,
            may_push_callee_saves: false,
            may_push_spills_at_frame_setup: false,
            orders_slots_by_use: false,
            prefers_stack_pointer_addresses: false,
            may_omit_frame_record: false,
            max_bytes_added_without_frame_record: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct LayoutPolicy {
    pub moves_blocks_without_successors_to_end: bool,
    pub places_rare_blocks_in_gaps: bool,
    pub places_rare_blocks_after_guards: bool,
    pub makes_gaps_for_rare_blocks: bool,
    pub orders_blocks_by_edge_frequency: bool,
    pub records_rare_code_start: bool,
    pub merges_identical_blocks: bool,
    pub duplicates_returns: bool,
}

#[derive(Clone, Debug)]
pub struct PeepholePolicy {
    pub pairs_spill_accesses: bool,
    pub forwards_register_copies: bool,
    pub hoists_common_moves: bool,
    pub reuses_condition_flags: bool,
    pub pairs_memory_accesses: bool,
    pub resequences_moves_before_patches: bool,
    pub emits_shuffles_in_pair_order: bool,
    pub trap_reach: u32,
}

impl Default for PeepholePolicy {
    fn default() -> Self {
        PeepholePolicy {
            pairs_spill_accesses: true,
            forwards_register_copies: false,
            hoists_common_moves: false,
            reuses_condition_flags: false,
            pairs_memory_accesses: false,
            resequences_moves_before_patches: false,
            emits_shuffles_in_pair_order: false,
            trap_reach: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Policy {
    pub registers: RegisterPolicy,
    pub splitting: LiveRangeSplitPolicy,
    pub frame: FramePolicy,
    pub layout: LayoutPolicy,
    pub peepholes: PeepholePolicy,
}

impl std::fmt::Display for Policy {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut parts: Vec<String> = Vec::new();
        let d = Policy::default();
        macro_rules! set {
            ($part:ident, $field:ident) => {
                if self.$part.$field {
                    parts.push(stringify!($field).to_string());
                }
            };
        }
        macro_rules! different {
            ($part:ident, $field:ident) => {
                if self.$part.$field != d.$part.$field {
                    parts.push(format!("{} = {}", stringify!($field), self.$part.$field));
                }
            };
        }
        macro_rules! not_empty {
            ($part:ident, $field:ident) => {
                if !self.$part.$field.is_empty() {
                    parts.push(format!("{}: {:?}", stringify!($field), self.$part.$field));
                }
            };
        }
        set!(registers, randomizes_register_order);
        if let Some(seed) = self.registers.register_order_seed {
            parts.push(format!("register_order_seed = {seed}"));
        }
        different!(registers, rare_block_penalty);
        set!(registers, spills_everything);
        set!(registers, charges_for_callee_saves);
        set!(registers, discounts_preferred_register_moves);
        set!(registers, hints_two_address_operands);
        set!(registers, uses_second_preferred_register);
        set!(registers, evicts_holder_of_preferred_register);
        set!(registers, patchpoints_keep_only_lower_halves_of_vectors);
        not_empty!(registers, unsaved_callee_saves);
        not_empty!(registers, saved_by_callee);
        not_empty!(registers, callee_saves_clobbered_at_suspensions);
        not_empty!(registers, pinned);
        set!(splitting, splits_around_loops);
        different!(splitting, split_multiplier);
        different!(splitting, max_loop_fraction_of_live_range);
        set!(splitting, splits_around_clobbers_early);
        set!(splitting, splits_around_clobbers_that_read);
        set!(splitting, keeps_unused_tmps_on_stack_through_loops);
        set!(splitting, spills_tmps_read_in_place_first);
        set!(splitting, spans_stretches_of_clobbers);
        different!(splitting, least_cost_of_split_around_clobber);
        set!(splitting, splits_into_clusters_over_blocks);
        set!(splitting, splits_around_frame);
        different!(frame, coalesces_spill_slots);
        set!(frame, emits_frame);
        set!(frame, shrink_wraps);
        set!(frame, needs_likely_frameless_path);
        set!(frame, hoists_frame_above_switches);
        set!(frame, sinks_frame_below_entry);
        set!(frame, sets_up_frame_at_entry);
        different!(frame, max_bytes_allocated_before_stack_check);
        different!(frame, smallest_frame_tested_at_setup);
        not_empty!(frame, registers_clobbered_by_frame_setup);
        set!(frame, may_place_slots_above_frame_record);
        set!(frame, may_push_callee_saves);
        set!(frame, may_push_spills_at_frame_setup);
        set!(frame, orders_slots_by_use);
        set!(frame, prefers_stack_pointer_addresses);
        set!(frame, may_omit_frame_record);
        different!(frame, max_bytes_added_without_frame_record);
        set!(layout, moves_blocks_without_successors_to_end);
        set!(layout, places_rare_blocks_in_gaps);
        set!(layout, places_rare_blocks_after_guards);
        set!(layout, makes_gaps_for_rare_blocks);
        set!(layout, orders_blocks_by_edge_frequency);
        set!(layout, records_rare_code_start);
        set!(layout, merges_identical_blocks);
        set!(layout, duplicates_returns);
        different!(peepholes, pairs_spill_accesses);
        set!(peepholes, forwards_register_copies);
        set!(peepholes, hoists_common_moves);
        set!(peepholes, reuses_condition_flags);
        set!(peepholes, pairs_memory_accesses);
        set!(peepholes, resequences_moves_before_patches);
        set!(peepholes, emits_shuffles_in_pair_order);
        different!(peepholes, trap_reach);
        write!(out, "{}", parts.join(", "))
    }
}
