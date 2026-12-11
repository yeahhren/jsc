// Ported from JavaScriptCore b3/air/AirStackAllocation.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::code::{round_up_to_multiple_of, stack_adjustment_for_alignment, Code, STACK_ALIGNMENT_BYTES};
use crate::stack_slot::StackSlotId;

fn ranges_overlap(left_min: isize, left_max: isize, right_min: isize, right_max: isize) -> bool {
    debug_assert!(left_min <= left_max);
    debug_assert!(right_min <= right_max);
    if left_min == left_max || right_min == right_max {
        return false;
    }
    left_max > right_min && right_max > left_min
}

fn update_frame_size_based_on_stack_slots_impl(code: &mut Code, collection: impl Iterator<Item = StackSlotId>) {
    let mut frame_size: u32 = 0;
    for slot in collection {
        frame_size = frame_size.max((-code.stack_slot(slot).offset_from_fp()) as u32);
    }
    code.set_frame_size(round_up_to_multiple_of(STACK_ALIGNMENT_BYTES as u64, frame_size as u64) as u32 + stack_adjustment_for_alignment());
}

pub fn assign(code: &mut Code, slot: StackSlotId, other_slots: &[StackSlotId]) {
    let byte_size = code.stack_slot(slot).byte_size() as isize;
    let alignment = code.stack_slot(slot).alignment() as u64;

    let mut offset_from_fp: isize = -byte_size;
    offset_from_fp = -(round_up_to_multiple_of(alignment, (-offset_from_fp) as u64) as isize);

    let mut prev_offset: isize = 0;
    for &other_slot in other_slots {
        let other = code.stack_slot(other_slot);
        debug_assert!(other.offset_from_fp() < 0);
        debug_assert!(other.offset_from_fp() <= prev_offset);
        prev_offset = other.offset_from_fp();
        let overlap = ranges_overlap(
            offset_from_fp,
            offset_from_fp + byte_size,
            other.offset_from_fp(),
            other.offset_from_fp() + other.byte_size() as isize,
        );
        if overlap {
            offset_from_fp = other.offset_from_fp() - byte_size;
            offset_from_fp = -(round_up_to_multiple_of(alignment, (-offset_from_fp) as u64) as isize);
        }
    }

    code.stack_slot_mut(slot).set_offset_from_fp(offset_from_fp);
}

pub fn allocate_and_get_escaped_stack_slots_without_changing_frame_size(code: &mut Code) -> Vec<StackSlotId> {
    assert_eq!(code.frame_size(), stack_adjustment_for_alignment());
    let mut assigned_escaped_stack_slots: Vec<StackSlotId> = Vec::new();
    let mut escaped_stack_slots_worklist: Vec<StackSlotId> = Vec::new();
    for slot in code.stack_slots() {
        if slot.is_locked() {
            if slot.offset_from_fp() != 0 {
                assigned_escaped_stack_slots.push(slot.id());
            } else {
                escaped_stack_slots_worklist.push(slot.id());
            }
        } else {
            debug_assert_eq!(slot.offset_from_fp(), 0);
        }
    }
    assigned_escaped_stack_slots.sort_by(|a, b| code.stack_slot(*b).offset_from_fp().cmp(&code.stack_slot(*a).offset_from_fp()));
    while let Some(slot) = escaped_stack_slots_worklist.pop() {
        assign(code, slot, &assigned_escaped_stack_slots);
        let offset = code.stack_slot(slot).offset_from_fp();
        let it = assigned_escaped_stack_slots.partition_point(|&other| code.stack_slot(other).offset_from_fp() >= offset);
        assigned_escaped_stack_slots.insert(it, slot);
    }
    assigned_escaped_stack_slots
}

pub fn allocate_escaped_stack_slots(code: &mut Code) {
    let slots = allocate_and_get_escaped_stack_slots_without_changing_frame_size(code);
    update_frame_size_based_on_stack_slots_impl(code, slots.into_iter());
}

pub fn update_frame_size_based_on_stack_slots(code: &mut Code) {
    let slots: Vec<StackSlotId> = code.stack_slots().iter().map(|slot| slot.id()).collect();
    update_frame_size_based_on_stack_slots_impl(code, slots.into_iter());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stack_slot::StackSlotKind;

    #[test]
    fn assign_pushes_slot_below_overlapping_slots() {
        let mut code = Code::new(1);
        let first = code.add_stack_slot(8, StackSlotKind::Locked);
        let second = code.add_stack_slot(16, StackSlotKind::Locked);
        let third = code.add_stack_slot(4, StackSlotKind::Spill);
        code.stack_slot_mut(first).set_offset_from_fp(-8);
        code.stack_slot_mut(second).set_offset_from_fp(-32);
        assign(&mut code, third, &[first, second]);
        assert_eq!(code.stack_slot(third).offset_from_fp(), -12);
        code.stack_slot_mut(third).set_offset_from_fp(0);
        let fourth = code.add_stack_slot(16, StackSlotKind::Spill);
        assign(&mut code, fourth, &[first, second]);
        assert_eq!(code.stack_slot(fourth).offset_from_fp(), -48);
    }

    #[test]
    fn escaped_slots_are_allocated_in_order() {
        let mut code = Code::new(1);
        code.set_frame_size(stack_adjustment_for_alignment());
        let a = code.add_stack_slot(8, StackSlotKind::Locked);
        let b = code.add_stack_slot(8, StackSlotKind::Locked);
        let spill = code.add_stack_slot(8, StackSlotKind::Spill);
        let assigned = allocate_and_get_escaped_stack_slots_without_changing_frame_size(&mut code);
        assert_eq!(assigned.len(), 2);
        assert_eq!(code.stack_slot(b).offset_from_fp(), -8);
        assert_eq!(code.stack_slot(a).offset_from_fp(), -16);
        assert_eq!(assigned, vec![b, a]);
        assert_eq!(code.stack_slot(spill).offset_from_fp(), 0);
        update_frame_size_based_on_stack_slots(&mut code);
        assert_eq!(code.frame_size(), 16 + stack_adjustment_for_alignment());
    }
}
