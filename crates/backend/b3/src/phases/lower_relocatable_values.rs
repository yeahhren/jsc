// Ported from JavaScriptCore b3/B3LowerRelocatableValues.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::procedure::{FailureKind, Procedure};
use crate::types::Type;

pub fn lower_relocatable_values(proc: &mut Procedure) -> bool {
    proc.set_last_phase_name("lowerRelocatableValues");
    let has_relocatables = proc.has_ever_added(Relocatable);
    let checks_callees = proc.policy().addressing.is_position_independent && !proc.policy().addressing.allows_absolute_callees && proc.has_ever_added(CCall);
    if !has_relocatables && !checks_callees {
        return false;
    }
    let lowering = proc.policy().addressing.relocation_lowering.clone();
    let mut changed = false;
    let mut insertion_set = InsertionSet::new();
    if let Some(lowering) = lowering.as_ref().filter(|_| has_relocatables && proc.has_ever_added(CCall)) {
        for block in proc.block_ids() {
            for index in 0..proc.block(block).size() {
                let value = proc.block(block).at(index);
                if proc.opcode(value) != CCall || proc.direct_callee(value).is_some() {
                    continue;
                }
                let callee = proc.fold_identity(proc.child(value, 0));
                if proc.opcode(callee) != Relocatable {
                    continue;
                }
                if let Some(direct) = lowering.direct_callee(proc, callee) {
                    let origin = proc.value(value).origin;
                    let placeholder = insertion_set.insert_int_constant(proc, index, origin, Type::Int64, 0);
                    proc.value_mut(value).set_child(0, placeholder);
                    proc.set_direct_callee(value, direct);
                    changed = true;
                }
            }
            insertion_set.execute(proc, block);
        }
    }
    for block in proc.block_ids() {
        let mut index = 0;
        while index < proc.block(block).size() {
            let value = proc.block(block).at(index);
            if proc.opcode(value) == Relocatable {
                let lowered = lowering.as_ref().and_then(|l| l.lower(proc, &mut insertion_set, index, value));
                match lowered {
                    None => {
                        let origin = proc.value(value).origin;
                        proc.fail(FailureKind::RelocationNotLowered, origin, "");
                    }
                    Some(lowered) => {
                        proc.replace_with_identity(value, lowered);
                        changed = true;
                    }
                }
                index += 1;
                continue;
            }
            if checks_callees && proc.opcode(value) == CCall && proc.direct_callee(value).is_none() {
                let callee = proc.fold_identity(proc.child(value, 0));
                if proc.value(callee).is_constant() {
                    let origin = proc.value(value).origin;
                    proc.fail(FailureKind::AbsoluteAddress, origin, "");
                }
            }
            index += 1;
        }
        insertion_set.execute(proc, block);
    }
    if changed {
        for v in proc.value_ids() {
            proc.perform_substitution(v);
        }
    }
    changed
}
