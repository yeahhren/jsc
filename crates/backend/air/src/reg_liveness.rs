// Ported from JavaScriptCore b3/air/AirRegLiveness.h and AirRegLiveness.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_early_def, is_early_use, is_late_def, is_late_use};
use crate::basic_block::BlockId;
use crate::code::Code;
use crate::reg::{Reg, RegisterSet};

#[derive(Clone, Default)]
pub struct RegActions {
    pub uses: RegisterSet,
    pub defs: RegisterSet,
}

pub struct RegLiveness {
    live_at_head: Vec<RegisterSet>,
    live_at_tail: Vec<RegisterSet>,
    actions: Vec<Vec<RegActions>>,
}

fn subsumes(a: &RegisterSet, b: &RegisterSet) -> bool {
    let mut x = *b;
    x.exclude(a);
    x.is_empty()
}

impl RegLiveness {
    pub fn new(code: &Code) -> RegLiveness {
        let n = code.size();
        let mut actions: Vec<Vec<RegActions>> = vec![Vec::new(); n];
        for b in code.blocks() {
            let block = code.block(b);
            let mut boundary = vec![RegActions::default(); block.size() + 1];
            for inst_index in (0..block.size()).rev() {
                block.insts[inst_index].for_each_reg_ref(|reg, role, _, width| {
                    if is_early_use(role) {
                        boundary[inst_index].uses.add(reg, width);
                    }
                    if is_early_def(role) {
                        boundary[inst_index].defs.add(reg, width);
                    }
                    if is_late_use(role) {
                        boundary[inst_index + 1].uses.add(reg, width);
                    }
                    if is_late_def(role) {
                        boundary[inst_index + 1].defs.add(reg, width);
                    }
                });
            }
            actions[block.index() as usize] = boundary;
        }

        let mut gen = vec![RegisterSet::default(); n];
        let mut kill = vec![RegisterSet::default(); n];
        let mut live_at_tail = vec![RegisterSet::default(); n];
        let mut live_at_head = vec![RegisterSet::default(); n];
        for b in code.blocks() {
            let bi = code.block(b).index() as usize;
            let acts = &actions[bi];
            let mut kill_set = RegisterSet::default();
            for a in acts {
                kill_set.merge(&a.defs);
            }
            kill[bi] = kill_set.include_whole_register_width();
            let mut workset = RegisterSet::default();
            for inst_index in (0..acts.len() - 1).rev() {
                acts[inst_index + 1].defs.for_each(|r| workset.remove(r));
                workset.merge(&acts[inst_index].uses);
            }
            acts[0].defs.for_each(|r| workset.remove(r));
            gen[bi] = workset;
            live_at_tail[bi].merge(&acts[acts.len() - 1].uses);
        }

        let mut dirty = vec![false; n];
        let mut worklist: Vec<usize> = Vec::new();
        for i in 0..n {
            if code.at(i).is_some() {
                dirty[i] = true;
                worklist.push(i);
            }
        }
        while let Some(bi) = worklist.pop() {
            dirty[bi] = false;
            let block = code.at(bi).unwrap();
            let mut head = gen[bi];
            let mut through = live_at_tail[bi];
            through.exclude(&kill[bi]);
            head.merge(&through);
            if subsumes(&live_at_head[bi], &head) {
                continue;
            }
            live_at_head[bi] = head;
            for &pred in &code.block(block).predecessors {
                let pi = code.block(pred).index() as usize;
                if subsumes(&live_at_tail[pi], &head) {
                    continue;
                }
                live_at_tail[pi].merge(&head);
                if !dirty[pi] {
                    dirty[pi] = true;
                    worklist.push(pi);
                }
            }
        }
        RegLiveness { live_at_head, live_at_tail, actions }
    }

    pub fn live_at_head(&self, code: &Code, block: BlockId) -> &RegisterSet {
        &self.live_at_head[code.block(block).index() as usize]
    }

    pub fn live_at_tail(&self, code: &Code, block: BlockId) -> &RegisterSet {
        &self.live_at_tail[code.block(block).index() as usize]
    }

    pub fn local_calc(&self, code: &Code, block: BlockId) -> RegLocalCalc<'_> {
        let bi = code.block(block).index() as usize;
        RegLocalCalc { actions: &self.actions[bi], workset: self.live_at_tail[bi] }
    }
}

pub struct RegLocalCalc<'a> {
    actions: &'a [RegActions],
    workset: RegisterSet,
}

impl RegLocalCalc<'_> {
    pub fn live(&self) -> &RegisterSet {
        &self.workset
    }

    pub fn is_live(&self, reg: Reg) -> bool {
        self.workset.includes_lower(reg)
    }

    pub fn execute(&mut self, inst_index: usize) {
        let w = &mut self.workset;
        self.actions[inst_index + 1].defs.for_each(|r| w.remove(r));
        self.workset.merge(&self.actions[inst_index].uses);
    }
}
