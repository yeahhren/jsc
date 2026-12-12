// Ported from JavaScriptCore b3/air/AirOptimizePairedLoadStore.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_any_def, is_early_use, is_late_use, Arg, Role};
use crate::basic_block::BlockId;
use crate::code::Code;
use crate::frame_states::{FrameState, FrameStates};
use crate::inst::Inst;
use crate::opcode::Opcode;
use crate::reg::{GPRInfo, RegisterSet, IGNORE_VECTORS, STACK_POINTER_REGISTER, FRAME_POINTER_REGISTER};
use crate::tmp::Tmp;
use crate::width::{bytes_for_width, pointer_width, Bank, Width};

const SCAN_INSTRUCTIONS: usize = 16;

fn access_width(opcode: Opcode) -> Width {
    match opcode {
        Opcode::Move => pointer_width(),
        Opcode::Move32 => Width::W32,
        Opcode::MoveFloat => Width::W32,
        Opcode::MoveDouble => Width::W64,
        _ => unreachable!(),
    }
}

fn is_valid_pair_imm(datasize: i64, offset: i64) -> bool {
    let scale = datasize / 8;
    offset % scale == 0 && (-64..=63).contains(&(offset / scale))
}

fn ranges_overlap(a_begin: i64, a_end: i64, b_begin: i64, b_end: i64) -> bool {
    a_begin < b_end && b_begin < a_end
}

fn for_each_use_arg(prev: Option<&Inst>, next: Option<&Inst>, mut f: impl FnMut(&Arg, Role, Bank, Width)) {
    if let Some(prev) = prev {
        prev.for_each_arg_ref(|a, r, b, w| {
            if is_late_use(r) {
                f(a, r, b, w)
            }
        });
    }
    if let Some(next) = next {
        next.for_each_arg_ref(|a, r, b, w| {
            if is_early_use(r) {
                f(a, r, b, w)
            }
        });
    }
}

fn is_frame_register(tmp: Tmp) -> bool {
    tmp == Tmp::from(STACK_POINTER_REGISTER) || tmp == Tmp::from(GPRInfo::CALL_FRAME_REGISTER)
}

fn try_store_pair(code: &mut Code, block: BlockId, current: usize, inst: &Inst, frame_is_set_up: bool) -> bool {
    let inst_width = access_width(inst.kind.opcode);
    let inst_offset = inst.args[1].offset() as i64;
    let bytes_below_frame_record = code.bytes_below_frame_record() as i64;
    let inst_base = inst.args[1].base();
    let limit = current.min(SCAN_INSTRUCTIONS);
    let mut clobbered = RegisterSet::default();
    for count in 1..=limit {
        let index = current - count;
        let insts = &code.block(block).insts;
        let target = &insts[index];

        if target.has_non_arg_effects() {
            return false;
        }

        Inst::for_each_def_with_extra_clobbered_regs(Some(target), insts.get(index + 1), |tmp, _, _, _, _| {
            if tmp.is_reg() {
                clobbered.add(tmp.reg(), IGNORE_VECTORS);
            }
        });
        if clobbered.contains(inst_base.reg(), IGNORE_VECTORS) || (inst.args[0].is_tmp() && clobbered.contains(inst.args[0].reg(), IGNORE_VECTORS)) {
            return false;
        }

        let clobber_memory = |arg_base: Tmp, arg_offset: i64, arg_width: Width| {
            if arg_base == inst_base {
                return ranges_overlap(arg_offset, arg_offset + bytes_for_width(arg_width) as i64, inst_offset, inst_offset + bytes_for_width(inst_width) as i64);
            }
            if is_frame_register(arg_base) && is_frame_register(inst_base) {
                let from_fp = |base: Tmp, offset: i64| if base == Tmp::from(STACK_POINTER_REGISTER) { offset - bytes_below_frame_record } else { offset };
                let arg_from_fp = from_fp(arg_base, arg_offset);
                let inst_from_fp = from_fp(inst_base, inst_offset);
                return ranges_overlap(arg_from_fp, arg_from_fp + bytes_for_width(arg_width) as i64, inst_from_fp, inst_from_fp + bytes_for_width(inst_width) as i64);
            }
            true
        };
        let mut interfere = false;
        let mut check_interfere = |arg: &Arg, _: Role, _: Bank, width: Width| {
            if !arg.is_memory() {
                return;
            }
            if arg.is_addr() && !clobber_memory(arg.base(), arg.offset() as i64, width) {
                return;
            }
            if arg.is_simple_addr() && !clobber_memory(arg.base(), 0, width) {
                return;
            }
            interfere = true;
        };
        for_each_use_arg(Some(target), insts.get(index + 1), &mut check_interfere);
        Inst::for_each_def_arg(Some(target), insts.get(index + 1), &mut check_interfere);
        if interfere {
            return false;
        }

        if target.kind != inst.kind || target.args.len() != 2 {
            continue;
        }
        if (!target.args[0].is_tmp() && !target.args[0].is_zero_reg()) || !target.args[1].is_addr() {
            continue;
        }
        if target.args[1].base() != inst_base {
            continue;
        }

        let (pair_opcode, datasize) = match inst.kind.opcode {
            Opcode::Move32 => (Opcode::StorePair32, 32),
            Opcode::Move => (Opcode::StorePair64, 64),
            Opcode::MoveDouble => (Opcode::StorePairDouble, 64),
            Opcode::MoveFloat => (Opcode::StorePairFloat, 32),
            _ => unreachable!(),
        };
        let is_valid_offset = |offset: i64| is_valid_pair_imm(datasize, offset);
        let size = bytes_for_width(inst_width) as i64;
        let target_offset = target.args[1].offset() as i64;
        let origin = target.origin;
        let target_arg = target.args[0];
        let target_addr = target.args[1];

        let new_inst = if is_valid_offset(inst_offset) && target_offset == inst_offset + size {
            Some(Inst::new(pair_opcode, origin, &[inst.args[0], target_arg, inst.args[1]]))
        } else if is_valid_offset(target_offset) && target_offset + size == inst_offset {
            Some(Inst::new(pair_opcode, origin, &[target_arg, inst.args[0], target_addr]))
        } else if frame_is_set_up && target_addr.base() == Tmp::from(STACK_POINTER_REGISTER) {
            let inst_offset_from_fp = inst_offset - bytes_below_frame_record;
            let target_offset_from_fp = target_offset - bytes_below_frame_record;
            let frame_pointer = Tmp::from(GPRInfo::CALL_FRAME_REGISTER);
            if is_valid_offset(inst_offset_from_fp) && target_offset_from_fp == inst_offset_from_fp + size {
                Some(Inst::new(pair_opcode, origin, &[inst.args[0], target_arg, Arg::addr(frame_pointer, inst_offset_from_fp as i32)]))
            } else if is_valid_offset(target_offset_from_fp) && target_offset_from_fp + size == inst_offset_from_fp {
                Some(Inst::new(pair_opcode, origin, &[target_arg, inst.args[0], Arg::addr(frame_pointer, target_offset_from_fp as i32)]))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(new_inst) = new_inst {
            *code.block_mut(block).at_mut(index) = new_inst;
            return true;
        }
    }
    false
}

fn try_load_pair(code: &mut Code, block: BlockId, current: usize, inst: &Inst) -> bool {
    let inst_width = access_width(inst.kind.opcode);
    let size = bytes_for_width(inst_width) as i64;
    let inst_offset = inst.args[0].offset() as i64;
    let base = inst.args[0].base();
    let loaded = inst.args[1].tmp();
    if loaded == base {
        return false;
    }
    let bytes_below_frame_record = code.bytes_below_frame_record() as i64;
    let from_fp = |tmp: Tmp, offset: i64| if tmp == Tmp::from(STACK_POINTER_REGISTER) { offset - bytes_below_frame_record } else { offset };
    let ignores_writes = code.proc().policy().validation.ignores_writes_between_paired_loads;
    let may_overlap = |arg: &Arg, width: Width| {
        if ignores_writes {
            return false;
        }
        if !arg.is_addr() && !arg.is_simple_addr() {
            return true;
        }
        let offset = if arg.is_addr() { arg.offset() as i64 } else { 0 };
        let arg_size = bytes_for_width(width) as i64;
        if arg.base() == base {
            return ranges_overlap(offset, offset + arg_size, inst_offset, inst_offset + size);
        }
        if is_frame_register(arg.base()) && is_frame_register(base) {
            let a = from_fp(arg.base(), offset);
            let b = from_fp(base, inst_offset);
            return ranges_overlap(a, a + arg_size, b, b + size);
        }
        true
    };
    let limit = current.min(SCAN_INSTRUCTIONS);
    for count in 1..=limit {
        let index = current - count;
        let target = code.block(block).at(index);
        if target.has_non_arg_effects() {
            return false;
        }
        let mut blocks_pairing = false;
        target.for_each_arg_ref(|arg, role, _, width| {
            if arg.is_memory() && is_any_def(role) && may_overlap(arg, width) {
                blocks_pairing = true;
            }
            if arg.is_tmp() && is_any_def(role) && arg.tmp() == base {
                blocks_pairing = true;
            }
            arg.for_each_tmp_fast_ref(|tmp| {
                if tmp == loaded {
                    blocks_pairing = true;
                }
            });
        });
        if blocks_pairing {
            return false;
        }
        if target.kind != inst.kind || target.args.len() != 2 || !target.args[0].is_addr() || !target.args[1].is_gp_tmp() || target.args[0].base() != base {
            continue;
        }
        let target_offset = target.args[0].offset() as i64;
        let target_is_first = target_offset + size == inst_offset;
        if !target_is_first && inst_offset + size != target_offset {
            continue;
        }
        let offset = if target_is_first { target_offset } else { inst_offset };
        if !is_valid_pair_imm(if inst_width == Width::W64 { 64 } else { 32 }, offset) {
            continue;
        }
        let other = target.args[1].tmp();
        let (first, second) = if target_is_first { (other, loaded) } else { (loaded, other) };
        let opcode = if inst_width == Width::W64 { Opcode::LoadPair64 } else { Opcode::LoadPair32 };
        let origin = target.origin;
        *code.block_mut(block).at_mut(index) = Inst::new(opcode, origin, &[Arg::addr(base, offset as i32), Arg::from(first), Arg::from(second)]);
        return true;
    }
    false
}

pub fn optimize_paired_load_store(code: &mut Code) -> bool {
    code.set_last_phase_name("optimizePairedLoadStore");
    let pairs_memory_accesses = code.policy().peepholes.pairs_memory_accesses;
    let frame_states = if code.policy().frame.emits_frame { Some(FrameStates::new(code)) } else { None };

    let mut changed = false;
    for block in code.blocks() {
        let mut removed_any = false;
        let mut frame_is_set_up = frame_states.as_ref().is_none_or(|states| states.at_tail(code, block) == FrameState::SetUp);
        let mut index = code.block(block).size();
        while index > 0 {
            index -= 1;
            let inst = code.block(block).at(index).clone();
            if inst.kind.opcode == Opcode::EnterFrame || inst.kind.opcode == Opcode::LeaveFrame {
                frame_is_set_up = inst.kind.opcode == Opcode::LeaveFrame;
            }
            if inst.has_non_arg_effects() {
                continue;
            }
            if inst.kind.opcode != Opcode::Move && inst.kind.opcode != Opcode::Move32 {
                continue;
            }
            if inst.args.len() != 2 {
                continue;
            }
            if (inst.args[0].is_gp_tmp() || inst.args[0].is_zero_reg()) && inst.args[1].is_addr() {
                let base = inst.args[1].base();
                if (base == Tmp::from(STACK_POINTER_REGISTER) || base == Tmp::from(FRAME_POINTER_REGISTER)) && !inst.kind.spill && !pairs_memory_accesses {
                    continue;
                }
                if try_store_pair(code, block, index, &inst, frame_is_set_up) {
                    *code.block_mut(block).at_mut(index) = Inst::default();
                    removed_any = true;
                    changed = true;
                }
                continue;
            }
            if pairs_memory_accesses && inst.args[0].is_addr() && inst.args[1].is_gp_tmp() && try_load_pair(code, block, index, &inst) {
                *code.block_mut(block).at_mut(index) = Inst::default();
                removed_any = true;
                changed = true;
            }
        }
        if removed_any {
            code.block_mut(block).insts.retain(|inst| inst.is_set());
        }
    }
    changed
}
