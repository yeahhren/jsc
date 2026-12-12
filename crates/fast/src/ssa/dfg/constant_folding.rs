// Ported from JavaScriptCore dfg/DFGConstantFoldingPhase.cpp, dfg/DFGAbstractValue.cpp and dfg/DFGAbstractInterpreterInlines.h, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::ir::{BlockId, Edge, Graph, Kind, NodeId, SpecType, Target, Term};
use overture_engine::value::{NULL_BITS, NUM_LIMIT, TAG_SHIFT, T_BIG, T_BOOL, T_STR, UNDEFINED_BITS};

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
            AbstractValue::Constant(b) if b < NUM_LIMIT => Some(f64::from_bits(b)),
            _ => None,
        }
    }

    fn boolean(self) -> Option<bool> {
        match self {
            AbstractValue::Constant(b) => to_boolean(b),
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

fn fold_num_compare(c: u8, x: f64, y: f64) -> Option<bool> {
    Some(match c {
        0 | 2 => x == y,
        1 | 3 => x != y,
        4 => x < y,
        5 => x <= y,
        6 => x > y,
        7 => x >= y,
        _ => return None,
    })
}

fn tag(b: u64) -> u64 {
    b >> TAG_SHIFT
}

fn is_nullish(b: u64) -> bool {
    b == UNDEFINED_BITS || b == NULL_BITS
}

fn is_comparable_by_bits(b: u64) -> bool {
    b >= NUM_LIMIT && tag(b) != T_STR && tag(b) != T_BIG
}

fn to_boolean(b: u64) -> Option<bool> {
    if b < NUM_LIMIT {
        let x = f64::from_bits(b);
        return Some(!(x == 0.0 || x.is_nan()));
    }
    if is_nullish(b) {
        return Some(false);
    }
    match tag(b) {
        t if t == T_BOOL => Some(b & 1 == 1),
        t if t == T_STR || t == T_BIG => None,
        _ if b < (T_BOOL << TAG_SHIFT) => None,
        _ => Some(true),
    }
}

fn fold_generic_compare(c: u8, a: u64, b: u64) -> Option<bool> {
    if a < NUM_LIMIT && b < NUM_LIMIT {
        return fold_num_compare(c, f64::from_bits(a), f64::from_bits(b));
    }
    let strict = match c {
        2 | 3 => true,
        0 | 1 => false,
        _ => return None,
    };
    let equal = if strict {
        if (a < NUM_LIMIT) != (b < NUM_LIMIT) {
            if (a < NUM_LIMIT || is_comparable_by_bits(a)) && (b < NUM_LIMIT || is_comparable_by_bits(b)) {
                false
            } else {
                return None;
            }
        } else if is_comparable_by_bits(a) && is_comparable_by_bits(b) {
            a == b
        } else {
            return None;
        }
    } else if is_nullish(a) || is_nullish(b) {
        if is_nullish(a) && is_nullish(b) {
            true
        } else if (a < NUM_LIMIT || is_comparable_by_bits(a)) && (b < NUM_LIMIT || is_comparable_by_bits(b)) {
            false
        } else {
            return None;
        }
    } else if tag(a) == T_BOOL && tag(b) == T_BOOL {
        a == b
    } else {
        return None;
    };
    Some(if c & 1 == 1 { !equal } else { equal })
}

fn number_bits(r: f64) -> u64 {
    if r.is_nan() {
        overture_engine::value::CANON_NAN
    } else {
        r.to_bits()
    }
}

fn bool_bits(v: bool) -> u64 {
    (T_BOOL << TAG_SHIFT) | v as u64
}

struct ConstantFoldingPhase<'g> {
    g: &'g mut Graph,
    values: Vec<AbstractValue>,
    reachable: Vec<bool>,
    branches: bool,
}

impl<'g> ConstantFoldingPhase<'g> {
    fn value(&self, e: Edge) -> AbstractValue {
        self.values[e.node().idx()]
    }

    fn execute(&self, n: NodeId) -> AbstractValue {
        let node = self.g.node(n);
        let kid = |i: usize| self.value(node.kids[i]);
        let any_bottom = node.kids.iter().any(|e| self.value(*e) == AbstractValue::Bottom);
        let folded = |r: Option<u64>| match r {
            Some(b) => AbstractValue::Constant(b),
            None if any_bottom => AbstractValue::Bottom,
            None => AbstractValue::Top,
        };
        match &node.kind {
            Kind::Const(b) => AbstractValue::Constant(*b),
            Kind::NumBinop(c) => {
                let r = match (kid(0).number(), kid(1).number()) {
                    (Some(x), Some(y)) => fold_num_binop(*c, x, y).map(number_bits),
                    _ => None,
                };
                folded(r)
            }
            Kind::NumCmp(c) => {
                let r = match (kid(0).number(), kid(1).number()) {
                    (Some(x), Some(y)) => fold_num_compare(*c, x, y).map(bool_bits),
                    _ => None,
                };
                folded(r)
            }
            Kind::Cmp(c) => {
                let r = match (kid(0), kid(1)) {
                    (AbstractValue::Constant(a), AbstractValue::Constant(b)) => fold_generic_compare(*c, a, b).map(bool_bits),
                    _ => None,
                };
                folded(r)
            }
            Kind::Not => folded(kid(0).boolean().map(|v| bool_bits(!v))),
            Kind::Truthy => folded(kid(0).boolean().map(bool_bits)),
            Kind::IsNullish => folded(match kid(0) {
                AbstractValue::Constant(b) => Some(bool_bits(is_nullish(b))),
                _ => None,
            }),
            Kind::IsUndef => folded(match kid(0) {
                AbstractValue::Constant(b) => Some(bool_bits(b == UNDEFINED_BITS)),
                _ => None,
            }),
            Kind::CheckNum | Kind::CheckInt => {
                let a = kid(0);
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

    fn branch_direction(&self, b: BlockId) -> Option<bool> {
        if !self.branches {
            return None;
        }
        match &self.g.blocks[b.idx()].term {
            Term::Branch { cond, .. } => self.value(*cond).boolean(),
            _ => None,
        }
    }

    fn feasible_targets(&self, b: BlockId) -> Vec<Target> {
        let term = &self.g.blocks[b.idx()].term;
        match term {
            Term::Branch { cond, t, f } => match self.value(*cond) {
                AbstractValue::Bottom if self.branches => Vec::new(),
                _ => match self.branch_direction(b) {
                    Some(true) => vec![t.clone()],
                    Some(false) => vec![f.clone()],
                    None => vec![t.clone(), f.clone()],
                },
            },
            _ => term.targets().into_iter().cloned().collect(),
        }
    }

    fn fixpoint(&mut self, order: &[BlockId]) -> bool {
        self.reachable[self.g.entry.idx()] = true;
        let mut changed = true;
        let mut rounds = 0;
        while changed {
            if rounds >= 32 {
                return false;
            }
            changed = false;
            rounds += 1;
            for &b in order {
                if !self.reachable[b.idx()] {
                    continue;
                }
                let params = self.g.blocks[b.idx()].params.clone();
                for (i, &p) in params.iter().enumerate() {
                    let mut v = AbstractValue::Bottom;
                    for &pred in &self.g.blocks[b.idx()].preds.clone() {
                        if !self.reachable[pred.idx()] {
                            continue;
                        }
                        for t in self.feasible_targets(pred) {
                            if t.block == b {
                                v = v.merge(t.args.get(i).map_or(AbstractValue::Top, |e| self.value(*e)));
                            }
                        }
                    }
                    if b == self.g.entry {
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
                for t in self.feasible_targets(b) {
                    if !self.reachable[t.block.idx()] {
                        self.reachable[t.block.idx()] = true;
                        changed = true;
                    }
                }
            }
        }
        true
    }

    fn constant_node(&mut self, bits: u64) -> NodeId {
        let e = self.g.entry;
        let found = self.g.blocks[e.idx()].insts.iter().copied().find(|&n| !self.g.nodes[n.idx()].dead && self.g.konst(n) == Some(bits));
        if let Some(n) = found {
            return n;
        }
        let n = self.g.make_node(e, Kind::Const(bits), vec![], 0);
        self.g.blocks[e.idx()].insts.insert(0, n);
        self.values.push(AbstractValue::Constant(bits));
        n
    }

    fn convert_to_constant(&mut self, n: NodeId, bits: u64) {
        let node = &mut self.g.nodes[n.idx()];
        node.kind = Kind::Const(bits);
        node.kids.clear();
        node.fs = None;
        node.cfs = None;
        node.fail.clear();
        node.ty = SpecType::of_bits(bits);
    }

    fn run(mut self) -> bool {
        let order = self.g.rpo();
        if !self.fixpoint(&order) {
            return false;
        }
        for &b in &order {
            if !self.reachable[b.idx()] {
                continue;
            }
            if let Term::Branch { cond, .. } = &self.g.blocks[b.idx()].term {
                if self.value(*cond) == AbstractValue::Bottom {
                    return false;
                }
            }
        }
        let mut folded = false;
        let mut map: Vec<NodeId> = (0..self.g.nodes.len() as u32).map(NodeId).collect();
        let mut param_constants = Vec::new();
        for &b in &order {
            if !self.reachable[b.idx()] {
                continue;
            }
            for &p in &self.g.blocks[b.idx()].params {
                if let AbstractValue::Constant(bits) = self.values[p.idx()] {
                    param_constants.push((p, bits));
                }
            }
            for &n in &self.g.blocks[b.idx()].insts.clone() {
                let AbstractValue::Constant(bits) = self.values[n.idx()] else { continue };
                match self.g.nodes[n.idx()].kind {
                    Kind::NumBinop(_) | Kind::NumCmp(_) | Kind::Cmp(_) | Kind::Not => {
                        self.convert_to_constant(n, bits);
                        folded = true;
                    }
                    Kind::CheckNum | Kind::CheckInt => {
                        map[n.idx()] = self.g.nodes[n.idx()].kids[0].node();
                        self.g.nodes[n.idx()].dead = true;
                        folded = true;
                    }
                    _ => {}
                }
            }
        }
        for (p, bits) in param_constants {
            let c = self.constant_node(bits);
            if map.len() < self.g.nodes.len() {
                map.extend((map.len() as u32..self.g.nodes.len() as u32).map(NodeId));
            }
            map[p.idx()] = c;
            folded = true;
        }
        let mut cfg_changed = false;
        for &b in &order {
            if !self.reachable[b.idx()] {
                continue;
            }
            let Some(direction) = self.branch_direction(b) else { continue };
            let Term::Branch { t, f, .. } = self.g.blocks[b.idx()].term.clone() else { continue };
            self.g.blocks[b.idx()].term = Term::Jump(if direction { t } else { f });
            cfg_changed = true;
        }
        if folded {
            self.g.replace_uses(&map);
            for b in self.g.live_blocks() {
                let nodes = &self.g.nodes;
                self.g.blocks[b.idx()].insts.retain(|n| !nodes[n.idx()].dead);
            }
        }
        if cfg_changed {
            self.g.remove_unreachable();
            let dead: Vec<BlockId> = self.g.entry_states.keys().copied().filter(|b| self.g.blocks[b.idx()].dead).collect();
            for b in dead {
                self.g.entry_states.remove(&b);
            }
        }
        folded || cfg_changed
    }
}

pub fn run(g: &mut Graph) -> bool {
    g.compute_preds();
    let mut values = vec![AbstractValue::Top; g.nodes.len()];
    for b in g.live_blocks() {
        let blk = &g.blocks[b.idx()];
        for &n in blk.params.iter().chain(blk.insts.iter()) {
            values[n.idx()] = AbstractValue::Bottom;
        }
    }
    let reachable = vec![false; g.blocks.len()];
    let branches = overture_base::options().ssa_dfg_fold_branches;
    ConstantFoldingPhase { g, values, reachable, branches }.run()
}
