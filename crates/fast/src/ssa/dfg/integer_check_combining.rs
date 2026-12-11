// Ported from JavaScriptCore dfg/DFGIntegerCheckCombiningPhase.cpp, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::ir::{BlockId, Graph, Kind, NodeId, SpecType};
use overture_air::fx::{HashMap, HashSet};

#[derive(Clone, Copy)]
struct RangeKeyAndAddend {
    node: NodeId,
    block: BlockId,
    index: usize,
    addend: i64,
}

struct IntegerCheckCombiningPhase<'g> {
    g: &'g Graph,
    idom: Vec<Option<BlockId>>,
}

impl<'g> IntegerCheckCombiningPhase<'g> {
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

    fn executes_before(&self, a: &RangeKeyAndAddend, b: &RangeKeyAndAddend) -> bool {
        if a.block == b.block {
            a.index < b.index
        } else {
            self.dominates(a.block, b.block)
        }
    }

    fn int32_constant(&self, n: NodeId) -> Option<i64> {
        let bits = self.g.konst(n)?;
        if bits >= overture_engine::value::NUM_LIMIT {
            return None;
        }
        let x = f64::from_bits(bits);
        if x.fract() == 0.0 && x.abs() < 2147483648.0 {
            Some(x as i64)
        } else {
            None
        }
    }

    fn range_key_and_addend(&self, n: NodeId) -> Option<(NodeId, i64)> {
        let node = self.g.node(n);
        let Kind::NumBinop(c @ 0..=1) = node.kind else { return None };
        if node.fs.is_none() {
            return None;
        }
        let (a, b) = (node.kids[0].node(), node.kids[1].node());
        let integral = |x: NodeId| {
            let t = self.g.ty(x);
            !t.is_none() && t.within(SpecType::INTEGRAL)
        };
        match (self.int32_constant(a), self.int32_constant(b)) {
            (_, Some(k)) if integral(a) => Some((a, if c == 0 { k } else { -k })),
            (Some(k), None) if c == 0 && integral(b) => Some((b, k)),
            _ => None,
        }
    }

    fn run(&self) -> HashSet<NodeId> {
        let mut ranges: HashMap<NodeId, Vec<RangeKeyAndAddend>> = HashMap::default();
        for b in self.g.rpo() {
            for (index, &n) in self.g.blocks[b.idx()].insts.iter().enumerate() {
                if let Some((source, addend)) = self.range_key_and_addend(n) {
                    ranges.entry(source).or_default().push(RangeKeyAndAddend { node: n, block: b, index, addend });
                }
            }
        }
        let mut unchecked = HashSet::default();
        for list in ranges.values() {
            if list.len() < 2 {
                continue;
            }
            for r in list {
                let covered = list.iter().any(|o| {
                    o.node != r.node && self.executes_before(o, r) && (o.addend.signum() == r.addend.signum() || r.addend == 0) && o.addend.abs() >= r.addend.abs()
                });
                if covered {
                    unchecked.insert(r.node);
                }
            }
        }
        unchecked
    }
}

pub fn run(g: &Graph) -> HashSet<NodeId> {
    let (_, idom) = g.idom();
    IntegerCheckCombiningPhase { g, idom }.run()
}
