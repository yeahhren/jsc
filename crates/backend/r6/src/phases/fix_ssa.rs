// Ported from JavaScriptCore b3/B3FixSSA.cpp, B3SSACalculator.h, B3VariableLiveness.h and dfg/DFGSSACalculator.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::phases::break_critical_edges;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::value::{BlockId, Value, ValueData, ValueId, VariableId};
use overture_air::fx::{HashMap, HashSet};

fn fix_ssa_locally(proc: &mut Procedure, values_to_delete: &mut HashSet<ValueId>) -> bool {
    let mut live_variables: HashSet<VariableId> = HashSet::default();
    let mut sets: Vec<ValueId> = Vec::new();
    for block in proc.block_ids() {
        let mut mapping: HashMap<VariableId, ValueId> = HashMap::default();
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

fn fix_ssa_globally(proc: &mut Procedure) {
    let dominators = proc.dominators();
    let n = proc.num_block_slots();
    let mut upward_exposed: HashMap<VariableId, Vec<BlockId>> = HashMap::default();
    for &block in proc.block_order() {
        let mut defined_here: HashSet<VariableId> = HashSet::default();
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
                    defined_here.insert(proc.value(v).variable());
                }
                _ => {}
            }
        }
    }
    let mut live = vec![false; n];
    let mut defined = vec![false; n];
    let mut touched: Vec<usize> = Vec::new();
    let mut live_worklist: Vec<BlockId> = Vec::new();
    let variables: Vec<VariableId> = proc.variables().map(|v| VariableId(v.index)).collect();

    let mut def_blocks: HashMap<VariableId, Vec<BlockId>> = HashMap::default();
    for block in proc.block_ids() {
        for &v in &proc.block(block).values {
            if proc.opcode(v) == Set {
                let var = proc.value(v).variable();
                let list = def_blocks.entry(var).or_default();
                if !list.contains(&block) {
                    list.push(block);
                }
            }
        }
    }

    let mut phis_for_block: HashMap<BlockId, Vec<(VariableId, ValueId)>> = HashMap::default();
    for &var in &variables {
        let Some(exposed) = upward_exposed.get(&var) else {
            continue;
        };
        let ty = proc.variable(var).ty;
        let defs: &[BlockId] = def_blocks.get(&var).map_or(&[], |d| d.as_slice());
        for d in defs {
            defined[d.index()] = true;
        }
        for &b in exposed {
            if !live[b.index()] {
                live[b.index()] = true;
                touched.push(b.index());
                live_worklist.push(b);
            }
        }
        while let Some(b) = live_worklist.pop() {
            for &p in &proc.block(b).predecessors {
                if live[p.index()] || defined[p.index()] {
                    continue;
                }
                live[p.index()] = true;
                touched.push(p.index());
                live_worklist.push(p);
            }
        }
        let mut worklist: Vec<BlockId> = def_blocks.get(&var).cloned().unwrap_or_default();
        let mut has_phi: HashSet<BlockId> = HashSet::default();
        while let Some(block) = worklist.pop() {
            for frontier in dominators.dominance_frontier_of(block) {
                if has_phi.contains(&frontier) {
                    continue;
                }
                if !live[frontier.index()] {
                    continue;
                }
                has_phi.insert(frontier);
                let origin = proc.value(proc.block(frontier).at(0)).origin;
                let phi = proc.add_phi(ty, origin);
                phis_for_block.entry(frontier).or_default().push((var, phi));
                worklist.push(frontier);
            }
        }
        for i in touched.drain(..) {
            live[i] = false;
        }
        for d in defs {
            defined[d.index()] = false;
        }
    }
    for list in phis_for_block.values_mut() {
        list.sort_by_key(|(var, _)| *var);
    }

    let var_slots = variables.iter().map(|v| v.0 as usize + 1).max().unwrap_or(0);
    let mut current: Vec<Option<ValueId>> = vec![None; var_slots];
    let mut children: HashMap<BlockId, Vec<BlockId>> = HashMap::default();
    let order = proc.blocks_in_pre_order();
    for &block in &order {
        if let Some(parent) = dominators.idom(block) {
            children.entry(parent).or_default().push(block);
        }
    }
    let mut undo: Vec<(usize, Option<ValueId>)> = Vec::new();
    let mut stack: Vec<(BlockId, bool, usize)> = vec![(proc.root(), false, 0)];
    let mut insertion_set = InsertionSet::new();
    while let Some((block, leaving, mark)) = stack.pop() {
        if leaving {
            while undo.len() > mark {
                let (slot, old) = undo.pop().unwrap();
                current[slot] = old;
            }
            continue;
        }
        let mark = undo.len();
        let mut assign = |current: &mut Vec<Option<ValueId>>, undo: &mut Vec<(usize, Option<ValueId>)>, var: VariableId, value: ValueId| {
            let slot = var.0 as usize;
            undo.push((slot, current[slot]));
            current[slot] = Some(value);
        };
        if let Some(list) = phis_for_block.get(&block) {
            for &(var, phi) in list {
                insertion_set.insert_value(0, phi);
                assign(&mut current, &mut undo, var, phi);
            }
        }
        for value_index in 0..proc.block(block).size() {
            let v = proc.block(block).at(value_index);
            proc.perform_substitution(v);
            match proc.opcode(v) {
                Get => {
                    let var = proc.value(v).variable();
                    let replacement = match current[var.0 as usize] {
                        Some(r) => r,
                        None => insertion_set.insert_bottom_like(proc, value_index, v),
                    };
                    let replacement = proc.fold_identity(replacement);
                    proc.replace_with_identity(v, replacement);
                }
                Set => {
                    let var = proc.value(v).variable();
                    let child = proc.child(v, 0);
                    assign(&mut current, &mut undo, var, child);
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
                let mapped = match current[var.0 as usize] {
                    Some(m) => m,
                    None => insertion_set.insert_bottom_like(proc, upsilon_insertion_point, phi),
                };
                let upsilon = proc.add_upsilon(upsilon_origin, mapped, Some(phi));
                insertion_set.insert_value(upsilon_insertion_point, upsilon);
            }
        }
        insertion_set.execute(proc, block);
        stack.push((block, true, mark));
        if let Some(kids) = children.get(&block) {
            for &child in kids.iter().rev() {
                stack.push((child, false, 0));
            }
        }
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
    let mut map: HashMap<ValueId, VariableId> = HashMap::default();
    let mut phi_map: HashMap<ValueId, VariableId> = HashMap::default();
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
    let mut values_to_delete: HashSet<ValueId> = HashSet::default();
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
