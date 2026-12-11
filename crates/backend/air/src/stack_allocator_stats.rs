// Ported from JavaScriptCore b3/air/AirStackAllocatorStats.h, BSD-2-Clause, Copyright Apple Inc.

use crate::register_allocator_stats::phase_stats;

phase_stats!(AirStackAllocatorStats {
    num_blocks,
    num_stack_slots,
    stack_slot_interference_size_bytes,
    num_stack_slots_coalesceable_moves,
    num_stack_slots_coalesced,
    frame_size,
});

impl AirStackAllocatorStats {
    pub fn new(label: &str) -> Self {
        let mut result = AirStackAllocatorStats::default();
        result.set_label(label);
        result
    }

    pub fn name(&self) -> &'static str {
        "StackAlloc"
    }
}
