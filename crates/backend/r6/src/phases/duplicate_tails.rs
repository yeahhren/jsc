// Ported from JavaScriptCore b3/B3DuplicateTails.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::opcode::*;
use crate::phases::{break_critical_edges, fix_ssa::demote_values};
use crate::procedure::Procedure;
use crate::types::Type;
use crate::value::{BlockId, ValueId};
use overture_air::fx::{HashMap, HashSet};

const MAX_THREADABLE_BLOCK_SIZE: usize = 12;
const MAX_THREADABLE_BLOCK_SUCCESSORS: usize = 4;

pub fn duplicate_tails(proc: &mut Procedure) {
    proc.set_last_phase_name("duplicateTails");
    let max_size = proc.policy().max_tail_duplication_block_size;
    let max_successors = proc.policy().max_tail_duplication_block_successors;

    break_critical_edges(proc);
    proc.reset_value_owners();

    let mut phis_with_constant_inputs: HashSet<ValueId> = HashSet::default();
    let mut phis_with_non_constant_inputs: HashSet<ValueId> = HashSet::default();
    for id in proc.value_ids() {
        if proc.opcode(id) != Upsilon {
            continue;
        }
        let phi = proc.value(id).phi().unwrap();
        if proc.value(proc.child(id, 0)).is_constant() {
            phis_with_constant_inputs.insert(phi);
        } else {
            phis_with_non_constant_inputs.insert(phi);
        }
    }

    let branches_on_constant_phi = |proc: &Procedure, block: BlockId| -> bool {
        let terminal = proc.block(block).last();
        if !matches!(proc.opcode(terminal), Branch | Switch) {
            return false;
        }
        let is_constant_phi = |v: ValueId| {
            proc.opcode(v) == Phi
                && proc.value(v).owner == Some(block)
                && phis_with_constant_inputs.contains(&v)
                && !phis_with_non_constant_inputs.contains(&v)
        };
        let condition = proc.child(terminal, 0);
        if is_constant_phi(condition) {
            return true;
        }
        if proc.value(condition).num_children() != 2 {
            return false;
        }
        let (a, b) = (proc.child(condition, 0), proc.child(condition, 1));
        (is_constant_phi(a) && proc.value(b).is_constant()) || (is_constant_phi(b) && proc.value(a).is_constant())
    };

    let mut candidates: HashSet<BlockId> = HashSet::default();
    for block in proc.block_ids() {
        let threadable = branches_on_constant_phi(proc, block);
        if proc.block(block).size() > if threadable { MAX_THREADABLE_BLOCK_SIZE } else { max_size } {
            continue;
        }
        if proc.block(block).num_successors() > if threadable { MAX_THREADABLE_BLOCK_SUCCESSORS } else { max_successors } {
            continue;
        }
        if proc.ty(proc.block(block).last()) != Type::Void {
            continue;
        }
        let can_copy = proc.block(block).values.iter().all(|&v| !proc.value(v).kind().is_cloning_forbidden());
        if can_copy {
            candidates.insert(block);
        }
    }

    let mut values_to_demote: HashSet<ValueId> = HashSet::default();
    for block in proc.block_ids() {
        for &v in &proc.block(block).values {
            if proc.opcode(v) == Phi && candidates.contains(&block) {
                values_to_demote.insert(v);
            }
            for &child in proc.value(v).children.iter() {
                let owner = proc.value(child).owner.unwrap();
                if owner != block && candidates.contains(&owner) {
                    values_to_demote.insert(child);
                }
            }
        }
    }
    demote_values(proc, &values_to_demote);

    for block in proc.block_ids() {
        if proc.opcode(proc.block(block).last()) != Jump {
            continue;
        }
        let tail = proc.block(block).successor_block(0);
        if !candidates.contains(&tail) || block == tail {
            continue;
        }
        candidates.remove(&block);
        proc.remove_last(block);
        let mut map: HashMap<ValueId, ValueId> = HashMap::default();
        for v in proc.block(tail).values.clone() {
            let clone = proc.clone_value(v);
            for ci in 0..proc.value(clone).num_children() {
                let child = proc.child(clone, ci);
                if let Some(&replacement) = map.get(&child) {
                    proc.value_mut(clone).set_child(ci, replacement);
                }
            }
            if proc.ty(v) != Type::Void {
                map.insert(v, clone);
            }
            proc.append(block, clone);
        }
        let successors = proc.block(tail).successors.clone();
        proc.block_mut(block).successors = successors;
    }
    proc.reset_reachability();
    proc.invalidate_cfg();
}
