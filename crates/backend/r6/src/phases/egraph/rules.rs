use super::graph::{bits, is_compare, norm, ones, result_type, unsigned, ClassId, EGraph, ENode, Op};
use crate::opcode::*;
use crate::types::Type;

#[derive(Clone, Copy, Default)]
pub struct Subst {
    bound: u8,
    vars: [ClassId; 4],
    kbound: u8,
    ks: [i64; 4],
    cmps: [Option<Opcode>; 2],
    root_ty: Option<Type>,
}

impl Subst {
    pub fn k(&self, i: usize) -> i64 {
        self.ks[i]
    }
    pub fn root(&self) -> Type {
        self.root_ty.unwrap_or(Type::Void)
    }
    fn mask(&self, i: usize) -> u32 {
        (self.ks[i] as u32) & (bits(self.root()) - 1)
    }
}

pub enum P {
    V(u8),
    K(u8),
    Lit(i64),
    Op(Opcode, &'static [P]),
    Cmp(u8, &'static [P]),
}

#[derive(Clone, Copy)]
pub enum Cty {
    Root,
    I32,
    Of(u8),
}

#[derive(Clone, Copy)]
pub enum Flip {
    Same,
    Invert,
    Swap,
}

pub type KFn = fn(&Subst) -> Option<i64>;

pub enum R {
    V(u8),
    K(Cty, KFn),
    Lit(Cty, i64),
    Op(Opcode, &'static [R]),
    Cmp(u8, Flip, &'static [R]),
    When(KFn, &'static R),
}

pub struct Rule {
    pub name: &'static str,
    pub lhs: P,
    pub rhs: R,
}

const X: P = P::V(0);
const Y: P = P::V(1);
const Z: P = P::V(2);
const K0: P = P::K(0);
const K1: P = P::K(1);
const RX: R = R::V(0);
const RY: R = R::V(1);
const RZ: R = R::V(2);

fn pow2(v: u64) -> Option<i64> {
    (v != 0 && v & (v - 1) == 0).then(|| v.trailing_zeros() as i64)
}

fn k_neg(s: &Subst) -> Option<i64> {
    Some(s.k(0).wrapping_neg())
}
fn k_add(s: &Subst) -> Option<i64> {
    Some(s.k(0).wrapping_add(s.k(1)))
}
fn k_sub10(s: &Subst) -> Option<i64> {
    Some(s.k(1).wrapping_sub(s.k(0)))
}
fn k_mul(s: &Subst) -> Option<i64> {
    Some(s.k(0).wrapping_mul(s.k(1)))
}
fn k_and(s: &Subst) -> Option<i64> {
    Some(s.k(0) & s.k(1))
}
fn k_or(s: &Subst) -> Option<i64> {
    Some(s.k(0) | s.k(1))
}
fn k_xor(s: &Subst) -> Option<i64> {
    Some(s.k(0) ^ s.k(1))
}
fn k_inc(s: &Subst) -> Option<i64> {
    Some(s.k(0).wrapping_add(1))
}
fn k_dec(s: &Subst) -> Option<i64> {
    Some(s.k(0).wrapping_sub(1))
}
fn k_one(_: &Subst) -> Option<i64> {
    Some(1)
}
fn when_shift_zero(s: &Subst) -> Option<i64> {
    (s.mask(0) == 0).then_some(0)
}
fn k_log2(s: &Subst) -> Option<i64> {
    pow2(unsigned(s.root(), s.k(0)))
}
fn k_log2_dec(s: &Subst) -> Option<i64> {
    let n = pow2(unsigned(s.root(), s.k(0)).wrapping_sub(1))?;
    (n >= 1 && n < bits(s.root()) as i64).then_some(n)
}
fn k_log2_inc(s: &Subst) -> Option<i64> {
    let n = pow2(unsigned(s.root(), s.k(0)).wrapping_add(1))?;
    (n >= 2 && n < bits(s.root()) as i64).then_some(n)
}
fn k_shift_sum(s: &Subst) -> Option<i64> {
    let sum = s.mask(0) + s.mask(1);
    (sum < bits(s.root())).then_some(sum as i64)
}
fn k_sshr_sum(s: &Subst) -> Option<i64> {
    Some((s.mask(0) + s.mask(1)).min(bits(s.root()) - 1) as i64)
}
fn k_zshr_overflow(s: &Subst) -> Option<i64> {
    (s.mask(0) + s.mask(1) >= bits(s.root())).then_some(0)
}
fn k_low_mask(s: &Subst) -> Option<i64> {
    (s.mask(0) == s.mask(1) && s.mask(0) != 0).then(|| (ones(s.root()) >> s.mask(0)) as i64)
}
fn k_high_mask(s: &Subst) -> Option<i64> {
    (s.mask(0) == s.mask(1) && s.mask(0) != 0).then(|| norm(s.root(), ((ones(s.root()) << s.mask(0)) & ones(s.root())) as i64))
}
fn when_low_mask(s: &Subst) -> Option<i64> {
    (unsigned(s.root(), s.k(1)) == ones(s.root()) >> s.mask(0)).then_some(0)
}
fn when_high_mask(s: &Subst) -> Option<i64> {
    (unsigned(s.root(), s.k(1)) == (ones(s.root()) << s.mask(0)) & ones(s.root())).then_some(0)
}
fn when_sext(s: &Subst, root: Type, amount: u32) -> Option<i64> {
    (s.root() == root && s.mask(0) == amount && s.mask(1) == amount).then_some(0)
}
fn when_sext8_32(s: &Subst) -> Option<i64> {
    when_sext(s, Type::Int32, 24)
}
fn when_sext16_32(s: &Subst) -> Option<i64> {
    when_sext(s, Type::Int32, 16)
}
fn when_sext8_64(s: &Subst) -> Option<i64> {
    when_sext(s, Type::Int64, 56)
}
fn when_sext16_64(s: &Subst) -> Option<i64> {
    when_sext(s, Type::Int64, 48)
}
fn when_sext32_64(s: &Subst) -> Option<i64> {
    when_sext(s, Type::Int64, 32)
}
fn when_low32(s: &Subst) -> Option<i64> {
    (s.root() == Type::Int64 && s.k(0) == u32::MAX as i64).then_some(0)
}
fn k_low32(_: &Subst) -> Option<i64> {
    Some(u32::MAX as i64)
}
fn when_nonzero(s: &Subst) -> Option<i64> {
    (s.k(0) != 0).then_some(0)
}
fn when_zero(s: &Subst) -> Option<i64> {
    (s.k(0) == 0).then_some(0)
}
fn k_reflexive(s: &Subst) -> Option<i64> {
    Some(matches!(s.cmps[0]?, Equal | LessEqual | GreaterEqual | AboveEqual | BelowEqual) as i64)
}

pub fn invert(op: Opcode) -> Opcode {
    match op {
        Equal => NotEqual,
        NotEqual => Equal,
        LessThan => GreaterEqual,
        GreaterEqual => LessThan,
        GreaterThan => LessEqual,
        LessEqual => GreaterThan,
        Above => BelowEqual,
        BelowEqual => Above,
        Below => AboveEqual,
        AboveEqual => Below,
        op => op,
    }
}

pub fn swap(op: Opcode) -> Opcode {
    match op {
        LessThan => GreaterThan,
        GreaterThan => LessThan,
        LessEqual => GreaterEqual,
        GreaterEqual => LessEqual,
        Above => Below,
        Below => Above,
        AboveEqual => BelowEqual,
        BelowEqual => AboveEqual,
        op => op,
    }
}

pub static RULES: &[Rule] = &[
    Rule { name: "add-zero", lhs: P::Op(Add, &[X, P::Lit(0)]), rhs: RX },
    Rule { name: "sub-zero", lhs: P::Op(Sub, &[X, P::Lit(0)]), rhs: RX },
    Rule { name: "sub-self", lhs: P::Op(Sub, &[X, X]), rhs: R::Lit(Cty::Root, 0) },
    Rule { name: "mul-one", lhs: P::Op(Mul, &[X, P::Lit(1)]), rhs: RX },
    Rule { name: "mul-zero", lhs: P::Op(Mul, &[X, P::Lit(0)]), rhs: R::Lit(Cty::Root, 0) },
    Rule { name: "mul-minus-one", lhs: P::Op(Mul, &[X, P::Lit(-1)]), rhs: R::Op(Neg, &[RX]) },
    Rule { name: "and-zero", lhs: P::Op(BitAnd, &[X, P::Lit(0)]), rhs: R::Lit(Cty::Root, 0) },
    Rule { name: "and-ones", lhs: P::Op(BitAnd, &[X, P::Lit(-1)]), rhs: RX },
    Rule { name: "and-self", lhs: P::Op(BitAnd, &[X, X]), rhs: RX },
    Rule { name: "or-zero", lhs: P::Op(BitOr, &[X, P::Lit(0)]), rhs: RX },
    Rule { name: "or-ones", lhs: P::Op(BitOr, &[X, P::Lit(-1)]), rhs: R::Lit(Cty::Root, -1) },
    Rule { name: "or-self", lhs: P::Op(BitOr, &[X, X]), rhs: RX },
    Rule { name: "xor-zero", lhs: P::Op(BitXor, &[X, P::Lit(0)]), rhs: RX },
    Rule { name: "xor-self", lhs: P::Op(BitXor, &[X, X]), rhs: R::Lit(Cty::Root, 0) },
    Rule { name: "xor-cancel", lhs: P::Op(BitXor, &[P::Op(BitXor, &[X, Y]), Y]), rhs: RX },
    Rule { name: "and-absorb", lhs: P::Op(BitAnd, &[X, P::Op(BitOr, &[X, Y])]), rhs: RX },
    Rule { name: "or-absorb", lhs: P::Op(BitOr, &[X, P::Op(BitAnd, &[X, Y])]), rhs: RX },
    Rule { name: "neg-neg", lhs: P::Op(Neg, &[P::Op(Neg, &[X])]), rhs: RX },
    Rule { name: "shl-zero", lhs: P::Op(Shl, &[X, K0]), rhs: R::When(when_shift_zero, &RX) },
    Rule { name: "sshr-zero", lhs: P::Op(SShr, &[X, K0]), rhs: R::When(when_shift_zero, &RX) },
    Rule { name: "zshr-zero", lhs: P::Op(ZShr, &[X, K0]), rhs: R::When(when_shift_zero, &RX) },
    Rule { name: "add-comm", lhs: P::Op(Add, &[X, Y]), rhs: R::Op(Add, &[RY, RX]) },
    Rule { name: "mul-comm", lhs: P::Op(Mul, &[X, Y]), rhs: R::Op(Mul, &[RY, RX]) },
    Rule { name: "and-comm", lhs: P::Op(BitAnd, &[X, Y]), rhs: R::Op(BitAnd, &[RY, RX]) },
    Rule { name: "or-comm", lhs: P::Op(BitOr, &[X, Y]), rhs: R::Op(BitOr, &[RY, RX]) },
    Rule { name: "xor-comm", lhs: P::Op(BitXor, &[X, Y]), rhs: R::Op(BitXor, &[RY, RX]) },
    Rule { name: "add-sub-cancel", lhs: P::Op(Sub, &[P::Op(Add, &[X, Y]), Y]), rhs: RX },
    Rule { name: "sub-add-cancel", lhs: P::Op(Add, &[P::Op(Sub, &[X, Y]), Y]), rhs: RX },
    Rule { name: "sub-sub-cancel", lhs: P::Op(Sub, &[X, P::Op(Sub, &[X, Y])]), rhs: RY },
    Rule { name: "zero-sub", lhs: P::Op(Sub, &[P::Lit(0), X]), rhs: R::Op(Neg, &[RX]) },
    Rule { name: "add-neg", lhs: P::Op(Add, &[X, P::Op(Neg, &[Y])]), rhs: R::Op(Sub, &[RX, RY]) },
    Rule { name: "sub-neg", lhs: P::Op(Sub, &[X, P::Op(Neg, &[Y])]), rhs: R::Op(Add, &[RX, RY]) },
    Rule { name: "sub-const", lhs: P::Op(Sub, &[X, K0]), rhs: R::Op(Add, &[RX, R::K(Cty::Root, k_neg)]) },
    Rule { name: "add-assoc-const", lhs: P::Op(Add, &[P::Op(Add, &[X, K0]), K1]), rhs: R::Op(Add, &[RX, R::K(Cty::Root, k_add)]) },
    Rule { name: "mul-assoc-const", lhs: P::Op(Mul, &[P::Op(Mul, &[X, K0]), K1]), rhs: R::Op(Mul, &[RX, R::K(Cty::Root, k_mul)]) },
    Rule { name: "and-assoc-const", lhs: P::Op(BitAnd, &[P::Op(BitAnd, &[X, K0]), K1]), rhs: R::Op(BitAnd, &[RX, R::K(Cty::Root, k_and)]) },
    Rule { name: "or-assoc-const", lhs: P::Op(BitOr, &[P::Op(BitOr, &[X, K0]), K1]), rhs: R::Op(BitOr, &[RX, R::K(Cty::Root, k_or)]) },
    Rule { name: "xor-assoc-const", lhs: P::Op(BitXor, &[P::Op(BitXor, &[X, K0]), K1]), rhs: R::Op(BitXor, &[RX, R::K(Cty::Root, k_xor)]) },
    Rule { name: "add-float-const", lhs: P::Op(Add, &[P::Op(Add, &[X, K0]), Y]), rhs: R::Op(Add, &[R::Op(Add, &[RX, RY]), R::K(Cty::Root, |s| Some(s.k(0)))]) },
    Rule { name: "mul-float-const", lhs: P::Op(Mul, &[P::Op(Mul, &[X, K0]), Y]), rhs: R::Op(Mul, &[R::Op(Mul, &[RX, RY]), R::K(Cty::Root, |s| Some(s.k(0)))]) },
    Rule { name: "and-float-const", lhs: P::Op(BitAnd, &[P::Op(BitAnd, &[X, K0]), Y]), rhs: R::Op(BitAnd, &[R::Op(BitAnd, &[RX, RY]), R::K(Cty::Root, |s| Some(s.k(0)))]) },
    Rule { name: "or-float-const", lhs: P::Op(BitOr, &[P::Op(BitOr, &[X, K0]), Y]), rhs: R::Op(BitOr, &[R::Op(BitOr, &[RX, RY]), R::K(Cty::Root, |s| Some(s.k(0)))]) },
    Rule { name: "xor-float-const", lhs: P::Op(BitXor, &[P::Op(BitXor, &[X, K0]), Y]), rhs: R::Op(BitXor, &[R::Op(BitXor, &[RX, RY]), R::K(Cty::Root, |s| Some(s.k(0)))]) },
    Rule { name: "add-self", lhs: P::Op(Add, &[X, X]), rhs: R::Op(Shl, &[RX, R::K(Cty::I32, k_one)]) },
    Rule { name: "mul-factor", lhs: P::Op(Add, &[P::Op(Mul, &[X, K0]), P::Op(Mul, &[X, K1])]), rhs: R::Op(Mul, &[RX, R::K(Cty::Root, k_add)]) },
    Rule { name: "mul-add-self", lhs: P::Op(Add, &[P::Op(Mul, &[X, K0]), X]), rhs: R::Op(Mul, &[RX, R::K(Cty::Root, k_inc)]) },
    Rule { name: "mul-sub-self", lhs: P::Op(Sub, &[P::Op(Mul, &[X, K0]), X]), rhs: R::Op(Mul, &[RX, R::K(Cty::Root, k_dec)]) },
    Rule { name: "mul-pow2", lhs: P::Op(Mul, &[X, K0]), rhs: R::Op(Shl, &[RX, R::K(Cty::I32, k_log2)]) },
    Rule { name: "mul-pow2-plus-one", lhs: P::Op(Mul, &[X, K0]), rhs: R::Op(Add, &[RX, R::Op(Shl, &[RX, R::K(Cty::I32, k_log2_dec)])]) },
    Rule { name: "mul-pow2-minus-one", lhs: P::Op(Mul, &[X, K0]), rhs: R::Op(Sub, &[R::Op(Shl, &[RX, R::K(Cty::I32, k_log2_inc)]), RX]) },
    Rule { name: "shl-shl", lhs: P::Op(Shl, &[P::Op(Shl, &[X, K0]), K1]), rhs: R::Op(Shl, &[RX, R::K(Cty::I32, k_shift_sum)]) },
    Rule { name: "sshr-sshr", lhs: P::Op(SShr, &[P::Op(SShr, &[X, K0]), K1]), rhs: R::Op(SShr, &[RX, R::K(Cty::I32, k_sshr_sum)]) },
    Rule { name: "zshr-zshr", lhs: P::Op(ZShr, &[P::Op(ZShr, &[X, K0]), K1]), rhs: R::Op(ZShr, &[RX, R::K(Cty::I32, k_shift_sum)]) },
    Rule { name: "zshr-zshr-overflow", lhs: P::Op(ZShr, &[P::Op(ZShr, &[X, K0]), K1]), rhs: R::K(Cty::Root, k_zshr_overflow) },
    Rule { name: "zshr-mask", lhs: P::Op(BitAnd, &[P::Op(ZShr, &[X, K0]), K1]), rhs: R::When(when_low_mask, &R::Op(ZShr, &[RX, R::K(Cty::I32, |s| Some(s.k(0)))])) },
    Rule { name: "shl-mask", lhs: P::Op(BitAnd, &[P::Op(Shl, &[X, K0]), K1]), rhs: R::When(when_high_mask, &R::Op(Shl, &[RX, R::K(Cty::I32, |s| Some(s.k(0)))])) },
    Rule { name: "shl-zshr", lhs: P::Op(ZShr, &[P::Op(Shl, &[X, K0]), K1]), rhs: R::Op(BitAnd, &[RX, R::K(Cty::Root, k_low_mask)]) },
    Rule { name: "zshr-shl", lhs: P::Op(Shl, &[P::Op(ZShr, &[X, K0]), K1]), rhs: R::Op(BitAnd, &[RX, R::K(Cty::Root, k_high_mask)]) },
    Rule { name: "sext8", lhs: P::Op(SShr, &[P::Op(Shl, &[X, K0]), K1]), rhs: R::When(when_sext8_32, &R::Op(SExt8, &[RX])) },
    Rule { name: "sext16", lhs: P::Op(SShr, &[P::Op(Shl, &[X, K0]), K1]), rhs: R::When(when_sext16_32, &R::Op(SExt16, &[RX])) },
    Rule { name: "sext8-64", lhs: P::Op(SShr, &[P::Op(Shl, &[X, K0]), K1]), rhs: R::When(when_sext8_64, &R::Op(SExt8To64, &[R::Op(Trunc, &[RX])])) },
    Rule { name: "sext16-64", lhs: P::Op(SShr, &[P::Op(Shl, &[X, K0]), K1]), rhs: R::When(when_sext16_64, &R::Op(SExt16To64, &[R::Op(Trunc, &[RX])])) },
    Rule { name: "sext32-64", lhs: P::Op(SShr, &[P::Op(Shl, &[X, K0]), K1]), rhs: R::When(when_sext32_64, &R::Op(SExt32, &[R::Op(Trunc, &[RX])])) },
    Rule { name: "and-low32", lhs: P::Op(BitAnd, &[X, K0]), rhs: R::When(when_low32, &R::Op(ZExt32, &[R::Op(Trunc, &[RX])])) },
    Rule { name: "zext-trunc", lhs: P::Op(ZExt32, &[P::Op(Trunc, &[X])]), rhs: R::Op(BitAnd, &[RX, R::K(Cty::Root, k_low32)]) },
    Rule { name: "trunc-zext", lhs: P::Op(Trunc, &[P::Op(ZExt32, &[X])]), rhs: RX },
    Rule { name: "trunc-sext", lhs: P::Op(Trunc, &[P::Op(SExt32, &[X])]), rhs: RX },
    Rule { name: "cmp-swap", lhs: P::Cmp(0, &[X, Y]), rhs: R::Cmp(0, Flip::Swap, &[RY, RX]) },
    Rule { name: "cmp-self", lhs: P::Cmp(0, &[X, X]), rhs: R::K(Cty::Root, k_reflexive) },
    Rule { name: "cmp-eq-zero", lhs: P::Op(Equal, &[P::Cmp(0, &[X, Y]), P::Lit(0)]), rhs: R::Cmp(0, Flip::Invert, &[RX, RY]) },
    Rule { name: "cmp-ne-zero", lhs: P::Op(NotEqual, &[P::Cmp(0, &[X, Y]), P::Lit(0)]), rhs: R::Cmp(0, Flip::Same, &[RX, RY]) },
    Rule { name: "cmp-eq-one", lhs: P::Op(Equal, &[P::Cmp(0, &[X, Y]), P::Lit(1)]), rhs: R::Cmp(0, Flip::Same, &[RX, RY]) },
    Rule { name: "cmp-ne-one", lhs: P::Op(NotEqual, &[P::Cmp(0, &[X, Y]), P::Lit(1)]), rhs: R::Cmp(0, Flip::Invert, &[RX, RY]) },
    Rule { name: "cmp-xor-one", lhs: P::Op(BitXor, &[P::Cmp(0, &[X, Y]), P::Lit(1)]), rhs: R::Cmp(0, Flip::Invert, &[RX, RY]) },
    Rule { name: "cmp-and-one", lhs: P::Op(BitAnd, &[P::Cmp(0, &[X, Y]), P::Lit(1)]), rhs: R::Cmp(0, Flip::Same, &[RX, RY]) },
    Rule { name: "eq-add-const", lhs: P::Op(Equal, &[P::Op(Add, &[X, K0]), K1]), rhs: R::Op(Equal, &[RX, R::K(Cty::Of(0), k_sub10)]) },
    Rule { name: "ne-add-const", lhs: P::Op(NotEqual, &[P::Op(Add, &[X, K0]), K1]), rhs: R::Op(NotEqual, &[RX, R::K(Cty::Of(0), k_sub10)]) },
    Rule { name: "eq-sub-zero", lhs: P::Op(Equal, &[P::Op(Sub, &[X, Y]), P::Lit(0)]), rhs: R::Op(Equal, &[RX, RY]) },
    Rule { name: "ne-sub-zero", lhs: P::Op(NotEqual, &[P::Op(Sub, &[X, Y]), P::Lit(0)]), rhs: R::Op(NotEqual, &[RX, RY]) },
    Rule { name: "eq-xor-zero", lhs: P::Op(Equal, &[P::Op(BitXor, &[X, Y]), P::Lit(0)]), rhs: R::Op(Equal, &[RX, RY]) },
    Rule { name: "ne-xor-zero", lhs: P::Op(NotEqual, &[P::Op(BitXor, &[X, Y]), P::Lit(0)]), rhs: R::Op(NotEqual, &[RX, RY]) },
    Rule { name: "above-zero", lhs: P::Op(Above, &[X, P::Lit(0)]), rhs: R::Op(NotEqual, &[RX, R::Lit(Cty::Of(0), 0)]) },
    Rule { name: "below-equal-zero", lhs: P::Op(BelowEqual, &[X, P::Lit(0)]), rhs: R::Op(Equal, &[RX, R::Lit(Cty::Of(0), 0)]) },
    Rule { name: "above-equal-zero", lhs: P::Op(AboveEqual, &[X, P::Lit(0)]), rhs: R::Lit(Cty::Root, 1) },
    Rule { name: "below-zero", lhs: P::Op(Below, &[X, P::Lit(0)]), rhs: R::Lit(Cty::Root, 0) },
    Rule { name: "select-same", lhs: P::Op(Select, &[Z, X, X]), rhs: RX },
    Rule { name: "select-eq-zero", lhs: P::Op(Select, &[P::Op(Equal, &[Z, P::Lit(0)]), X, Y]), rhs: R::Op(Select, &[RZ, RY, RX]) },
    Rule { name: "select-ne-zero", lhs: P::Op(Select, &[P::Op(NotEqual, &[Z, P::Lit(0)]), X, Y]), rhs: R::Op(Select, &[RZ, RX, RY]) },
    Rule { name: "select-true", lhs: P::Op(Select, &[K0, X, Y]), rhs: R::When(when_nonzero, &RX) },
    Rule { name: "select-false", lhs: P::Op(Select, &[K0, X, Y]), rhs: R::When(when_zero, &RY) },
];

pub struct Match {
    pub rule: usize,
    pub class: ClassId,
    pub subst: Subst,
}

pub fn node_mask(op: Op) -> u128 {
    match op {
        Op::Pure(o) => 1u128 << (o as u8 as u32 & 127),
        _ => 0,
    }
}

pub fn root_mask(p: &P) -> u128 {
    match *p {
        P::Op(op, _) => 1u128 << (op as u8 as u32 & 127),
        P::Cmp(..) => (0..crate::opcode::NUMBER_OF_OPCODES).filter(|&i| is_compare(crate::opcode::opcode_from_index(i))).fold(0u128, |m, i| m | (1u128 << (i as u32 & 127))),
        _ => u128::MAX,
    }
}

pub fn search(graph: &EGraph, rule: usize, class: ClassId, limit: usize, out: &mut Vec<Match>) {
    let mut found = Vec::new();
    let subst = Subst { root_ty: Some(graph.ty(class)), ..Subst::default() };
    match_pattern(graph, &RULES[rule].lhs, class, subst, &mut found, limit);
    for subst in found {
        out.push(Match { rule, class, subst });
    }
}

fn match_pattern(graph: &EGraph, p: &P, class: ClassId, s: Subst, out: &mut Vec<Subst>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let class = graph.find(class);
    match *p {
        P::V(i) => {
            let i = i as usize;
            let mut s = s;
            if s.bound & (1 << i) != 0 {
                if graph.find(s.vars[i]) != class {
                    return;
                }
            } else {
                s.bound |= 1 << i;
                s.vars[i] = class;
            }
            out.push(s);
        }
        P::K(i) => {
            let Some(k) = graph.konst(class) else {
                return;
            };
            let i = i as usize;
            let mut s = s;
            if s.kbound & (1 << i) != 0 {
                if s.ks[i] != k {
                    return;
                }
            } else {
                s.kbound |= 1 << i;
                s.ks[i] = k;
            }
            out.push(s);
        }
        P::Lit(v) => {
            if graph.konst(class).is_some_and(|k| k == norm(graph.ty(class), v)) {
                out.push(s);
            }
        }
        P::Op(op, children) => {
            for node in &graph.class(class).nodes {
                if node.op == Op::Pure(op) && node.arity as usize == children.len() {
                    match_children(graph, children, node, s, out, limit);
                }
            }
        }
        P::Cmp(slot, children) => {
            for node in &graph.class(class).nodes {
                let Op::Pure(op) = node.op else {
                    continue;
                };
                if !is_compare(op) || node.arity as usize != children.len() {
                    continue;
                }
                let slot = slot as usize;
                let mut s = s;
                match s.cmps[slot] {
                    Some(bound) if bound != op => continue,
                    _ => s.cmps[slot] = Some(op),
                }
                match_children(graph, children, node, s, out, limit);
            }
        }
    }
}

fn match_children(graph: &EGraph, children: &[P], node: &ENode, s: Subst, out: &mut Vec<Subst>, limit: usize) {
    let mut current = vec![s];
    for (i, child) in children.iter().enumerate() {
        let mut next = Vec::new();
        for s in current {
            match_pattern(graph, child, node.ch[i], s, &mut next, limit);
        }
        if next.is_empty() {
            return;
        }
        current = next;
    }
    for s in current {
        if out.len() >= limit {
            return;
        }
        out.push(s);
    }
}

fn const_type(graph: &EGraph, cty: Cty, s: &Subst) -> Type {
    match cty {
        Cty::Root => s.root(),
        Cty::I32 => Type::Int32,
        Cty::Of(i) => graph.ty(s.vars[i as usize]),
    }
}

pub fn instantiate(graph: &mut EGraph, r: &R, s: &Subst) -> Option<ClassId> {
    match *r {
        R::V(i) => Some(graph.find(s.vars[i as usize])),
        R::K(cty, f) => {
            let ty = const_type(graph, cty, s);
            if !ty.is_int() {
                return None;
            }
            let k = f(s)?;
            Some(graph.add(ENode::konst(ty, k)))
        }
        R::Lit(cty, v) => {
            let ty = const_type(graph, cty, s);
            if !ty.is_int() {
                return None;
            }
            Some(graph.add(ENode::konst(ty, v)))
        }
        R::When(f, inner) => {
            f(s)?;
            instantiate(graph, inner, s)
        }
        R::Op(op, children) => build(graph, op, children, s),
        R::Cmp(slot, flip, children) => {
            let op = s.cmps[slot as usize]?;
            let op = match flip {
                Flip::Same => op,
                Flip::Invert => invert(op),
                Flip::Swap => swap(op),
            };
            build(graph, op, children, s)
        }
    }
}

fn build(graph: &mut EGraph, op: Opcode, children: &[R], s: &Subst) -> Option<ClassId> {
    let mut ids = [0; 3];
    let mut tys = [Type::Void; 3];
    for (i, child) in children.iter().enumerate() {
        ids[i] = instantiate(graph, child, s)?;
        tys[i] = graph.ty(ids[i]);
    }
    let n = children.len();
    let ty = result_type(op, &tys[..n])?;
    Some(graph.add(ENode::pure(op, ty, &ids[..n])))
}
