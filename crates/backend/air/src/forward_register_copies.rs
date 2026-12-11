// Ported from JavaScriptCore b3/air/AirForwardRegisterCopies.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_any_def, is_any_use, is_early_def, is_zdef, Role};
use crate::basic_block::BlockId;
use crate::cfg::{append_nodes_in_order, BitVector, GraphOrder};
use crate::code::Code;
use crate::inst::Inst;
use crate::opcode::{is_return, may_zero_extend_word, Opcode};
use crate::procedure::ValueRepKind;
use crate::reg::{Reg, NUMBER_OF_FPRS, NUMBER_OF_GPRS, STACK_POINTER_REGISTER};
use crate::tmp::Tmp;
use crate::width::{Width, GP};

const NUMBER_OF_REGISTERS: usize = NUMBER_OF_GPRS as usize + NUMBER_OF_FPRS as usize;
const _: () = assert!(NUMBER_OF_REGISTERS <= 64);

fn bit(reg: Reg) -> u64 {
    1u64 << reg.index()
}

#[derive(Clone, Copy)]
struct Copies {
    source_of: [u8; NUMBER_OF_REGISTERS],
    inlined_copies: u64,
    sources: u64,
    zero_extended: u64,
}

impl Default for Copies {
    fn default() -> Self {
        Copies { source_of: [0; NUMBER_OF_REGISTERS], inlined_copies: 0, sources: 0, zero_extended: 0 }
    }
}

impl Copies {
    fn source_of(&self, reg: Reg) -> Reg {
        let source = self.source_of[reg.index() as usize];
        if source != 0 {
            Reg::from_index(source as u32 - 1)
        } else {
            Reg::default()
        }
    }

    fn add(&mut self, copy: Reg, source: Reg) {
        self.source_of[copy.index() as usize] = source.index() as u8 + 1;
        self.inlined_copies |= bit(copy);
        self.sources |= bit(source);
    }

    fn forget(&mut self, changed: u64) {
        self.zero_extended &= !changed;
        let mut copies = self.inlined_copies & changed;
        while copies != 0 {
            self.source_of[copies.trailing_zeros() as usize] = 0;
            copies &= copies - 1;
        }
        self.inlined_copies &= !changed;
        if self.sources & changed == 0 {
            return;
        }
        self.sources = 0;
        let mut copies = self.inlined_copies;
        while copies != 0 {
            let copy = copies.trailing_zeros() as usize;
            let source = 1u64 << (self.source_of[copy] - 1);
            if source & changed != 0 {
                self.source_of[copy] = 0;
                self.inlined_copies &= !(1u64 << copy);
            } else {
                self.sources |= source;
            }
            copies &= copies - 1;
        }
    }

    fn meet(&mut self, other: &Copies) {
        self.zero_extended &= other.zero_extended;
        let mut sources = 0u64;
        let mut copies = self.inlined_copies;
        while copies != 0 {
            let copy = copies.trailing_zeros() as usize;
            if self.source_of[copy] != other.source_of[copy] {
                self.source_of[copy] = 0;
                self.inlined_copies &= !(1u64 << copy);
            } else {
                sources |= 1u64 << (self.source_of[copy] - 1);
            }
            copies &= copies - 1;
        }
        self.sources = sources;
    }

    fn is_zero_extended(&self, reg: Reg) -> bool {
        self.zero_extended & bit(reg) != 0
    }

    fn set_zero_extended(&mut self, registers: u64) {
        self.zero_extended |= registers;
    }

    fn copies(&self) -> u64 {
        self.inlined_copies
    }

    fn named(&self) -> u64 {
        self.inlined_copies | self.sources | self.zero_extended
    }
}

pub fn forward_register_copies(code: &mut Code) {
    let mut post_order: Vec<BlockId> = Vec::new();
    {
        let cfg = code.cfg();
        append_nodes_in_order(&cfg, GraphOrder::PostOrder, &mut post_order);
    }

    let mut at_tail = vec![Copies::default(); code.size()];
    let mut is_done = BitVector::new(code.size());
    let features = code.target_features();
    for &block in post_order.iter().rev() {
        let block_index = code.block(block).index() as usize;
        let mut copies = Copies::default();
        let mut is_first = true;
        for &predecessor in &code.block(block).predecessors {
            let predecessor_index = code.block(predecessor).index() as usize;
            if !is_done.quick_get(predecessor_index) || Some(block) == code.at(0) {
                copies = Copies::default();
                break;
            }
            if is_first {
                copies = at_tail[predecessor_index];
            } else {
                copies.meet(&at_tail[predecessor_index]);
            }
            is_first = false;
        }

        let mut did_remove = false;
        for inst_index in 0..code.block(block).size() {
            let mut inst = code.block(block).at(inst_index).clone();
            let is_between_registers = inst.args.len() == 2 && inst.args[0].is_reg() && inst.args[1].is_reg();
            if is_between_registers
                && (inst.kind.opcode == Opcode::Move
                    || inst.kind.opcode == Opcode::MoveDouble
                    || (inst.kind.opcode == Opcode::Move32 && copies.is_zero_extended(inst.args[0].reg())))
            {
                let mut source = inst.args[0].reg();
                let copy = inst.args[1].reg();
                let is_zero_extended = copies.is_zero_extended(source);
                let original = copies.source_of(source);
                if original.is_set() {
                    source = original;
                }
                if source == copy || copies.source_of(copy) == source {
                    code.block_mut(block).insts[inst_index] = Inst::default();
                    did_remove = true;
                    continue;
                }
                inst.args[0] = Tmp::from(source).into();
                copies.forget(bit(copy));
                if source != Reg::from(STACK_POINTER_REGISTER) {
                    copies.add(copy, source);
                }
                if is_zero_extended {
                    copies.set_zero_extended(bit(copy));
                }
                code.block_mut(block).insts[inst_index] = inst;
                continue;
            }

            let is_patch = inst.kind.opcode == Opcode::Patch;
            if !is_patch && !may_zero_extend_word(inst.kind.opcode) {
                let mut named = 0u64;
                inst.for_each_tmp_fast_ref(|tmp| named |= bit(tmp.reg()));
                if named & copies.named() == 0 {
                    continue;
                }
            }

            let mut uses = 0u64;
            let mut defined_early = 0u64;
            let mut defined = 0u64;
            let mut zero_extended = 0u64;
            inst.for_each_tmp_ref(|tmp, role, bank, width| {
                if is_any_use(role) {
                    uses |= bit(tmp.reg());
                }
                if is_early_def(role) {
                    defined_early |= bit(tmp.reg());
                }
                if is_any_def(role) {
                    defined |= bit(tmp.reg());
                    if is_zdef(role) && bank == GP && width <= Width::W32 {
                        zero_extended |= bit(tmp.reg());
                    }
                }
            });

            if is_patch {
                zero_extended = 0;
                inst.extra_early_clobbered_regs().for_each(|reg| {
                    defined |= bit(reg);
                    defined_early |= bit(reg);
                });
                inst.extra_clobbered_regs().for_each(|reg| defined |= bit(reg));

                let mut kept = 0u64;
                let mut fixed = 0u64;
                let is_lowered_from_origin = inst.origin.0 != 0 && !inst.clobbers_at_block_entry();
                if is_lowered_from_origin && code.proc().is_patchpoint(inst.origin) {
                    let patchpoint = inst.origin;
                    let first = 1 + code.proc().result_count(code.proc().value_type(patchpoint));
                    for child in 0..code.proc().num_children(patchpoint) {
                        let arg = inst.args[first + child];
                        if !arg.is_reg() {
                            continue;
                        }
                        match code.proc().constrained_child_rep_kind(patchpoint, child) {
                            ValueRepKind::SomeRegister | ValueRepKind::WarmAny | ValueRepKind::ColdAny => {
                                kept |= bit(arg.reg());
                                let source = copies.source_of(arg.reg());
                                if source.is_set() && defined_early & bit(source) == 0 {
                                    inst.args[first + child] = Tmp::from(source).into();
                                }
                                kept |= bit(inst.args[first + child].reg());
                            }
                            ValueRepKind::SomeLateRegister | ValueRepKind::LateColdAny => {
                                kept |= bit(arg.reg());
                            }
                            _ => {
                                fixed |= bit(arg.reg());
                            }
                        }
                    }
                }
                defined |= uses & !(kept & !fixed);
            } else if uses & copies.copies() != 0 && !is_return(inst.kind.opcode) {
                let original = inst.clone();
                let mut did_change = false;
                inst.for_each_tmp(|tmp, role, _, _| {
                    if role != Role::Use && role != Role::ColdUse {
                        return;
                    }
                    let source = copies.source_of(tmp.reg());
                    if !source.is_set() || defined_early & bit(source) != 0 {
                        return;
                    }
                    *tmp = Tmp::from(source);
                    did_change = true;
                });
                if did_change && !inst.is_valid_form(features) {
                    inst = original;
                }
            }

            copies.forget(defined);
            copies.set_zero_extended(zero_extended);
            code.block_mut(block).insts[inst_index] = inst;
        }

        if did_remove {
            code.block_mut(block).insts.retain(|inst| inst.is_set());
        }
        at_tail[block_index] = copies;
        is_done.quick_set(block_index);
    }
}
