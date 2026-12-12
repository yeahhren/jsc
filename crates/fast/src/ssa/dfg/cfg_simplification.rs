// Ported from JavaScriptCore dfg/DFGCFGSimplificationPhase.cpp, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::ir::{BlockId, Graph, NodeId, Term};

struct CFGSimplificationPhase<'g> {
    g: &'g mut Graph,
}

impl<'g> CFGSimplificationPhase<'g> {
    fn can_merge_blocks(&self, block: BlockId, target: BlockId) -> bool {
        target != block && target != self.g.entry && self.g.blocks[target.idx()].preds.len() == 1 && self.g.blocks[target.idx()].preds[0] == block
    }

    fn convert_to_jump(&mut self, block: BlockId) {
        let Term::Branch { t, .. } = self.g.blocks[block.idx()].term.clone() else { return };
        self.g.blocks[block.idx()].term = Term::Jump(t);
    }

    fn same_successor(&self, block: BlockId) -> bool {
        match &self.g.blocks[block.idx()].term {
            Term::Branch { t, f, .. } => t.block == f.block && t.args.iter().map(|e| e.node()).eq(f.args.iter().map(|e| e.node())),
            _ => false,
        }
    }

    fn merge_blocks(&mut self, first: BlockId, second: BlockId) {
        let Term::Jump(t) = self.g.blocks[first.idx()].term.clone() else { return };
        let mut map: Vec<NodeId> = (0..self.g.nodes.len() as u32).map(NodeId).collect();
        let params = std::mem::take(&mut self.g.blocks[second.idx()].params);
        for (p, a) in params.iter().zip(t.args.iter()) {
            map[p.idx()] = a.node();
            self.g.nodes[p.idx()].dead = true;
        }
        let insts = std::mem::take(&mut self.g.blocks[second.idx()].insts);
        for &n in &insts {
            self.g.nodes[n.idx()].block = first;
        }
        self.g.blocks[first.idx()].insts.extend(insts);
        let term = std::mem::replace(&mut self.g.blocks[second.idx()].term, Term::None);
        self.g.blocks[first.idx()].term = term;
        let fail = std::mem::take(&mut self.g.blocks[second.idx()].fail);
        self.g.blocks[first.idx()].fail.extend(fail);
        self.g.blocks[second.idx()].dead = true;
        self.g.entry_states.remove(&second);
        self.g.replace_uses(&map);
        self.g.compute_preds();
    }

    fn run(&mut self) -> bool {
        let mut outer_changed = false;
        loop {
            let mut inner_changed = false;
            self.g.compute_preds();
            for block in self.g.rpo() {
                if self.g.blocks[block.idx()].dead {
                    continue;
                }
                match &self.g.blocks[block.idx()].term {
                    Term::Jump(t) => {
                        let target = t.block;
                        if t.args.len() == self.g.blocks[target.idx()].params.len() && self.can_merge_blocks(block, target) {
                            self.merge_blocks(block, target);
                            inner_changed = true;
                        }
                    }
                    Term::Branch { .. } => {
                        if self.same_successor(block) {
                            self.convert_to_jump(block);
                            self.g.compute_preds();
                            inner_changed = true;
                        }
                    }
                    _ => {}
                }
            }
            if !inner_changed {
                break;
            }
            outer_changed = true;
            self.g.remove_unreachable();
        }
        outer_changed
    }
}

pub fn run(g: &mut Graph) -> bool {
    CFGSimplificationPhase { g }.run()
}
