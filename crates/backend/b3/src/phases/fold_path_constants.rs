// Ported from JavaScriptCore b3/B3FoldPathConstants.cpp, BSD-2-Clause, Copyright Apple Inc.

use super::reduce_strength::value_returns_bool;
use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::value::{BlockId, ValueId};
use overture_air::fx::HashMap;

#[derive(Clone, Copy, Default, Debug)]
struct Override {
    block: Option<BlockId>,
    has_value: bool,
    is_non_zero: bool,
    value: i64,
    value_node: Option<ValueId>,
}

impl Override {
    fn constant(block: BlockId, value: i64) -> Override {
        Override { block: Some(block), has_value: true, is_non_zero: value != 0, value, value_node: None }
    }
    fn non_zero(block: BlockId) -> Override {
        Override { block: Some(block), is_non_zero: true, ..Override::default() }
    }
    fn is_better_than(&self, other: &Override) -> bool {
        if self.has_value && !other.has_value {
            return true;
        }
        if self.is_non_zero && !other.is_non_zero {
            return true;
        }
        false
    }
}

pub fn fold_path_constants(proc: &mut Procedure) {
    proc.set_last_phase_name("foldPathConstants");
    let mut insertion_set = InsertionSet::new();
    let mut changed = false;
    let mut overrides: HashMap<ValueId, Vec<Override>> = HashMap::default();
    let mut override_order: Vec<ValueId> = Vec::new();
    let dominators = proc.dominators();

    let mut add_override = |proc: &Procedure, from: BlockId, value: ValueId, o: Override| {
        let block = o.block.unwrap();
        if proc.block(block).num_predecessors() != 1 {
            return;
        }
        debug_assert_eq!(proc.block(block).predecessor(0), from);
        let for_value = overrides.entry(value).or_insert_with(|| {
            override_order.push(value);
            Vec::new()
        });
        debug_assert!(for_value.iter().all(|other| other.block != o.block));
        for_value.push(o);
    };

    for block in proc.block_order().to_vec() {
        let branch = proc.block(block).last();
        match proc.opcode(branch) {
            Branch => {
                let (taken, not_taken) = (proc.block(block).successor_block(0), proc.block(block).successor_block(1));
                if taken == not_taken {
                    continue;
                }
                let child = proc.child(branch, 0);
                let o = if value_returns_bool(proc, child) { Override::constant(taken, 1) } else { Override::non_zero(taken) };
                add_override(proc, block, child, o);
                add_override(proc, block, child, Override::constant(not_taken, 0));
            }
            Switch => {
                let child = proc.child(branch, 0);
                let case_values = proc.value(branch).case_values().to_vec();
                let mut target_uses: HashMap<BlockId, u32> = HashMap::default();
                for i in 0..case_values.len() {
                    *target_uses.entry(proc.block(block).successor_block(i)).or_insert(0) += 1;
                }
                *target_uses.entry(proc.block(block).fall_through().block).or_insert(0) += 1;
                for (i, &case_value) in case_values.iter().enumerate() {
                    let target = proc.block(block).successor_block(i);
                    if target_uses[&target] != 1 {
                        continue;
                    }
                    add_override(proc, block, child, Override::constant(target, case_value));
                }
            }
            _ => {}
        }
    }

    for key in &override_order {
        let for_value = overrides.get_mut(key).unwrap();
        for o in for_value.iter_mut() {
            if !o.has_value {
                continue;
            }
            o.value_node = Some(insertion_set.insert_int_constant_like(proc, 0, *key, o.value));
            insertion_set.execute(proc, o.block.unwrap());
        }
    }

    let get_override = |block: BlockId, value: ValueId| -> Override {
        let Some(for_value) = overrides.get(&value) else {
            return Override::default();
        };
        let mut result = Override::default();
        for o in for_value {
            if dominators.dominates(o.block.unwrap(), block) && o.is_better_than(&result) {
                result = *o;
            }
        }
        result
    };

    for block in proc.block_order().to_vec() {
        let mut value_index = 0;
        while value_index < proc.block(block).size() {
            let value = proc.block(block).at(value_index);
            match proc.opcode(value) {
                Branch => {
                    if get_override(block, proc.child(value, 0)).is_non_zero {
                        let taken = proc.block(block).taken();
                        proc.replace_with_jump(block, value, taken);
                        changed = true;
                    }
                }
                Equal | NotEqual => {
                    let result = if proc.opcode(value) == Equal { 0 } else { 1 };
                    if proc.value(proc.child(value, 1)).is_int(0) && get_override(block, proc.child(value, 0)).is_non_zero {
                        let constant = insertion_set.insert_int_constant_like(proc, value_index, value, result);
                        proc.replace_with_identity(value, constant);
                    }
                }
                _ => {}
            }
            for child_index in 0..proc.value(value).num_children() {
                let child = proc.child(value, child_index);
                if let Some(node) = get_override(block, child).value_node {
                    proc.value_mut(value).set_child(child_index, node);
                }
            }
            value_index += 1;
        }
        insertion_set.execute(proc, block);
    }

    if changed {
        proc.reset_reachability();
        proc.invalidate_cfg();
    }
}
