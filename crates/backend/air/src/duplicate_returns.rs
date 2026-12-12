// Ported from JavaScriptCore b3/air/AirDuplicateReturns.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::basic_block::BlockId;
use crate::code::Code;
use crate::frame_emission::max_bytes_of_frame_teardown;
use crate::opcode::{is_return, Opcode};

fn is_worth_duplicating(code: &Code, target: BlockId) -> bool {
    let target = code.block(target);
    if !is_return(target.last().kind.opcode) {
        return false;
    }
    if !code.policy().frame.emits_frame {
        return target.size() == 1 && cfg!(target_arch = "x86_64") && code.callee_save_registers().is_empty();
    }
    if target.size() == 1 {
        return true;
    }
    if target.size() != 2
        || target.at(0).kind.opcode != Opcode::LeaveFrame
        || target.at(0).args.len() != code.callee_save_register_at_offset_list().register_count()
    {
        return false;
    }
    let bytes_of_return: u32 = if cfg!(target_arch = "x86_64") { 1 } else { 4 };
    let bytes_of_short_jump: u32 = if cfg!(target_arch = "x86_64") { 2 } else { 4 };
    max_bytes_of_frame_teardown(code) + bytes_of_return <= bytes_of_short_jump
}

pub fn duplicate_returns(code: &mut Code) -> bool {
    let mut did_change = false;
    for block in code.blocks() {
        if code.block(block).last().kind.opcode != Opcode::Jump {
            continue;
        }
        let target = code.block(block).successor_block(0);
        if Some(target) == code.find_next_block(block) || !is_worth_duplicating(code, target) {
            continue;
        }
        let insts = code.block(target).insts.clone();
        let block_ref = code.block_mut(block);
        block_ref.insts.pop();
        for inst in insts {
            block_ref.append(inst);
        }
        block_ref.successors.clear();
        did_change = true;
    }
    if did_change {
        code.reset_reachability();
    }
    did_change
}
