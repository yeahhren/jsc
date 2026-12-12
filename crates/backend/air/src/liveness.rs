// Ported from JavaScriptCore b3/air/AirLivenessAdapter.h, AirLiveness.h and wtf/Liveness.h, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_early_def, is_early_use, is_late_def, is_late_use, temperature, Role, Temperature};
use crate::basic_block::BlockId;
use crate::code::Code;
use crate::stack_slot::StackSlotId;
use crate::tmp::Tmp;
use crate::width::{Bank, FP, GP};

#[derive(Clone, Default)]
pub struct IndexSparseSet {
    dense: Vec<u32>,
    sparse: Vec<u32>,
}

impl IndexSparseSet {
    pub fn new(size: usize) -> Self {
        IndexSparseSet { dense: Vec::new(), sparse: vec![0; size] }
    }

    pub fn add(&mut self, i: u32) -> bool {
        if self.contains(i) {
            return false;
        }
        self.sparse[i as usize] = self.dense.len() as u32;
        self.dense.push(i);
        true
    }

    pub fn remove(&mut self, i: u32) -> bool {
        if !self.contains(i) {
            return false;
        }
        let pos = self.sparse[i as usize] as usize;
        let last = *self.dense.last().unwrap();
        self.dense[pos] = last;
        self.sparse[last as usize] = pos as u32;
        self.dense.pop();
        true
    }

    pub fn contains(&self, i: u32) -> bool {
        let pos = self.sparse[i as usize] as usize;
        pos < self.dense.len() && self.dense[pos] == i
    }

    pub fn clear(&mut self) {
        self.dense.clear();
    }

    pub fn values(&self) -> &[u32] {
        &self.dense
    }

    pub fn len(&self) -> usize {
        self.dense.len()
    }

    pub fn is_empty(&self) -> bool {
        self.dense.is_empty()
    }
}

#[derive(Clone, Default, Debug)]
pub struct Actions {
    pub uses: Vec<u32>,
    pub defs: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LivenessKind {
    Tmp { bank: Bank, minimum_temperature: Temperature },
    UnifiedTmp,
    StackSlot,
}

fn temperature_rank(t: Temperature) -> u8 {
    match t {
        Temperature::Cold => 0,
        Temperature::Warm => 1,
    }
}

pub struct Liveness {
    pub kind: LivenessKind,
    num_indices: usize,
    gp_end: u32,
    block_index_of: Vec<u32>,
    actions: Vec<Vec<Actions>>,
    live_at_head: Vec<Vec<u32>>,
    live_at_tail: Vec<Vec<u32>>,
}

impl Liveness {
    pub fn tmp(code: &Code, bank: Bank) -> Liveness {
        Self::compute(code, LivenessKind::Tmp { bank, minimum_temperature: Temperature::Cold })
    }

    pub fn tmp_with_temperature(code: &Code, bank: Bank, minimum_temperature: Temperature) -> Liveness {
        Self::compute(code, LivenessKind::Tmp { bank, minimum_temperature })
    }

    pub fn unified_tmp(code: &Code) -> Liveness {
        Self::compute(code, LivenessKind::UnifiedTmp)
    }

    pub fn stack_slot(code: &Code) -> Liveness {
        Self::compute(code, LivenessKind::StackSlot)
    }

    pub fn num_indices(&self) -> usize {
        self.num_indices
    }

    fn accepts(&self, role: Role, bank: Bank) -> bool {
        match self.kind {
            LivenessKind::Tmp { bank: b, minimum_temperature } => {
                bank == b && temperature_rank(temperature(role)) >= temperature_rank(minimum_temperature)
            }
            _ => true,
        }
    }

    pub fn tmp_to_index(&self, tmp: Tmp) -> u32 {
        match self.kind {
            LivenessKind::UnifiedTmp => {
                if tmp.is_gp() {
                    tmp.absolute_index()
                } else {
                    self.gp_end + tmp.absolute_index()
                }
            }
            _ => tmp.absolute_index(),
        }
    }

    pub fn index_to_tmp(&self, index: u32) -> Tmp {
        match self.kind {
            LivenessKind::Tmp { bank, .. } => Tmp::tmp_for_absolute_index(bank, index),
            LivenessKind::UnifiedTmp => {
                if index < self.gp_end {
                    Tmp::tmp_for_absolute_index(GP, index)
                } else {
                    Tmp::tmp_for_absolute_index(FP, index - self.gp_end)
                }
            }
            LivenessKind::StackSlot => panic!("not a tmp liveness"),
        }
    }

    fn for_each_thing(&self, inst: &crate::inst::Inst, mut f: impl FnMut(u32, Role)) {
        match self.kind {
            LivenessKind::StackSlot => inst.for_each_stack_slot_ref(|slot: StackSlotId, role, _, _| f(slot.0, role)),
            _ => inst.for_each_tmp_ref(|tmp, role, bank, _| {
                if self.accepts(role, bank) {
                    f(self.tmp_to_index(tmp), role);
                }
            }),
        }
    }

    fn compute(code: &Code, kind: LivenessKind) -> Liveness {
        let gp_end = code.absolute_index_end(GP);
        let num_indices = match kind {
            LivenessKind::Tmp { bank, .. } => code.absolute_index_end(bank) as usize,
            LivenessKind::UnifiedTmp => (gp_end + code.absolute_index_end(FP)) as usize,
            LivenessKind::StackSlot => code.stack_slots().len(),
        };
        let mut liveness = Liveness {
            kind,
            num_indices,
            gp_end,
            block_index_of: Vec::new(),
            actions: vec![Vec::new(); code.size()],
            live_at_head: vec![Vec::new(); code.size()],
            live_at_tail: vec![Vec::new(); code.size()],
        };
        let mut actions = std::mem::take(&mut liveness.actions);
        for b in code.blocks() {
            let block = code.block(b);
            let bi = block.index() as usize;
            let mut boundary = vec![Actions::default(); block.size() + 1];
            for inst_index in (0..block.size()).rev() {
                liveness.for_each_thing(&block.insts[inst_index], |index, role| {
                    let push = |v: &mut Vec<u32>| {
                        if !v.contains(&index) {
                            v.push(index)
                        }
                    };
                    if is_early_use(role) {
                        push(&mut boundary[inst_index].uses);
                    }
                    if is_early_def(role) {
                        push(&mut boundary[inst_index].defs);
                    }
                    if is_late_use(role) {
                        push(&mut boundary[inst_index + 1].uses);
                    }
                    if is_late_def(role) {
                        push(&mut boundary[inst_index + 1].defs);
                    }
                });
            }
            actions[bi] = boundary;
        }
        liveness.actions = actions;

        let mut workset = IndexSparseSet::new(num_indices);
        let mut dirty = vec![false; code.size()];
        let mut worklist: Vec<usize> = Vec::new();
        for b in code.blocks() {
            let bi = code.block(b).index() as usize;
            let last = liveness.actions[bi].len() - 1;
            let tail = liveness.actions[bi][last].uses.clone();
            liveness.live_at_tail[bi] = tail;
        }
        for i in (0..code.size()).rev() {
            if code.at(i).is_some() {
                dirty[i] = true;
                worklist.push(i);
            }
        }
        worklist.reverse();
        while let Some(bi) = worklist.pop() {
            dirty[bi] = false;
            let block_id = code.at(bi).unwrap();
            workset.clear();
            for &i in &liveness.live_at_tail[bi] {
                workset.add(i);
            }
            let acts = &liveness.actions[bi];
            for inst_index in (0..acts.len() - 1).rev() {
                for &d in &acts[inst_index + 1].defs {
                    workset.remove(d);
                }
                for &u in &acts[inst_index].uses {
                    workset.add(u);
                }
            }
            for &d in &acts[0].defs {
                workset.remove(d);
            }
            let head = &liveness.live_at_head[bi];
            if head.len() == workset.len() && head.iter().all(|&i| workset.contains(i)) {
                continue;
            }
            liveness.live_at_head[bi] = workset.values().to_vec();
            for &pred in &code.block(block_id).predecessors {
                let pi = code.block(pred).index() as usize;
                let tail = &mut liveness.live_at_tail[pi];
                let mut changed = false;
                for &i in workset.values() {
                    if !tail.contains(&i) {
                        tail.push(i);
                        changed = true;
                    }
                }
                if changed && !dirty[pi] {
                    dirty[pi] = true;
                    worklist.push(pi);
                }
            }
        }
        liveness.block_index_of = (0..code.size()).map(|i| i as u32).collect();
        liveness
    }

    pub fn live_at_head(&self, code: &Code, block: BlockId) -> &[u32] {
        &self.live_at_head[code.block(block).index() as usize]
    }

    pub fn live_at_tail(&self, code: &Code, block: BlockId) -> &[u32] {
        &self.live_at_tail[code.block(block).index() as usize]
    }

    pub fn live_at_head_tmps(&self, code: &Code, block: BlockId) -> Vec<Tmp> {
        self.live_at_head(code, block).iter().map(|&i| self.index_to_tmp(i)).collect()
    }

    pub fn live_at_tail_tmps(&self, code: &Code, block: BlockId) -> Vec<Tmp> {
        self.live_at_tail(code, block).iter().map(|&i| self.index_to_tmp(i)).collect()
    }

    pub fn actions(&self, code: &Code, block: BlockId) -> &[Actions] {
        &self.actions[code.block(block).index() as usize]
    }

    pub fn local_calc(&self, code: &Code, block: BlockId) -> LocalCalc<'_> {
        let bi = code.block(block).index() as usize;
        let mut workset = IndexSparseSet::new(self.num_indices);
        for &i in &self.live_at_tail[bi] {
            workset.add(i);
        }
        LocalCalc { liveness: self, block_index: bi, workset }
    }
}

pub struct LocalCalc<'a> {
    liveness: &'a Liveness,
    block_index: usize,
    workset: IndexSparseSet,
}

impl<'a> LocalCalc<'a> {
    pub fn live(&self) -> &[u32] {
        self.workset.values()
    }

    pub fn live_tmps(&self) -> Vec<Tmp> {
        self.workset.values().iter().map(|&i| self.liveness.index_to_tmp(i)).collect()
    }

    pub fn is_live(&self, index: u32) -> bool {
        self.workset.contains(index)
    }

    pub fn is_live_tmp(&self, tmp: Tmp) -> bool {
        self.workset.contains(self.liveness.tmp_to_index(tmp))
    }

    pub fn execute(&mut self, inst_index: usize) {
        let acts = &self.liveness.actions[self.block_index];
        for &d in &acts[inst_index + 1].defs {
            self.workset.remove(d);
        }
        for &u in &acts[inst_index].uses {
            self.workset.add(u);
        }
    }
}
