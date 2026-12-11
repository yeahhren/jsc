// Ported from JavaScriptCore b3/air/AirLogRegisterPressure.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::code::Code;
use crate::reg::RegisterSet;
use crate::reg_liveness::RegLiveness;
use crate::inst::Inst;
use std::fmt::Write;

pub fn log_register_pressure(code: &Code) {
    const TOTAL_COLUMNS: usize = 200;
    const REGISTER_COLUMNS: usize = 100;

    let liveness = RegLiveness::new(code);
    let mut out = String::new();
    for b in code.blocks() {
        let block = code.block(b);
        let mut local_calc = liveness.local_calc(code, b);
        let _ = writeln!(out, "BB#{}: ; frequency = {}", block.index(), block.frequency());
        let mut inst_dumps: Vec<String> = Vec::new();
        for inst_index in (0..block.size()).rev() {
            let inst = block.at(inst_index);
            let prev_inst = if inst_index > 0 { block.get(inst_index - 1) } else { None };
            local_calc.execute(inst_index);
            let mut set = RegisterSet::default();
            set.merge(local_calc.live());
            Inst::for_each_def_with_extra_clobbered_regs(prev_inst, Some(inst), |tmp, _, _, width, _| {
                if tmp.is_reg() {
                    set.add(tmp.reg(), width);
                }
            });
            let mut inst_out = String::new();
            let mut line_out = String::from("   ");
            if set.number_of_set_registers() != 0 {
                set.for_each(|reg| {
                    let text = format!(" {reg:?}");
                    if text.len() + line_out.len() > TOTAL_COLUMNS {
                        inst_out.push_str(&line_out);
                        inst_out.push('\n');
                        line_out = String::from("       ");
                    }
                    line_out.push_str(&text);
                });
                line_out.push(':');
            }
            if line_out.len() > REGISTER_COLUMNS {
                inst_out.push_str(&line_out);
                inst_out.push('\n');
                line_out.clear();
            }
            while line_out.len() < REGISTER_COLUMNS {
                line_out.push(' ');
            }
            let _ = write!(line_out, " {inst:?}");
            inst_out.push_str(&line_out);
            inst_out.push('\n');
            inst_dumps.push(inst_out);
        }
        for dump in inst_dumps.iter().rev() {
            out.push_str(dump);
        }
        let successors: Vec<String> = block.successor_blocks().map(|s| format!("#{}", code.block(s).index())).collect();
        let _ = writeln!(out, "  Successors: {}", successors.join(", "));
    }
    eprint!("{out}");
}
