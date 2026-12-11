// Ported from JavaScriptCore b3/air/AirFrameStates.h and AirFrameStates.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_any_def, Arg};
use crate::basic_block::BlockId;
use crate::code::{Code, CALLER_FRAME_AND_PC_SIZE};
use crate::inst::Inst;
use crate::opcode::{is_return, Opcode};
use crate::reg::{GPRInfo, Reg, RegisterSet, STACK_POINTER_REGISTER};
use crate::tmp::Tmp;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FrameState {
    Unreachable,
    NotSetUp,
    SetUp,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct FrameNeeds {
    pub needs_frame: bool,
    pub addresses_incoming_arguments: bool,
    pub names_stack_pointer: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FrameStateViolationKind {
    StatesDifferAtMerge,
    FrameSetUpTwice,
    FrameTornDownTwice,
    ReturnsWithFrame,
    NeedsFrame,
    WritesAheadOfFrame,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FrameStateViolation {
    pub kind: FrameStateViolationKind,
    pub block: BlockId,
    pub inst_index: u32,
}

const _: () = assert!(crate::reg::NUMBER_OF_GPRS as u32 + crate::reg::NUMBER_OF_FPRS as u32 <= 64);

pub(crate) fn bit_of(reg: Reg) -> u64 {
    1u64 << reg.index()
}

pub(crate) fn bits_of(registers: &RegisterSet) -> u64 {
    let mut result = 0;
    registers.for_each(|reg| {
        result |= bit_of(reg);
    });
    result
}

fn state_after_inst(inst: &Inst, state: FrameState) -> FrameState {
    if inst.kind.opcode == Opcode::EnterFrame {
        return FrameState::SetUp;
    }
    if inst.kind.opcode == Opcode::LeaveFrame {
        return FrameState::NotSetUp;
    }
    state
}

fn record_first_violation(violation: &mut Option<FrameStateViolation>, kind: FrameStateViolationKind, block: BlockId, inst_index: u32) {
    if violation.is_none() {
        *violation = Some(FrameStateViolation { kind, block, inst_index });
    }
}

pub fn saved_callee_save_bits(code: &Code) -> u64 {
    let mut result = 0;
    let saves = code.callee_save_register_at_offset_list();
    for entry in saves.iter() {
        result |= bit_of(entry.reg());
    }
    result
}

pub fn is_incoming_argument_address(arg: &Arg) -> bool {
    let frame_pointer = Tmp::from(GPRInfo::CALL_FRAME_REGISTER);
    (arg.is_addr() || (arg.is_index() && arg.index_tmp() != frame_pointer))
        && arg.base() == frame_pointer
        && arg.offset() as i64 >= CALLER_FRAME_AND_PC_SIZE as i64
}

pub fn writes_memory_outside_frame(code: &Code, inst: &Inst) -> bool {
    if inst.kind.opcode == Opcode::Patch {
        if !inst.origin.is_set() {
            return true;
        }
        return code.proc().effects_write_or_fence(inst.origin);
    }
    let mut result = false;
    inst.for_each_arg_ref(|arg, role, _, _| {
        result |= is_any_def(role) && arg.is_memory() && !arg.is_stack() && !arg.is_call_arg();
    });
    result
}

pub fn frame_needs_of(inst: &Inst, saved_callee_saves: u64) -> FrameNeeds {
    let mut result = FrameNeeds::default();
    if inst.kind.opcode == Opcode::EnterFrame || inst.kind.opcode == Opcode::LeaveFrame {
        return result;
    }

    result.needs_frame = inst.needs_frame();
    let is_patch = inst.kind.opcode == Opcode::Patch;
    let mut add_needs_of = |result: &mut FrameNeeds, tmp: Tmp| {
        if !tmp.is_reg() {
            return;
        }
        let reg = tmp.reg();
        if reg == Reg::from(GPRInfo::CALL_FRAME_REGISTER) || (saved_callee_saves & bit_of(reg)) != 0 {
            result.needs_frame = true;
        } else if reg == Reg::from(STACK_POINTER_REGISTER) {
            result.names_stack_pointer = true;
        }
    };
    for arg in &inst.args {
        if arg.is_stack() || arg.is_call_arg() {
            result.needs_frame = true;
            continue;
        }
        if !is_patch && is_incoming_argument_address(arg) {
            result.addresses_incoming_arguments = true;
            if arg.is_index() {
                add_needs_of(&mut result, arg.index_tmp());
            }
            continue;
        }
        arg.for_each_tmp_fast_ref(|tmp| add_needs_of(&mut result, tmp));
    }

    if is_patch && !result.needs_frame && saved_callee_saves != 0 {
        result.needs_frame =
            ((bits_of(&inst.extra_early_clobbered_regs()) | bits_of(&inst.extra_clobbered_regs())) & saved_callee_saves) != 0;
    }
    result
}

pub struct FrameStates {
    at_head: Vec<FrameState>,
    at_tail: Vec<FrameState>,
    violation: Option<FrameStateViolation>,
}

impl FrameStates {
    pub fn new(code: &Code) -> FrameStates {
        debug_assert!(code.policy().frame.emits_frame);
        let mut states = FrameStates {
            at_head: vec![FrameState::Unreachable; code.size()],
            at_tail: vec![FrameState::Unreachable; code.size()],
            violation: None,
        };

        let mut worklist: Vec<BlockId> = Vec::with_capacity(16);
        let mut add_root = |states: &mut FrameStates, block: BlockId| {
            let index = code.block(block).index() as usize;
            if states.at_head[index] != FrameState::Unreachable {
                return;
            }
            states.at_head[index] = FrameState::NotSetUp;
            worklist.push(block);
        };
        if code.num_entrypoints() != 0 {
            for entrypoint in code.entrypoints() {
                add_root(&mut states, entrypoint.block());
            }
        } else {
            add_root(&mut states, code.at(0).expect("no root block"));
        }

        while let Some(block) = worklist.pop() {
            let head = states.at_head[code.block(block).index() as usize];
            let tail = states.state_after(code, block, head);
            states.at_tail[code.block(block).index() as usize] = tail;
            for successor in code.block(block).successor_blocks() {
                let index = code.block(successor).index() as usize;
                let head = states.at_head[index];
                if head == FrameState::Unreachable {
                    states.at_head[index] = tail;
                    worklist.push(successor);
                } else if head != tail {
                    record_first_violation(&mut states.violation, FrameStateViolationKind::StatesDifferAtMerge, successor, 0);
                }
            }
        }
        states
    }

    pub fn at_head(&self, code: &Code, block: BlockId) -> FrameState {
        self.at_head[code.block(block).index() as usize]
    }

    pub fn at_tail(&self, code: &Code, block: BlockId) -> FrameState {
        self.at_tail[code.block(block).index() as usize]
    }

    pub fn violation(&self) -> &Option<FrameStateViolation> {
        &self.violation
    }

    fn state_after(&mut self, code: &Code, block: BlockId, mut state: FrameState) -> FrameState {
        let insts = &code.block(block).insts;
        for (inst_index, inst) in insts.iter().enumerate() {
            let inst_index = inst_index as u32;
            if inst.kind.opcode == Opcode::EnterFrame && state == FrameState::SetUp {
                record_first_violation(&mut self.violation, FrameStateViolationKind::FrameSetUpTwice, block, inst_index);
            } else if inst.kind.opcode == Opcode::LeaveFrame && state == FrameState::NotSetUp {
                record_first_violation(&mut self.violation, FrameStateViolationKind::FrameTornDownTwice, block, inst_index);
            } else if is_return(inst.kind.opcode) && state == FrameState::SetUp {
                record_first_violation(&mut self.violation, FrameStateViolationKind::ReturnsWithFrame, block, inst_index);
            }
            state = state_after_inst(inst, state);
        }
        state
    }
}

fn find_write_ahead_of_frame(code: &Code) -> Option<FrameStateViolation> {
    let smallest_frame_tested = code.policy().frame.smallest_frame_tested_at_setup;
    if smallest_frame_tested != 0 && (!code.frame_layout().is_planned || code.frame_size() < smallest_frame_tested) {
        return None;
    }

    const HAS_HAD_NO_FRAME: u8 = 1;
    const HAS_WRITTEN: u8 = 2;
    let mut at_head: Vec<u8> = vec![0; code.size()];
    let mut worklist: Vec<BlockId> = Vec::with_capacity(16);
    let mut reach = |at_head: &mut Vec<u8>, worklist: &mut Vec<BlockId>, block: BlockId, state: u8| {
        let index = code.block(block).index() as usize;
        if (at_head[index] | state) == at_head[index] {
            return;
        }
        at_head[index] |= state;
        worklist.push(block);
    };
    if code.num_entrypoints() != 0 {
        for entrypoint in code.entrypoints() {
            reach(&mut at_head, &mut worklist, entrypoint.block(), HAS_HAD_NO_FRAME);
        }
    } else {
        reach(&mut at_head, &mut worklist, code.at(0).expect("no root block"), HAS_HAD_NO_FRAME);
    }

    while let Some(block) = worklist.pop() {
        let mut state = at_head[code.block(block).index() as usize];
        let insts = &code.block(block).insts;
        let mut inst_index = 0;
        while inst_index < insts.len() && state != 0 {
            let inst = &insts[inst_index];
            if inst.kind.opcode == Opcode::EnterFrame {
                if state & HAS_WRITTEN != 0 {
                    return Some(FrameStateViolation {
                        kind: FrameStateViolationKind::WritesAheadOfFrame,
                        block,
                        inst_index: inst_index as u32,
                    });
                }
                state = 0;
            } else if writes_memory_outside_frame(code, inst) {
                state |= HAS_WRITTEN;
            }
            inst_index += 1;
        }
        if state == 0 {
            continue;
        }
        for successor in code.block(block).successor_blocks() {
            reach(&mut at_head, &mut worklist, successor, state);
        }
    }
    None
}

pub fn find_frame_state_violation(code: &Code) -> Option<FrameStateViolation> {
    let states = FrameStates::new(code);
    if states.violation().is_some() {
        return *states.violation();
    }

    let saved_callee_saves = saved_callee_save_bits(code);
    for block in code.blocks() {
        let mut state = states.at_head(code, block);
        if state == FrameState::Unreachable {
            continue;
        }
        for (inst_index, inst) in code.block(block).insts.iter().enumerate() {
            if state == FrameState::NotSetUp {
                let needs = frame_needs_of(inst, saved_callee_saves);
                if needs.needs_frame || needs.addresses_incoming_arguments {
                    return Some(FrameStateViolation {
                        kind: FrameStateViolationKind::NeedsFrame,
                        block,
                        inst_index: inst_index as u32,
                    });
                }
            }
            state = state_after_inst(inst, state);
        }
    }
    find_write_ahead_of_frame(code)
}
