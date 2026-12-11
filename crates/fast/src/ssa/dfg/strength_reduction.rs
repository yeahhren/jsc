// Ported from JavaScriptCore dfg/DFGStrengthReductionPhase.cpp, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::ir::{BlockId, Edge, Graph, Kind, NodeId, SpecType, Term};

fn safe_reciprocal_for_div_by_const(c: f64) -> Option<f64> {
    if !c.is_normal() || c.to_bits() & ((1u64 << 52) - 1) != 0 {
        return None;
    }
    let r = 1.0 / c;
    if !r.is_normal() || r.to_bits() & ((1u64 << 52) - 1) != 0 || r * c != 1.0 {
        return None;
    }
    Some(r)
}

struct StrengthReductionPhase<'g> {
    g: &'g mut Graph,
    map: Vec<NodeId>,
    changed: bool,
}

impl<'g> StrengthReductionPhase<'g> {
    fn number(&self, e: Edge) -> Option<f64> {
        self.g.konst(e.node()).filter(|b| *b < overture_engine::value::NUM_LIMIT).map(f64::from_bits)
    }

    fn is_int32_constant(&self, e: Edge, v: i32) -> bool {
        self.number(e).is_some_and(|x| x == v as f64 && !(x == 0.0 && x.is_sign_negative()))
    }

    fn within(&self, e: Edge, t: SpecType) -> bool {
        let ty = self.g.ty(e.node());
        !ty.is_none() && ty.within(t)
    }

    fn insert_constant(&mut self, bits: u64) -> NodeId {
        let e = self.g.entry;
        if let Some(n) = self.g.blocks[e.idx()].insts.iter().copied().find(|&n| !self.g.nodes[n.idx()].dead && self.g.konst(n) == Some(bits)) {
            return n;
        }
        let n = self.g.make_node(e, Kind::Const(bits), vec![], 0);
        self.g.blocks[e.idx()].insts.insert(0, n);
        self.map.push(n);
        n
    }

    fn convert_to_identity_over_child1(&mut self, n: NodeId) {
        let kid = self.g.nodes[n.idx()].kids[0].node();
        self.map[n.idx()] = kid;
        self.g.nodes[n.idx()].dead = true;
        self.changed = true;
    }

    fn handle_commutativity(&mut self, n: NodeId) {
        let node = &self.g.nodes[n.idx()];
        let (a, b) = (node.kids[0], node.kids[1]);
        if self.g.konst(a.node()).is_some() && self.g.konst(b.node()).is_none() {
            self.g.nodes[n.idx()].kids.swap(0, 1);
            self.changed = true;
        }
    }

    fn handle_node(&mut self, n: NodeId) {
        let Kind::NumBinop(c) = self.g.nodes[n.idx()].kind else {
            if self.g.nodes[n.idx()].kind == Kind::Not {
                self.handle_not(n);
            }
            return;
        };
        let int_spec = self.g.nodes[n.idx()].fs.is_some();
        match c {
            0 | 2 | 6 | 7 | 8 => self.handle_commutativity(n),
            _ => {}
        }
        let (a, b) = (self.g.nodes[n.idx()].kids[0], self.g.nodes[n.idx()].kids[1]);
        match c {
            7 | 8 if self.within(a, SpecType::INT32) && self.is_int32_constant(b, 0) => self.convert_to_identity_over_child1(n),
            6 if self.within(a, SpecType::INT32) && self.is_int32_constant(b, -1) => self.convert_to_identity_over_child1(n),
            9 | 10 if self.within(a, SpecType::INT32) && self.number(b).is_some_and(|y| y.is_finite() && y.fract() == 0.0 && (y as i64) & 0x1f == 0) => {
                self.convert_to_identity_over_child1(n)
            }
            0 if self.within(a, SpecType::INTEGRAL) && self.is_int32_constant(b, 0) => self.convert_to_identity_over_child1(n),
            0 if self.number(b).is_some_and(|y| y == 0.0 && y.is_sign_negative()) => self.convert_to_identity_over_child1(n),
            1 if self.number(b).is_some_and(|y| y == 0.0 && !y.is_sign_negative()) => self.convert_to_identity_over_child1(n),
            2 if self.number(b) == Some(1.0) => self.convert_to_identity_over_child1(n),
            3 if self.number(b) == Some(1.0) => self.convert_to_identity_over_child1(n),
            2 if self.number(b) == Some(2.0) => {
                let node = &mut self.g.nodes[n.idx()];
                node.kind = Kind::NumBinop(0);
                node.kids[1] = node.kids[0];
                self.changed = true;
            }
            3 if !int_spec => {
                if let Some(r) = self.number(b).and_then(safe_reciprocal_for_div_by_const) {
                    let k = self.insert_constant(r.to_bits());
                    let node = &mut self.g.nodes[n.idx()];
                    node.kind = Kind::NumBinop(2);
                    node.kids[1] = Edge::of(k);
                    self.changed = true;
                }
            }
            _ => {}
        }
    }

    fn handle_not(&mut self, n: NodeId) {
        let kid = self.g.nodes[n.idx()].kids[0].node();
        match self.g.nodes[kid.idx()].kind.clone() {
            Kind::Not => {
                let inner = self.g.nodes[kid.idx()].kids[0];
                if self.within(inner, SpecType::BOOL) {
                    self.map[n.idx()] = inner.node();
                    self.g.nodes[n.idx()].dead = true;
                    self.changed = true;
                }
            }
            Kind::NumCmp(c @ 0..=3) => {
                let kids = self.g.nodes[kid.idx()].kids.clone();
                let node = &mut self.g.nodes[n.idx()];
                node.kind = Kind::NumCmp(c ^ 1);
                node.kids = kids;
                node.ty = SpecType::BOOL;
                self.changed = true;
            }
            _ => {}
        }
    }

    fn handle_branch(&mut self, b: BlockId) {
        loop {
            let Term::Branch { cond, .. } = &self.g.blocks[b.idx()].term else { return };
            let truthy = cond.node();
            if self.g.nodes[truthy.idx()].kind != Kind::Truthy {
                return;
            }
            let inner = self.g.nodes[truthy.idx()].kids[0].node();
            if self.g.nodes[inner.idx()].kind != Kind::Not {
                return;
            }
            let operand = self.g.nodes[inner.idx()].kids[0];
            let pc = self.g.nodes[truthy.idx()].pc;
            let fresh = self.g.add_node(b, Kind::Truthy, vec![operand], pc);
            self.map.push(fresh);
            let Term::Branch { t, f, .. } = self.g.blocks[b.idx()].term.clone() else { return };
            self.g.blocks[b.idx()].term = Term::Branch { cond: Edge::of(fresh), t: f, f: t };
            self.changed = true;
        }
    }

    fn run(mut self) -> bool {
        for b in self.g.rpo() {
            for n in self.g.blocks[b.idx()].insts.clone() {
                if !self.g.nodes[n.idx()].dead {
                    self.handle_node(n);
                }
            }
            self.handle_branch(b);
        }
        if self.changed {
            self.g.replace_uses(&self.map);
            for b in self.g.live_blocks() {
                let nodes = &self.g.nodes;
                self.g.blocks[b.idx()].insts.retain(|n| !nodes[n.idx()].dead);
            }
        }
        self.changed
    }
}

pub fn run(g: &mut Graph) -> bool {
    let map = (0..g.nodes.len() as u32).map(NodeId).collect();
    StrengthReductionPhase { g, map, changed: false }.run()
}
