// Ported from JavaScriptCore b3/B3PureCSE.cpp, B3PureCSE.h, B3LegalizeMemoryOffsets.cpp, B3MemoryValue.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::dominators::Dominators;
use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::types::{pointer_type, Width};
use crate::value::{BlockId, ValueId, ValueKey};
use std::collections::HashMap;

#[derive(Default)]
pub struct PureCSE {
    map: HashMap<ValueKey, Vec<ValueId>>,
}

impl PureCSE {
    pub fn new() -> PureCSE {
        PureCSE::default()
    }
    pub fn clear(&mut self) {
        self.map.clear();
    }
    fn is_inserted(proc: &Procedure, value: ValueId) -> Option<BlockId> {
        let v = proc.try_value(value)?;
        let owner = v.owner?;
        if proc.block_exists(owner) { Some(owner) } else { None }
    }
    pub fn find_match(&self, proc: &Procedure, key: &ValueKey, block: BlockId, dominators: &Dominators) -> Option<ValueId> {
        let matches = self.map.get(key)?;
        for &m in matches {
            if let Some(owner) = Self::is_inserted(proc, m) {
                if dominators.dominates(owner, block) {
                    return Some(m);
                }
            }
        }
        None
    }
    pub fn process(&mut self, proc: &mut Procedure, value: ValueId, dominators: &Dominators) -> bool {
        let v = proc.value(value);
        if v.opcode() == Identity || v.is_constant() {
            return false;
        }
        let key = match v.key() {
            Some(key) => key,
            None => return false,
        };
        let owner = v.owner.unwrap();
        let matches = self.map.entry(key).or_default();
        for &m in matches.iter() {
            if m == value {
                return false;
            }
            if let Some(match_owner) = Self::is_inserted(proc, m) {
                if proc.opcode(m) != key.opcode() {
                    continue;
                }
                if dominators.dominates(match_owner, owner) {
                    proc.replace_with_identity(value, m);
                    return true;
                }
            }
        }
        matches.push(value);
        false
    }
}

pub fn pure_cse(proc: &mut Procedure) -> bool {
    proc.set_last_phase_name("pureCSE");
    let dominators = proc.dominators();
    let mut cse = PureCSE::new();
    let mut result = false;
    for block in proc.blocks_in_pre_order() {
        for v in proc.block(block).values.clone() {
            result |= proc.perform_substitution(v);
            result |= cse.process(proc, v, &dominators);
        }
    }
    result
}

pub fn is_x86() -> bool {
    cfg!(target_arch = "x86_64") || cfg!(target_arch = "x86")
}

pub fn is_legal_offset_for_width(offset: i64, width: Width) -> bool {
    if is_x86() {
        return offset >= i32::MIN as i64 && offset <= i32::MAX as i64;
    }
    let bytes = width.bytes() as i64;
    (-256..=255).contains(&offset) || (offset >= 0 && offset % bytes == 0 && offset / bytes < 4096)
}

pub fn legalize_memory_offsets(proc: &mut Procedure) {
    if is_x86() {
        return;
    }
    proc.set_last_phase_name("legalizeMemoryOffsets");
    let mut insertion_set = InsertionSet::new();
    for block in proc.block_ids() {
        for index in 0..proc.block(block).size() {
            let v = proc.block(block).at(index);
            let (offset, width) = match proc.value(v).memory() {
                Some(m) => (m.offset, m.access_width),
                None => continue,
            };
            let is_atomic = is_atom(proc.opcode(v));
            let legal = if is_atomic { offset == 0 } else { is_legal_offset_for_width(offset as i64, width) };
            if legal {
                continue;
            }
            let origin = proc.value(v).origin;
            let base = proc.value(v).last_child();
            let offset_value = insertion_set.insert_int_constant(proc, index, origin, pointer_type(), offset as i64);
            let resolved = proc.new_value(Add, origin, &[base, offset_value]);
            insertion_set.insert_value(index, resolved);
            let n = proc.value(v).num_children();
            proc.value_mut(v).set_child(n - 1, resolved);
            proc.value_mut(v).memory_mut().unwrap().offset = 0;
        }
        insertion_set.execute(proc, block);
    }
}
