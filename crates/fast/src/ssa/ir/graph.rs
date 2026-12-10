use super::node::*;
use super::types::SpecType;

#[derive(Clone, Debug)]
pub struct Target {
    pub block: BlockId,
    pub args: Vec<Edge>,
}

#[derive(Clone, Debug)]
pub enum Term {
    None,
    Jump(Target),
    Branch { cond: Edge, t: Target, f: Target },
    Return(Edge),
    Throw { v: Edge, cfs: Option<FsId> },
    Exit(FsId),
}

impl Term {
    pub fn targets(&self) -> Vec<&Target> {
        match self {
            Term::Jump(t) => vec![t],
            Term::Branch { t, f, .. } => vec![t, f],
            _ => Vec::new(),
        }
    }

    pub fn targets_mut(&mut self) -> Vec<&mut Target> {
        match self {
            Term::Jump(t) => vec![t],
            Term::Branch { t, f, .. } => vec![t, f],
            _ => Vec::new(),
        }
    }

    pub fn uses(&self) -> Vec<Edge> {
        match self {
            Term::Jump(t) => t.args.clone(),
            Term::Branch { cond, t, f } => {
                let mut v = vec![*cond];
                v.extend(t.args.iter().copied());
                v.extend(f.args.iter().copied());
                v
            }
            Term::Return(e) => vec![*e],
            Term::Throw { v, .. } => vec![*v],
            _ => Vec::new(),
        }
    }

    pub fn edges_mut(&mut self) -> Vec<&mut Edge> {
        match self {
            Term::Jump(t) => t.args.iter_mut().collect(),
            Term::Branch { cond, t, f } => {
                let mut v = vec![cond];
                v.extend(t.args.iter_mut());
                v.extend(f.args.iter_mut());
                v
            }
            Term::Return(e) => vec![e],
            Term::Throw { v, .. } => vec![v],
            _ => Vec::new(),
        }
    }

    pub fn fs(&self) -> Option<FsId> {
        match self {
            Term::Throw { cfs, .. } => *cfs,
            Term::Exit(f) => Some(*f),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub params: Vec<NodeId>,
    pub insts: Vec<NodeId>,
    pub term: Term,
    pub preds: Vec<BlockId>,
    pub pc: Option<u32>,
    pub loop_head: bool,
    pub cold: bool,
    pub fail: Vec<NodeId>,
    pub dead: bool,
}

#[derive(Clone, Debug)]
pub struct FrameState {
    pub pc: u32,
    pub nlocals: u32,
    pub slots: Vec<Edge>,
}

pub struct Graph {
    pub nodes: Vec<Node>,
    pub blocks: Vec<Block>,
    pub states: Vec<FrameState>,
    pub entry: BlockId,
    pub undef: NodeId,
    pub exc: NodeId,
    pub length_idx: Option<u32>,
    pub osr: Option<u32>,
    pub entry_states: std::collections::HashMap<BlockId, FsId>,
}

impl Graph {
    pub fn new() -> Graph {
        let mut g = Graph {
            nodes: Vec::new(),
            blocks: Vec::new(),
            states: Vec::new(),
            entry: BlockId(0),
            undef: NodeId(0),
            exc: NodeId(0),
            length_idx: None, osr: None, entry_states: std::collections::HashMap::new(),
        };
        let e = g.add_block(None);
        g.entry = e;
        g.undef = g.add_node(e, Kind::Const(overture_engine::value::UNDEFINED_BITS), vec![], 0);
        g.exc = g.make_node(e, Kind::ExcValue, vec![], 0);
        g
    }

    pub fn add_block(&mut self, pc: Option<u32>) -> BlockId {
        let id = BlockId(self.blocks.len() as u32);
        self.blocks.push(Block {
            params: Vec::new(),
            insts: Vec::new(),
            term: Term::None,
            preds: Vec::new(),
            pc,
            loop_head: false,
            cold: false,
            fail: Vec::new(),
            dead: false,
        });
        id
    }

    pub fn make_node(&mut self, b: BlockId, kind: Kind, kids: Vec<Edge>, pc: u32) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        let ty = kind.result_type();
        self.nodes.push(Node { kind, kids, block: b, pc, fs: None, cfs: None, ty, fail: Vec::new(), dead: false });
        id
    }

    pub fn add_node(&mut self, b: BlockId, kind: Kind, kids: Vec<Edge>, pc: u32) -> NodeId {
        let id = self.make_node(b, kind, kids, pc);
        self.blocks[b.idx()].insts.push(id);
        id
    }

    pub fn add_param(&mut self, b: BlockId) -> NodeId {
        let pc = self.blocks[b.idx()].pc.unwrap_or(0);
        let id = self.make_node(b, Kind::Param, vec![], pc);
        self.blocks[b.idx()].params.push(id);
        id
    }

    pub fn add_state(&mut self, pc: u32, nlocals: usize, slots: Vec<Edge>) -> FsId {
        let id = FsId(self.states.len() as u32);
        self.states.push(FrameState { pc, nlocals: nlocals as u32, slots });
        id
    }

    pub fn node(&self, n: NodeId) -> &Node {
        &self.nodes[n.idx()]
    }

    pub fn kind(&self, n: NodeId) -> &Kind {
        &self.nodes[n.idx()].kind
    }

    pub fn block(&self, b: BlockId) -> &Block {
        &self.blocks[b.idx()]
    }

    pub fn ty(&self, n: NodeId) -> SpecType {
        self.nodes[n.idx()].ty
    }

    pub fn konst(&self, n: NodeId) -> Option<u64> {
        match self.kind(n) {
            Kind::Const(b) => Some(*b),
            _ => None,
        }
    }

    pub fn may_rc(&self, n: NodeId) -> bool {
        let node = self.node(n);
        node.kind.repr() == Repr::Boxed && node.ty.overlaps(SpecType::REFCOUNTED)
    }

    pub fn owned(&self, n: NodeId) -> bool {
        self.node(n).kind.owned_result() && self.may_rc(n)
    }

    pub fn live_blocks(&self) -> Vec<BlockId> {
        (0..self.blocks.len()).map(|i| BlockId(i as u32)).filter(|b| !self.blocks[b.idx()].dead).collect()
    }

    pub fn succs(&self, b: BlockId) -> Vec<BlockId> {
        self.blocks[b.idx()].term.targets().iter().map(|t| t.block).collect()
    }

    pub fn compute_preds(&mut self) {
        for b in self.blocks.iter_mut() {
            b.preds.clear();
        }
        for b in self.live_blocks() {
            for s in self.succs(b) {
                self.blocks[s.idx()].preds.push(b);
            }
        }
    }

    pub fn rpo(&self) -> Vec<BlockId> {
        let n = self.blocks.len();
        let mut seen = vec![false; n];
        let mut post = Vec::new();
        let mut stack: Vec<(BlockId, usize)> = vec![(self.entry, 0)];
        seen[self.entry.idx()] = true;
        while let Some((b, i)) = stack.pop() {
            let ss = self.succs(b);
            if i < ss.len() {
                stack.push((b, i + 1));
                let s = ss[i];
                if !seen[s.idx()] {
                    seen[s.idx()] = true;
                    stack.push((s, 0));
                }
            } else {
                post.push(b);
            }
        }
        post.reverse();
        post
    }

    pub fn remove_unreachable(&mut self) {
        let order = self.rpo();
        let mut keep = vec![false; self.blocks.len()];
        for b in &order {
            keep[b.idx()] = true;
        }
        for (i, b) in self.blocks.iter_mut().enumerate() {
            if !keep[i] && !b.dead {
                b.dead = true;
                for n in b.insts.iter().chain(b.params.iter()) {
                    self.nodes[n.idx()].dead = true;
                }
            }
        }
        self.compute_preds();
    }

    pub fn idom(&self) -> (Vec<BlockId>, Vec<Option<BlockId>>) {
        let order = self.rpo();
        let mut num = vec![usize::MAX; self.blocks.len()];
        for (i, b) in order.iter().enumerate() {
            num[b.idx()] = i;
        }
        let mut idom: Vec<Option<BlockId>> = vec![None; self.blocks.len()];
        idom[self.entry.idx()] = Some(self.entry);
        let mut changed = true;
        while changed {
            changed = false;
            for &b in order.iter().skip(1) {
                let mut new: Option<BlockId> = None;
                for &p in &self.blocks[b.idx()].preds {
                    if num[p.idx()] == usize::MAX || idom[p.idx()].is_none() {
                        continue;
                    }
                    new = Some(match new {
                        None => p,
                        Some(mut a) => {
                            let mut c = p;
                            while a != c {
                                while num[a.idx()] > num[c.idx()] {
                                    a = idom[a.idx()].unwrap();
                                }
                                while num[c.idx()] > num[a.idx()] {
                                    c = idom[c.idx()].unwrap();
                                }
                            }
                            a
                        }
                    });
                }
                if new.is_some() && idom[b.idx()] != new {
                    idom[b.idx()] = new;
                    changed = true;
                }
            }
        }
        (order, idom)
    }

    pub fn replace_uses(&mut self, map: &[NodeId]) {
        let f = |e: &mut Edge| {
            let mut n = e.node();
            while map[n.idx()] != n {
                n = map[n.idx()];
            }
            *e = e.with_node(n);
        };
        for node in self.nodes.iter_mut() {
            for e in node.kids.iter_mut() {
                f(e);
            }
        }
        for b in self.blocks.iter_mut() {
            for e in b.term.edges_mut() {
                f(e);
            }
        }
        for s in self.states.iter_mut() {
            for e in s.slots.iter_mut() {
                f(e);
            }
        }
    }

    pub fn state_of_term(&self, b: BlockId) -> Option<FsId> {
        self.blocks[b.idx()].term.fs()
    }
}
