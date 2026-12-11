// Ported from JavaScriptCore b3/air/AirReportUsedRegisters.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_early_def, is_late_def};
use crate::code::Code;
use crate::inst::Inst;
use crate::opcode::Opcode;
use crate::pad_interference::pad_interference;
use crate::reg_liveness::RegLiveness;

pub fn report_used_registers(code: &mut Code) -> bool {
    code.set_last_phase_name("reportUsedRegisters");
    pad_interference(code);
    let liveness = RegLiveness::new(code);
    let mut changed = false;
    for b in code.blocks() {
        let mut deletions: Vec<usize> = Vec::new();
        {
            let block = code.block(b);
            let mut local_calc = liveness.local_calc(code, b);
            for inst_index in (0..block.size()).rev() {
                let inst = block.at(inst_index);
                let mut deleted = false;
                if !inst.has_non_arg_effects() {
                    let mut can_delete = true;
                    inst.for_each_arg_ref(|arg, role, _, _| {
                        if is_early_def(role) {
                            can_delete = false;
                            return;
                        }
                        if !is_late_def(role) {
                            return;
                        }
                        if !arg.is_reg() || local_calc.is_live(arg.reg()) {
                            can_delete = false;
                        }
                    });
                    if can_delete {
                        deletions.push(inst_index);
                        deleted = true;
                    }
                }
                if !deleted && inst.kind.opcode == Opcode::Patch {
                    inst.report_used_registers(local_calc.live());
                }
                local_calc.execute(inst_index);
            }
        }
        let size_before = code.block(b).size();
        let block = code.block_mut(b);
        for &i in &deletions {
            block.insts[i] = Inst::default();
        }
        block.insts.retain(|inst| inst.is_set());
        let removed = size_before - block.size();
        if removed != 0 && size_before - removed <= 1 {
            changed = true;
        }
    }
    changed
}
