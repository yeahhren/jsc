// Ported from JavaScriptCore dfg/DFGConstantFoldingPhase.cpp, dfg/DFGAbstractValue.cpp and dfg/DFGAbstractInterpreterInlines.h, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::ir::{Graph, Kind, NodeId, SpecType};

#[derive(Clone, Copy, PartialEq, Debug)]
enum AbstractValue {
    Bottom,
    Constant(u64),
    Top,
}

impl AbstractValue {
    fn merge(self, other: AbstractValue) -> AbstractValue {
        match (self, other) {
            (AbstractValue::Bottom, x) | (x, AbstractValue::Bottom) => x,
            (AbstractValue::Constant(a), AbstractValue::Constant(b)) if a == b => self,
            _ => AbstractValue::Top,
        }
    }

    fn number(self) -> Option<f64> {
        match self {
            AbstractValue::Constant(b) if b < overture_engine::value::NUM_LIMIT => Some(f64::from_bits(b)),
            _ => None,
        }
    }
}

fn to_int32(x: f64) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    let t = x.trunc();
    let m = t.rem_euclid(4294967296.0);
    m as u64 as u32 as i32
}

fn fold_num_binop(c: u8, x: f64, y: f64) -> Option<f64> {
    let r = match c {
        0 => x + y,
        1 => x - y,
        2 => x * y,
        3 => x / y,
        4 => {
            if y == 0.0 || !x.is_finite() || x.is_nan() || y.is_nan() {
                f64::NAN
            } else if y.is_infinite() {
                x
            } else {
                x % y
            }
        }
        6 => (to_int32(x) & to_int32(y)) as f64,
        7 => (to_int32(x) | to_int32(y)) as f64,
        8 => (to_int32(x) ^ to_int32(y)) as f64,
        9 => to_int32(x).wrapping_shl(to_int32(y) as u32 & 31) as f64,
        10 => (to_int32(x) >> (to_int32(y) as u32 & 31)) as f64,
        11 => ((to_int32(x) as u32) >> (to_int32(y) as u32 & 31)) as f64,
        _ => return None,
    };
    Some(r)
}

fn number_bits(r: f64) -> u64 {
    if r.is_nan() {
        overture_engine::value::CANON_NAN
    } else {
        r.to_bits()
    }
}

struct ConstantFoldingPhase<'g> {
    g: &'g mut Graph,
    values: Vec<AbstractValue>,
}

impl<'g> ConstantFoldingPhase<'g> {
    fn execute(&self, n: NodeId) -> AbstractValue {
        let node = self.g.node(n);
        match &node.kind {
            Kind::Const(b) => AbstractValue::Constant(*b),
            Kind::NumBinop(c) => {
                let (a, b) = (self.values[node.kids[0].node().idx()], self.values[node.kids[1].node().idx()]);
                match (a.number(), b.number()) {
                    (Some(x), Some(y)) => fold_num_binop(*c, x, y).map_or(AbstractValue::Top, |r| AbstractValue::Constant(number_bits(r))),
                    _ if a == AbstractValue::Bottom || b == AbstractValue::Bottom => AbstractValue::Bottom,
                    _ => AbstractValue::Top,
                }
            }
            Kind::CheckNum | Kind::CheckInt => {
                let a = self.values[node.kids[0].node().idx()];
                let ok = match (node.kind.clone(), a) {
                    (Kind::CheckNum, AbstractValue::Constant(_)) => a.number().is_some(),
                    (Kind::CheckInt, AbstractValue::Constant(b)) => SpecType::of_bits(b).within(SpecType::INTEGRAL),
                    _ => false,
                };
                if ok {
                    a
                } else if a == AbstractValue::Bottom {
                    AbstractValue::Bottom
                } else {
                    AbstractValue::Top
                }
            }
            _ => AbstractValue::Top,
        }
    }

    fn run(mut self) -> bool {
        let order = self.g.rpo();
        let mut changed = true;
        let mut rounds = 0;
        while changed && rounds < 8 {
            changed = false;
            rounds += 1;
            for &b in &order {
                for &p in &self.g.blocks[b.idx()].params.clone() {
                    let mut v = AbstractValue::Bottom;
                    let i = self.g.blocks[b.idx()].params.iter().position(|x| *x == p).unwrap();
                    for &pred in &self.g.blocks[b.idx()].preds.clone() {
                        for t in self.g.blocks[pred.idx()].term.targets() {
                            if t.block == b {
                                v = v.merge(t.args.get(i).map_or(AbstractValue::Top, |e| self.values[e.node().idx()]));
                            }
                        }
                    }
                    if self.g.entry == b || self.g.entry_states.contains_key(&b) && self.g.blocks[b.idx()].preds.is_empty() {
                        v = AbstractValue::Top;
                    }
                    if v != self.values[p.idx()] {
                        self.values[p.idx()] = v;
                        changed = true;
                    }
                }
                for &n in &self.g.blocks[b.idx()].insts.clone() {
                    let v = self.execute(n);
                    if v != self.values[n.idx()] {
                        self.values[n.idx()] = v;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            return false;
        }
        let mut folded = false;
        let mut map: Vec<NodeId> = (0..self.g.nodes.len() as u32).map(NodeId).collect();
        for &b in &order {
            for &n in &self.g.blocks[b.idx()].insts.clone() {
                let AbstractValue::Constant(bits) = self.values[n.idx()] else { continue };
                let node = &self.g.nodes[n.idx()];
                match node.kind {
                    Kind::NumBinop(_) => {
                        let node = &mut self.g.nodes[n.idx()];
                        node.kind = Kind::Const(bits);
                        node.kids.clear();
                        node.fs = None;
                        node.cfs = None;
                        node.fail.clear();
                        node.ty = SpecType::of_bits(bits);
                        folded = true;
                    }
                    Kind::CheckNum | Kind::CheckInt => {
                        map[n.idx()] = node.kids[0].node();
                        self.g.nodes[n.idx()].dead = true;
                        folded = true;
                    }
                    _ => {}
                }
            }
        }
        if folded {
            self.g.replace_uses(&map);
            for b in self.g.live_blocks() {
                let dead: Vec<NodeId> = self.g.blocks[b.idx()].insts.iter().filter(|n| self.g.nodes[n.idx()].dead).copied().collect();
                if !dead.is_empty() {
                    self.g.blocks[b.idx()].insts.retain(|n| !dead.contains(n));
                }
            }
        }
        folded
    }
}

pub fn run(g: &mut Graph) -> bool {
    g.compute_preds();
    let values = vec![AbstractValue::Bottom; g.nodes.len()];
    ConstantFoldingPhase { g, values }.run()
}
