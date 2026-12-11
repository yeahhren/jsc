// Ported from JavaScriptCore dfg/DFGCSEPhase.cpp, dfg/DFGClobberize.h and dfg/DFGAbstractHeap.h, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::ir::{BlockId, Graph, Kind, NodeId, SpecType};
use overture_air::fx::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AbstractHeap {
    World,
    Misc,
    Slot(u32),
    Elems,
    Env(u32),
}

impl AbstractHeap {
    pub fn overlaps(self, other: AbstractHeap) -> bool {
        match (self, other) {
            (AbstractHeap::World, _) | (_, AbstractHeap::World) => true,
            (AbstractHeap::Slot(a), AbstractHeap::Slot(b)) => a == b,
            (AbstractHeap::Elems, AbstractHeap::Elems) => true,
            (AbstractHeap::Elems, AbstractHeap::Slot(0)) | (AbstractHeap::Slot(0), AbstractHeap::Elems) => true,
            (AbstractHeap::Env(a), AbstractHeap::Env(b)) => a == b,
            (AbstractHeap::Misc, AbstractHeap::Misc) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Clobber {
    Pure,
    Read(AbstractHeap),
    Other,
}

pub fn reads(k: &Kind) -> Clobber {
    match k {
        Kind::Const(_)
        | Kind::Arg(_)
        | Kind::NumBinop(_)
        | Kind::NumCmp(_)
        | Kind::Not
        | Kind::Truthy
        | Kind::IsNullish
        | Kind::IsUndef
        | Kind::CheckNum
        | Kind::CheckInt
        | Kind::CheckCallee(_)
        | Kind::EnvCell(_) => Clobber::Pure,
        Kind::Tni(_) if k.pure() => Clobber::Pure,
        Kind::Tni(_) if k.tni_reads_only() => Clobber::Read(AbstractHeap::World),
        Kind::GetByOffset { idx, .. } => Clobber::Read(AbstractHeap::Slot(*idx)),
        Kind::GetLength | Kind::LoadElem | Kind::LoadElemObj => Clobber::Read(AbstractHeap::Elems),
        Kind::GetEnvVar(_, s, _) => Clobber::Read(AbstractHeap::Env(*s)),
        Kind::CheckShape { .. } | Kind::LoadGlobal { .. } | Kind::EnvSlot(..) | Kind::CheckGuard(..) => Clobber::Read(AbstractHeap::Misc),
        _ => Clobber::Other,
    }
}

pub fn writes(k: &Kind) -> Vec<AbstractHeap> {
    match k {
        Kind::Tick => Vec::new(),
        Kind::PutByOffset { idx, .. } => vec![AbstractHeap::Slot(*idx)],
        Kind::PushNum => vec![AbstractHeap::Elems],
        Kind::SetEnvVar(_, s, _) => vec![AbstractHeap::Env(*s)],
        Kind::NewObject(_) | Kind::NewArray | Kind::Closure(_) => Vec::new(),
        _ if k.writes_heap() || k.may_throw() => vec![AbstractHeap::World],
        _ => Vec::new(),
    }
}

type HeapLocation = (Kind, Vec<NodeId>, bool);

#[derive(Default, Clone)]
struct ImpureBlockData {
    writes: Vec<AbstractHeap>,
    available_at_tail: HashMap<HeapLocation, (NodeId, AbstractHeap)>,
    did_visit: bool,
}

impl ImpureBlockData {
    fn clobber(&mut self, heap: AbstractHeap) {
        self.available_at_tail.retain(|_, (_, h)| !h.overlaps(heap));
    }

    fn writes_overlap(&self, heap: AbstractHeap) -> bool {
        self.writes.iter().any(|w| w.overlaps(heap))
    }
}

struct GlobalCSEPhase<'g> {
    g: &'g mut Graph,
    idom: Vec<Option<BlockId>>,
    impure: Vec<ImpureBlockData>,
    pure_values: HashMap<HeapLocation, Vec<NodeId>>,
    map: Vec<NodeId>,
    writes_so_far: Vec<AbstractHeap>,
    changed: bool,
}

impl<'g> GlobalCSEPhase<'g> {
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

    fn strictly_dominates(&self, a: BlockId, b: BlockId) -> bool {
        a != b && self.dominates(a, b)
    }

    fn resolve(&self, mut n: NodeId) -> NodeId {
        while self.map[n.idx()] != n {
            n = self.map[n.idx()];
        }
        n
    }

    fn location(&self, n: NodeId) -> HeapLocation {
        let node = &self.g.nodes[n.idx()];
        (node.kind.clone(), node.kids.iter().map(|e| self.resolve(e.node())).collect(), node.fs.is_some())
    }

    fn replace(&mut self, n: NodeId, with: NodeId) {
        self.map[n.idx()] = with;
        self.g.nodes[n.idx()].dead = true;
        self.changed = true;
    }

    fn find_replacement(&mut self, block: BlockId, location: &HeapLocation, heap: AbstractHeap) -> Option<NodeId> {
        if let Some(&(m, _)) = self.impure[block.idx()].available_at_tail.get(location) {
            return Some(m);
        }
        if self.writes_so_far.iter().any(|w| w.overlaps(heap)) {
            return None;
        }
        let mut worklist = Vec::new();
        let mut seen_list = Vec::new();
        let mut seen = vec![false; self.g.blocks.len()];
        for &p in &self.g.blocks[block.idx()].preds {
            if !seen[p.idx()] {
                worklist.push(p);
                seen[p.idx()] = true;
            }
        }
        let mut found = None;
        while let Some(b) = worklist.pop() {
            seen_list.push(b);
            if self.strictly_dominates(b, block) {
                if !self.impure[b.idx()].did_visit {
                    return None;
                }
                if let Some(&(m, _)) = self.impure[b.idx()].available_at_tail.get(location) {
                    found = Some(m);
                    continue;
                }
            }
            if self.impure[b.idx()].writes_overlap(heap) {
                return None;
            }
            for &p in &self.g.blocks[b.idx()].preds {
                if !seen[p.idx()] {
                    worklist.push(p);
                    seen[p.idx()] = true;
                }
            }
        }
        let m = found?;
        for b in seen_list {
            self.impure[b.idx()].available_at_tail.insert(location.clone(), (m, heap));
        }
        self.impure[block.idx()].available_at_tail.insert(location.clone(), (m, heap));
        Some(m)
    }

    fn def_pure(&mut self, block: BlockId, n: NodeId) -> bool {
        let location = self.location(n);
        let candidates = self.pure_values.entry(location.clone()).or_default().clone();
        for &c in candidates.iter().rev() {
            if self.dominates(self.g.nodes[c.idx()].block, block) {
                self.replace(n, c);
                return true;
            }
        }
        self.pure_values.get_mut(&location).unwrap().push(n);
        false
    }

    fn def_heap(&mut self, block: BlockId, n: NodeId, heap: AbstractHeap) -> bool {
        let location = self.location(n);
        if let Some(m) = self.find_replacement(block, &location, heap) {
            self.replace(n, m);
            return true;
        }
        self.impure[block.idx()].available_at_tail.insert(location, (n, heap));
        false
    }

    fn write(&mut self, block: BlockId, heap: AbstractHeap) {
        self.impure[block.idx()].clobber(heap);
        self.writes_so_far.push(heap);
    }

    fn run(mut self) -> bool {
        let order = self.g.rpo();
        for &b in &order {
            let mut w = Vec::new();
            for &n in &self.g.blocks[b.idx()].insts {
                for h in writes(&self.g.nodes[n.idx()].kind) {
                    if !w.contains(&h) {
                        w.push(h);
                    }
                }
            }
            self.impure[b.idx()].writes = w;
        }
        for &b in &order {
            self.writes_so_far.clear();
            let mut keep = Vec::new();
            for n in self.g.blocks[b.idx()].insts.clone() {
                if self.g.nodes[n.idx()].dead {
                    continue;
                }
                let kids: Vec<_> = self.g.nodes[n.idx()].kids.iter().map(|e| e.with_node(self.resolve(e.node()))).collect();
                self.g.nodes[n.idx()].kids = kids;
                let kind = self.g.nodes[n.idx()].kind.clone();
                let replaced = match reads(&kind) {
                    Clobber::Pure => self.def_pure(b, n),
                    Clobber::Read(h) => self.def_heap(b, n, h),
                    Clobber::Other => false,
                };
                if replaced {
                    continue;
                }
                for h in writes(&kind) {
                    self.write(b, h);
                }
                if let Kind::SetEnvVar(h, s, _) = kind {
                    let ks = &self.g.nodes[n.idx()].kids;
                    let (a, v) = (self.resolve(ks[1].node()), self.resolve(ks[2].node()));
                    let heap = AbstractHeap::Env(s);
                    self.impure[b.idx()].available_at_tail.insert((Kind::GetEnvVar(h, s, false), vec![a], true), (v, heap));
                    if self.g.nodes[v.idx()].ty.within(SpecType::NUMBER) {
                        self.impure[b.idx()].available_at_tail.insert((Kind::GetEnvVar(h, s, true), vec![a], true), (v, heap));
                    }
                }
                keep.push(n);
            }
            self.g.blocks[b.idx()].insts = keep;
            self.impure[b.idx()].did_visit = true;
        }
        if self.changed {
            self.g.replace_uses(&self.map);
        }
        self.changed
    }
}

pub fn run(g: &mut Graph) -> bool {
    g.compute_preds();
    let (_, idom) = g.idom();
    let impure = vec![ImpureBlockData::default(); g.blocks.len()];
    let map = (0..g.nodes.len() as u32).map(NodeId).collect();
    let changed = GlobalCSEPhase { g, idom, impure, pure_values: HashMap::default(), map, writes_so_far: Vec::new(), changed: false }.run();
    crate::ssa::passes::gvn::dce(g);
    changed
}
