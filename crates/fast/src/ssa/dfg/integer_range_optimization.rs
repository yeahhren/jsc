// Ported from JavaScriptCore dfg/DFGIntegerRangeOptimizationPhase.cpp, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::ir::{BlockId, Graph, Kind, NodeId, SpecType, Term};
use overture_air::fx::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum RelKind {
    LessThan,
    Equal,
    NotEqual,
    GreaterThan,
}

impl RelKind {
    fn vagueness(self) -> u32 {
        match self {
            RelKind::Equal => 0,
            RelKind::LessThan | RelKind::GreaterThan => 1,
            RelKind::NotEqual => 2,
        }
    }

    fn flipped(self) -> RelKind {
        match self {
            RelKind::LessThan => RelKind::GreaterThan,
            RelKind::Equal => RelKind::Equal,
            RelKind::NotEqual => RelKind::NotEqual,
            RelKind::GreaterThan => RelKind::LessThan,
        }
    }
}

const MIN_VAGUENESS: u32 = 0;
const MAX_VAGUENESS: u32 = 2;

fn sum_overflows(a: i32, b: i32) -> bool {
    a.checked_add(b).is_none()
}

fn difference_overflows(a: i32, b: i32) -> bool {
    a.checked_sub(b).is_none()
}

fn clamped_sum(values: &[i64]) -> i32 {
    values.iter().sum::<i64>().clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn is_general_offset(offset: i32) -> bool {
    (-1..=1).contains(&offset)
}

pub struct Consts(HashMap<NodeId, i32>);

impl Consts {
    fn int32(&self, n: NodeId) -> Option<i32> {
        self.0.get(&n).copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Relationship {
    left: NodeId,
    right: NodeId,
    kind: RelKind,
    offset: i32,
}

impl PartialOrd for Relationship {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Relationship {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.left, self.right, self.kind, self.offset).cmp(&(other.left, other.right, other.kind, other.offset))
    }
}

impl Relationship {
    pub fn new(left: NodeId, right: NodeId, kind: RelKind, offset: i32) -> Relationship {
        assert!(left != right);
        Relationship { left, right, kind, offset }
    }

    pub fn safe_create(left: NodeId, right: NodeId, kind: RelKind, offset: i32) -> Option<Relationship> {
        if left == right {
            return None;
        }
        Some(Relationship::new(left, right, kind, offset))
    }

    fn vagueness(&self) -> u32 {
        self.kind.vagueness()
    }

    pub fn flipped(&self) -> Option<Relationship> {
        if self.offset == i32::MIN {
            return None;
        }
        Some(Relationship::new(self.right, self.left, self.kind.flipped(), -self.offset))
    }

    pub fn inverse(&self) -> Option<Relationship> {
        match self.kind {
            RelKind::Equal => Some(Relationship { kind: RelKind::NotEqual, ..*self }),
            RelKind::NotEqual => Some(Relationship { kind: RelKind::Equal, ..*self }),
            RelKind::LessThan => {
                if sum_overflows(self.offset, -1) {
                    return None;
                }
                Some(Relationship { kind: RelKind::GreaterThan, offset: self.offset - 1, ..*self })
            }
            RelKind::GreaterThan => {
                if sum_overflows(self.offset, 1) {
                    return None;
                }
                Some(Relationship { kind: RelKind::LessThan, offset: self.offset + 1, ..*self })
            }
        }
    }

    fn same_nodes_as(&self, other: &Relationship) -> bool {
        self.left == other.left && self.right == other.right
    }

    fn is_equivalent_to(&self, other: &Relationship, c: &Consts) -> bool {
        if self.left != other.left || self.kind != other.kind {
            return false;
        }
        if self == other {
            return true;
        }
        if let (Some(this_right), Some(other_right)) = (c.int32(self.right), c.int32(other.right)) {
            if sum_overflows(this_right, self.offset) || sum_overflows(other_right, other.offset) {
                return false;
            }
            return this_right + self.offset == other_right + other.offset;
        }
        false
    }

    fn set_left(&mut self, left: NodeId) {
        assert!(left != self.right);
        self.left = left;
    }

    fn set_right(&mut self, right: NodeId) {
        assert!(right != self.left);
        self.right = right;
    }

    fn add_to_offset(&mut self, offset: i32) -> bool {
        if sum_overflows(self.offset, offset) {
            return false;
        }
        self.offset += offset;
        true
    }

    fn merge(&self, other: &Relationship, c: &Consts, functor: &mut dyn FnMut(Relationship)) {
        if self == other {
            functor(*self);
            return;
        }
        if self.left != other.left {
            return;
        }
        if self.right != other.right {
            self.merge_constants_impl(other, c, functor);
            return;
        }
        let mut a = *self;
        let mut b = *other;
        let mut need_flip = false;
        if a.kind == RelKind::GreaterThan || b.kind == RelKind::GreaterThan {
            let (Some(fa), Some(fb)) = (a.flipped(), b.flipped()) else { return };
            a = fa;
            b = fb;
            need_flip = true;
            if a.kind == RelKind::GreaterThan || b.kind == RelKind::GreaterThan {
                return;
            }
        }
        if b.kind == RelKind::LessThan {
            std::mem::swap(&mut a, &mut b);
        }
        if b.kind == RelKind::NotEqual {
            std::mem::swap(&mut a, &mut b);
        }
        let Some(mut result) = a.merge_impl(&b) else { return };
        if need_flip {
            let Some(r) = result.flipped() else { return };
            result = r;
        }
        functor(result);
    }

    fn filter(&self, other: &Relationship) -> Option<Relationship> {
        debug_assert!(self.same_nodes_as(other));
        if self == other {
            return Some(*self);
        }
        if self.kind == RelKind::Equal {
            return Some(*self);
        }
        if other.kind == RelKind::Equal {
            return Some(*other);
        }
        let filter_flipped = || -> Option<Relationship> {
            let (Some(a), Some(b)) = (self.flipped(), other.flipped()) else { return Some(*self) };
            let result = a.filter(&b)?;
            match result.flipped() {
                Some(r) => Some(r),
                None => Some(*self),
            }
        };
        if self.kind == RelKind::NotEqual {
            if other.kind == RelKind::NotEqual {
                return Some(*self);
            }
            if other.kind == RelKind::GreaterThan {
                return filter_flipped();
            }
            if self.offset == other.offset.wrapping_sub(1) {
                return Some(Relationship::new(self.left, self.right, RelKind::LessThan, self.offset));
            }
            return Some(*other);
        }
        if other.kind == RelKind::NotEqual {
            return other.filter(self);
        }
        if self.kind == RelKind::LessThan {
            if other.kind == RelKind::LessThan {
                return Some(Relationship::new(self.left, self.right, RelKind::LessThan, self.offset.min(other.offset)));
            }
            if sum_overflows(self.offset, -1) || sum_overflows(other.offset, 1) {
                return None;
            }
            if self.offset - 1 == other.offset + 1 {
                return Some(Relationship::new(self.left, self.right, RelKind::Equal, self.offset - 1));
            }
            return None;
        }
        filter_flipped()
    }

    fn filter_constant(&self, other: &Relationship, c: &Consts) -> Relationship {
        if self.vagueness() == other.vagueness() {
            return *self;
        }
        let (Some(this_right), Some(other_right)) = (c.int32(self.right), c.int32(other.right)) else { return *self };
        if sum_overflows(other_right, other.offset) {
            return *self;
        }
        let other_effective_right = other_right + other.offset;
        match other.kind {
            RelKind::Equal => {
                if difference_overflows(other_effective_right, this_right) {
                    return *self;
                }
                Relationship::new(self.left, self.right, RelKind::Equal, other_effective_right - this_right)
            }
            _ => *self,
        }
    }

    pub fn min_value_of_left(&self, c: &Consts) -> i32 {
        if let Some(v) = c.int32(self.left) {
            return v;
        }
        if matches!(self.kind, RelKind::LessThan | RelKind::NotEqual) {
            return i32::MIN;
        }
        let min_right = c.int32(self.right).unwrap_or(i32::MIN) as i64;
        if self.kind == RelKind::GreaterThan {
            return clamped_sum(&[min_right, self.offset as i64, 1]);
        }
        clamped_sum(&[min_right, self.offset as i64])
    }

    pub fn max_value_of_left(&self, c: &Consts) -> i32 {
        if let Some(v) = c.int32(self.left) {
            return v;
        }
        if matches!(self.kind, RelKind::GreaterThan | RelKind::NotEqual) {
            return i32::MAX;
        }
        let max_right = c.int32(self.right).unwrap_or(i32::MAX) as i64;
        if self.kind == RelKind::LessThan {
            return clamped_sum(&[max_right, self.offset as i64, -1]);
        }
        clamped_sum(&[max_right, self.offset as i64])
    }

    fn merge_impl(&self, other: &Relationship) -> Option<Relationship> {
        if self.kind == RelKind::NotEqual {
            if other.kind == RelKind::NotEqual {
                return None;
            }
            if other.kind == RelKind::Equal {
                if self.offset != other.offset {
                    return Some(*self);
                }
                return None;
            }
            if self.offset < other.offset {
                return None;
            }
            return Some(*self);
        }
        if self.kind == RelKind::LessThan {
            if other.kind == RelKind::LessThan {
                let best = self.offset.max(other.offset);
                if best <= 1 {
                    return Some(Relationship::new(self.left, self.right, RelKind::LessThan, best.max(-1)));
                }
                return None;
            }
            if sum_overflows(other.offset, 1) {
                return None;
            }
            let best = self.offset.max(other.offset + 1);
            if best <= 1 {
                return Some(Relationship::new(self.left, self.right, RelKind::LessThan, best.max(-1)));
            }
            return None;
        }
        let less_than_eq_offset = self.offset.max(other.offset);
        if less_than_eq_offset <= 0 {
            return Some(Relationship::new(self.left, other.right, RelKind::LessThan, (less_than_eq_offset + 1).max(-1)));
        }
        let greater_than_eq_offset = self.offset.min(other.offset);
        if greater_than_eq_offset >= 0 {
            return Some(Relationship::new(self.left, other.right, RelKind::GreaterThan, (greater_than_eq_offset - 1).min(1)));
        }
        None
    }

    fn merge_constants_impl(&self, other: &Relationship, c: &Consts, functor: &mut dyn FnMut(Relationship)) {
        let (Some(this_right), Some(other_right)) = (c.int32(self.right), c.int32(other.right)) else { return };
        if sum_overflows(this_right, self.offset) || sum_overflows(other_right, other.offset) {
            return;
        }
        let this_eff = this_right + self.offset;
        let other_eff = other_right + other.offset;
        let (left, sr, or) = (self.left, self.right, other.right);
        let make_upper = |upper: i64, functor: &mut dyn FnMut(Relationship)| {
            if upper <= this_right as i64 {
                functor(Relationship::new(left, sr, RelKind::LessThan, (1 + upper - this_right as i64).max(-1) as i32));
            }
            if upper <= other_right as i64 {
                functor(Relationship::new(left, or, RelKind::LessThan, (1 + upper - other_right as i64).max(-1) as i32));
            }
        };
        let make_lower = |lower: i64, functor: &mut dyn FnMut(Relationship)| {
            if lower >= this_right as i64 {
                functor(Relationship::new(left, sr, RelKind::GreaterThan, (-1 + lower - this_right as i64).min(1) as i32));
            }
            if lower >= other_right as i64 {
                functor(Relationship::new(left, or, RelKind::GreaterThan, (-1 + lower - other_right as i64).min(1) as i32));
            }
        };
        match self.kind {
            RelKind::Equal => match other.kind {
                RelKind::Equal => {
                    if this_eff == other_eff {
                        if is_general_offset(self.offset) {
                            functor(*self);
                        }
                        if is_general_offset(other.offset) {
                            functor(*other);
                        }
                        return;
                    }
                    make_upper(this_eff.max(other_eff) as i64, functor);
                    make_lower(this_eff.min(other_eff) as i64, functor);
                }
                RelKind::LessThan => make_upper((this_eff as i64).max(other_eff as i64 - 1), functor),
                RelKind::GreaterThan => make_lower((this_eff as i64).min(other_eff as i64 + 1), functor),
                RelKind::NotEqual => {
                    if other_eff == this_eff || !is_general_offset(other.offset) {
                        return;
                    }
                    functor(*other);
                }
            },
            RelKind::LessThan => match other.kind {
                RelKind::Equal => other.merge_constants_impl(self, c, functor),
                RelKind::LessThan => make_upper((this_eff as i64 - 1).max(other_eff as i64 - 1), functor),
                _ => {}
            },
            RelKind::GreaterThan => match other.kind {
                RelKind::Equal => other.merge_constants_impl(self, c, functor),
                RelKind::GreaterThan => make_lower((this_eff as i64 + 1).min(other_eff as i64 + 1), functor),
                _ => {}
            },
            RelKind::NotEqual => {
                if other.kind == RelKind::Equal {
                    other.merge_constants_impl(self, c, functor);
                }
            }
        }
    }
}

type RelationshipMap = HashMap<NodeId, Vec<Relationship>>;

const MAX_RELATIONSHIPS_PER_NODE: usize = 6;
const WORK_BUDGET: u64 = 200_000;

struct IntegerRangeOptimizationPhase<'g> {
    g: &'g Graph,
    consts: Consts,
    zero: Option<NodeId>,
    relationships: RelationshipMap,
    relationships_at_head: HashMap<BlockId, RelationshipMap>,
    seen_blocks: HashSet<BlockId>,
    work: u64,
}

fn integral(g: &Graph, n: NodeId) -> bool {
    let t = g.ty(n);
    !t.is_none() && t.within(SpecType::INTEGRAL)
}

fn int32_of_bits(bits: u64) -> Option<i32> {
    if bits >= overture_engine::value::NUM_LIMIT {
        return None;
    }
    let x = f64::from_bits(bits);
    if x.fract() == 0.0 && x >= i32::MIN as f64 && x <= i32::MAX as f64 && !(x == 0.0 && x.is_sign_negative()) {
        Some(x as i32)
    } else {
        None
    }
}

impl<'g> IntegerRangeOptimizationPhase<'g> {
    fn new(g: &'g Graph) -> Self {
        let mut consts = HashMap::default();
        let mut zero = None;
        for (i, n) in g.nodes.iter().enumerate() {
            if n.dead {
                continue;
            }
            if let Kind::Const(b) = n.kind {
                if let Some(v) = int32_of_bits(b) {
                    consts.insert(NodeId(i as u32), v);
                    if v == 0 && zero.is_none() {
                        zero = Some(NodeId(i as u32));
                    }
                }
            }
        }
        IntegerRangeOptimizationPhase {
            g,
            consts: Consts(consts),
            zero,
            relationships: HashMap::default(),
            relationships_at_head: HashMap::default(),
            seen_blocks: HashSet::default(),
            work: 0,
        }
    }

    fn out_of_work_budget(&self) -> bool {
        self.work >= WORK_BUDGET
    }

    fn tracked(&self, n: NodeId) -> bool {
        self.consts.int32(n).is_some() || integral(self.g, n)
    }

    fn range_for(&self, n: NodeId) -> (i32, i32) {
        if let Some(v) = self.consts.int32(n) {
            return (v, v);
        }
        let (mut lo, mut hi) = (i32::MIN, i32::MAX);
        if let Some(rels) = self.relationships.get(&n) {
            for r in rels.iter().filter(|r| self.consts.int32(r.right).is_some()) {
                lo = lo.max(r.min_value_of_left(&self.consts));
                hi = hi.min(r.max_value_of_left(&self.consts));
            }
        }
        (lo, hi)
    }

    fn add_stays_in_range(&self, x: NodeId, k: i32) -> bool {
        let (lo, hi) = self.range_for(x);
        if (k >= 0 && hi < i32::MAX) || (k < 0 && lo > i32::MIN) {
            return true;
        }
        let Some(rels) = self.relationships.get(&x) else { return false };
        rels.iter().any(|r| {
            if !integral(self.g, r.right) {
                return false;
            }
            let (o, k) = (r.offset as i64, k as i64);
            match r.kind {
                RelKind::LessThan => k >= 0 && o + k <= 1,
                RelKind::GreaterThan => k < 0 && o + k >= -1,
                RelKind::Equal => o + k == 0,
                RelKind::NotEqual => false,
            }
        })
    }

    fn known_range(&self, n: NodeId) -> Option<(i32, i32)> {
        if !self.tracked(n) {
            return None;
        }
        let (lo, hi) = self.range_for(n);
        if lo == i32::MIN || hi == i32::MAX {
            return None;
        }
        Some((lo, hi))
    }

    fn ranges_stay_in_bounds(&self, n: NodeId, c: u8) -> bool {
        let node = self.g.node(n);
        let (Some((l0, l1)), Some((r0, r1))) = (self.known_range(node.kids[0].node()), self.known_range(node.kids[1].node())) else { return false };
        let op = |a: i32, b: i32| match c {
            0 => a.checked_add(b),
            1 => a.checked_sub(b),
            _ => a.checked_mul(b),
        };
        [(l0, r0), (l1, r0), (l0, r1), (l1, r1)].iter().all(|&(a, b)| op(a, b).is_some())
    }

    fn kill(map: &mut RelationshipMap, node: NodeId) {
        map.remove(&node);
        for rels in map.values_mut() {
            rels.retain(|r| r.right != node);
        }
    }

    fn set_equivalence(map: &mut RelationshipMap, consts: &Consts, work: &mut u64, old: NodeId, new: NodeId) {
        Self::set_relationship(map, consts, work, Relationship::safe_create(old, new, RelKind::Equal, 0), 1);
        if let Some(rels) = map.get(&old).cloned() {
            for mut r in rels {
                if new == r.right {
                    continue;
                }
                r.set_left(new);
                Self::set_relationship(map, consts, work, Some(r), 1);
            }
        }
    }

    fn set_relationship(map: &mut RelationshipMap, consts: &Consts, work: &mut u64, relationship: Option<Relationship>, ttl: u32) {
        let Some(r) = relationship else { return };
        Self::set_one_side(map, consts, work, Some(r), ttl);
        Self::set_one_side(map, consts, work, r.flipped(), ttl);
    }

    fn set_one_side(map: &mut RelationshipMap, consts: &Consts, work: &mut u64, relationship: Option<Relationship>, ttl: u32) {
        let Some(mut relationship) = relationship else { return };
        let mut to_add = Vec::new();
        let possible_equalities = if ttl > 0 && relationship.kind != RelKind::Equal { map.get(&relationship.right).cloned() } else { None };
        let rels = map.entry(relationship.left).or_default();
        *work += rels.len() as u64;
        if consts.int32(relationship.right).is_some() {
            if relationship.vagueness() != MIN_VAGUENESS {
                for other in rels.iter() {
                    if other.vagueness() < relationship.vagueness() && consts.int32(other.right).is_some() {
                        relationship = relationship.filter_constant(other, consts);
                    }
                }
            }
            if relationship.vagueness() != MAX_VAGUENESS {
                for other in rels.iter_mut() {
                    if other.vagueness() > relationship.vagueness() && consts.int32(other.right).is_some() {
                        *other = other.filter_constant(&relationship, consts);
                    }
                }
            }
        }
        let mut found = false;
        for other in rels.iter_mut() {
            if other.same_nodes_as(&relationship) {
                if let Some(filtered) = other.filter(&relationship) {
                    *other = filtered;
                    found = true;
                }
            }
            if ttl > 0 && other.kind == RelKind::Equal && other.offset != i32::MIN {
                let mut n = relationship;
                if n.right != other.right {
                    n.set_left(other.right);
                    if n.add_to_offset(-other.offset) {
                        to_add.push(n);
                    }
                }
            }
        }
        if let Some(eqs) = possible_equalities {
            for eq in eqs {
                if eq.kind != RelKind::Equal || eq.offset == i32::MIN || eq.right == relationship.left {
                    continue;
                }
                let mut n = relationship;
                n.set_right(eq.right);
                if n.add_to_offset(eq.offset) {
                    to_add.push(n);
                }
            }
        }
        if !found && rels.len() < MAX_RELATIONSHIPS_PER_NODE {
            rels.push(relationship);
        }
        for r in to_add {
            Self::set_one_side(map, consts, work, Some(r), ttl - 1);
        }
    }

    fn set(&mut self, r: Option<Relationship>, ttl: u32) {
        Self::set_relationship(&mut self.relationships, &self.consts, &mut self.work, r, ttl);
    }

    fn arith_const(&self, n: NodeId) -> Option<(NodeId, i32)> {
        let node = self.g.node(n);
        let (a, b) = (node.kids[0].node(), node.kids[1].node());
        match node.kind {
            Kind::NumBinop(0) => {
                if let Some(k) = self.consts.int32(b) {
                    Some((a, k))
                } else {
                    self.consts.int32(a).map(|k| (b, k))
                }
            }
            Kind::NumBinop(1) => self.consts.int32(b).and_then(|k| k.checked_neg()).map(|k| (a, k)),
            _ => None,
        }
    }

    fn execute_node(&mut self, n: NodeId) {
        let node = self.g.node(n);
        if node.dead {
            return;
        }
        match &node.kind {
            Kind::NumBinop(0 | 1) if node.fs.is_some() && integral(self.g, n) => {
                let Some((x, offset)) = self.arith_const(n) else { return };
                if !self.tracked(x) {
                    return;
                }
                self.set(Relationship::safe_create(n, x, RelKind::Equal, offset), 1);
                if let Some(rels) = self.relationships.get(&x).cloned() {
                    for mut r in rels {
                        if r.right == n {
                            continue;
                        }
                        r.set_left(n);
                        if r.add_to_offset(offset) {
                            self.set(Some(r), 0);
                        }
                    }
                }
            }
            Kind::CheckInt => {
                let x = node.kids[0].node();
                Self::set_equivalence(&mut self.relationships, &self.consts, &mut self.work, x, n);
            }
            Kind::GetLength => {
                if let Some(z) = self.zero {
                    self.set(Relationship::safe_create(n, z, RelKind::GreaterThan, -1), 1);
                }
            }
            Kind::CharCodeAt => {
                if let Some(z) = self.zero {
                    self.set(Relationship::safe_create(n, z, RelKind::GreaterThan, -1), 1);
                    self.set(Relationship::safe_create(n, z, RelKind::LessThan, u16::MAX as i32 + 1), 1);
                }
            }
            Kind::NumBinop(6) => {
                let Some(z) = self.zero else { return };
                for e in node.kids.clone() {
                    if let Some(k) = self.consts.int32(e.node()) {
                        if k >= 0 {
                            self.set(Relationship::safe_create(n, z, RelKind::GreaterThan, -1), 1);
                            self.set(Relationship::safe_create(n, z, RelKind::LessThan, k.saturating_add(1)), 1);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn extract_relationship(&self, compare: NodeId) -> Option<Relationship> {
        let Kind::NumCmp(op) = *self.g.kind(compare) else { return None };
        let (a, b) = (self.g.node(compare).kids[0].node(), self.g.node(compare).kids[1].node());
        if !self.tracked(a) || !self.tracked(b) {
            return None;
        }
        let (kind, offset) = match op {
            4 => (RelKind::LessThan, 0),
            5 => (RelKind::LessThan, 1),
            6 => (RelKind::GreaterThan, 0),
            7 => (RelKind::GreaterThan, -1),
            0 | 2 => (RelKind::Equal, 0),
            1 | 3 => (RelKind::NotEqual, 0),
            _ => return None,
        };
        Relationship::safe_create(a, b, kind, offset)
    }

    fn branch_relationships(&self, cond: NodeId) -> (Vec<Relationship>, Vec<Relationship>) {
        let mut for_true = Vec::new();
        let mut for_false = Vec::new();
        let mut c = cond;
        if self.g.kind(c) == &Kind::Truthy {
            c = self.g.node(c).kids[0].node();
        }
        let mut invert = false;
        if self.g.kind(c) == &Kind::Not {
            c = self.g.node(c).kids[0].node();
            invert = true;
        }
        if matches!(self.g.kind(c), Kind::NumCmp(_)) {
            if let Some(r) = self.extract_relationship(c) {
                for_true.push(r);
                if let Some(i) = r.inverse() {
                    for_false.push(i);
                }
            }
        } else if self.tracked(c) {
            if let Some(z) = self.zero {
                for_true.extend(Relationship::safe_create(c, z, RelKind::NotEqual, 0));
                for_false.extend(Relationship::safe_create(c, z, RelKind::Equal, 0));
            }
        }
        if invert {
            std::mem::swap(&mut for_true, &mut for_false);
        }
        (for_true, for_false)
    }

    fn merge_to(&mut self, map: RelationshipMap, target: BlockId) -> bool {
        if self.seen_blocks.insert(target) {
            let mut head = HashMap::default();
            for (k, mut v) in map {
                v.sort();
                head.insert(k, v);
            }
            self.relationships_at_head.insert(target, head);
            return true;
        }
        let consts = &self.consts;
        let head = self.relationships_at_head.get_mut(&target).unwrap();
        let mut changed = false;
        let mut to_remove = Vec::new();
        for (key, at_head) in head.iter_mut() {
            let Some(source) = map.get(key) else {
                to_remove.push(*key);
                changed = true;
                continue;
            };
            let constant_at_head: Vec<Relationship> = at_head.iter().filter(|r| consts.int32(r.right).is_some()).copied().collect();
            let mut merged: Vec<Relationship> = Vec::new();
            self.work += (at_head.len() * source.len()) as u64;
            for t in at_head.iter() {
                for s in source {
                    t.merge(s, consts, &mut |mut nr: Relationship| {
                        if consts.int32(nr.right).is_some() {
                            if let Some(e) = constant_at_head.iter().find(|e| e.is_equivalent_to(&nr, consts)) {
                                nr = *e;
                            }
                        }
                        let mut found = false;
                        for e in merged.iter_mut() {
                            if e.same_nodes_as(&nr) {
                                if let Some(f) = e.filter(&nr) {
                                    *e = f;
                                    found = true;
                                    break;
                                }
                            }
                        }
                        if !found {
                            merged.push(nr);
                        }
                    });
                }
            }
            merged.sort();
            if *at_head == merged {
                continue;
            }
            *at_head = merged;
            changed = true;
        }
        for k in to_remove {
            head.remove(&k);
        }
        changed
    }

    fn edge_map(&mut self, target: BlockId, args: &[crate::ssa::ir::Edge], extra: &[Relationship]) -> RelationshipMap {
        let mut map = self.relationships.clone();
        for r in extra {
            Self::set_relationship(&mut map, &self.consts, &mut self.work, Some(*r), 1);
        }
        let params = self.g.blocks[target.idx()].params.clone();
        let upsilons: Vec<(NodeId, NodeId)> = params.iter().zip(args).map(|(p, a)| (*p, a.node())).filter(|(p, a)| p != a).collect();
        for &(p, _) in &upsilons {
            Self::kill(&mut map, p);
        }
        for &(p, a) in &upsilons {
            if upsilons.iter().any(|(q, _)| *q == a) {
                continue;
            }
            if self.tracked(p) && self.tracked(a) {
                Self::set_equivalence(&mut map, &self.consts, &mut self.work, a, p);
            }
        }
        map
    }

    fn propagate_block(&mut self, b: BlockId) -> Vec<(BlockId, RelationshipMap)> {
        self.relationships = self.relationships_at_head.get(&b).cloned().unwrap_or_default();
        for &n in &self.g.blocks[b.idx()].insts.clone() {
            self.execute_node(n);
        }
        let term = self.g.blocks[b.idx()].term.clone();
        let mut out = Vec::new();
        match &term {
            Term::Jump(t) => {
                let m = self.edge_map(t.block, &t.args, &[]);
                out.push((t.block, m));
            }
            Term::Branch { cond, t, f } => {
                let (rt, rf) = self.branch_relationships(cond.node());
                let mt = self.edge_map(t.block, &t.args, &rt);
                let mf = self.edge_map(f.block, &f.args, &rf);
                out.push((t.block, mt));
                out.push((f.block, mf));
            }
            _ => {}
        }
        out
    }

    fn run(mut self) -> HashSet<NodeId> {
        let order = self.g.rpo();
        let Some(&root) = order.first() else { return HashSet::default() };
        self.seen_blocks.insert(root);
        self.relationships_at_head.insert(root, HashMap::default());
        let mut changed = true;
        while changed && !self.out_of_work_budget() {
            changed = false;
            for &b in &order {
                if !self.seen_blocks.contains(&b) {
                    continue;
                }
                for (target, map) in self.propagate_block(b) {
                    changed |= self.merge_to(map, target);
                }
                if self.out_of_work_budget() {
                    break;
                }
            }
        }
        let mut bounded = HashSet::default();
        if self.out_of_work_budget() {
            return bounded;
        }
        for &b in &order {
            if !self.seen_blocks.contains(&b) {
                continue;
            }
            self.relationships = self.relationships_at_head.get(&b).cloned().unwrap_or_default();
            for &n in &self.g.blocks[b.idx()].insts.clone() {
                if let (Kind::NumBinop(c @ 0..=2), Some(_)) = (self.g.node(n).kind.clone(), self.g.node(n).fs) {
                    let in_bounds = match self.arith_const(n) {
                        Some((x, offset)) if c <= 1 => self.add_stays_in_range(x, offset),
                        _ => false,
                    };
                    if in_bounds || self.ranges_stay_in_bounds(n, c) {
                        bounded.insert(n);
                    }
                }
                self.execute_node(n);
            }
        }
        bounded
    }
}

pub fn run(g: &Graph) -> HashSet<NodeId> {
    IntegerRangeOptimizationPhase::new(g).run()
}
