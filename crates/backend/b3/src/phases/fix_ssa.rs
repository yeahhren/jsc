// Ported from JavaScriptCore b3/B3FixSSA.cpp, B3SSACalculator.h, B3VariableLiveness.h and dfg/DFGSSACalculator.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::phases::break_critical_edges;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::value::{BlockId, Value, ValueData, ValueId, VariableId};
use std::collections::{HashMap, HashSet};

fn fix_ssa_locally(proc: &mut Procedure, values_to_delete: &mut HashSet<ValueId>) -> bool {
    let mut live_variables: HashSet<VariableId> = HashSet::new();
    let mut sets: Vec<ValueId> = Vec::new();
    for block in proc.block_ids() {
        let mut mapping: HashMap<VariableId, ValueId> = HashMap::new();
        for v in proc.block(block).values.clone() {
            match proc.opcode(v) {
                Get => {
                    let variable = proc.value(v).variable();
                    if let Some(&replacement) = mapping.get(&variable) {
                        proc.replace_with_identity(v, replacement);
                        values_to_delete.insert(v);
                    } else {
                        live_variables.insert(variable);
                    }
                }
                Set => {
                    let variable = proc.value(v).variable();
                    let folded = proc.fold_identity(proc.child(v, 0));
                    mapping.insert(variable, folded);
                    sets.push(v);
                }
                _ => {}
            }
        }
    }
    for set in sets {
        if !live_variables.contains(&proc.value(set).variable()) {
            proc.replace_with_nop(set);
        }
    }
    if live_variables.is_empty() {
        proc.delete_all_variables();
        return true;
    }
    let all: Vec<u32> = proc.variables().map(|v| v.index).collect();
    for index in all {
        if !live_variables.contains(&VariableId(index)) {
            proc.delete_variable(VariableId(index));
        }
    }
    false
}

struct VariableLiveness {
    live_at_head: HashMap<VariableId, Vec<bool>>,
}

impl VariableLiveness {
    fn compute(proc: &Procedure) -> VariableLiveness {
        let n = proc.num_block_slots();
        let mut upward_exposed: HashMap<VariableId, Vec<BlockId>> = HashMap::new();
        let mut defines: HashMap<VariableId, Vec<bool>> = HashMap::new();
        for &block in proc.block_order() {
            let mut defined_here: HashSet<VariableId> = HashSet::new();
            for &v in &proc.block(block).values {
                match proc.opcode(v) {
                    Get => {
                        let var = proc.value(v).variable();
                        if !defined_here.contains(&var) {
                            let list = upward_exposed.entry(var).or_default();
                            if list.last() != Some(&block) {
                                list.push(block);
                            }
                        }
                    }
                    Set => {
                        let var = proc.value(v).variable();
                        defined_here.insert(var);
                        defines.entry(var).or_insert_with(|| vec![false; n])[block.index()] = true;
                    }
                    _ => {}
                }
            }
        }
        let mut live_at_head = HashMap::new();
        for (var, blocks) in upward_exposed {
            let defs = defines.get(&var);
            let mut live = vec![false; n];
            let mut worklist = blocks.clone();
            for b in &blocks {
                live[b.index()] = true;
            }
            while let Some(b) = worklist.pop() {
                for &p in &proc.block(b).predecessors {
                    if live[p.index()] || defs.map_or(false, |d| d[p.index()]) {
                        continue;
                    }
                    live[p.index()] = true;
                    worklist.push(p);
                }
            }
            live_at_head.insert(var, live);
        }
        VariableLiveness { live_at_head }
    }
    fn is_live_at_head(&self, var: VariableId, block: BlockId) -> bool {
        self.live_at_head.get(&var).map_or(false, |l| l[block.index()])
    }
}

fn fix_ssa_globally(proc: &mut Procedure) {
    let liveness = VariableLiveness::compute(proc);
    let dominators = proc.dominators();
    let variables: Vec<VariableId> = proc.variables().map(|v| VariableId(v.index)).collect();

    let mut def_at_tail: HashMap<(VariableId, BlockId), ValueId> = HashMap::new();
    let mut def_blocks: HashMap<VariableId, Vec<BlockId>> = HashMap::new();
    for block in proc.block_ids() {
        for &v in &proc.block(block).values {
            if proc.opcode(v) == Set {
                let var = proc.value(v).variable();
                def_at_tail.insert((var, block), proc.child(v, 0));
                let list = def_blocks.entry(var).or_default();
                if !list.contains(&block) {
                    list.push(block);
                }
            }
        }
    }

    let mut phis_for_block: HashMap<BlockId, Vec<(VariableId, ValueId)>> = HashMap::new();
    for &var in &variables {
        let ty = proc.variable(var).ty;
        let mut worklist: Vec<BlockId> = def_blocks.get(&var).cloned().unwrap_or_default();
        let mut has_phi: HashSet<BlockId> = HashSet::new();
        while let Some(block) = worklist.pop() {
            for frontier in dominators.dominance_frontier_of(block) {
                if has_phi.contains(&frontier) {
                    continue;
                }
                if !liveness.is_live_at_head(var, frontier) {
                    continue;
                }
                has_phi.insert(frontier);
                let origin = proc.value(proc.block(frontier).at(0)).origin;
                let phi = proc.add_phi(ty, origin);
                phis_for_block.entry(frontier).or_default().push((var, phi));
                worklist.push(frontier);
            }
        }
    }
    for list in phis_for_block.values_mut() {
        list.sort_by_key(|(var, _)| *var);
    }

    let reaching_def_at_tail = |mut block: Option<BlockId>, var: VariableId| -> Option<ValueId> {
        while let Some(b) = block {
            if let Some(&def) = def_at_tail.get(&(var, b)) {
                return Some(def);
            }
            if let Some(list) = phis_for_block.get(&b) {
                if let Some(&(_, phi)) = list.iter().find(|(v, _)| *v == var) {
                    return Some(phi);
                }
            }
            block = dominators.idom(b);
        }
        None
    };

    let mut insertion_set = InsertionSet::new();
    for block in proc.blocks_in_pre_order() {
        let mut mapping: HashMap<VariableId, ValueId> = HashMap::new();
        for &var in &variables {
            if let Some(def) = reaching_def_at_tail(dominators.idom(block), var) {
                mapping.insert(var, def);
            }
        }
        if let Some(list) = phis_for_block.get(&block) {
            for &(var, phi) in list {
                insertion_set.insert_value(0, phi);
                mapping.insert(var, phi);
            }
        }
        for value_index in 0..proc.block(block).size() {
            let v = proc.block(block).at(value_index);
            proc.perform_substitution(v);
            match proc.opcode(v) {
                Get => {
                    let var = proc.value(v).variable();
                    let replacement = match mapping.get(&var) {
                        Some(&r) => r,
                        None => insertion_set.insert_bottom_like(proc, value_index, v),
                    };
                    let replacement = proc.fold_identity(replacement);
                    proc.replace_with_identity(v, replacement);
                }
                Set => {
                    let var = proc.value(v).variable();
                    mapping.insert(var, proc.child(v, 0));
                    proc.replace_with_nop(v);
                }
                _ => {}
            }
        }
        let upsilon_insertion_point = proc.block(block).size() - 1;
        let upsilon_origin = proc.value(proc.block(block).last()).origin;
        for successor in proc.successor_blocks(block) {
            let phis = match phis_for_block.get(&successor) {
                Some(list) => list.clone(),
                None => continue,
            };
            for (var, phi) in phis {
                let mapped = match mapping.get(&var) {
                    Some(&m) => m,
                    None => insertion_set.insert_bottom_like(proc, upsilon_insertion_point, phi),
                };
                let upsilon = proc.add_upsilon(upsilon_origin, mapped, Some(phi));
                insertion_set.insert_value(upsilon_insertion_point, upsilon);
            }
        }
        insertion_set.execute(proc, block);
    }
    for v in proc.value_ids() {
        proc.perform_substitution(v);
    }
}

pub fn add_variable_for_demoted_value(proc: &mut Procedure, value: ValueId) -> VariableId {
    let ty = proc.ty(value);
    assert!(ty != Type::Void);
    proc.add_variable(ty)
}

pub fn demote_values(proc: &mut Procedure, values: &HashSet<ValueId>) {
    let mut map: HashMap<ValueId, VariableId> = HashMap::new();
    let mut phi_map: HashMap<ValueId, VariableId> = HashMap::new();
    let mut ordered: Vec<ValueId> = values.iter().copied().collect();
    ordered.sort();
    for &v in &ordered {
        let var = add_variable_for_demoted_value(proc, v);
        map.insert(v, var);
        if proc.opcode(v) == Phi {
            let phi_var = add_variable_for_demoted_value(proc, v);
            phi_map.insert(v, phi_var);
        }
    }
    let mut insertion_set = InsertionSet::new();
    for block in proc.block_ids() {
        if proc.block(block).num_predecessors() > 0 {
            let pred = proc.block(block).predecessor(0);
            let value = proc.block(pred).last();
            if let Some(&var) = map.get(&value) {
                if proc.block(pred).successor_block(0) == block {
                    assert_eq!(proc.block(block).num_predecessors(), 1);
                    let origin = proc.value(value).origin;
                    let set = proc.add_set(origin, var, value);
                    insertion_set.insert_value(0, set);
                }
            }
        }
        for value_index in 0..proc.block(block).size() {
            let v = proc.block(block).at(value_index);
            let origin = proc.value(v).origin;
            if proc.opcode(v) == Phi {
                if let Some(&var) = phi_map.get(&v) {
                    let get = proc.add_get(origin, var);
                    insertion_set.insert_value(value_index, get);
                    proc.replace_with_identity(v, get);
                }
            } else {
                for ci in 0..proc.value(v).num_children() {
                    let child = proc.child(v, ci);
                    if let Some(&var) = map.get(&child) {
                        let get = proc.add_get(origin, var);
                        insertion_set.insert_value(value_index, get);
                        proc.value_mut(v).set_child(ci, get);
                    }
                }
                if proc.opcode(v) == Upsilon {
                    let phi = proc.value(v).phi().unwrap();
                    if let Some(&var) = phi_map.get(&phi) {
                        let child = proc.child(v, 0);
                        let set = proc.add_set(origin, var, child);
                        insertion_set.insert_value(value_index, set);
                        proc.replace_with_nop(v);
                    }
                }
            }
            if let Some(&var) = map.get(&v) {
                if value_index + 1 < proc.block(block).size() {
                    let set = proc.add_set(origin, var, v);
                    insertion_set.insert_value(value_index + 1, set);
                }
            }
        }
        insertion_set.execute(proc, block);
    }
}

pub fn fix_ssa(proc: &mut Procedure) -> bool {
    proc.set_last_phase_name("fixSSA");
    if proc.variables().next().is_none() {
        return false;
    }
    let mut values_to_delete: HashSet<ValueId> = HashSet::new();
    if fix_ssa_locally(proc, &mut values_to_delete) {
        for v in proc.value_ids() {
            proc.perform_substitution(v);
        }
        for block in proc.block_ids() {
            let values = std::mem::take(&mut proc.block_mut(block).values);
            let mut kept = Vec::with_capacity(values.len());
            for v in values {
                if values_to_delete.remove(&v) {
                    proc.delete_value(v);
                } else {
                    kept.push(v);
                }
            }
            proc.block_mut(block).values = kept;
        }
        return false;
    }
    break_critical_edges(proc);
    fix_ssa_globally(proc);
    proc.delete_all_variables();
    true
}

pub fn is_variable_value(value: &Value) -> bool {
    matches!(value.data, ValueData::Variable(_))
}
