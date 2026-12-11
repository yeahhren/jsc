// Ported from JavaScriptCore b3/B3CanonicalizePrePostIncrements.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::value::{BlockId, ValueId};
use overture_air::fx::{HashMap, HashSet};

fn is_arm64() -> bool {
    cfg!(target_arch = "aarch64")
}

fn is_valid_increment_index_form(offset: i32) -> bool {
    is_arm64() && (-256..=255).contains(&offset)
}

#[derive(Default)]
struct OrderedMap<K: std::hash::Hash + Eq + Copy, V: Default> {
    index: HashMap<K, usize>,
    entries: Vec<(K, V)>,
}

impl<K: std::hash::Hash + Eq + Copy, V: Default> OrderedMap<K, V> {
    fn new() -> Self {
        OrderedMap { index: HashMap::default(), entries: Vec::new() }
    }
    fn entry(&mut self, key: K) -> &mut V {
        let i = *self.index.entry(key).or_insert_with(|| {
            self.entries.push((key, V::default()));
            self.entries.len() - 1
        });
        &mut self.entries[i].1
    }
    fn get(&self, key: &K) -> Option<&V> {
        self.index.get(key).map(|&i| &self.entries[i].1)
    }
    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.index.get(key).copied().map(move |i| &mut self.entries[i].1)
    }
}

pub fn canonicalize_pre_post_increments(proc: &mut Procedure) -> bool {
    if !is_arm64() {
        return false;
    }
    proc.set_last_phase_name("canonicalizePrePostIncrements");
    let mut insertion_set = InsertionSet::new();
    proc.reset_value_owners();
    let dominators = proc.dominators();
    let backwards_dominators = proc.backwards_dominators();

    let mut base_to_memories: HashMap<ValueId, Vec<ValueId>> = HashMap::default();
    let mut post_index_candidates: HashMap<ValueId, Vec<ValueId>> = HashMap::default();
    let mut address_uses: OrderedMap<ValueId, Vec<ValueId>> = OrderedMap::new();
    let mut base_offset_to_addresses: HashMap<(ValueId, i32), Vec<ValueId>> = HashMap::default();
    let mut pre_index_candidates: HashMap<ValueId, Vec<ValueId>> = HashMap::default();
    let mut memory_to_index: HashMap<ValueId, usize> = HashMap::default();
    let mut block_to_pre_post_index_candidates: OrderedMap<BlockId, Vec<ValueId>> = OrderedMap::new();

    for basic_block in proc.blocks_in_pre_order() {
        for index in 0..proc.block(basic_block).size() {
            let value = proc.block(basic_block).at(index);
            match proc.opcode(value) {
                Load | Store => {
                    let memory = value;
                    let typed = if proc.opcode(value) == Load { memory } else { proc.child(memory, 0) };
                    if proc.ty(typed) == Type::Int32 || proc.ty(typed) == Type::Int64 {
                        let base = proc.value(memory).last_child();
                        let offset = proc.value(memory).memory().unwrap().offset;
                        if offset != 0 {
                            if let Some(addresses) = base_offset_to_addresses.get(&(base, offset)) {
                                for &address in addresses {
                                    let address_base = proc.child(address, 0);
                                    let address_offset = proc.value(proc.child(address, 1)).as_int_ptr() as i32;
                                    if base != address_base || offset != address_offset {
                                        continue;
                                    }
                                    if address_uses.get(&address).is_some_and(|u| !u.is_empty()) {
                                        continue;
                                    }
                                    pre_index_candidates.entry(memory).or_default().push(address);
                                    let owner = proc.value(memory).owner.unwrap();
                                    let set = block_to_pre_post_index_candidates.entry(owner);
                                    if !set.contains(&memory) {
                                        set.push(memory);
                                    }
                                }
                                memory_to_index.entry(memory).or_insert(index);
                            }
                        } else {
                            base_to_memories.entry(base).or_default().push(memory);
                            memory_to_index.entry(memory).or_insert(index);
                        }
                    }
                }
                Add => {
                    let address = value;
                    let base = proc.child(address, 0);
                    let offset = proc.child(address, 1);
                    if proc.value(offset).has_int_ptr() && proc.ty(address) == Type::Int64 {
                        let offset64 = proc.value(offset).as_int_ptr();
                        let offset32 = offset64 as i32;
                        if offset32 as i64 == offset64 && is_valid_increment_index_form(offset32) {
                            address_uses.entry(address);
                            base_offset_to_addresses.entry((base, offset32)).or_default().push(address);
                            if let Some(memories) = base_to_memories.get(&base) {
                                for &memory in memories {
                                    post_index_candidates.entry(memory).or_default().push(address);
                                    let owner = proc.value(memory).owner.unwrap();
                                    let set = block_to_pre_post_index_candidates.entry(owner);
                                    if !set.contains(&memory) {
                                        set.push(memory);
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            for child in proc.value(value).children.to_vec() {
                if let Some(uses) = address_uses.get_mut(&child) {
                    uses.push(value);
                }
            }
        }
    }

    let control_equivalent = |proc: &Procedure, v1: ValueId, v2: ValueId| -> bool {
        let (o1, o2) = (proc.value(v1).owner.unwrap(), proc.value(v2).owner.unwrap());
        dominators.dominates(o1, o2) && backwards_dominators.dominates(o2, o1)
    };

    let mut handled_values: HashSet<ValueId> = HashSet::default();
    let blocks: Vec<(BlockId, Vec<ValueId>)> = block_to_pre_post_index_candidates.entries.drain(..).collect();
    for (block, memories) in blocks {
        for memory in memories {
            let mut did_pre_index = false;
            for &address in pre_index_candidates.get(&memory).map(|v| v.as_slice()).unwrap_or(&[]) {
                if handled_values.contains(&address) || !control_equivalent(proc, address, memory) {
                    continue;
                }
                let uses = address_uses.get(&address).cloned().unwrap_or_default();
                debug_assert!(!uses.is_empty());
                let memory_owner = proc.value(memory).owner.unwrap();
                let all_uses_dominated = uses.iter().all(|&u| dominators.dominates(memory_owner, proc.value(u).owner.unwrap()));
                if !all_uses_dominated {
                    continue;
                }
                let index = memory_to_index[&memory];
                let origin = proc.value(memory).origin;
                let (c0, c1) = (proc.child(address, 0), proc.child(address, 1));
                let new_address = insertion_set.insert(proc, index, Add, origin, &[c0, c1]);
                for &u in &uses {
                    for i in 0..proc.value(u).num_children() {
                        if proc.child(u, i) == address {
                            proc.value_mut(u).set_child(i, new_address);
                        }
                    }
                }
                proc.replace_with_nop_ignoring_type(address);
                handled_values.insert(address);
                did_pre_index = true;
                break;
            }
            if did_pre_index {
                continue;
            }
            for &address in post_index_candidates.get(&memory).map(|v| v.as_slice()).unwrap_or(&[]) {
                if handled_values.contains(&address) || !control_equivalent(proc, memory, address) {
                    continue;
                }
                let index = memory_to_index[&memory];
                let origin = proc.value(memory).origin;
                let amount = proc.value(proc.child(address, 1)).as_int();
                let new_offset = insertion_set.insert_int_constant(proc, index, origin, Type::Int64, amount);
                let c0 = proc.child(address, 0);
                let new_address = insertion_set.insert(proc, index, Add, origin, &[c0, new_offset]);
                proc.replace_with_identity(address, new_address);
                handled_values.insert(address);
            }
        }
        insertion_set.execute(proc, block);
    }
    true
}
