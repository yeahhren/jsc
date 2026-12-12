// Ported from JavaScriptCore b3/B3MoveConstants.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::heap::HeapRange;
use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::phases::legalize_memory_offsets::{is_legal_offset_for_width, is_x86};
use crate::procedure::Procedure;
use crate::value::{BlockId, Value, ValueId, ValueKey};
use overture_air::fx::{HashMap, HashSet};

struct ConstantUse {
    block: BlockId,
    user: ValueId,
    child_index: usize,
    user_index: usize,
}

#[derive(Default)]
struct ConstantPlacement {
    block_of: HashMap<ValueId, BlockId>,
    materializations: HashMap<BlockId, Vec<ValueId>>,
    values_by_key: HashMap<ValueKey, Vec<ValueId>>,
}

impl ConstantPlacement {
    fn add(&mut self, proc: &Procedure, value: ValueId, block: BlockId) {
        self.block_of.insert(value, block);
        self.materializations.entry(block).or_default().push(value);
        if let Some(key) = proc.value(value).key() {
            self.values_by_key.entry(key).or_default().push(value);
        }
    }
}

pub fn is_valid_imm_form(value: i64) -> bool {
    if is_x86() {
        return value >= i32::MIN as i64 && value <= i32::MAX as i64;
    }
    (0..4096).contains(&value) || (value & 0xfff == 0 && (0..(4096 << 12)).contains(&value))
}

fn splits(value: &Value) -> bool {
    match value.opcode() {
        ConstDouble | ConstFloat | Const128 => true,
        Const64 => !is_valid_imm_form(value.as_int()),
        _ => false,
    }
}

fn goes_in_table(value: &Value) -> bool {
    match value.opcode() {
        ConstDouble => value.as_double().to_bits() != 0,
        Const128 => value.as_v128() != 0 && value.as_v128() != u128::MAX,
        _ => false,
    }
}

struct MoveConstants<'a> {
    proc: &'a mut Procedure,
    insertion_set: InsertionSet,
}

impl<'a> MoveConstants<'a> {
    fn run(&mut self) {
        let may_have_wide_constants = self.proc.has_ever_added(ConstDouble) || self.proc.has_ever_added(Const128);
        if may_have_wide_constants {
            self.hoist_constants(&|v: &Value| v.opcode() == ConstDouble || v.opcode() == Const128);
            self.lower_materialization_cost_heavy_constants();
        }
        self.hoist_constants(&|v: &Value| matches!(v.opcode(), Const32 | ConstFloat | Const64 | ArgumentReg | Relocatable));
    }

    fn hoist_constants(&mut self, filter: &dyn Fn(&Value) -> bool) {
        let proc = &mut *self.proc;
        let dominators = proc.dominators();
        let mut value_for_constant: HashMap<ValueKey, ValueId> = HashMap::default();
        let mut key_order: Vec<ValueKey> = Vec::new();
        let mut placement = ConstantPlacement::default();
        let mut ordered_uses: Vec<ConstantUse> = Vec::new();
        let mut ordered_locations: Vec<(BlockId, usize)> = Vec::new();

        for block in proc.block_ids() {
            for index in 0..proc.block(block).size() {
                let v = proc.block(block).at(index);
                if filter(proc.value(v)) {
                    ordered_locations.push((block, index));
                }
                for (ci, &c) in proc.value(v).children.iter().enumerate() {
                    if filter(proc.value(c)) {
                        ordered_uses.push(ConstantUse { block, user: v, child_index: ci, user_index: index });
                    }
                }
            }
        }

        let loops = proc.natural_loops();
        let root = proc.block_ids().first().copied();
        let hoist_target = |b: BlockId| -> BlockId {
            let mut cur = b;
            while loops.loop_depth(cur) > 0 {
                match dominators.idom(cur) {
                    Some(d) => cur = d,
                    None => return root.unwrap_or(b),
                }
            }
            cur
        };
        let mut split_owner: HashMap<(ValueKey, BlockId), ValueId> = HashMap::default();
        let mut split_order: Vec<(ValueId, BlockId)> = Vec::new();

        for u in &ordered_uses {
            let child = proc.value(u.user).child(u.child_index);
            let key = proc.value(child).key().expect("constant has a key");
            if splits(proc.value(child)) {
                let target = hoist_target(u.block);
                match split_owner.get(&(key, target)) {
                    Some(&existing) => {
                        proc.value_mut(u.user).set_child(u.child_index, existing);
                        if loops.loop_depth(u.block) == 0 {
                            loop {
                                let owner = proc.value(existing).owner.unwrap();
                                if dominators.dominates(owner, u.block) {
                                    break;
                                }
                                proc.value_mut(existing).owner = dominators.idom(owner);
                            }
                        } else {
                            proc.value_mut(existing).owner = Some(target);
                        }
                    }
                    None => {
                        let v = if value_for_constant.contains_key(&key) {
                            let origin = proc.value(child).origin;
                            let fresh = proc.materialize_key(&key, origin).expect("materializable constant");
                            proc.value_mut(u.user).set_child(u.child_index, fresh);
                            fresh
                        } else {
                            value_for_constant.insert(key, child);
                            child
                        };
                        proc.value_mut(v).owner = Some(if loops.loop_depth(u.block) == 0 { u.block } else { target });
                        split_owner.insert((key, target), v);
                        split_order.push((v, target));
                    }
                }
                continue;
            }
            match value_for_constant.get(&key) {
                None => {
                    value_for_constant.insert(key, child);
                    key_order.push(key);
                    proc.value_mut(child).owner = Some(u.block);
                }
                Some(&existing) => {
                    proc.value_mut(u.user).set_child(u.child_index, existing);
                    loop {
                        let owner = proc.value(existing).owner.unwrap();
                        if dominators.dominates(owner, u.block) {
                            break;
                        }
                        proc.value_mut(existing).owner = dominators.idom(owner);
                    }
                }
            }
        }

        let mut hoisted: Vec<ValueId> = key_order.iter().map(|k| value_for_constant[k]).collect();
        hoisted.extend(split_order.iter().map(|&(v, _)| v));
        for value in hoisted {
            let mut block = proc.value(value).owner;
            while let Some(b) = block {
                let owner = proc.value(value).owner.unwrap();
                if proc.block(b).frequency < proc.block(owner).frequency {
                    proc.value_mut(value).owner = Some(b);
                }
                block = dominators.idom(b);
            }
            let owner = proc.value(value).owner.unwrap();
            placement.add(proc, value, owner);
        }

        let mut placed_values: HashSet<ValueId> = HashSet::default();
        for &(block, index) in &ordered_locations {
            let value = proc.block(block).at(index);
            if placement.block_of.contains_key(&value) {
                let origin = proc.value(value).origin;
                let nop = proc.new_typed_value(Nop, crate::types::Type::Void, origin, &[]);
                proc.value_mut(nop).owner = Some(block);
                proc.block_mut(block).values[index] = nop;
                placed_values.insert(value);
            } else {
                proc.replace_with_nop_ignoring_type(value);
            }
        }

        let mut next_use = 0;
        for block in proc.block_ids() {
            while next_use < ordered_uses.len() && ordered_uses[next_use].block == block {
                let value = ordered_uses[next_use].user;
                let value_index = ordered_uses[next_use].user_index;
                while next_use < ordered_uses.len() && ordered_uses[next_use].user == value {
                    next_use += 1;
                }

                let find_best_constant = |proc: &Procedure, predicate: &dyn Fn(&Procedure, ValueId) -> bool| -> Option<ValueId> {
                    let mut result = None;
                    for dominator in dominators.dominators_of(block) {
                        if let Some(list) = placement.materializations.get(&dominator) {
                            for &candidate in list {
                                if predicate(proc, candidate) {
                                    result = Some(candidate);
                                    break;
                                }
                            }
                        }
                    }
                    result
                };

                let is_memory = proc.value(value).memory().is_some();
                if is_memory {
                    let pointer = proc.value(value).last_child();
                    if proc.value(pointer).has_int_ptr() && filter(proc.value(pointer)) && !proc.value(value).traps() {
                        let m = proc.value(value).memory().unwrap().clone();
                        let p = proc.value(pointer).as_int_ptr() as u64;
                        let desired_offset = |proc: &Procedure, other: ValueId| -> i64 {
                            let c = m.offset as i64 as u64;
                            let q = proc.value(other).as_int_ptr() as u64;
                            c.wrapping_add(p).wrapping_sub(q) as i64
                        };
                        let best = find_best_constant(proc, &|proc: &Procedure, candidate: ValueId| {
                            if !proc.value(candidate).has_int_ptr() {
                                return false;
                            }
                            let offset = desired_offset(proc, candidate);
                            offset >= i32::MIN as i64 && offset <= i32::MAX as i64 && is_legal_offset_for_width(offset, m.access_width)
                        });
                        if let Some(best) = best {
                            let offset = desired_offset(proc, best) as i32;
                            let n = proc.value(value).num_children();
                            proc.value_mut(value).set_child(n - 1, best);
                            proc.value_mut(value).memory_mut().unwrap().offset = offset;
                        }
                    }
                } else if matches!(proc.opcode(value), Add | Sub) {
                    self::try_negated_addend(proc, &mut self.insertion_set, &placement, &value_for_constant, &dominators, filter, block, value, value_index);
                }

                let children: Vec<ValueId> = proc.value(value).children.to_vec();
                for child in children {
                    materialize(proc, &mut self.insertion_set, filter, block, value_index, child);
                }
            }
            if let Some(list) = placement.materializations.get(&block) {
                for &v in list {
                    if proc.value(v).owner.is_none() {
                        continue;
                    }
                    let size = proc.block(block).size();
                    self.insertion_set.insert_value(size - 1, v);
                }
            }
            self.insertion_set.execute(proc, block);
        }
        let _ = placed_values;
    }

    fn lower_materialization_cost_heavy_constants(&mut self) {
        let proc = &mut *self.proc;
        let mut double_size = 0usize;
        let mut v128_size = 0usize;
        let mut const_table: HashMap<ValueKey, usize> = HashMap::default();
        for id in proc.value_ids() {
            let value = proc.value(id);
            if !goes_in_table(value) {
                continue;
            }
            let key = value.key().unwrap();
            if const_table.contains_key(&key) {
                continue;
            }
            match value.opcode() {
                Const128 => {
                    const_table.insert(key, v128_size);
                    v128_size += 1;
                }
                _ => {
                    const_table.insert(key, double_size);
                    double_size += 1;
                }
            }
        }
        if const_table.is_empty() {
            return;
        }
        let get_offset = |opcode: Opcode, index: usize| -> usize {
            match opcode {
                Const128 => 16 * index,
                _ => 16 * v128_size + 8 * index,
            }
        };
        let section = proc.add_data_section(16 * v128_size + 8 * double_size);
        for (key, &index) in &const_table {
            let offset = get_offset(key.opcode(), index);
            let data = proc.data_section_mut(section);
            match key.opcode() {
                Const128 => {
                    data[offset..offset + 8].copy_from_slice(&key.data[0].to_le_bytes());
                    data[offset + 8..offset + 16].copy_from_slice(&key.data[1].to_le_bytes());
                }
                _ => data[offset..offset + 8].copy_from_slice(&key.data[0].to_le_bytes()),
            }
        }

        let mut off_limits: HashSet<ValueId> = HashSet::default();
        for block in proc.block_ids() {
            for value_index in 0..proc.block(block).size() {
                let v = proc.block(block).at(value_index);
                if proc.value(v).stackmap().is_none() {
                    continue;
                }
                for child_index in 0..proc.value(v).num_children() {
                    if !proc.value(v).stackmap().unwrap().rep(child_index).is_any() {
                        continue;
                    }
                    let child = proc.value(v).child(child_index);
                    if !goes_in_table(proc.value(child)) || proc.ty(child).is_vector() {
                        continue;
                    }
                    let key = proc.value(child).key().unwrap();
                    let origin = proc.value(v).origin;
                    let materialized = proc.materialize_key(&key, origin).unwrap();
                    self.insertion_set.insert_value(value_index, materialized);
                    proc.value_mut(v).set_child(child_index, materialized);
                    off_limits.insert(materialized);
                }
            }
            self.insertion_set.execute(proc, block);
        }

        for block in proc.block_ids() {
            for value_index in 0..proc.block(block).size() {
                let v = proc.block(block).at(value_index);
                if !goes_in_table(proc.value(v)) || off_limits.contains(&v) {
                    continue;
                }
                let key = proc.value(v).key().unwrap();
                let offset = get_offset(key.opcode(), const_table[&key]);
                if offset > i32::MAX as usize {
                    continue;
                }
                let (origin, ty) = (proc.value(v).origin, proc.ty(v));
                let table_base = proc.add_data_section_address(origin, section);
                self.insertion_set.insert_value(value_index, table_base);
                let load = proc.add_load(Load, ty, origin, table_base, offset as i32, HeapRange::top());
                self.insertion_set.insert_value(value_index, load);
                proc.replace_with_identity(v, load);
            }
            self.insertion_set.execute(proc, block);
        }
    }
}

fn materialize(proc: &mut Procedure, insertion_set: &mut InsertionSet, filter: &dyn Fn(&Value) -> bool, block: BlockId, value_index: usize, child: ValueId) {
    if !filter(proc.value(child)) {
        return;
    }
    if proc.value(child).owner != Some(block) {
        return;
    }
    insertion_set.insert_value(value_index, child);
    proc.value_mut(child).owner = None;
}

#[allow(clippy::too_many_arguments)]
fn try_negated_addend(
    proc: &mut Procedure,
    insertion_set: &mut InsertionSet,
    placement: &ConstantPlacement,
    value_for_constant: &HashMap<ValueKey, ValueId>,
    dominators: &crate::dominators::Dominators,
    filter: &dyn Fn(&Value) -> bool,
    block: BlockId,
    value: ValueId,
    value_index: usize,
) {
    let addend = proc.value(value).child(1);
    if !proc.value(addend).has_int() || !filter(proc.value(addend)) {
        return;
    }
    let addend_const = proc.value(addend).as_int();
    if is_valid_imm_form(addend_const) {
        return;
    }
    let negated_const = addend_const.wrapping_neg();
    let negated = ValueKey { kind: proc.value(addend).kind(), ty: proc.ty(addend), data: [if proc.ty(addend) == crate::types::Type::Int32 { negated_const as i32 as i64 as u64 } else { negated_const as u64 }, 0, 0] };
    let mut best_addend = value_for_constant.get(&negated).copied();
    if let Some(candidates) = placement.values_by_key.get(&negated) {
        for &candidate in candidates {
            if dominators.dominates(placement.block_of[&candidate], block) {
                best_addend = Some(candidate);
                break;
            }
        }
    }
    let best_addend = match best_addend {
        Some(b) if b != addend && proc.value(b).as_int() == negated_const => b,
        _ => return,
    };
    let (best_block, addend_block) = match (placement.block_of.get(&best_addend), placement.block_of.get(&addend)) {
        (Some(&a), Some(&b)) => (a, b),
        _ => return,
    };
    if !dominators.dominates(best_block, block) {
        return;
    }
    let keeps_addend = if best_block != addend_block {
        dominators.dominates(addend_block, best_block)
    } else {
        let list = &placement.materializations[&best_block];
        list.iter().position(|&v| v == addend) < list.iter().position(|&v| v == best_addend)
    };
    if keeps_addend {
        return;
    }
    let left = proc.value(value).child(0);
    materialize(proc, insertion_set, filter, block, value_index, left);
    materialize(proc, insertion_set, filter, block, value_index, best_addend);
    let op = if proc.opcode(value) == Add { Sub } else { Add };
    let origin = proc.value(value).origin;
    let replacement = insertion_set.insert(proc, value_index, op, origin, &[left, best_addend]);
    proc.replace_with_identity(value, replacement);
}

pub fn move_constants(proc: &mut Procedure) {
    proc.set_last_phase_name("moveConstants");
    let mut phase = MoveConstants { proc, insertion_set: InsertionSet::new() };
    phase.run();
}
