// Ported from JavaScriptCore b3/B3OptimizeAssociativeExpressionTrees.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::value::{BlockId, ValueId};
use overture_air::fx::{HashMap, HashSet};

fn neutral_element(op: Opcode) -> i64 {
    match op {
        Add | BitOr | BitXor => 0,
        Mul => 1,
        BitAnd => -1,
        _ => unreachable!(),
    }
}

fn is_absorbing_element(op: Opcode, constant: i64) -> bool {
    match op {
        Add | BitXor => false,
        Mul | BitAnd => constant == 0,
        BitOr => constant == -1,
        _ => unreachable!(),
    }
}

fn combine_constants(op: Opcode, a: i64, b: i64) -> i64 {
    match op {
        Add => a.wrapping_add(b),
        Mul => a.wrapping_mul(b),
        BitAnd => a & b,
        BitOr => a | b,
        BitXor => a ^ b,
        _ => unreachable!(),
    }
}

fn is_associative(op: Opcode) -> bool {
    matches!(op, Mul | Add | BitAnd | BitOr | BitXor)
}

fn emit_value(proc: &mut Procedure, op: Opcode, value: ValueId, num_seen: u32, insertion_set: &mut InsertionSet, index: usize, results: &mut Vec<ValueId>) {
    match op {
        Add => {
            if num_seen > 1 {
                let origin = proc.value(value).origin;
                let ty = proc.ty(value);
                let constant = insertion_set.insert_int_constant(proc, index, origin, ty, num_seen as i64);
                results.push(insertion_set.insert(proc, index, Mul, origin, &[value, constant]));
            } else {
                results.push(value);
            }
        }
        Mul => {
            for _ in 0..num_seen {
                results.push(value);
            }
        }
        BitAnd | BitOr => results.push(value),
        BitXor => {
            if num_seen % 2 == 1 {
                results.push(value);
            }
        }
        _ => unreachable!(),
    }
}

fn int_constant(proc: &mut Procedure, insertion_set: &mut InsertionSet, index: usize, root: ValueId, constant: i64) -> ValueId {
    let origin = proc.value(root).origin;
    let ty = proc.ty(root);
    let constant = if ty == Type::Int32 { constant as i32 as i64 } else { constant };
    insertion_set.insert_int_constant(proc, index, origin, ty, constant)
}

fn optimize_rooted_tree(proc: &mut Procedure, root: ValueId, insertion_set: &mut InsertionSet, index: usize, use_counts: &[u32]) -> bool {
    let op = proc.opcode(root);
    let (c0, c1) = (proc.child(root, 0), proc.child(root, 1));
    if (proc.opcode(c0) != op || use_counts[c0.0 as usize] > 1) && (proc.opcode(c1) != op || use_counts[c1.0 as usize] > 1) {
        return false;
    }
    let mut leaves: Vec<ValueId> = Vec::new();
    let mut worklist = vec![c0, c1];
    let mut constant = neutral_element(op);
    let mut num_visited = 0u32;
    while let Some(val) = worklist.pop() {
        if proc.opcode(val) == op && use_counts[val.0 as usize] < 2 {
            worklist.push(proc.child(val, 0));
            worklist.push(proc.child(val, 1));
        } else if proc.value(val).has_int() {
            constant = combine_constants(op, constant, proc.value(val).as_int());
            num_visited += 1;
        } else {
            num_visited += 1;
            leaves.push(val);
        }
    }
    if is_absorbing_element(op, constant) {
        let new_root = int_constant(proc, insertion_set, index, root, constant);
        proc.replace_with_identity(root, new_root);
        return true;
    }
    let max_leaves = proc.policy().max_leaves_to_rebalance;
    if leaves.len() > max_leaves {
        let mut remaining = leaves.len();
        if op != Mul {
            let mut sorted = leaves.clone();
            sorted.sort_by_key(|v| v.0);
            remaining = 0;
            let mut begin = 0;
            while begin < sorted.len() {
                let mut end = begin + 1;
                while end < sorted.len() && sorted[end] == sorted[begin] {
                    end += 1;
                }
                if op != BitXor || (end - begin) % 2 == 1 {
                    remaining += 1;
                }
                begin = end;
            }
        }
        if remaining > max_leaves {
            return false;
        }
    }
    let ty = proc.ty(root);
    let mut folded_rotate = false;
    if (op == BitXor || op == BitOr) && (ty == Type::Int32 || ty == Type::Int64) && leaves.len() >= 2 {
        let width: u32 = if ty == Type::Int32 { 32 } else { 64 };
        let shift_info = |proc: &Procedure, leaf: ValueId, opcode: Opcode| -> Option<ValueId> {
            if proc.opcode(leaf) == opcode && proc.value(proc.child(leaf, 1)).has_int32() {
                Some(proc.child(leaf, 0))
            } else {
                None
            }
        };
        let mut shl_indices: HashMap<ValueId, Vec<usize>> = HashMap::default();
        let mut zshr_indices: HashMap<ValueId, Vec<usize>> = HashMap::default();
        let mut shl_bases: Vec<ValueId> = Vec::new();
        for (i, &leaf) in leaves.iter().enumerate() {
            if let Some(base) = shift_info(proc, leaf, Shl) {
                shl_indices.entry(base).or_default().push(i);
                if !shl_bases.contains(&base) {
                    shl_bases.push(base);
                }
            } else if let Some(base) = shift_info(proc, leaf, ZShr) {
                zshr_indices.entry(base).or_default().push(i);
            }
        }
        let mut slots: Vec<Option<ValueId>> = leaves.iter().map(|&v| Some(v)).collect();
        for base in shl_bases {
            let zshrs = match zshr_indices.get_mut(&base) {
                Some(z) => z,
                None => continue,
            };
            for &shl_idx in &shl_indices[&base] {
                let shl = match slots[shl_idx] {
                    Some(s) => s,
                    None => continue,
                };
                let n = (proc.value(proc.child(shl, 1)).as_int32() as u32) & (width - 1);
                if n == 0 {
                    continue;
                }
                let mut k = 0;
                while k < zshrs.len() {
                    let zshr = match slots[zshrs[k]] {
                        Some(z) => z,
                        None => {
                            k += 1;
                            continue;
                        }
                    };
                    let m = (proc.value(proc.child(zshr, 1)).as_int32() as u32) & (width - 1);
                    if n + m != width {
                        k += 1;
                        continue;
                    }
                    let origin = proc.value(root).origin;
                    let amount = insertion_set.insert_int_constant(proc, index, origin, Type::Int32, m as i64);
                    let rotate = insertion_set.insert(proc, index, RotR, origin, &[base, amount]);
                    slots[shl_idx] = Some(rotate);
                    slots[zshrs[k]] = None;
                    zshrs.swap_remove(k);
                    folded_rotate = true;
                    break;
                }
            }
        }
        if folded_rotate {
            leaves = slots.into_iter().flatten().collect();
        }
    }
    if num_visited < 4 && !folded_rotate {
        return false;
    }
    leaves.sort_by_key(|v| v.0);
    let mut opt_leaves: Vec<ValueId> = Vec::new();
    let mut last_value: Option<ValueId> = None;
    let mut num_seen = 0u32;
    for &value in &leaves {
        if last_value == Some(value) {
            num_seen += 1;
        } else {
            if let Some(last) = last_value {
                emit_value(proc, op, last, num_seen, insertion_set, index, &mut opt_leaves);
            }
            last_value = Some(value);
            num_seen = 1;
        }
    }
    if let Some(last) = last_value {
        emit_value(proc, op, last, num_seen, insertion_set, index, &mut opt_leaves);
    }
    let needs_constant = constant != neutral_element(op) || opt_leaves.is_empty();
    let builds_chain = proc.policy().chains_associative_operations;
    if builds_chain && !folded_rotate && opt_leaves.len() + needs_constant as usize == num_visited as usize {
        return false;
    }
    if needs_constant {
        let k = int_constant(proc, insertion_set, index, root, constant);
        opt_leaves.push(k);
    }
    let origin = proc.value(root).origin;
    if builds_chain {
        let mut chain = opt_leaves[0];
        for &leaf in &opt_leaves[1..] {
            chain = insertion_set.insert(proc, index, op, origin, &[chain, leaf]);
        }
        proc.replace_with_identity(root, chain);
        return true;
    }
    let mut leaf_index = 0;
    while leaf_index + 1 < opt_leaves.len() {
        let combined = insertion_set.insert(proc, index, op, origin, &[opt_leaves[leaf_index], opt_leaves[leaf_index + 1]]);
        opt_leaves.push(combined);
        leaf_index += 2;
    }
    debug_assert_eq!(leaf_index, opt_leaves.len() - 1);
    proc.replace_with_identity(root, opt_leaves[leaf_index]);
    true
}

pub fn optimize_associative_expression_trees(proc: &mut Procedure) -> bool {
    proc.set_last_phase_name("optimizeAssociativeExpressionTrees");
    let blocks = proc.block_ids();
    let mut has_tree_of_three = false;
    for &block in &blocks {
        for &value in &proc.block(block).values {
            let op = proc.opcode(value);
            if is_associative(op) {
                has_tree_of_three |= proc.opcode(proc.child(value, 0)) == op || proc.opcode(proc.child(value, 1)) == op;
            }
        }
    }
    if !has_tree_of_three {
        return false;
    }
    proc.reset_value_owners();
    let mut use_counts = vec![0u32; proc.num_value_slots()];
    let mut roots: HashSet<ValueId> = HashSet::default();
    let mut root_owners: HashSet<BlockId> = HashSet::default();
    for &block in &blocks {
        for &value in &proc.block(block).values {
            let value_op = proc.opcode(value);
            for i in 0..proc.value(value).num_children() {
                let child = proc.child(value, i);
                if !proc.ty(child).is_int() {
                    continue;
                }
                let child_op = proc.opcode(child);
                if !is_associative(child_op) {
                    continue;
                }
                use_counts[child.0 as usize] += 1;
                if proc.opcode(proc.child(child, 0)) != child_op && proc.opcode(proc.child(child, 1)) != child_op {
                    continue;
                }
                if child_op != value_op || use_counts[child.0 as usize] > 1 {
                    roots.insert(child);
                    if let Some(owner) = proc.value(child).owner {
                        root_owners.insert(owner);
                    }
                }
            }
        }
    }
    let mut changed = false;
    let mut insertion_set = InsertionSet::new();
    for &block in &blocks {
        if !root_owners.contains(&block) {
            continue;
        }
        let mut index = 0;
        while index < proc.block(block).size() {
            let value = proc.block(block).at(index);
            if roots.contains(&value) {
                changed |= optimize_rooted_tree(proc, value, &mut insertion_set, index, &use_counts);
            }
            index += 1;
        }
        insertion_set.execute(proc, block);
    }
    changed
}
