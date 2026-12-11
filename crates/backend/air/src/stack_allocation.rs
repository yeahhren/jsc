// Ported from JavaScriptCore b3/air/AirStackAllocation.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::code::{round_up_to_multiple_of, stack_adjustment_for_alignment, Code, STACK_ALIGNMENT_BYTES};
use crate::stack_slot::{StackSlot, StackSlotId};

fn ranges_overlap(a0: isize, a1: isize, b0: isize, b1: isize) -> bool {
    a0 < b1 && b0 < a1
}

pub fn assign(slot: &mut StackSlot, other_slots: &[(isize, u32)]) {
    let byte_size = slot.byte_size() as isize;
    let alignment = slot.alignment() as u64;
    let mut offset = -byte_size;
    offset = -(round_up_to_multiple_of(alignment, (-offset) as u64) as isize);
    for &(other_offset, other_size) in other_slots {
        debug_assert!(other_offset < 0);
        if ranges_overlap(offset, offset + byte_size, other_offset, other_offset + other_size as isize) {
            offset = other_offset - byte_size;
            offset = -(round_up_to_multiple_of(alignment, (-offset) as u64) as isize);
        }
    }
    slot.set_offset_from_fp(offset);
}

fn update_frame_size_impl(code: &mut Code, slots: &[StackSlotId]) {
    let mut frame_size: u32 = 0;
    for &s in slots {
        frame_size = frame_size.max((-code.stack_slot(s).offset_from_fp()) as u32);
    }
    code.set_frame_size(
        round_up_to_multiple_of(STACK_ALIGNMENT_BYTES as u64, frame_size as u64) as u32 + stack_adjustment_for_alignment(),
    );
}

pub fn allocate_and_get_escaped_stack_slots_without_changing_frame_size(code: &mut Code) -> Vec<StackSlotId> {
    assert_eq!(code.frame_size(), stack_adjustment_for_alignment());
    let mut assigned: Vec<StackSlotId> = Vec::new();
    let mut worklist: Vec<StackSlotId> = Vec::new();
    for (i, slot) in code.stack_slots().iter().enumerate() {
        let id = StackSlotId(i as u32);
        if slot.is_locked() {
            if slot.offset_from_fp() != 0 {
                assigned.push(id);
            } else {
                worklist.push(id);
            }
        } else {
            debug_assert_eq!(slot.offset_from_fp(), 0);
        }
    }
    assigned.sort_by(|a, b| code.stack_slot(*b).offset_from_fp().cmp(&code.stack_slot(*a).offset_from_fp()));
    while let Some(id) = worklist.pop() {
        let others: Vec<(isize, u32)> =
            assigned.iter().map(|&s| (code.stack_slot(s).offset_from_fp(), code.stack_slot(s).byte_size())).collect();
        assign(code.stack_slot_mut(id), &others);
        let off = code.stack_slot(id).offset_from_fp();
        let pos = assigned.partition_point(|&s| code.stack_slot(s).offset_from_fp() >= off);
        assigned.insert(pos, id);
    }
    assigned
}

pub fn allocate_escaped_stack_slots(code: &mut Code) {
    let slots = allocate_and_get_escaped_stack_slots_without_changing_frame_size(code);
    update_frame_size_impl(code, &slots);
}

pub fn update_frame_size_based_on_stack_slots(code: &mut Code) {
    let slots: Vec<StackSlotId> = (0..code.stack_slots().len() as u32).map(StackSlotId).collect();
    update_frame_size_impl(code, &slots);
}
