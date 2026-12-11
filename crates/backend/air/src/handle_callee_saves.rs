// Ported from JavaScriptCore b3/air/AirHandleCalleeSaves.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::is_any_def;
use crate::code::Code;
use crate::opcode::Opcode;
use crate::reg::{Reg, RegisterAtOffsetList, RegisterSet, IGNORE_VECTORS};
use crate::stack_slot::StackSlotKind;

fn add_suffix_saved_for_suspensions(used_callee_saves: &mut RegisterSet, clobbered_at_suspensions: &RegisterSet) {
    let mut registers_in_save_order: Vec<Reg> = Vec::new();
    clobbered_at_suspensions.for_each(|reg| registers_in_save_order.push(reg));
    let Some(first) = registers_in_save_order.iter().position(|&reg| used_callee_saves.contains(reg, IGNORE_VECTORS)) else {
        return;
    };
    let registers_per_save = if cfg!(target_arch = "aarch64") { 2 } else { 1 };
    for &reg in &registers_in_save_order[first - first % registers_per_save..] {
        used_callee_saves.add(reg, IGNORE_VECTORS);
    }
}

fn check_pinned_registers_are_only_read(code: &Code) {
    let mut written_registers = RegisterSet::default();
    for b in code.blocks() {
        for inst in &code.block(b).insts {
            inst.for_each_tmp_ref(|tmp, role, _, _| {
                if is_any_def(role) {
                    written_registers.add(tmp.reg(), IGNORE_VECTORS);
                }
            });
            if inst.kind.opcode == Opcode::Patch {
                written_registers.merge(&inst.extra_clobbered_regs());
                written_registers.merge(&inst.extra_early_clobbered_regs());
            }
        }
    }
    written_registers.filter(&code.policy().registers.pinned);
    if written_registers.is_empty() {
        return;
    }
    panic!("Air: the code writes or clobbers {written_registers:?}, which the register policy pins");
}

pub fn handle_callee_saves(code: &mut Code) {
    let mut named_registers: u64 = 0;
    let mut clobbered_registers = RegisterSet::default();
    for b in code.blocks() {
        for inst in &code.block(b).insts {
            inst.for_each_tmp_fast_ref(|tmp| {
                named_registers |= 1u64 << tmp.reg().index();
            });
            if inst.kind.opcode == Opcode::Patch {
                clobbered_registers.merge(&inst.extra_clobbered_regs());
                clobbered_registers.merge(&inst.extra_early_clobbered_regs());
            }
        }
    }
    clobbered_registers.exclude(code.callee_saves_clobbered_at_suspensions());
    let mut registers = named_registers;
    while registers != 0 {
        clobbered_registers.add(Reg::from_index(registers.trailing_zeros()), IGNORE_VECTORS);
        registers &= registers - 1;
    }

    let mut pinned_registers_in_use = clobbered_registers;
    pinned_registers_in_use.filter(&code.policy().registers.pinned);
    if !pinned_registers_in_use.is_empty() {
        check_pinned_registers_are_only_read(code);
    }

    handle_callee_saves_with(code, clobbered_registers);
}

pub fn handle_callee_saves_with(code: &mut Code, mut used_callee_saves: RegisterSet) {
    let mut callee_saves = RegisterSet::callee_save_registers();
    callee_saves.exclude(code.unsaved_callee_saves());
    callee_saves.merge(&code.policy().registers.saved_by_callee);
    used_callee_saves.filter(&callee_saves);
    used_callee_saves.filter(&code.mutable_regs());
    used_callee_saves.exclude(&RegisterSet::stack_registers());
    let clobbered_at_suspensions = *code.callee_saves_clobbered_at_suspensions();
    add_suffix_saved_for_suspensions(&mut used_callee_saves, &clobbered_at_suspensions);

    let callee_saves_to_save = used_callee_saves;
    if callee_saves_to_save.number_of_set_registers() == 0 {
        return;
    }

    let callee_save_registers = RegisterAtOffsetList::from_set_below(&callee_saves_to_save);

    let mut byte_size: usize = 0;
    for entry in callee_save_registers.iter() {
        byte_size = byte_size.max((-entry.offset()) as usize);
    }
    debug_assert_eq!(callee_save_registers.size_of_area_in_bytes(), byte_size);

    let slot = code.add_stack_slot(byte_size as u64, StackSlotKind::Locked);
    code.set_callee_save_register_at_offset_list(callee_save_registers, Some(slot));
}
