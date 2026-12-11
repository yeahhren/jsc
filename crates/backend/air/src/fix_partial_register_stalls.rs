// Ported from JavaScriptCore b3/air/AirFixPartialRegisterStalls.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_any_def, is_any_use, Arg};
use crate::basic_block::BlockId;
use crate::code::Code;
use crate::insertion_set::InsertionSet;
use crate::inst::Inst;
use crate::opcode::Opcode;
use crate::reg::{Reg, RegisterSet, IGNORE_VECTORS, NUMBER_OF_FPRS};
use crate::tmp::Tmp;
use crate::width::Width;
use std::collections::HashSet;

fn has_partial_xmm_reg_update(inst: &Inst) -> bool {
    use Opcode::*;
    matches!(
        inst.kind.opcode,
        ConvertDoubleToFloat
            | ConvertFloatToDouble
            | ConvertInt32ToDouble
            | ConvertInt64ToDouble
            | ConvertInt32ToFloat
            | ConvertInt64ToFloat
            | SqrtDouble
            | SqrtFloat
            | CeilDouble
            | CeilFloat
            | FloorDouble
            | FloorFloat
            | TruncDouble
            | TruncFloat
    )
}

fn is_dependency_breaking(inst: &Inst) -> bool {
    match inst.kind.opcode {
        Opcode::MoveFloat | Opcode::MoveDouble | Opcode::MoveVector => inst.args[0].is_fp_imm_zero(),
        _ => false,
    }
}

const MINIMUM_SAFE_DISTANCE: u32 = 16;

#[derive(Clone, Copy)]
struct FPDefDistance {
    distance: [u8; NUMBER_OF_FPRS as usize],
}

impl Default for FPDefDistance {
    fn default() -> Self {
        FPDefDistance { distance: [255; NUMBER_OF_FPRS as usize] }
    }
}

impl FPDefDistance {
    fn reset(&mut self, index: usize) {
        self.distance[index] = 255;
    }

    fn add(&mut self, index: usize, d: u32) {
        if d < self.distance[index] as u32 {
            self.distance[index] = d as u8;
        }
    }

    fn has_no_information(&self) -> bool {
        self.distance.iter().all(|&d| d == 255)
    }

    fn update_from_predecessor(&mut self, pred: &FPDefDistance, constant_offset: u32) -> bool {
        if pred.has_no_information() {
            return false;
        }
        let mut changed = false;
        for i in 0..self.distance.len() {
            let d = pred.distance[i] as u32 + constant_offset;
            if d < MINIMUM_SAFE_DISTANCE && d < self.distance[i] as u32 {
                self.distance[i] = d as u8;
                changed = true;
            }
        }
        changed
    }
}

fn update_distances(inst: &Inst, local: &mut FPDefDistance, distance_to_block_end: &mut u32) {
    *distance_to_block_end -= 1;
    if is_dependency_breaking(inst) {
        local.reset(inst.args[1].tmp().fpr().0 as usize);
        return;
    }
    let d = *distance_to_block_end;
    inst.for_each_tmp_ref(|tmp, role, _, _| {
        debug_assert!(tmp.is_reg(), "This phase must be run after register allocation.");
        if tmp.is_fpr() && is_any_def(role) {
            local.add(tmp.fpr().0 as usize, d);
        }
    });
}

pub fn fix_partial_register_stalls(code: &mut Code) {
    if !cfg!(target_arch = "x86_64") {
        return;
    }
    code.set_last_phase_name("fixPartialRegisterStalls");
    let blocks = code.blocks();
    let candidates: Vec<BlockId> =
        blocks.iter().copied().filter(|&b| code.block(b).insts.iter().any(has_partial_xmm_reg_update)).collect();
    if candidates.is_empty() {
        return;
    }
    let mut last_def_distance = vec![FPDefDistance::default(); code.size()];
    let mut dirty: HashSet<usize> = HashSet::new();
    for &b in &blocks {
        let block = code.block(b);
        let mut local = FPDefDistance::default();
        let mut distance_to_block_end = block.size() as u32;
        for inst in &block.insts {
            update_distances(inst, &mut local, &mut distance_to_block_end);
        }
        for s in block.successor_blocks() {
            let si = code.block(s).index() as usize;
            if last_def_distance[si].update_from_predecessor(&local, 0) {
                dirty.insert(si);
            }
        }
    }
    loop {
        let mut changed = false;
        for &b in &blocks {
            let bi = code.block(b).index() as usize;
            if !dirty.remove(&bi) {
                continue;
            }
            let block = code.block(b);
            if block.size() as u32 >= MINIMUM_SAFE_DISTANCE {
                continue;
            }
            let block_distance = last_def_distance[bi];
            for s in block.successor_blocks() {
                let si = code.block(s).index() as usize;
                if last_def_distance[si].update_from_predecessor(&block_distance, block.size() as u32) {
                    dirty.insert(si);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut insertion_set = InsertionSet::new();
    for b in candidates {
        let bi = code.block(b).index() as usize;
        let mut distance_to_block_end = code.block(b).size() as u32;
        let mut local = last_def_distance[bi];
        for i in 0..code.block(b).size() {
            let inst = code.block(b).at(i);
            if has_partial_xmm_reg_update(inst) {
                let mut defs = RegisterSet::default();
                let mut uses = RegisterSet::default();
                inst.for_each_tmp_ref(|tmp, role, _, width| {
                    if tmp.is_fpr() && width <= Width::W64 {
                        if is_any_def(role) {
                            defs.add(tmp.reg(), IGNORE_VECTORS);
                        }
                        if is_any_use(role) {
                            uses.add(tmp.reg(), IGNORE_VECTORS);
                        }
                    }
                });
                defs.exclude(&uses);
                defs.for_each(|reg: Reg| {
                    if (local.distance[reg.fpr().0 as usize] as u32) < MINIMUM_SAFE_DISTANCE {
                        insertion_set.insert(i, Inst::new(Opcode::MoveDouble, inst.origin, &[Arg::fp_imm64(0), Tmp::from(reg).into()]));
                    }
                });
            }
            update_distances(inst, &mut local, &mut distance_to_block_end);
        }
        insertion_set.execute(code, b);
    }
}
