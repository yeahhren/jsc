// Ported from JavaScriptCore dfg/DFGTypeCheckHoistingPhase.cpp, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::ir::{BlockId, Edge, FsId, Graph, Kind, NodeId, SpecType, Term};

struct TypeCheckHoistingPhase<'g> {
    g: &'g mut Graph,
    idom: Vec<Option<BlockId>>,
}

impl<'g> TypeCheckHoistingPhase<'g> {
    fn dominates(&self, a: BlockId, mut b: BlockId) -> bool {
        loop {
            if a == b {
                return true;
            }
            match self.idom[b.idx()] {
                Some(p) if p != b => b = p,
                _ => return false,
            }
        }
    }

    fn header_check(&self, h: BlockId, p: NodeId) -> Option<(NodeId, u64, bool)> {
        for &n in &self.g.blocks[h.idx()].insts {
            let node = &self.g.nodes[n.idx()];
            if let Kind::CheckShape { shape, named } = node.kind {
                if node.kids[0].node() == p {
                    return Some((n, shape, named));
                }
            }
            if node.kind.writes_heap() || node.kind.may_throw() {
                return None;
            }
        }
        None
    }

    fn already_checked(&self, q: BlockId, arg: NodeId, shape: u64, named: bool) -> bool {
        let node = &self.g.nodes[arg.idx()];
        let Kind::CheckShape { shape: s2, named: n2 } = node.kind else { return false };
        if s2 != shape || !(n2 == named || !n2) || node.block != q {
            return false;
        }
        let insts = &self.g.blocks[q.idx()].insts;
        let Some(i) = insts.iter().position(|&x| x == arg) else { return false };
        !insts[i + 1..].iter().any(|&x| self.g.nodes[x.idx()].kind.writes_heap())
    }

    fn mapped_state(&mut self, hs: FsId, h: BlockId, q: BlockId) -> Option<FsId> {
        let Term::Jump(t) = &self.g.blocks[q.idx()].term else { return None };
        if t.block != h {
            return None;
        }
        let args = t.args.clone();
        let params = self.g.blocks[h.idx()].params.clone();
        let s = self.g.states[hs.0 as usize].clone();
        let slots = s
            .slots
            .iter()
            .map(|e| match params.iter().position(|x| *x == e.node()) {
                Some(i) => args[i],
                None => *e,
            })
            .collect();
        Some(self.g.add_state(s.pc, s.nlocals as usize, slots))
    }

    fn hoist(&mut self, h: BlockId) -> bool {
        let Some(&hs) = self.g.entry_states.get(&h) else { return false };
        let mut preds = self.g.blocks[h.idx()].preds.clone();
        preds.sort();
        preds.dedup();
        if preds.is_empty() || preds.iter().any(|&q| !matches!(&self.g.blocks[q.idx()].term, Term::Jump(t) if t.block == h)) {
            return false;
        }
        if self.g.states[hs.0 as usize].slots.iter().any(|e| self.g.nodes[e.node().idx()].kind.phantom()) {
            return false;
        }
        let mut changed = false;
        let params = self.g.blocks[h.idx()].params.clone();
        for (i, &p) in params.iter().enumerate() {
            let Some((c, shape, named)) = self.header_check(h, p) else { continue };
            let latches: Vec<BlockId> = preds.iter().copied().filter(|&q| self.dominates(h, q)).collect();
            let arg_of = |g: &Graph, q: BlockId| match &g.blocks[q.idx()].term {
                Term::Jump(t) => t.args[i].node(),
                _ => unreachable!(),
            };
            if !latches.iter().all(|&q| self.already_checked(q, arg_of(self.g, q), shape, named)) {
                continue;
            }
            let entries: Vec<BlockId> = preds.iter().copied().filter(|q| !latches.contains(q)).collect();
            if entries.is_empty() {
                continue;
            }
            let mut inserted = Vec::new();
            for &q in &entries {
                let arg = arg_of(self.g, q);
                if self.already_checked(q, arg, shape, named) {
                    continue;
                }
                let Some(f) = self.mapped_state(hs, h, q) else { return changed };
                inserted.push((q, arg, f));
            }
            for (q, arg, f) in inserted {
                let pc = self.g.states[f.0 as usize].pc;
                let n = self.g.add_node(q, Kind::CheckShape { shape, named }, vec![Edge::of(arg)], pc);
                self.g.nodes[n.idx()].fs = Some(f);
                self.g.nodes[n.idx()].ty = SpecType::OBJECT;
                if let Term::Jump(t) = &mut self.g.blocks[q.idx()].term {
                    t.args[i] = t.args[i].with_node(n);
                }
            }
            let mut map: Vec<NodeId> = (0..self.g.nodes.len()).map(|k| NodeId(k as u32)).collect();
            map[c.idx()] = p;
            self.g.nodes[c.idx()].dead = true;
            self.g.blocks[h.idx()].insts.retain(|&x| x != c);
            self.g.replace_uses(&map);
            changed = true;
        }
        changed
    }
}

pub fn run(g: &mut Graph) -> bool {
    g.compute_preds();
    let (order, idom) = g.idom();
    let mut phase = TypeCheckHoistingPhase { g, idom };
    let mut changed = false;
    for h in order {
        if phase.g.blocks[h.idx()].loop_head && !phase.g.blocks[h.idx()].params.is_empty() {
            changed |= phase.hoist(h);
        }
    }
    changed
}
