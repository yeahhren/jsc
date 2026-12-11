// Ported from JavaScriptCore b3/B3PureCSE.cpp, B3PureCSE.h, BSD-2-Clause, Copyright Apple Inc.

use crate::dominators::Dominators;
use crate::opcode::*;
use crate::procedure::Procedure;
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
