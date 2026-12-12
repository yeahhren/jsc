mod cost;
mod graph;
mod rules;

use self::graph::{is_commutative, result_type, ClassId, EGraph, ENode, Op};
use self::rules::{instantiate, node_mask, root_mask, search, Match, RULES};
use crate::opcode::*;
use crate::origin::Origin;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::value::{BlockId, ValueId};
use overture_air::fx::{HashMap, HashSet};

const ITERATION_LIMIT: usize = 8;
const NODE_LIMIT: usize = 60_000;
const NODE_GROWTH: usize = 8;
const MATCH_LIMIT: usize = 4_000;
const MAX_DEPTH: u32 = 6;
const SITE_BUDGET: usize = 2_000;

fn is_pure_opcode(op: Opcode) -> bool {
    matches!(
        op,
        Add | Sub
            | Mul
            | Neg
            | BitAnd
            | BitOr
            | BitXor
            | Shl
            | SShr
            | ZShr
            | Equal
            | NotEqual
            | LessThan
            | GreaterThan
            | LessEqual
            | GreaterEqual
            | Above
            | Below
            | AboveEqual
            | BelowEqual
            | Select
            | SExt8
            | SExt16
            | SExt8To64
            | SExt16To64
            | SExt32
            | ZExt32
            | Trunc
    )
}

struct Builder {
    graph: EGraph,
    class_of: Vec<Option<ClassId>>,
    original: Vec<Option<ENode>>,
    pure: Vec<bool>,
}

impl Builder {
    fn leaf(&mut self, proc: &Procedure, v: ValueId) -> ClassId {
        if let Some(c) = self.class_of[v.index()] {
            return c;
        }
        let c = self.graph.add(ENode::leaf(v.0, proc.ty(v)));
        self.class_of[v.index()] = Some(c);
        c
    }

    fn visit(&mut self, proc: &Procedure, v: ValueId) {
        let value = proc.value(v);
        let op = value.opcode();
        let ty = value.ty();
        match op {
            Identity => {
                let target = proc.fold_identity(v);
                if let Some(c) = self.class_of[target.index()] {
                    self.class_of[v.index()] = Some(c);
                }
            }
            Const32 | Const64 => {
                let node = ENode::konst(ty, value.as_int());
                let c = self.graph.add(node);
                self.class_of[v.index()] = Some(c);
                self.original[v.index()] = Some(node);
                self.pure[v.index()] = true;
            }
            op if is_pure_opcode(op) && !value.kind().has_extra_bits() && value.num_children() <= 3 => {
                let mut ids = [0; 3];
                let mut tys = [Type::Void; 3];
                let n = value.num_children();
                for i in 0..n {
                    let child = proc.fold_identity(value.child(i));
                    ids[i] = self.leaf(proc, child);
                    tys[i] = proc.ty(child);
                }
                if result_type(op, &tys[..n]) != Some(ty) {
                    return;
                }
                let node = ENode::pure(op, ty, &ids[..n]);
                let c = self.graph.add(node);
                self.class_of[v.index()] = Some(c);
                self.original[v.index()] = Some(node);
                self.pure[v.index()] = true;
            }
            _ => {}
        }
    }
}

fn root_masks() -> &'static [u128] {
    static M: std::sync::OnceLock<Vec<u128>> = std::sync::OnceLock::new();
    M.get_or_init(|| RULES.iter().map(|r| root_mask(&r.lhs)).collect())
}

fn saturate(graph: &mut EGraph) {
    let node_limit = (graph.node_count * NODE_GROWTH + 1_000).min(NODE_LIMIT);
    for _ in 0..ITERATION_LIMIT {
        let classes = graph.class_ids();
        let masks: Vec<u128> = classes.iter().map(|&c| graph.class(c).nodes.iter().fold(0u128, |m, n| m | node_mask(n.op))).collect();
        let mut matches: Vec<Match> = Vec::new();
        for (rule, &want) in root_masks().iter().enumerate() {
            let before = matches.len();
            for (ci, &c) in classes.iter().enumerate() {
                if masks[ci] & want == 0 {
                    continue;
                }
                let used = matches.len() - before;
                if used >= MATCH_LIMIT {
                    break;
                }
                search(graph, rule, c, MATCH_LIMIT - used, &mut matches);
            }
        }
        let nodes_before = graph.node_count;
        let mut changed = false;
        for m in &matches {
            if graph.node_count > node_limit {
                break;
            }
            if let Some(new) = instantiate(graph, &RULES[m.rule].rhs, &m.subst) {
                changed |= graph.union(m.class, new);
            }
        }
        graph.rebuild();
        graph.fold_constants();
        graph.rebuild();
        changed |= graph.node_count != nodes_before;
        if !changed || graph.node_count > node_limit {
            break;
        }
    }
}

struct Elaborator<'a> {
    proc: &'a mut Procedure,
    graph: &'a EGraph,
    pure: Vec<bool>,
    users: Vec<u32>,
    retained: HashMap<ValueId, u32>,
    avail: HashMap<ClassId, ValueId>,
    undo: Vec<(ClassId, Option<ValueId>)>,
    memo: HashMap<ClassId, Option<(u32, ENode)>>,
    in_progress: HashSet<ClassId>,
    steps: usize,
    emitted: Vec<ValueId>,
    changed: bool,
}

impl Elaborator<'_> {
    fn set_avail(&mut self, c: ClassId, v: ValueId) {
        let previous = self.avail.insert(c, v);
        self.undo.push((c, previous));
    }

    fn offer(&mut self, c: ClassId, v: ValueId) {
        if !self.avail.contains_key(&c) {
            self.set_avail(c, v);
        }
    }

    fn is_pure(&self, v: ValueId) -> bool {
        self.pure.get(v.index()).copied().unwrap_or(true)
    }

    fn set_users(&mut self, v: ValueId, users: u32) {
        if self.users.len() <= v.index() {
            self.users.resize(v.index() + 1, 0);
        }
        self.users[v.index()] = users;
    }

    fn retain_cost(&mut self, v: ValueId, depth: u32) -> u32 {
        let v = self.proc.fold_identity(v);
        if !self.is_pure(v) || self.proc.value(v).is_constant() {
            return 0;
        }
        if self.users.get(v.index()).copied().unwrap_or(1) > 1 || depth > MAX_DEPTH {
            return cost::REUSE_PURE;
        }
        if let Some(&cost) = self.retained.get(&v) {
            return cost;
        }
        let value = self.proc.value(v);
        let children: Vec<ValueId> = value.children.iter().copied().collect();
        let constant_amount = children.len() == 2 && self.proc.value(self.proc.fold_identity(children[1])).is_constant();
        let mut cost = cost::opcode_cost(value.opcode(), constant_amount);
        let mut seen: Vec<ValueId> = Vec::with_capacity(children.len());
        for child in children {
            let child = self.proc.fold_identity(child);
            if !seen.contains(&child) {
                seen.push(child);
                cost += self.retain_cost(child, depth + 1);
            }
        }
        self.retained.insert(v, cost);
        cost
    }

    fn class_cost(&mut self, c: ClassId, depth: u32) -> Option<u32> {
        let c = self.graph.find(c);
        if let Some(&v) = self.avail.get(&c) {
            if self.graph.konst(c).is_some() {
                return Some(0);
            }
            return Some(self.retain_cost(v, 0));
        }
        self.choose(c, depth).map(|(cost, _)| cost)
    }

    fn node_cost(&mut self, node: &ENode, depth: u32) -> Option<u32> {
        match node.op {
            Op::Leaf(_) => None,
            Op::Const(k) => Some(cost::const_cost(node.ty, k)),
            Op::Pure(_) => {
                let mut sum = cost::op_cost(self.graph, node);
                for &child in node.children() {
                    sum += self.class_cost(child, depth + 1)?;
                }
                Some(sum)
            }
        }
    }

    fn choose(&mut self, c: ClassId, depth: u32) -> Option<(u32, ENode)> {
        if let Some(&r) = self.memo.get(&c) {
            return r;
        }
        if depth > MAX_DEPTH || self.steps > SITE_BUDGET || !self.in_progress.insert(c) {
            return None;
        }
        self.steps += 1;
        let mut best: Option<(u32, ENode)> = None;
        for node in &self.graph.class(c).nodes {
            if let Some(cost) = self.node_cost(node, depth) {
                if best.map_or(true, |(b, _)| cost < b) {
                    best = Some((cost, *node));
                }
            }
        }
        self.in_progress.remove(&c);
        self.memo.insert(c, best);
        best
    }

    fn materialize_class(&mut self, c: ClassId, origin: Origin) -> Option<ValueId> {
        let c = self.graph.find(c);
        if let Some(&v) = self.avail.get(&c) {
            return Some(v);
        }
        let (_, node) = self.choose(c, 0)?;
        let v = self.materialize_node(&node, origin)?;
        self.set_avail(c, v);
        Some(v)
    }

    fn materialize_node(&mut self, node: &ENode, origin: Origin) -> Option<ValueId> {
        let v = match node.op {
            Op::Leaf(_) => return None,
            Op::Const(k) => self.proc.add_int_constant(origin, node.ty, k),
            Op::Pure(op) => {
                let mut children = Vec::with_capacity(node.arity as usize);
                for &child in node.children() {
                    children.push(self.materialize_class(child, origin)?);
                }
                if is_commutative(op) && children.len() == 2 && self.proc.value(children[0]).is_constant() && !self.proc.value(children[1]).is_constant() {
                    children.swap(0, 1);
                }
                self.proc.new_typed_value(Kind::new(op), node.ty, origin, &children)
            }
        };
        if self.pure.len() <= v.index() {
            self.pure.resize(v.index() + 1, true);
        }
        self.pure[v.index()] = true;
        self.set_users(v, 1);
        self.emitted.push(v);
        Some(v)
    }

    fn rewrite(&mut self, v: ValueId, c: ClassId, original: ENode) {
        if let Some(&existing) = self.avail.get(&c) {
            if existing != v {
                let users = self.users.get(v.index()).copied().unwrap_or(0);
                let existing_users = self.users.get(existing.index()).copied().unwrap_or(0);
                self.set_users(existing, existing_users + users);
                self.proc.replace_with_identity(v, existing);
                self.changed = true;
            }
            return;
        }
        if matches!(original.op, Op::Const(_)) {
            self.set_avail(c, v);
            return;
        }
        self.memo.clear();
        self.retained.clear();
        self.in_progress.clear();
        self.steps = 0;
        let original = self.graph.canon(original);
        let original_cost = self.node_cost(&original, 0);
        let best = self.choose(c, 0);
        let replacement = match (best, original_cost) {
            (Some((cost, node)), Some(base)) if cost < base && node != original => Some(node),
            (Some((_, node)), None) if node != original => Some(node),
            _ => None,
        };
        let Some(node) = replacement else {
            self.set_avail(c, v);
            return;
        };
        let mark = self.emitted.len();
        let undo_mark = self.undo.len();
        let origin = self.proc.value(v).origin;
        match self.materialize_node(&node, origin) {
            Some(w) => {
                let users = self.users.get(v.index()).copied().unwrap_or(0);
                self.set_users(w, users);
                self.proc.replace_with_identity(v, w);
                self.set_avail(c, w);
                self.changed = true;
            }
            None => {
                while self.undo.len() > undo_mark {
                    let (c, previous) = self.undo.pop().unwrap();
                    match previous {
                        Some(v) => self.avail.insert(c, v),
                        None => self.avail.remove(&c),
                    };
                }
                for dead in self.emitted.drain(mark..) {
                    self.proc.delete_value(dead);
                }
                self.set_avail(c, v);
            }
        }
    }

    fn block(&mut self, b: BlockId, builder: &Builder) {
        let values = std::mem::take(&mut self.proc.block_mut(b).values);
        let mut rebuilt = Vec::with_capacity(values.len());
        for v in values {
            let class = builder.class_of.get(v.index()).copied().flatten().map(|c| self.graph.find(c));
            let op = self.proc.opcode(v);
            match (class, builder.original.get(v.index()).copied().flatten()) {
                (Some(c), Some(original)) if op != Identity => {
                    self.emitted.clear();
                    self.rewrite(v, c, original);
                    for &w in &self.emitted {
                        self.proc.value_mut(w).owner = Some(b);
                        rebuilt.push(w);
                    }
                    self.emitted.clear();
                }
                (Some(c), _) => {
                    let target = self.proc.fold_identity(v);
                    self.offer(c, target);
                }
                _ => {}
            }
            rebuilt.push(v);
        }
        self.proc.block_mut(b).values = rebuilt;
    }
}

pub fn egraph_rule_names() -> impl Iterator<Item = &'static str> {
    RULES.iter().map(|rule| rule.name)
}

pub fn rewrite_with_egraph(proc: &mut Procedure) -> bool {
    let dominators = proc.dominators();
    let order = dominators.pre_order();
    let slots = proc.num_value_slots();
    let mut builder = Builder { graph: EGraph::new(), class_of: vec![None; slots], original: vec![None; slots], pure: vec![false; slots] };
    let mut pure_count = 0;
    for &b in &order {
        for &v in &proc.block(b).values {
            builder.visit(proc, v);
            if builder.pure[v.index()] && !proc.value(v).is_constant() {
                pure_count += 1;
            }
        }
    }
    if pure_count == 0 || builder.graph.node_count > NODE_LIMIT / 2 {
        return false;
    }
    builder.graph.rebuild();
    saturate(&mut builder.graph);
    let graph = std::mem::replace(&mut builder.graph, EGraph::new());
    let pure = std::mem::take(&mut builder.pure);
    let mut users = vec![0u32; proc.num_value_slots()];
    for b in proc.block_ids() {
        for &v in &proc.block(b).values {
            let mut seen: Vec<ValueId> = Vec::new();
            for &child in proc.value(v).children.iter() {
                let child = proc.fold_identity(child);
                if !seen.contains(&child) {
                    seen.push(child);
                    users[child.index()] += 1;
                }
            }
        }
    }
    let mut elaborator = Elaborator {
        proc,
        graph: &graph,
        pure,
        users,
        retained: HashMap::default(),
        avail: HashMap::default(),
        undo: Vec::new(),
        memo: HashMap::default(),
        in_progress: HashSet::default(),
        steps: 0,
        emitted: Vec::new(),
        changed: false,
    };
    enum Visit {
        Enter(BlockId),
        Exit(usize),
    }
    let mut stack = vec![Visit::Enter(dominators.root())];
    while let Some(visit) = stack.pop() {
        match visit {
            Visit::Enter(b) => {
                stack.push(Visit::Exit(elaborator.undo.len()));
                elaborator.block(b, &builder);
                for child in dominators.dom_children(b).into_iter().rev() {
                    stack.push(Visit::Enter(child));
                }
            }
            Visit::Exit(mark) => {
                while elaborator.undo.len() > mark {
                    let (c, previous) = elaborator.undo.pop().unwrap();
                    match previous {
                        Some(v) => elaborator.avail.insert(c, v),
                        None => elaborator.avail.remove(&c),
                    };
                }
            }
        }
    }
    let changed = elaborator.changed;
    if changed {
        for b in proc.block_ids() {
            let values = proc.block(b).values.clone();
            for v in values {
                proc.perform_substitution(v);
            }
        }
    }
    changed
}
