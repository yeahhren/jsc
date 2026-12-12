// Ported from JavaScriptCore b3/B3SSACalculator.h and WTF SSACalculator.h, BSD-2-Clause, Copyright Apple Inc.

use crate::dominators::Dominators;
use crate::procedure::Procedure;
use crate::value::{BlockId, ValueId};
use overture_air::fx::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SsaVariable(pub u32);

impl SsaVariable {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SsaDefId(pub u32);

#[derive(Clone, Copy, Debug)]
pub struct SsaDef {
    pub variable: SsaVariable,
    pub block: BlockId,
    pub value: ValueId,
}

#[derive(Default, Clone)]
struct BlockData {
    defs: HashMap<SsaVariable, SsaDefId>,
    phis: Vec<SsaDefId>,
}

pub struct SsaCalculator {
    variables: Vec<Vec<BlockId>>,
    defs: Vec<SsaDef>,
    data: Vec<BlockData>,
}

impl SsaCalculator {
    pub fn new(proc: &Procedure) -> SsaCalculator {
        SsaCalculator { variables: Vec::new(), defs: Vec::new(), data: vec![BlockData::default(); proc.num_block_slots()] }
    }

    fn data_mut(&mut self, block: BlockId) -> &mut BlockData {
        if block.index() >= self.data.len() {
            self.data.resize(block.index() + 1, BlockData::default());
        }
        &mut self.data[block.index()]
    }

    fn data(&self, block: BlockId) -> Option<&BlockData> {
        self.data.get(block.index())
    }

    pub fn new_variable(&mut self) -> SsaVariable {
        self.variables.push(Vec::new());
        SsaVariable(self.variables.len() as u32 - 1)
    }

    pub fn def(&self, def: SsaDefId) -> &SsaDef {
        &self.defs[def.0 as usize]
    }

    pub fn new_def(&mut self, variable: SsaVariable, block: BlockId, value: ValueId) -> SsaDefId {
        let id = SsaDefId(self.defs.len() as u32);
        self.defs.push(SsaDef { variable, block, value });
        self.data_mut(block).defs.insert(variable, id);
        self.variables[variable.index()].push(block);
        id
    }

    fn non_local_reaching_def(&self, dominators: &Dominators, block: BlockId, variable: SsaVariable) -> Option<SsaDefId> {
        self.reaching_def_at_tail(dominators, dominators.idom(block)?, variable)
    }

    pub fn compute_phis(&mut self, proc: &mut Procedure, dominators: &Dominators, mut functor: impl FnMut(&mut Procedure, SsaVariable, BlockId) -> Option<ValueId>) {
        for variable_index in 0..self.variables.len() {
            let variable = SsaVariable(variable_index as u32);
            let mut worklist: Vec<BlockId> = self.variables[variable_index].clone();
            let mut has_phi: std::collections::HashSet<BlockId> = std::collections::HashSet::default();
            let mut seen: std::collections::HashSet<BlockId> = worklist.iter().copied().collect();
            while let Some(block) = worklist.pop() {
                for frontier in dominators.dominance_frontier_of(block) {
                    if has_phi.contains(&frontier) {
                        continue;
                    }
                    let phi = match functor(proc, variable, frontier) {
                        Some(phi) => phi,
                        None => continue,
                    };
                    has_phi.insert(frontier);
                    let id = SsaDefId(self.defs.len() as u32);
                    self.defs.push(SsaDef { variable, block: frontier, value: phi });
                    let data = self.data_mut(frontier);
                    data.phis.push(id);
                    data.defs.entry(variable).or_insert(id);
                    if seen.insert(frontier) {
                        worklist.push(frontier);
                    }
                }
            }
        }
    }

    pub fn phis_for_block(&self, block: BlockId) -> Vec<SsaDefId> {
        self.data(block).map_or(Vec::new(), |d| d.phis.clone())
    }

    pub fn reaching_def_at_head(&self, dominators: &Dominators, block: BlockId, variable: SsaVariable) -> Option<SsaDefId> {
        if let Some(data) = self.data(block) {
            for &phi in data.phis.iter().rev() {
                if self.def(phi).variable == variable {
                    return Some(phi);
                }
            }
        }
        self.non_local_reaching_def(dominators, block, variable)
    }

    pub fn reaching_def_at_tail(&self, dominators: &Dominators, mut block: BlockId, variable: SsaVariable) -> Option<SsaDefId> {
        loop {
            if let Some(&def) = self.data(block).and_then(|d| d.defs.get(&variable)) {
                return Some(def);
            }
            block = dominators.idom(block)?;
        }
    }
}
