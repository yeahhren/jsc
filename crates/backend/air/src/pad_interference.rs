// Ported from JavaScriptCore b3/air/AirPadInterference.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::code::Code;
use crate::insertion_set::InsertionSet;
use crate::inst::Inst;
use crate::opcode::Opcode;

pub fn pad_interference(code: &mut Code) {
    let mut insertion_set = InsertionSet::new();
    for b in code.blocks() {
        let block = code.block(b);
        if block.size() < 2 {
            continue;
        }
        let mut prev_has_late_use_or_def = block.at(0).padding_summary().1;
        for inst_index in 1..block.size() {
            let inst = block.at(inst_index);
            let (has_early_def, has_late_use_or_def) = inst.padding_summary();
            if prev_has_late_use_or_def && has_early_def {
                insertion_set.insert(inst_index, Inst::new(Opcode::Padding, inst.origin, &[]));
            }
            prev_has_late_use_or_def = has_late_use_or_def;
        }
        insertion_set.execute(code, b);
    }
}
