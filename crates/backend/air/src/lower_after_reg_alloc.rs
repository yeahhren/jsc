// Ported from JavaScriptCore b3/air/AirLowerAfterRegAlloc.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::Arg;
use crate::ccalling_convention::{build_ccall, c_call_result, c_call_result_count, compute_ccalling_convention};
use crate::code::Code;
use crate::emit_shuffle::{emit_shuffle_banks, ShufflePair};
use crate::insertion_set::InsertionSet;
use crate::inst::Inst;
use crate::opcode::Opcode;
use crate::pad_interference::pad_interference;
use crate::procedure::width_for_type;
use crate::reg::{RegisterSet, IGNORE_VECTORS};
use crate::reg_liveness::RegLiveness;
use crate::stack_slot::{StackSlotId, StackSlotKind};
use crate::tmp::Tmp;
use crate::width::{bytes_for_width, conservative_register_bytes, conservative_register_bytes_without_vectors, Bank, Width, FP, GP};
use std::collections::HashMap;

fn is_relevant(inst: &Inst) -> bool {
    inst.kind.opcode == Opcode::Shuffle || inst.kind.opcode == Opcode::ColdCCall
}

fn scalar(set: &RegisterSet) -> RegisterSet {
    let mut result = RegisterSet::new();
    set.for_each(|reg| result.add(reg, IGNORE_VECTORS));
    result
}

pub fn lower_after_reg_alloc(code: &mut Code) {
    if !code.proc().uses_cold_ccall() && !code.proc().uses_shuffle() {
        return;
    }

    pad_interference(code);

    let mut used_registers: HashMap<(usize, usize), RegisterSet> = HashMap::new();
    {
        let liveness = RegLiveness::new(code);
        for block in code.blocks() {
            let block_index = code.block(block).index() as usize;
            let mut local_calc = liveness.local_calc(code, block);
            for inst_index in (0..code.block(block).size()).rev() {
                let relevant = is_relevant(code.block(block).at(inst_index));
                let set = if relevant { *local_calc.live() } else { RegisterSet::new() };
                local_calc.execute(inst_index);
                if relevant {
                    used_registers.insert((block_index, inst_index), set);
                }
            }
        }
    }

    let mut slots: [[Option<StackSlotId>; 2]; 2] = [[None; 2]; 2];

    let mut disallowed_callee_saves = RegisterSet::new();
    if code.stack_is_allocated() {
        let mut disallowed = RegisterSet::callee_save_registers();
        let used_callee_saves = code.callee_save_registers();
        disallowed.exclude(&used_callee_saves);
        disallowed_callee_saves = scalar(&disallowed);
    }

    let get_scratches = |code: &mut Code, slots: &mut [[Option<StackSlotId>; 2]; 2], mut set: RegisterSet, bank: Bank| -> [Arg; 2] {
        let mut result = [Arg::default(); 2];
        for (i, slot_result) in result.iter_mut().enumerate() {
            let mut found = false;
            for &reg in code.regs_in_priority_order(bank) {
                if !set.contains(reg, IGNORE_VECTORS) && !disallowed_callee_saves.contains(reg, IGNORE_VECTORS) {
                    *slot_result = Tmp::from(reg).into();
                    set.add(reg, IGNORE_VECTORS);
                    found = true;
                    break;
                }
            }
            if !found {
                let slot = match slots[bank as usize][i] {
                    Some(slot) => slot,
                    None => {
                        let size = if code.uses_simd() { conservative_register_bytes(bank) } else { conservative_register_bytes_without_vectors(bank) };
                        let slot = code.add_stack_slot(size as u64, StackSlotKind::Spill);
                        slots[bank as usize][i] = Some(slot);
                        slot
                    }
                };
                *slot_result = Arg::stack(code.stack_slot(slot), 0);
            }
        }
        result
    };

    let mut insertion_set = InsertionSet::new();
    for block in code.blocks() {
        let block_index = code.block(block).index() as usize;
        for inst_index in 0..code.block(block).size() {
            let inst = code.block(block).at(inst_index).clone();
            match inst.kind.opcode {
                Opcode::Shuffle => {
                    let mut set = scalar(&used_registers[&(block_index, inst_index)]);
                    let mut pairs: Vec<ShufflePair> = Vec::new();
                    let mut i = 0;
                    while i < inst.args.len() {
                        let src = inst.args[i];
                        let dst = inst.args[i + 1];
                        let width = inst.args[i + 2].width();
                        let mut exclude = |tmp: Tmp| {
                            if tmp.is_reg() {
                                set.add(tmp.reg(), IGNORE_VECTORS);
                            }
                        };
                        src.for_each_tmp_fast_ref(&mut exclude);
                        dst.for_each_tmp_fast_ref(&mut exclude);
                        pairs.push(ShufflePair::new(src, dst, width));
                        i += 3;
                    }
                    let gp_scratch = get_scratches(code, &mut slots, set, GP);
                    let fp_scratch = get_scratches(code, &mut slots, set, FP);
                    let insts = emit_shuffle_banks(code, &pairs, gp_scratch, fp_scratch, inst.origin);
                    insertion_set.insert_insts(inst_index, insts);
                    code.block_mut(block).insts[inst_index] = Inst::default();
                }
                Opcode::ColdCCall => {
                    let value = inst.origin;
                    let old_kind = inst.kind;

                    let live_regs = used_registers[&(block_index, inst_index)];
                    let mut unsaved_regs = live_regs;
                    unsaved_regs.exclude(&RegisterSet::callee_save_registers());
                    unsaved_regs.exclude(&RegisterSet::stack_registers());
                    unsaved_regs.exclude(&RegisterSet::reserved_hardware_registers());

                    let mut regs_to_save = unsaved_regs.include_whole_register_width();

                    let mut pre_used = scalar(&live_regs);
                    let mut post_used = pre_used;
                    let destinations = compute_ccalling_convention(code, value);

                    let mut results: Vec<Tmp> = Vec::new();
                    let mut original_results: Vec<Arg> = Vec::new();
                    for i in 0..c_call_result_count(code, value) {
                        results.push(c_call_result(code, value, i));
                        original_results.push(inst.args[i + 2]);
                    }

                    let mut pairs: Vec<ShufflePair> = Vec::new();
                    for (i, &dst) in destinations.iter().enumerate() {
                        let child_type = code.proc().child_type(value, i);
                        let src = inst.args[if i >= 1 { i + results.len() + 1 } else { i + 1 }];
                        let width = width_for_type(child_type);
                        pairs.push(ShufflePair::new(src, dst, width));
                        let mut exclude = |tmp: Tmp| {
                            if tmp.is_reg() {
                                pre_used.add(tmp.reg(), IGNORE_VECTORS);
                            }
                        };
                        src.for_each_tmp_fast_ref(&mut exclude);
                        dst.for_each_tmp_fast_ref(&mut exclude);
                    }

                    let gp_scratch = get_scratches(code, &mut slots, pre_used, GP);
                    let fp_scratch = get_scratches(code, &mut slots, pre_used, FP);

                    for original_result in &original_results {
                        if original_result.is_reg() {
                            regs_to_save.remove(original_result.reg());
                        }
                    }
                    let mut saves: Vec<(crate::reg::Reg, Width)> = Vec::new();
                    regs_to_save.for_each_with_width(|reg, width| saves.push((reg, width)));
                    let mut stack_slots: Vec<StackSlotId> = Vec::new();
                    for &(reg, width) in &saves {
                        let arg: Arg = Tmp::from(reg).into();
                        let stack_slot = code.add_stack_slot(bytes_for_width(width) as u64, StackSlotKind::Spill);
                        pairs.push(ShufflePair::new(arg, Arg::stack(code.stack_slot(stack_slot), 0), width));
                        stack_slots.push(stack_slot);
                    }

                    let insts = emit_shuffle_banks(code, &pairs, gp_scratch, fp_scratch, inst.origin);
                    insertion_set.insert_insts(inst_index, insts);
                    let mut new_inst = build_ccall(code, inst.origin, &destinations);
                    if old_kind.effects {
                        new_inst.kind.effects = true;
                    }
                    code.block_mut(block).insts[inst_index] = new_inst;

                    pairs.clear();
                    for (stack_slot_index, &(reg, width)) in saves.iter().enumerate() {
                        let arg: Arg = Tmp::from(reg).into();
                        let stack_slot = stack_slots[stack_slot_index];
                        debug_assert!(code.stack_slot(stack_slot).byte_size() as usize >= bytes_for_width(width) as usize);
                        pairs.push(ShufflePair::new(Arg::stack(code.stack_slot(stack_slot), 0), arg, width));
                    }
                    let value_type = code.proc().value_type(value);
                    for i in 0..results.len() {
                        let ty = if value_type.is_tuple() { code.proc().type_at_offset(value_type, i) } else { value_type };
                        pairs.push(ShufflePair::new(results[i].into(), original_results[i], width_for_type(ty)));
                        if original_results[i].is_reg() {
                            post_used.add(original_results[i].reg(), IGNORE_VECTORS);
                        }
                    }

                    let gp_scratch = get_scratches(code, &mut slots, post_used, GP);
                    let fp_scratch = get_scratches(code, &mut slots, post_used, FP);
                    let insts = emit_shuffle_banks(code, &pairs, gp_scratch, fp_scratch, inst.origin);
                    insertion_set.insert_insts(inst_index + 1, insts);
                }
                _ => {}
            }
        }
        insertion_set.execute(code, block);
        code.block_mut(block).insts.retain(|inst| inst.is_set());
    }
}
