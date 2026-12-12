// Ported from JavaScriptCore b3/B3InferSwitches.cpp, BSD-2-Clause, Copyright Apple Inc. and Oven, Inc.

use crate::block::FrequentedBlock;
use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::value::{BlockId, ValueId};
use crate::UseCounts;

struct SwitchDescription {
    block: BlockId,
    branch: ValueId,
    extra: Option<ValueId>,
    source: ValueId,
    cases: Vec<(i64, FrequentedBlock)>,
    fall_through: FrequentedBlock,
}

struct InferSwitches<'a> {
    proc: &'a mut Procedure,
    insertion_set: InsertionSet,
    use_counts: Option<UseCounts>,
}

impl<'a> InferSwitches<'a> {
    fn use_counts(&mut self) -> &UseCounts {
        if self.use_counts.is_none() {
            self.use_counts = Some(UseCounts::new(self.proc));
        }
        self.use_counts.as_ref().unwrap()
    }

    fn run(&mut self) -> bool {
        let mut changed = true;
        let mut ever_changed = false;
        while changed {
            changed = false;
            for block in self.proc.block_ids() {
                changed |= self.attempt_to_merge_with_predecessor(block);
            }
            ever_changed |= changed;
        }
        if ever_changed {
            self.proc.reset_reachability();
            self.proc.invalidate_cfg();
            self.proc.delete_orphans();
            return true;
        }
        false
    }

    fn attempt_to_merge_with_predecessor(&mut self, block: BlockId) -> bool {
        if !self.proc.block_exists(block) || self.proc.block(block).num_predecessors() != 1 {
            return false;
        }
        let description = match self.describe(block) {
            Some(d) => d,
            None => return false,
        };
        for &value in &self.proc.block(block).values {
            if self.proc.value(value).is_free() || Some(value) == description.extra || value == description.branch {
                continue;
            }
            return false;
        }
        let predecessor = self.proc.block(block).predecessor(0);
        let predecessor_description = match self.describe(predecessor) {
            Some(d) => d,
            None => return false,
        };
        if description.source != predecessor_description.source {
            return false;
        }
        if predecessor_description.fall_through.block != block {
            return false;
        }
        if description.fall_through.block == block || description.fall_through.block == predecessor {
            return false;
        }
        for (_, target) in description.cases.iter().chain(predecessor_description.cases.iter()) {
            if target.block == block || target.block == predecessor {
                return false;
            }
        }
        self.use_counts();
        let pred_values = self.proc.block(predecessor).values.clone();
        for value in pred_values {
            if Some(value) == predecessor_description.extra {
                self.proc.replace_with_nop_ignoring_type(value);
            }
        }
        let pred_size = self.proc.block(predecessor).size();
        let block_values = self.proc.block(block).values.clone();
        for &value in &block_values[..block_values.len() - 1] {
            if Some(value) != description.extra && self.proc.opcode(value) != Nop {
                self.insertion_set.insert_value(pred_size - 1, value);
            }
        }
        self.insertion_set.execute(self.proc, predecessor);
        let branch_origin = self.proc.value(description.branch).origin;
        self.proc.block_mut(block).values.clear();
        self.proc.append_typed(block, Oops, crate::types::Type::Void, branch_origin, &[]);
        self.proc.block_mut(block).remove_predecessor(predecessor);
        for successor in self.proc.successor_blocks(description.block) {
            self.proc.block_mut(successor).replace_predecessor(block, predecessor);
        }
        self.proc.block_mut(block).successors.clear();
        let pred_last_origin = self.proc.value(self.proc.block(predecessor).last()).origin;
        let switch_value = self.proc.add_switch(pred_last_origin, description.source);
        self.proc.replace_last_with_new(predecessor, switch_value);
        self.proc.block_mut(predecessor).successors.clear();
        self.proc.switch_set_fall_through(predecessor, description.fall_through);
        let mut predecessor_cases = Vec::new();
        for &(case_value, target) in &predecessor_description.cases {
            self.proc.switch_append_case(predecessor, case_value, target);
            predecessor_cases.push(case_value);
        }
        predecessor_cases.sort_unstable();
        for &(case_value, target) in &description.cases {
            if predecessor_cases.binary_search(&case_value).is_err() {
                self.proc.switch_append_case(predecessor, case_value, target);
            }
        }
        true
    }

    fn describe(&mut self, block: BlockId) -> Option<SwitchDescription> {
        let branch = self.proc.block(block).last();
        match self.proc.opcode(branch) {
            Branch => {
                let predicate = self.proc.child(branch, 0);
                let taken = self.proc.block(block).taken();
                let not_taken = self.proc.block(block).not_taken();
                let p = self.proc.value(predicate);
                if p.num_children() == 2 && self.proc.value(p.child(1)).has_int() {
                    let op = p.opcode();
                    let (source, case_value) = (p.child(0), self.proc.value(p.child(1)).as_int());
                    if (op == Equal || op == NotEqual) && self.use_counts().num_uses(predicate) == 1 {
                        let (case_target, fall_through) = if op == Equal { (taken, not_taken) } else { (not_taken, taken) };
                        return Some(SwitchDescription {
                            block,
                            branch,
                            extra: Some(predicate),
                            source,
                            cases: vec![(case_value, case_target)],
                            fall_through,
                        });
                    }
                }
                Some(SwitchDescription { block, branch, extra: None, source: predicate, cases: vec![(0, not_taken)], fall_through: taken })
            }
            Switch => {
                let source = self.proc.child(branch, 0);
                let successors = &self.proc.block(block).successors;
                let cases = self.proc.value(branch).case_values().iter().enumerate().map(|(i, &c)| (c, successors[i])).collect();
                Some(SwitchDescription { block, branch, extra: None, source, cases, fall_through: self.proc.block(block).fall_through() })
            }
            _ => None,
        }
    }
}

pub fn infer_switches(proc: &mut Procedure) -> bool {
    proc.set_last_phase_name("inferSwitches");
    let mut phase = InferSwitches { proc, insertion_set: InsertionSet::new(), use_counts: None };
    phase.run()
}
