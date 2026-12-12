// Ported from JavaScriptCore b3/air/AirResequenceMovesBeforePatches.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_any_def, is_any_use, Arg};
use crate::code::Code;
use crate::inst::Inst;
use crate::opcode::Opcode;
use crate::reg::{Reg, RegisterSet, IGNORE_VECTORS};
use crate::tmp::Tmp;

fn is_simple_move(inst: &Inst) -> bool {
    if (inst.kind.opcode != Opcode::Move && inst.kind.opcode != Opcode::MoveDouble) || inst.args.len() != 2 || !inst.args[1].is_reg() {
        return false;
    }
    if inst.args[0].is_reg() {
        return true;
    }
    inst.kind.opcode == Opcode::Move && (inst.args[0].is_some_imm() || inst.args[0].is_zero_reg())
}

#[derive(Clone, Copy)]
struct PendingMove {
    source: Arg,
    destination: Reg,
    original: usize,
}

pub fn resequence_moves_before_patches(code: &mut Code) -> bool {
    let mut changed = false;
    for b in code.blocks() {
        let mut did_change = false;
        let mut end = 0usize;
        while end < code.block(b).size() {
            let block = code.block(b);
            let patch = block.at(end);
            if patch.kind.opcode != Opcode::Patch {
                end += 1;
                continue;
            }
            let leave_frame = if end != 0 && block.at(end - 1).kind.opcode == Opcode::LeaveFrame { Some(end - 1) } else { None };
            let end_of_moves = end - leave_frame.is_some() as usize;
            let mut begin = end_of_moves;
            while begin != 0 && block.at(begin - 1).is_set() && is_simple_move(block.at(begin - 1)) {
                begin -= 1;
            }
            if end_of_moves - begin < 2 {
                end += 1;
                continue;
            }

            let mut pending: Vec<PendingMove> = Vec::new();
            let mut forwards_wide_immediate = false;
            for i in begin..end_of_moves {
                let inst = block.at(i);
                let mut source = inst.args[0];
                if source.is_reg() {
                    if let Some(m) = pending.iter().find(|m| m.destination == source.reg()) {
                        forwards_wide_immediate |= m.source.is_big_imm();
                        source = m.source;
                    }
                }
                let destination = inst.args[1].reg();
                pending.retain(|m| m.destination != destination);
                pending.push(PendingMove { source, destination, original: i });
            }
            if forwards_wide_immediate {
                end += 1;
                continue;
            }

            let mut used = RegisterSet::new();
            let mut overwritten = patch.extra_early_clobbered_regs();
            overwritten.merge(&patch.extra_clobbered_regs());
            patch.for_each_tmp_ref(|tmp, role, _, _| {
                if !tmp.is_reg() {
                    return;
                }
                if is_any_use(role) {
                    used.add(tmp.reg(), IGNORE_VECTORS);
                }
                if is_any_def(role) {
                    overwritten.add(tmp.reg(), IGNORE_VECTORS);
                }
            });
            if let Some(leave_frame) = leave_frame {
                block.at(leave_frame).for_each_tmp_fast_ref(|tmp| {
                    overwritten.add(tmp.reg(), IGNORE_VECTORS);
                    used.remove(tmp.reg());
                });
            }

            pending.retain(|m| {
                if m.source.is_reg() && m.source.reg() == m.destination {
                    return false;
                }
                !(overwritten.contains(m.destination, IGNORE_VECTORS) && !used.contains(m.destination, IGNORE_VECTORS))
            });
            if pending.len() >= end_of_moves - begin {
                end += 1;
                continue;
            }

            let mut ordered: Vec<Inst> = Vec::new();
            while !pending.is_empty() {
                let next = (0..pending.len()).find(|&c| {
                    !(0..pending.len()).any(|o| o != c && pending[o].source.is_reg() && pending[o].source.reg() == pending[c].destination)
                });
                let Some(next) = next else {
                    break;
                };
                let m = pending[next];
                let opcode = if m.destination.is_gpr() { Opcode::Move } else { Opcode::MoveDouble };
                ordered.push(Inst::new(opcode, block.at(m.original).origin, &[m.source, Arg::from(Tmp::from(m.destination))]));
                pending.remove(next);
            }
            if !pending.is_empty() {
                end += 1;
                continue;
            }

            let block = code.block_mut(b);
            for i in begin..end_of_moves {
                block.insts[i] = if i - begin < ordered.len() { ordered[i - begin].clone() } else { Inst::default() };
            }
            did_change = true;
            changed = true;
            end += 1;
        }
        if did_change {
            code.block_mut(b).insts.retain(|inst| inst.is_set());
        }
    }
    changed
}
