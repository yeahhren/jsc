// Ported from JavaScriptCore b3/air/AirLowerStackArgs.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_zdef, Arg, ArgKind, Role};
use crate::code::Code;
use crate::insertion_set::InsertionSet;
use crate::inst::Inst;
use crate::opcode::Opcode;
use crate::reg::{GPRInfo, STACK_POINTER_REGISTER};
use crate::stack_slot::StackSlotKind;
use crate::tmp::Tmp;
use crate::width::{bytes_for_width, conservative_register_bytes, conservative_register_bytes_without_vectors, Bank, Width};

fn stack_addr(code: &Code, inst: &Inst, arg_index: usize, width: Width, offset_from_fp: i32) -> Arg {
    let offset_from_sp = offset_from_fp + code.frame_size() as i32;
    if inst.admits_extended_offset_addr(arg_index) {
        return Arg::extended_offset_addr(offset_from_fp);
    }
    let result = Arg::addr(Tmp::from(GPRInfo::CALL_FRAME_REGISTER), offset_from_fp);
    if result.is_valid_form(Opcode::Move, Some(width)) {
        return result;
    }
    let result = Arg::addr(Tmp::from(STACK_POINTER_REGISTER), offset_from_sp);
    if result.is_valid_form(Opcode::Move, Some(width)) {
        return result;
    }
    if inst.kind.opcode == Opcode::Patch {
        return Arg::extended_offset_addr(offset_from_fp);
    }
    unreachable!("immediates are always big enough for frame size on x86")
}

pub fn lower_stack_args(code: &mut Code) {
    code.set_last_phase_name("lowerStackArgs");
    let conservative_call_arg_bytes = if code.uses_simd() {
        conservative_register_bytes(Bank::FP)
    } else {
        conservative_register_bytes_without_vectors(Bank::FP)
    } as i32;
    let mut sites: Vec<(crate::basic_block::BlockId, usize)> = Vec::new();
    for b in code.blocks() {
        for i in 0..code.block(b).size() {
            let mut is_site = false;
            let mut request = 0u32;
            for arg in &code.block(b).at(i).args {
                if arg.is_call_arg() {
                    debug_assert!(arg.offset() >= 0);
                    request = request.max((arg.offset() + conservative_call_arg_bytes) as u32);
                    is_site = true;
                } else if arg.is_stack() {
                    is_site = true;
                }
            }
            if request != 0 {
                code.request_call_arg_area_size_in_bytes(request);
            }
            if is_site {
                sites.push((b, i));
            }
        }
    }
    let fs = code.frame_size() + code.call_arg_area_size_in_bytes();
    code.set_frame_size(fs);
    let bytes_below_frame_record = code.frame_size() as i32;

    let mut site = 0;
    while site < sites.len() {
        let block = sites[site].0;
        let mut insertion_set = InsertionSet::new();
        while site < sites.len() && sites[site].0 == block {
            let inst_index = sites[site].1;
            site += 1;
            let inst = code.block(block).at(inst_index).clone();
            let mut roles: Vec<(usize, Role, Width)> = Vec::new();
            inst.for_each_arg_index(&mut |i, role, _, width| roles.push((i, role, width)));
            let mut new_inst = inst.clone();
            for (i, role, width) in roles {
                let arg = inst.args[i];
                match arg.kind() {
                    ArgKind::Stack => {
                        let slot = code.stack_slot(arg.stack_slot());
                        let slot_kind = slot.kind();
                        let slot_offset = slot.offset_from_fp() as i32;
                        let slot_size = slot.byte_size();
                        if inst.kind.opcode == Opcode::Move && slot_kind == StackSlotKind::Spill {
                            new_inst.kind.spill = true;
                        }
                        if is_zdef(role) && slot_kind == StackSlotKind::Spill && slot_size > bytes_for_width(width) as u32 {
                            assert_eq!(slot_size, 8);
                            assert_eq!(width, Width::W32);
                            let addr = stack_addr(code, &inst, i, width, arg.offset() + 4 + slot_offset);
                            insertion_set.insert(inst_index + 1, Inst::new(Opcode::Move32, inst.origin, &[Arg::imm(0), addr]));
                        }
                        new_inst.args[i] = stack_addr(code, &inst, i, width, arg.offset() + slot_offset);
                    }
                    ArgKind::CallArg => {
                        new_inst.args[i] = stack_addr(code, &inst, i, width, arg.offset() - bytes_below_frame_record);
                    }
                    _ => {}
                }
            }
            *code.block_mut(block).at_mut(inst_index) = new_inst;
        }
        insertion_set.execute(code, block);
    }
}
