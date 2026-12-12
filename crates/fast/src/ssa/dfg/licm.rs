// Ported from JavaScriptCore dfg/DFGLICMPhase.cpp, BSD-2-Clause, Copyright Apple Inc.
use super::cse::{reads, writes, AbstractHeap, Clobber};
use crate::ssa::ir::{BlockId, FsId, Graph, Kind, NodeId, Repr, Term};
use overture_air::fx::HashSet;

struct LoopData {
    header: BlockId,
    pre_header: Option<BlockId>,
    body: HashSet<BlockId>,
    latches: Vec<BlockId>,
    writes: Vec<AbstractHeap>,
    state: Option<FsId>,
}

struct LICMPhase<'g> {
    g: &'g mut Graph,
    idom: Vec<Option<BlockId>>,
    loops: Vec<LoopData>,
}

fn speculation_free(k: &Kind) -> bool {
    matches!(k, Kind::NumBinop(_) | Kind::NumCmp(_) | Kind::Not)
}

impl<'g> LICMPhase<'g> {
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

    fn find_loops(&mut self, order: &[BlockId]) {
        for &h in order {
            let preds = self.g.blocks[h.idx()].preds.clone();
            let latches: Vec<BlockId> = preds.iter().copied().filter(|&p| self.dominates(h, p)).collect();
            if latches.is_empty() {
                continue;
            }
            let entries: Vec<BlockId> = preds.iter().copied().filter(|p| !latches.contains(p)).collect();
            let mut body = HashSet::default();
            body.insert(h);
            let mut work = latches.clone();
            while let Some(b) = work.pop() {
                if body.insert(b) {
                    work.extend(self.g.blocks[b.idx()].preds.iter().copied());
                }
            }
            let pre_header = match entries.as_slice() {
                [p] if matches!(&self.g.blocks[p.idx()].term, Term::Jump(t) if t.block == h) && self.g.entry_states.contains_key(&h) => Some(*p),
                _ => None,
            };
            let mut w = Vec::new();
            for &b in &body {
                for &n in &self.g.blocks[b.idx()].insts {
                    for x in writes(&self.g.nodes[n.idx()].kind) {
                        if !w.contains(&x) {
                            w.push(x);
                        }
                    }
                }
            }
            self.loops.push(LoopData { header: h, pre_header, body, latches, writes: w, state: None });
        }
    }

    fn pre_header_state(&mut self, l: usize) -> Option<FsId> {
        if let Some(f) = self.loops[l].state {
            return Some(f);
        }
        let (h, p) = (self.loops[l].header, self.loops[l].pre_header?);
        let hs = *self.g.entry_states.get(&h)?;
        let Term::Jump(t) = &self.g.blocks[p.idx()].term else { return None };
        let jargs = t.args.clone();
        let params = self.g.blocks[h.idx()].params.clone();
        let s = self.g.states[hs.0 as usize].clone();
        let slots = s.slots.iter().map(|e| match params.iter().position(|q| *q == e.node()) {
            Some(i) => jargs[i],
            None => *e,
        }).collect();
        let f = self.g.add_state(s.pc, s.nlocals as usize, slots);
        self.loops[l].state = Some(f);
        Some(f)
    }

    fn attempt_hoist(&mut self, from: BlockId, n: NodeId, l: usize) -> bool {
        let Some(pre_header) = self.loops[l].pre_header else { return false };
        let node = &self.g.nodes[n.idx()];
        if node.dead || node.cfs.is_some() || matches!(node.kind, Kind::Const(_) | Kind::Arg(_)) {
            return false;
        }
        let kind = node.kind.clone();
        let clobber = reads(&kind);
        if clobber == Clobber::Other || kind.repr() != Repr::Boxed && !matches!(kind, Kind::EnvCell(_) | Kind::EnvSlot(..) | Kind::CheckGuard(..) | Kind::CheckCallee(_)) {
            return false;
        }
        if matches!(kind, Kind::EnvCell(_))
            && !self.g.blocks[pre_header.idx()].insts.iter().any(|&m| {
                let o = &self.g.nodes[m.idx()];
                !o.dead && matches!(o.kind, Kind::CheckGuard(..)) && o.kids == node.kids
            })
        {
            return false;
        }
        if node.kids.iter().any(|e| self.loops[l].body.contains(&self.g.nodes[e.node().idx()].block)) {
            return false;
        }
        if let Clobber::Read(h) = clobber {
            if self.loops[l].writes.iter().any(|w| w.overlaps(h)) {
                return false;
            }
        }
        let may_exit = kind.exits() || node.fs.is_some();
        let control_equivalent = self.loops[l].latches.iter().all(|&x| self.dominates(from, x));
        if !control_equivalent && (may_exit || !speculation_free(&kind)) {
            return false;
        }
        let fs = if may_exit {
            match self.pre_header_state(l) {
                Some(f) => Some(f),
                None => return false,
            }
        } else {
            None
        };
        self.g.blocks[from.idx()].insts.retain(|&m| m != n);
        let node = &mut self.g.nodes[n.idx()];
        node.block = pre_header;
        if may_exit {
            node.fs = fs;
        }
        self.g.blocks[pre_header.idx()].insts.push(n);
        true
    }

    fn run(mut self) -> bool {
        let order = self.g.rpo();
        self.find_loops(&order);
        if self.loops.is_empty() {
            return false;
        }
        let mut changed = false;
        for &b in &order {
            let mut stack: Vec<usize> = (0..self.loops.len()).filter(|&l| self.loops[l].body.contains(&b)).collect();
            if stack.is_empty() {
                continue;
            }
            stack.sort_by_key(|&l| std::cmp::Reverse(self.loops[l].body.len()));
            for n in self.g.blocks[b.idx()].insts.clone() {
                if self.g.nodes[n.idx()].kind == Kind::ForcePoint {
                    break;
                }
                for &l in &stack {
                    if self.attempt_hoist(b, n, l) {
                        changed = true;
                        break;
                    }
                }
            }
        }
        changed
    }
}

pub fn run(g: &mut Graph) -> bool {
    g.compute_preds();
    let (_, idom) = g.idom();
    LICMPhase { g, idom, loops: Vec::new() }.run()
}
