use crate::opcode::*;
use crate::types::Type;
use overture_air::fx::HashMap;

pub type ClassId = u32;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Op {
    Leaf(u32),
    Const(i64),
    Pure(Opcode),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ENode {
    pub op: Op,
    pub ty: Type,
    pub arity: u8,
    pub ch: [ClassId; 3],
}

impl ENode {
    pub fn leaf(index: u32, ty: Type) -> ENode {
        ENode { op: Op::Leaf(index), ty, arity: 0, ch: [0; 3] }
    }
    pub fn konst(ty: Type, value: i64) -> ENode {
        ENode { op: Op::Const(norm(ty, value)), ty, arity: 0, ch: [0; 3] }
    }
    pub fn pure(op: Opcode, ty: Type, children: &[ClassId]) -> ENode {
        let mut ch = [0; 3];
        ch[..children.len()].copy_from_slice(children);
        ENode { op: Op::Pure(op), ty, arity: children.len() as u8, ch }
    }
    pub fn children(&self) -> &[ClassId] {
        &self.ch[..self.arity as usize]
    }
}

#[derive(Default)]
pub struct EClass {
    pub nodes: Vec<ENode>,
    pub parents: Vec<(ENode, ClassId)>,
    pub konst: Option<i64>,
    pub ty: Option<Type>,
    pub size: u32,
}

pub fn bits(ty: Type) -> u32 {
    if ty == Type::Int32 {
        32
    } else {
        64
    }
}

pub fn norm(ty: Type, value: i64) -> i64 {
    if ty == Type::Int32 {
        value as i32 as i64
    } else {
        value
    }
}

pub fn ones(ty: Type) -> u64 {
    if ty == Type::Int32 {
        u32::MAX as u64
    } else {
        u64::MAX
    }
}

pub fn unsigned(ty: Type, value: i64) -> u64 {
    value as u64 & ones(ty)
}

pub fn is_compare(op: Opcode) -> bool {
    matches!(op, Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual)
}

pub fn is_commutative(op: Opcode) -> bool {
    matches!(op, Add | Mul | BitAnd | BitOr | BitXor | Equal | NotEqual)
}

pub fn result_type(op: Opcode, tys: &[Type]) -> Option<Type> {
    let t = |i: usize| tys.get(i).copied();
    let n = tys.len();
    match op {
        Add | Sub | Mul | BitAnd | BitOr | BitXor if n == 2 && t(0)?.is_int() && t(0) == t(1) => t(0),
        Neg if n == 1 && t(0)?.is_int() => t(0),
        Shl | SShr | ZShr if n == 2 && t(0)?.is_int() && t(1) == Some(Type::Int32) => t(0),
        op if is_compare(op) && n == 2 && t(0)?.is_int() && t(0) == t(1) => Some(Type::Int32),
        Select if n == 3 && t(0)?.is_int() && t(1) == t(2) && t(1) != Some(Type::Void) => t(1),
        SExt8 | SExt16 if n == 1 && t(0) == Some(Type::Int32) => Some(Type::Int32),
        SExt8To64 | SExt16To64 | SExt32 | ZExt32 if n == 1 && t(0) == Some(Type::Int32) => Some(Type::Int64),
        Trunc if n == 1 && t(0) == Some(Type::Int64) => Some(Type::Int32),
        _ => None,
    }
}

pub fn fold(op: Opcode, ty: Type, child_ty: Type, k: &[i64]) -> Option<i64> {
    let a = *k.first()?;
    let b = || k.get(1).copied();
    let shift = |s: i64| (s as u32) & (bits(ty) - 1);
    let value = match op {
        Add => a.wrapping_add(b()?),
        Sub => a.wrapping_sub(b()?),
        Mul => a.wrapping_mul(b()?),
        Neg => a.wrapping_neg(),
        BitAnd => a & b()?,
        BitOr => a | b()?,
        BitXor => a ^ b()?,
        Shl => ((a as u64) << shift(b()?)) as i64,
        SShr => {
            if ty == Type::Int32 {
                ((a as i32) >> shift(b()?)) as i64
            } else {
                a >> shift(b()?)
            }
        }
        ZShr => (unsigned(ty, a) >> shift(b()?)) as i64,
        Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual => {
            let (x, y) = (norm(child_ty, a), norm(child_ty, b()?));
            let (ux, uy) = (unsigned(child_ty, a), unsigned(child_ty, b()?));
            let r = match op {
                Equal => x == y,
                NotEqual => x != y,
                LessThan => x < y,
                GreaterThan => x > y,
                LessEqual => x <= y,
                GreaterEqual => x >= y,
                Above => ux > uy,
                Below => ux < uy,
                AboveEqual => ux >= uy,
                _ => ux <= uy,
            };
            r as i64
        }
        Select => {
            if a != 0 {
                b()?
            } else {
                *k.get(2)?
            }
        }
        ZExt32 => a as u32 as i64,
        SExt32 => a as i32 as i64,
        Trunc => a as i32 as i64,
        SExt8 | SExt8To64 => a as i8 as i64,
        SExt16 | SExt16To64 => a as i16 as i64,
        _ => return None,
    };
    Some(norm(ty, value))
}

pub struct EGraph {
    parent: Vec<ClassId>,
    pub classes: Vec<EClass>,
    memo: HashMap<ENode, ClassId>,
    pending: Vec<ClassId>,
    pub node_count: usize,
}

impl EGraph {
    pub fn new() -> EGraph {
        EGraph { parent: Vec::new(), classes: Vec::new(), memo: HashMap::default(), pending: Vec::new(), node_count: 0 }
    }

    pub fn find(&self, mut c: ClassId) -> ClassId {
        while self.parent[c as usize] != c {
            c = self.parent[c as usize];
        }
        c
    }

    fn compress(&mut self) {
        for i in 0..self.parent.len() {
            let root = self.find(i as ClassId);
            self.parent[i] = root;
        }
    }

    pub fn class(&self, c: ClassId) -> &EClass {
        &self.classes[self.find(c) as usize]
    }

    pub fn konst(&self, c: ClassId) -> Option<i64> {
        self.class(c).konst
    }

    pub fn ty(&self, c: ClassId) -> Type {
        self.class(c).ty.unwrap_or(Type::Void)
    }

    pub fn canon(&self, mut node: ENode) -> ENode {
        for i in 0..node.arity as usize {
            node.ch[i] = self.find(node.ch[i]);
        }
        node
    }

    pub fn add(&mut self, node: ENode) -> ClassId {
        let node = self.canon(node);
        if let Some(&c) = self.memo.get(&node) {
            return self.find(c);
        }
        let id = self.parent.len() as ClassId;
        self.parent.push(id);
        let konst = match node.op {
            Op::Const(k) => Some(k),
            _ => None,
        };
        self.classes.push(EClass { nodes: vec![node], parents: Vec::new(), konst, ty: Some(node.ty), size: 1 });
        for &child in node.children() {
            self.classes[child as usize].parents.push((node, id));
        }
        self.memo.insert(node, id);
        self.node_count += 1;
        if konst.is_none() {
            self.try_fold(id, node);
        }
        self.find(id)
    }

    fn try_fold(&mut self, id: ClassId, node: ENode) {
        let Op::Pure(op) = node.op else {
            return;
        };
        let mut ks = [0i64; 3];
        for (i, &child) in node.children().iter().enumerate() {
            match self.konst(child) {
                Some(k) => ks[i] = k,
                None => return,
            }
        }
        let child_ty = node.children().first().map_or(node.ty, |&c| self.ty(c));
        if let Some(k) = fold(op, node.ty, child_ty, &ks[..node.arity as usize]) {
            let kc = self.add(ENode::konst(node.ty, k));
            self.union(id, kc);
        }
    }

    pub fn union(&mut self, a: ClassId, b: ClassId) -> bool {
        let (mut a, mut b) = (self.find(a), self.find(b));
        if a == b {
            return false;
        }
        if self.classes[a as usize].ty != self.classes[b as usize].ty {
            return false;
        }
        if self.classes[a as usize].size < self.classes[b as usize].size {
            std::mem::swap(&mut a, &mut b);
        }
        self.parent[b as usize] = a;
        let taken = std::mem::take(&mut self.classes[b as usize]);
        let target = &mut self.classes[a as usize];
        target.nodes.extend(taken.nodes);
        target.parents.extend(taken.parents);
        target.size += taken.size;
        if target.konst.is_none() {
            target.konst = taken.konst;
        }
        self.pending.push(a);
        true
    }

    pub fn rebuild(&mut self) {
        while !self.pending.is_empty() {
            let mut todo = std::mem::take(&mut self.pending);
            for c in todo.iter_mut() {
                *c = self.find(*c);
            }
            todo.sort_unstable();
            todo.dedup();
            for c in todo {
                self.repair(c);
            }
        }
        self.compress();
        for i in 0..self.classes.len() {
            if self.parent[i] != i as ClassId {
                continue;
            }
            let mut nodes = std::mem::take(&mut self.classes[i].nodes);
            for n in nodes.iter_mut() {
                *n = self.canon(*n);
            }
            nodes.sort_unstable_by(|x, y| (x.op, x.ch).cmp(&(y.op, y.ch)));
            nodes.dedup();
            self.classes[i].nodes = nodes;
        }
        self.node_count = self.classes.iter().map(|c| c.nodes.len()).sum();
    }

    fn repair(&mut self, c: ClassId) {
        let parents = std::mem::take(&mut self.classes[c as usize].parents);
        for (node, _) in &parents {
            self.memo.remove(node);
        }
        let mut seen: HashMap<ENode, ClassId> = HashMap::default();
        for (node, pc) in parents {
            let node = self.canon(node);
            let pc = self.find(pc);
            if let Some(&other) = self.memo.get(&node) {
                self.union(other, pc);
            }
            self.memo.insert(node, self.find(pc));
            if let Some(&prev) = seen.get(&node) {
                self.union(prev, pc);
            }
            seen.insert(node, self.find(pc));
        }
        let c = self.find(c);
        let entries: Vec<(ENode, ClassId)> = seen.into_iter().collect();
        self.classes[c as usize].parents.extend(entries);
    }

    pub fn fold_constants(&mut self) {
        let mut found = Vec::new();
        for i in 0..self.classes.len() {
            if self.parent[i] != i as ClassId || self.classes[i].konst.is_some() {
                continue;
            }
            for &node in &self.classes[i].nodes {
                if matches!(node.op, Op::Pure(_)) && node.children().iter().all(|&c| self.konst(c).is_some()) {
                    found.push((i as ClassId, node));
                    break;
                }
            }
        }
        for (id, node) in found {
            self.try_fold(id, node);
        }
    }

    pub fn class_ids(&self) -> Vec<ClassId> {
        (0..self.parent.len() as ClassId).filter(|&c| self.parent[c as usize] == c).collect()
    }
}
