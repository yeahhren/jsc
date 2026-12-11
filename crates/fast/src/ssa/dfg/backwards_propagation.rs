// Ported from JavaScriptCore dfg/DFGBackwardsPropagationPhase.cpp, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::ir::{Graph, Kind, NodeId, SpecType};
use overture_air::fx::HashSet;

const NEEDS_NEG_ZERO: u8 = 1;

struct BackwardsPropagationPhase<'g> {
    g: &'g Graph,
    flags: Vec<u8>,
}

impl<'g> BackwardsPropagationPhase<'g> {
    fn is_not_neg_zero(&self, n: NodeId) -> bool {
        if let Some(bits) = self.g.konst(n) {
            return bits != (-0.0f64).to_bits();
        }
        let node = self.g.node(n);
        let t = node.ty;
        !t.is_none()
            && t.within(SpecType::INTEGRAL)
            && match node.kind {
                Kind::NumBinop(0..=1) => node.fs.is_some(),
                Kind::NumBinop(6..=11) | Kind::GetLength => true,
                _ => false,
            }
    }

    fn merge_child(&mut self, n: NodeId, flags: u8) -> bool {
        let old = self.flags[n.idx()];
        self.flags[n.idx()] |= flags;
        old != self.flags[n.idx()]
    }

    fn propagate(&mut self, n: NodeId) -> bool {
        let node = self.g.node(n);
        let flags = self.flags[n.idx()];
        let mut changed = false;
        match &node.kind {
            Kind::NumCmp(_) | Kind::Truthy | Kind::Not | Kind::IsNullish | Kind::IsUndef => {}
            Kind::NumBinop(6..=11) => {}
            Kind::CheckInt | Kind::CheckNum => {
                changed |= self.merge_child(node.kids[0].node(), flags);
            }
            Kind::LoadElem | Kind::LoadElemObj | Kind::CharCodeAt | Kind::GetElem | Kind::SetElem => {
                for (i, e) in node.kids.iter().enumerate() {
                    if i != 1 {
                        changed |= self.merge_child(e.node(), NEEDS_NEG_ZERO);
                    }
                }
            }
            Kind::NumBinop(c @ 0..=1) => {
                let (a, b) = (node.kids[0].node(), node.kids[1].node());
                let ignores = node.fs.is_some() || self.is_not_neg_zero(a) || (*c == 0 && self.is_not_neg_zero(b));
                let f = if ignores { flags & !NEEDS_NEG_ZERO } else { flags };
                changed |= self.merge_child(a, f);
                changed |= self.merge_child(b, f);
            }
            _ => {
                for e in &node.kids {
                    changed |= self.merge_child(e.node(), NEEDS_NEG_ZERO);
                }
            }
        }
        changed
    }

    fn run(mut self) -> HashSet<NodeId> {
        let live = self.g.live_blocks();
        let mark_state = |flags: &mut Vec<u8>, f: crate::ssa::ir::FsId| {
            for e in &self.g.states[f.0 as usize].slots {
                flags[e.node().idx()] |= NEEDS_NEG_ZERO;
            }
        };
        let mut flags = std::mem::take(&mut self.flags);
        for &f in self.g.entry_states.values() {
            mark_state(&mut flags, f);
        }
        for &b in &live {
            let blk = &self.g.blocks[b.idx()];
            for &n in &blk.insts {
                let node = self.g.node(n);
                for f in [node.fs, node.cfs].into_iter().flatten() {
                    mark_state(&mut flags, f);
                }
            }
            for e in blk.term.uses() {
                flags[e.node().idx()] |= NEEDS_NEG_ZERO;
            }
            if let Some(f) = blk.term.fs() {
                mark_state(&mut flags, f);
            }
        }
        self.flags = flags;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in live.iter().rev() {
                for &n in self.g.blocks[b.idx()].insts.iter().rev() {
                    changed |= self.propagate(n);
                }
            }
        }
        let mut out = HashSet::default();
        for &b in &live {
            for &n in &self.g.blocks[b.idx()].insts {
                let node = self.g.node(n);
                if matches!(node.kind, Kind::NumBinop(2)) && node.fs.is_some() && self.flags[n.idx()] & NEEDS_NEG_ZERO == 0 {
                    out.insert(n);
                }
            }
        }
        out
    }
}

pub fn run(g: &Graph) -> HashSet<NodeId> {
    let flags = vec![0; g.nodes.len()];
    BackwardsPropagationPhase { g, flags }.run()
}
