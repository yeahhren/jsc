// Ported from JavaScriptCore b3/B3ReduceStrength.cpp, B3ReduceStrength.h, BSD-2-Clause, Copyright Apple Inc. and Oven, Inc.

use crate::block::FrequentedBlock;
use crate::dominators::Dominators;
use crate::effects::Effects;
use crate::heap::HeapSet;
use crate::insertion_set::InsertionSet;
use crate::int_range::{compute_division_magic_i32, IntRange};
use crate::opcode::*;
use crate::origin::Origin;
use crate::phases::eliminate_dead_code;
use crate::phases::pure_cse::PureCSE;
use crate::procedure::Procedure;
use crate::range_reductions::{find_range_reduction, RangeReductionKind};
use crate::stackmap::ConstrainedValue;
use crate::types::Type;
use crate::value::*;
use crate::PhiChildren;
use overture_air::fx::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReduceStrengthPass {
    Initial,
    Final,
}

fn returns_bool(proc: &Procedure, value: ValueId, depth: u32) -> bool {
    let v = proc.value(value);
    if v.ty() != Type::Int32 || depth > 8 {
        return false;
    }
    let ask = |i: usize| returns_bool(proc, v.child(i), depth + 1);
    match v.opcode() {
        Const32 => v.as_int32() == 0 || v.as_int32() == 1,
        BitAnd => ask(0) || ask(1),
        BitOr | BitXor => ask(0) && ask(1),
        Select => ask(1) && ask(2),
        Identity => ask(0),
        Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual | EqualOrUnordered
        | AtomicWeakCAS => true,
        _ => false,
    }
}

pub fn value_returns_bool(proc: &Procedure, value: ValueId) -> bool {
    returns_bool(proc, value, 0)
}

pub fn range_for(proc: &Procedure, value: ValueId, time_to_live: u32) -> IntRange {
    let v = proc.value(value);
    if time_to_live == 0 {
        return IntRange::top(v.ty());
    }
    let child = |i: usize| proc.value(v.child(i));
    let range = |i: usize| range_for(proc, v.child(i), time_to_live - 1);
    match v.opcode() {
        Const32 | Const64 => {
            let x = v.as_int();
            return IntRange::new(x, x);
        }
        BitAnd => {
            if child(1).has_int() {
                return IntRange::range_for_mask(child(1).as_int(), v.ty());
            }
        }
        SShr => {
            if child(1).has_int32() {
                return range(0).sshr(child(1).as_int32(), v.ty());
            }
        }
        ZShr => {
            if child(1).has_int32() {
                return range(0).zshr(child(1).as_int32(), v.ty());
            }
        }
        Shl => {
            if child(1).has_int32() {
                return range(0).shl(child(1).as_int32(), v.ty());
            }
        }
        Add => return range(0).add(&range(1), v.ty()),
        Sub => return range(0).sub(&range(1), v.ty()),
        Mul => return range(0).mul(&range(1), v.ty()),
        SExt8 | SExt8To64 => return range(0).sext(8),
        SExt16 | SExt16To64 => return range(0).sext(16),
        SExt32 => return range(0).sext(32),
        ZExt32 => return range(0).zext32(),
        Trunc => {
            if proc.ty(v.child(0)) == Type::Int64 {
                let r = range(0);
                if r.is_subset_of(&IntRange::top(Type::Int32)) {
                    return r;
                }
            }
        }
        Select => {
            if v.ty().is_int() {
                let when_true = range_for(proc, v.child(1), time_to_live - 1);
                let when_false = range_for(proc, v.child(2), time_to_live - 1);
                return IntRange::new(when_true.min().min(when_false.min()), when_true.max().max(when_false.max()));
            }
        }
        Load8Z => return IntRange::new(0, u8::MAX as i64),
        Load8S => return IntRange::new(i8::MIN as i64, i8::MAX as i64),
        Load16Z => return IntRange::new(0, u16::MAX as i64),
        Load16S => return IntRange::new(i16::MIN as i64, i16::MAX as i64),
        _ => {}
    }
    IntRange::top(v.ty())
}

fn should_swap_binary_operands(proc: &Procedure, value: ValueId) -> bool {
    let v = proc.value(value);
    let (c0, c1) = (proc.value(v.child(0)), proc.value(v.child(1)));
    if c1.is_constant() || c0.opcode() == AtomicStrongCAS {
        return false;
    }
    if c0.is_constant() {
        return true;
    }
    if c1.opcode() == AtomicStrongCAS {
        return true;
    }
    c0.index() > c1.index()
}

struct ReduceStrength<'a> {
    proc: &'a mut Procedure,
    insertion_set: InsertionSet,
    root: BlockId,
    value_for_constant: HashMap<ValueKey, ValueId>,
    block: BlockId,
    index: usize,
    value: ValueId,
    dominators: Option<Arc<Dominators>>,
    pure_cse: PureCSE,
    changed: bool,
    changed_cfg: bool,
}

impl<'a> ReduceStrength<'a> {
    fn c(&self, i: usize) -> ValueId {
        self.proc.child(self.value, i)
    }
    fn cv(&self, i: usize) -> &Value {
        self.proc.value(self.c(i))
    }
    fn gc(&self, i: usize, j: usize) -> ValueId {
        self.proc.child(self.c(i), j)
    }
    fn gcv(&self, i: usize, j: usize) -> &Value {
        self.proc.value(self.gc(i, j))
    }
    fn me(&self) -> &Value {
        self.proc.value(self.value)
    }
    fn origin(&self) -> Origin {
        self.me().origin
    }
    fn ty(&self) -> Type {
        self.me().ty()
    }
    fn op_of(&self, id: ValueId) -> Opcode {
        self.proc.opcode(id)
    }
    fn set_child(&mut self, i: usize, id: ValueId) {
        self.proc.value_mut(self.value).set_child(i, id);
    }
    fn swap_children(&mut self, i: usize, j: usize) {
        let (a, b) = (self.c(i), self.c(j));
        self.set_child(i, b);
        self.set_child(j, a);
    }
    fn insert(&mut self, kind: impl Into<Kind>, children: &[ValueId]) -> ValueId {
        let origin = self.origin();
        self.insertion_set.insert(self.proc, self.index, kind, origin, children)
    }
    fn insert_const32(&mut self, v: i32) -> ValueId {
        let origin = self.origin();
        self.insertion_set.insert_int_constant(self.proc, self.index, origin, Type::Int32, v as i64)
    }
    fn insert_const64(&mut self, v: i64) -> ValueId {
        let origin = self.origin();
        self.insertion_set.insert_int_constant(self.proc, self.index, origin, Type::Int64, v)
    }
    fn insert_int_constant_like(&mut self, like: ValueId, v: i64) -> ValueId {
        self.insertion_set.insert_int_constant_like(self.proc, self.index, like, v)
    }
    fn konst(&mut self, k: Option<Konst>) -> Option<ValueId> {
        let origin = self.origin();
        k.map(|k| self.proc.add_konst(origin, k))
    }
    fn replace_with_new_value(&mut self, new_value: Option<ValueId>) -> bool {
        let new_value = match new_value {
            Some(v) => v,
            None => return false,
        };
        self.insertion_set.insert_value(self.index, new_value);
        self.proc.replace_with_identity(self.value, new_value);
        self.changed = true;
        true
    }
    fn replace_with_konst(&mut self, k: Option<Konst>) -> bool {
        let v = self.konst(k);
        self.replace_with_new_value(v)
    }
    fn replace_with_new(&mut self, kind: impl Into<Kind>, children: &[ValueId]) {
        let origin = self.origin();
        let v = self.proc.new_value(kind, origin, children);
        self.replace_with_new_value(Some(v));
    }
    fn replace_with_identity(&mut self, new_value: ValueId) {
        self.proc.replace_with_identity(self.value, new_value);
        self.changed = true;
    }
    fn handle_commutativity(&mut self) {
        if should_swap_binary_operands(self.proc, self.value) {
            self.swap_children(0, 1);
            self.changed = true;
        }
    }
    fn range_for(&self, v: ValueId) -> IntRange {
        range_for(self.proc, v, 5)
    }
    fn returns_bool(&self, v: ValueId) -> bool {
        value_returns_bool(self.proc, v)
    }
    fn all_ones(&self, v: ValueId) -> bool {
        let ty = self.proc.ty(v);
        (ty == Type::Int64 && self.proc.value(v).is_int64(-1)) || (ty == Type::Int32 && self.proc.value(v).is_int32(-1))
    }

    fn run(&mut self) -> bool {
        let mut result = false;
        loop {
            self.changed = false;
            self.changed_cfg = false;
            self.simplify_cfg();
            if self.changed_cfg {
                self.proc.reset_reachability();
                self.proc.invalidate_cfg();
                self.changed = true;
            }
            eliminate_dead_code::eliminate_dead_code(self.proc);
            self.simplify_ssa();
            if self.proc.opt_level() >= 2 {
                self.proc.reset_value_owners();
                self.dominators = Some(self.proc.dominators());
                self.pure_cse.clear();
            } else {
                self.dominators = None;
            }
            self.value_for_constant.clear();
            self.root = self.proc.root();
            for block in self.proc.blocks_in_pre_order() {
                self.block = block;
                self.index = 0;
                while self.index < self.proc.block(block).size() {
                    self.value = self.proc.block(block).at(self.index);
                    self.proc.perform_substitution(self.value);
                    const MAX_REDUCTION_ATTEMPTS: u32 = 8;
                    for _ in 0..MAX_REDUCTION_ATTEMPTS {
                        let saved = std::mem::replace(&mut self.changed, false);
                        self.reduce_value_strength();
                        let changed_this_attempt = self.changed;
                        self.changed |= saved;
                        if !changed_this_attempt {
                            break;
                        }
                        let op = self.proc.opcode(self.value);
                        if op == Identity || op == Nop || self.changed_cfg {
                            break;
                        }
                    }
                    if self.proc.opt_level() >= 2 {
                        self.replace_if_redundant();
                    }
                    self.index += 1;
                }
                self.insertion_set.execute(self.proc, block);
            }
            self.handle_changed_cfg_if_necessary();
            result |= self.changed;
            if !(self.changed && self.proc.opt_level() >= 2) {
                break;
            }
        }
        if self.proc.opt_level() < 2 {
            self.changed_cfg = false;
            self.simplify_cfg();
            self.handle_changed_cfg_if_necessary();
        }
        result
    }

    fn replace_if_redundant(&mut self) {
        if let Some(dominators) = self.dominators.clone() {
            if self.proc.try_value(self.value).map_or(false, |v| v.owner.is_some()) {
                self.changed |= self.pure_cse.process(self.proc, self.value, &dominators);
            }
        }
    }

    fn handle_changed_cfg_if_necessary(&mut self) {
        if self.changed_cfg {
            self.proc.reset_reachability();
            self.proc.invalidate_cfg();
            self.dominators = None;
            self.changed = true;
        }
    }

    fn handle_shift_amount(&mut self) {
        if self.cv(1).is_int32(0) {
            let c0 = self.c(0);
            self.replace_with_identity(c0);
            return;
        }
        let mask = if self.ty() == Type::Int32 { 31 } else { 63 };
        if self.op_of(self.c(1)) == BitAnd && self.gcv(1, 1).has_int32() && (self.gcv(1, 1).as_int32() & mask) == mask {
            let inner = self.gc(1, 0);
            self.set_child(1, inner);
            self.changed = true;
        }
    }

    fn handle_mul_distributivity(&mut self) -> bool {
        if self.op_of(self.c(0)) != Mul || self.op_of(self.c(1)) != Mul {
            return false;
        }
        let (a0, a1, b0, b1) = (self.gc(0, 0), self.gc(0, 1), self.gc(1, 0), self.gc(1, 1));
        let (common, x1, x2) = if a0 == b0 {
            (a0, a1, b1)
        } else if a0 == b1 {
            (a0, a1, b0)
        } else if a1 == b0 {
            (a1, a0, b1)
        } else if a1 == b1 {
            (a1, a0, b0)
        } else {
            return false;
        };
        let op = self.me().opcode();
        let sum = self.insert(op, &[x1, x2]);
        self.replace_with_new(Mul, &[common, sum]);
        true
    }

    fn handle_bit_and_distributivity(&mut self) -> bool {
        let outer = self.me().opcode();
        let inner = self.op_of(self.c(0));
        if inner != self.op_of(self.c(1)) || !matches!(inner, BitAnd | BitOr | BitXor) {
            return false;
        }
        let (a0, a1, b0, b1) = (self.gc(0, 0), self.gc(0, 1), self.gc(1, 0), self.gc(1, 1));
        let (common, x1, x2) = if a0 == b0 {
            (a0, a1, b1)
        } else if a0 == b1 {
            (a0, a1, b0)
        } else if a1 == b0 {
            (a1, a0, b1)
        } else if a1 == b1 {
            (a1, a0, b0)
        } else {
            return false;
        };
        if outer == BitXor && inner == BitXor {
            self.replace_with_new(BitXor, &[x1, x2]);
            return true;
        }
        let distributes = inner == outer || matches!((outer, inner), (BitOr, BitAnd) | (BitAnd, BitOr) | (BitXor, BitAnd));
        if !distributes {
            return false;
        }
        let bit_op = self.insert(outer, &[x1, x2]);
        self.replace_with_new(inner, &[bit_op, common]);
        true
    }

    fn canonicalize_comparison(&self) -> (Opcode, ValueId, ValueId) {
        if should_swap_binary_operands(self.proc, self.value) {
            (flipped_relation(self.me().opcode()), self.c(1), self.c(0))
        } else {
            (self.me().opcode(), self.c(0), self.c(1))
        }
    }

    fn reduce_value_strength(&mut self) {
        if self.try_reduce_with_ranges() {
            return;
        }
        let op = self.me().opcode();
        match op {
            Opaque => {
                if self.op_of(self.c(0)) == Opaque {
                    let c0 = self.c(0);
                    self.replace_with_identity(c0);
                }
            }
            Add => self.reduce_add(),
            Sub => self.reduce_sub(),
            PurifyNaN => {
                let k = const_purify_nan(self.cv(0));
                if self.replace_with_konst(k) {
                    return;
                }
                if matches!(self.op_of(self.c(0)), PurifyNaN | IToD | IToF | FloatToDouble | DoubleToFloat) || !self.cv(0).ty().is_float() {
                    let c0 = self.c(0);
                    self.replace_with_identity(c0);
                }
            }
            Neg => self.reduce_neg(),
            Mul => self.reduce_mul(),
            MulHigh => {
                let k = const_mul_high(self.cv(0), self.cv(1));
                self.replace_with_konst(k);
            }
            UMulHigh => {
                let k = const_umul_high(self.cv(0), self.cv(1));
                self.replace_with_konst(k);
            }
            Div => self.reduce_div(),
            UDiv => {
                let k = const_udiv(self.cv(0), self.cv(1));
                if self.replace_with_konst(k) {
                    return;
                }
                if self.cv(1).has_int() {
                    let divisor = self.cv(1).as_int();
                    let divisor = if self.ty() == Type::Int32 { divisor as u32 as u64 } else { divisor as u64 };
                    if divisor == 1 {
                        let c0 = self.c(0);
                        self.replace_with_identity(c0);
                    } else if divisor.is_power_of_two() {
                        let c0 = self.c(0);
                        let shift = self.insert_const32(divisor.trailing_zeros() as i32);
                        self.replace_with_new(ZShr, &[c0, shift]);
                    }
                }
            }
            Mod => self.reduce_mod(),
            UMod => {
                let k = const_umod(self.cv(0), self.cv(1));
                if self.replace_with_konst(k) {
                    return;
                }
                if self.cv(1).has_int() {
                    let divisor = self.cv(1).as_int();
                    let divisor = if self.ty() == Type::Int32 { divisor as u32 as u64 } else { divisor as u64 };
                    if divisor == 1 {
                        let me = self.value;
                        let zero = self.proc.add_int_constant_like(me, 0);
                        self.replace_with_new_value(Some(zero));
                    } else if divisor.is_power_of_two() {
                        let c0 = self.c(0);
                        let mask = self.insert_int_constant_like(self.value, (divisor - 1) as i64);
                        self.replace_with_new(BitAnd, &[c0, mask]);
                    }
                }
            }
            FMax => {
                let k = const_fmax(self.cv(0), self.cv(1));
                self.replace_with_konst(k);
            }
            FMin => {
                let k = const_fmin(self.cv(0), self.cv(1));
                self.replace_with_konst(k);
            }
            BitAnd => self.reduce_bit_and(),
            BitOr => self.reduce_bit_or(),
            BitXor => self.reduce_bit_xor(),
            Shl => self.reduce_shl(),
            SShr => self.reduce_sshr(),
            ZShr => {
                let k = const_zshr(self.cv(0), self.cv(1));
                if self.replace_with_konst(k) {
                    return;
                }
                self.handle_shift_amount();
            }
            RotR => {
                let k = const_rotr(self.cv(0), self.cv(1));
                if self.replace_with_konst(k) {
                    return;
                }
                self.handle_shift_amount();
            }
            RotL => {
                let k = const_rotl(self.cv(0), self.cv(1));
                if self.replace_with_konst(k) {
                    return;
                }
                self.handle_shift_amount();
            }
            PopCount => {
                if self.cv(0).has_int() {
                    let x = self.cv(0).as_int();
                    let n = if self.ty() == Type::Int32 { (x as u32).count_ones() } else { (x as u64).count_ones() };
                    let v = self.insert_int_constant_like(self.value, n as i64);
                    self.replace_with_identity(v);
                }
            }
            Abs => self.reduce_abs(),
            Ceil => {
                let k = const_ceil(self.cv(0));
                if self.replace_with_konst(k) {
                    return;
                }
                if self.cv(0).is_rounded() {
                    let c0 = self.c(0);
                    self.replace_with_identity(c0);
                }
            }
            Floor => {
                let k = const_floor(self.cv(0));
                if self.replace_with_konst(k) {
                    return;
                }
                if self.cv(0).is_rounded() {
                    let c0 = self.c(0);
                    self.replace_with_identity(c0);
                }
            }
            FTrunc => {
                let k = const_ftrunc(self.cv(0));
                if self.replace_with_konst(k) {
                    return;
                }
                if self.cv(0).is_rounded() {
                    let c0 = self.c(0);
                    self.replace_with_identity(c0);
                }
            }
            Sqrt => {
                let k = const_sqrt(self.cv(0));
                self.replace_with_konst(k);
            }
            BitwiseCast => {
                let k = const_bitwise_cast(self.cv(0));
                if self.replace_with_konst(k) {
                    return;
                }
                if self.op_of(self.c(0)) == BitwiseCast {
                    let inner = self.gc(0, 0);
                    self.replace_with_identity(inner);
                }
            }
            SExt8 => self.reduce_sext(8),
            SExt16 => self.reduce_sext(16),
            SExt8To64 | SExt16To64 => {
                if self.cv(0).has_int32() {
                    let x = self.cv(0).as_int32();
                    let r = if op == SExt8To64 { x as i8 as i64 } else { x as i16 as i64 };
                    let me = self.value;
                    let v = self.proc.add_int_constant_like(me, r);
                    self.replace_with_new_value(Some(v));
                }
            }
            SExt32 => {
                if self.cv(0).has_int32() {
                    let x = self.cv(0).as_int32() as i64;
                    let me = self.value;
                    let v = self.proc.add_int_constant_like(me, x);
                    self.replace_with_new_value(Some(v));
                    return;
                }
                if self.op_of(self.c(0)) == BitAnd && self.gcv(0, 1).has_int32() && (self.gcv(0, 1).as_int32() as u32 & 0x8000_0000) == 0 {
                    let c0 = self.c(0);
                    self.replace_with_new(ZExt32, &[c0]);
                }
            }
            ZExt32 => {
                if self.cv(0).has_int32() {
                    let x = self.cv(0).as_int32() as u32 as i64;
                    let me = self.value;
                    let v = self.proc.add_int_constant_like(me, x);
                    self.replace_with_new_value(Some(v));
                }
            }
            Trunc => self.reduce_trunc(),
            IToD => {
                let k = const_itod(self.cv(0));
                self.replace_with_konst(k);
            }
            IToF => {
                let k = const_itof(self.cv(0));
                self.replace_with_konst(k);
            }
            FloatToDouble => {
                let k = const_float_to_double(self.cv(0));
                self.replace_with_konst(k);
            }
            DoubleToFloat => {
                let k = const_double_to_float(self.cv(0));
                if self.replace_with_konst(k) {
                    return;
                }
                if self.op_of(self.c(0)) == FloatToDouble {
                    let inner = self.gc(0, 0);
                    self.replace_with_identity(inner);
                }
            }
            Select => self.reduce_select(),
            Load8Z | Load8S | Load16Z | Load16S | Load | Store8 | Store16 | Store => self.reduce_memory(),
            MemoryMove => self.reduce_memory_move(),
            MemoryFill8 | MemoryFill16 | MemoryFill32 | MemoryFill64 | MemoryFill128 => self.reduce_memory_fill(),
            CCall => self.reduce_ccall(),
            Equal => {
                self.handle_commutativity();
                if self.try_fold_sign_comparison() {
                    return;
                }
                if self.returns_bool(self.c(0)) && self.cv(1).is_int32(0) {
                    let c0 = self.c(0);
                    let one = self.insert_const32(1);
                    self.replace_with_new(BitXor, &[c0, one]);
                    return;
                }
                if self.returns_bool(self.c(0)) && self.cv(1).is_int32(1) {
                    let c0 = self.c(0);
                    self.replace_with_identity(c0);
                    return;
                }
                let state = const_equal(self.cv(0), self.cv(1));
                let origin = self.origin();
                let v = self.proc.add_bool_constant(origin, state);
                self.replace_with_new_value(v);
            }
            NotEqual => {
                self.handle_commutativity();
                if self.try_fold_sign_comparison() {
                    return;
                }
                if self.returns_bool(self.c(0)) {
                    if self.cv(1).is_int32(0) {
                        let c0 = self.c(0);
                        self.replace_with_identity(c0);
                        return;
                    }
                    if self.cv(1).is_int32(1) {
                        let c0 = self.c(0);
                        let zero = self.insert_const32(0);
                        self.replace_with_new(Equal, &[c0, zero]);
                        return;
                    }
                }
                let state = const_not_equal(self.cv(0), self.cv(1));
                let origin = self.origin();
                let v = self.proc.add_bool_constant(origin, state);
                self.replace_with_new_value(v);
            }
            LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual => self.reduce_relational_comparison(),
            EqualOrUnordered => {
                self.handle_commutativity();
                let nan = |v: &Value| (v.has_double() && v.as_double().is_nan()) || (v.has_float() && v.as_float().is_nan());
                if nan(self.cv(1)) {
                    let v = self.insert_const32(1);
                    self.replace_with_identity(v);
                    return;
                }
                let state = const_equal_or_unordered(self.cv(0), self.cv(1));
                let origin = self.origin();
                let v = self.proc.add_bool_constant(origin, state);
                self.replace_with_new_value(v);
            }
            CheckAdd => {
                let k = const_check_add(self.cv(0), self.cv(1));
                if self.replace_with_konst(k) {
                    return;
                }
                self.handle_commutativity();
                if self.cv(1).is_int(0) {
                    let c0 = self.c(0);
                    self.replace_with_identity(c0);
                    return;
                }
                let (l, r) = (self.range_for(self.c(0)), self.range_for(self.c(1)));
                if !l.could_overflow_add(&r, self.ty()) {
                    let (c0, c1) = (self.c(0), self.c(1));
                    self.replace_with_new(Add, &[c0, c1]);
                }
            }
            CheckSub => {
                let k = const_check_sub(self.cv(0), self.cv(1));
                if self.replace_with_konst(k) {
                    return;
                }
                if self.cv(1).is_int(0) {
                    let c0 = self.c(0);
                    self.replace_with_identity(c0);
                    return;
                }
                if let Some(neg) = const_check_neg(self.cv(1)) {
                    let negated = self.konst(Some(neg)).unwrap();
                    self.insertion_set.insert_value(self.index, negated);
                    self.proc.value_mut(self.value).set_kind_unsafely(Kind::new(CheckAdd));
                    self.set_child(1, negated);
                    self.changed = true;
                    return;
                }
                let (l, r) = (self.range_for(self.c(0)), self.range_for(self.c(1)));
                if !l.could_overflow_sub(&r, self.ty()) {
                    let (c0, c1) = (self.c(0), self.c(1));
                    self.replace_with_new(Sub, &[c0, c1]);
                }
            }
            CheckMul => {
                let k = const_check_mul(self.cv(0), self.cv(1));
                if self.replace_with_konst(k) {
                    return;
                }
                self.handle_commutativity();
                if self.cv(1).has_int() {
                    match self.cv(1).as_int() {
                        0 => {
                            let me = self.value;
                            let zero = self.proc.add_int_constant_like(me, 0);
                            self.replace_with_new_value(Some(zero));
                            return;
                        }
                        1 => {
                            let c0 = self.c(0);
                            self.replace_with_identity(c0);
                            return;
                        }
                        2 => {
                            self.proc.value_mut(self.value).set_kind_unsafely(Kind::new(CheckAdd));
                            let c0 = self.c(0);
                            self.set_child(1, c0);
                            self.changed = true;
                            return;
                        }
                        _ => {}
                    }
                }
                let (l, r) = (self.range_for(self.c(0)), self.range_for(self.c(1)));
                if !l.could_overflow_mul(&r, self.ty()) {
                    let (c0, c1) = (self.c(0), self.c(1));
                    self.replace_with_new(Mul, &[c0, c1]);
                }
            }
            Check => self.reduce_check(),
            Branch => self.reduce_branch(),
            Switch => self.reduce_switch(),
            Const32 | Const64 | Const128 | ConstFloat | ConstDouble => self.reduce_constant(),
            _ => {}
        }
    }

    fn reduce_add(&mut self) {
        self.handle_commutativity();
        let is_int = self.ty().is_int();
        if self.op_of(self.c(0)) == Add && is_int {
            if let Some(k) = const_add(self.cv(1), self.gcv(0, 1)) {
                let new_sum = self.konst(Some(k)).unwrap();
                self.insertion_set.insert_value(self.index, new_sum);
                let inner = self.gc(0, 0);
                self.set_child(0, inner);
                self.set_child(1, new_sum);
                self.changed = true;
                return;
            }
            if !self.cv(1).has_int() && self.gcv(0, 1).has_int() {
                let (value, constant, other) = (self.gc(0, 0), self.gc(0, 1), self.c(1));
                let sum = self.insert(Add, &[value, other]);
                self.set_child(0, sum);
                self.set_child(1, constant);
                self.changed = true;
                return;
            }
        }
        if is_int && !self.cv(0).has_int() && self.op_of(self.c(1)) == Add && self.gcv(1, 1).has_int() {
            let (value, constant, other) = (self.gc(1, 0), self.gc(1, 1), self.c(0));
            let sum = self.insert(Add, &[value, other]);
            self.set_child(0, sum);
            self.set_child(1, constant);
            self.changed = true;
            return;
        }
        let k = const_add(self.cv(0), self.cv(1));
        if self.replace_with_konst(k) {
            return;
        }
        if is_int && self.c(0) == self.c(1) {
            let c0 = self.c(0);
            let one = self.insert_const32(1);
            self.replace_with_new(Shl, &[c0, one]);
            return;
        }
        if self.cv(1).is_int(0) {
            let c0 = self.c(0);
            self.replace_with_identity(c0);
            return;
        }
        if is_int {
            if self.op_of(self.c(1)) == Neg {
                let (c0, inner) = (self.c(0), self.gc(1, 0));
                self.replace_with_new(Sub, &[c0, inner]);
                return;
            }
            if self.op_of(self.c(0)) == Neg {
                let (c1, inner) = (self.c(1), self.gc(0, 0));
                self.replace_with_new(Sub, &[c1, inner]);
                return;
            }
            if self.op_of(self.c(0)) == Sub && self.cv(1).is_int(-1) && self.gcv(0, 0).is_int(0) {
                let (x, c1) = (self.gc(0, 1), self.c(1));
                self.replace_with_new(BitXor, &[x, c1]);
                return;
            }
            self.handle_mul_distributivity();
        }
    }

    fn reduce_sub(&mut self) {
        let k = const_sub(self.cv(0), self.cv(1));
        if self.replace_with_konst(k) {
            return;
        }
        if !self.ty().is_int() {
            return;
        }
        if let Some(neg) = const_neg(self.cv(1)) {
            let negated = self.konst(Some(neg)).unwrap();
            self.insertion_set.insert_value(self.index, negated);
            let c0 = self.c(0);
            self.replace_with_new(Add, &[c0, negated]);
            return;
        }
        if self.cv(0).is_int(0) {
            let c1 = self.c(1);
            self.replace_with_new(Neg, &[c1]);
            return;
        }
        if self.c(0) == self.c(1) {
            let me = self.value;
            let zero = self.proc.add_int_constant_like(me, 0);
            self.replace_with_new_value(Some(zero));
            return;
        }
        if self.op_of(self.c(1)) == Neg {
            let (c0, inner) = (self.c(0), self.gc(1, 0));
            self.replace_with_new(Add, &[c0, inner]);
            return;
        }
        if self.op_of(self.c(0)) == Neg {
            let (inner, c1) = (self.gc(0, 0), self.c(1));
            let sum = self.insert(Add, &[inner, c1]);
            self.replace_with_new(Neg, &[sum]);
            return;
        }
        self.handle_mul_distributivity();
    }

    fn reduce_neg(&mut self) {
        let k = const_neg(self.cv(0));
        if self.replace_with_konst(k) {
            return;
        }
        if self.op_of(self.c(0)) == Neg {
            let inner = self.gc(0, 0);
            self.replace_with_identity(inner);
            return;
        }
        if self.ty().is_int() {
            if self.op_of(self.c(0)) == Sub {
                let (a, b) = (self.gc(0, 0), self.gc(0, 1));
                self.replace_with_new(Sub, &[b, a]);
                return;
            }
            if self.op_of(self.c(0)) == Mul && self.gcv(0, 1).has_int() {
                let factor = self.gcv(0, 1).as_int();
                let min = if self.ty() == Type::Int32 { i32::MIN as i64 } else { i64::MIN };
                if factor != min {
                    let x = self.gc(0, 0);
                    let negated = self.insert_int_constant_like(self.gc(0, 1), -factor);
                    self.replace_with_new(Mul, &[x, negated]);
                }
            }
        }
    }

    fn reduce_mul(&mut self) {
        self.handle_commutativity();
        let k = const_mul(self.cv(0), self.cv(1));
        if self.replace_with_konst(k) {
            return;
        }
        if self.cv(1).has_int() {
            let factor = self.cv(1).as_int();
            if factor == 0 {
                let c1 = self.c(1);
                self.replace_with_identity(c1);
                return;
            }
            if factor == 1 {
                let c0 = self.c(0);
                self.replace_with_identity(c0);
                return;
            }
            if factor == -1 {
                let c0 = self.c(0);
                self.replace_with_new(Neg, &[c0]);
                return;
            }
            let unsigned = if self.ty() == Type::Int32 { factor as u32 as u64 } else { factor as u64 };
            if unsigned.is_power_of_two() {
                let c0 = self.c(0);
                let shift = self.insert_const32(unsigned.trailing_zeros() as i32);
                self.replace_with_new(Shl, &[c0, shift]);
                return;
            }
        } else if self.cv(1).has_double() {
            if self.cv(1).as_double() == 1.0 {
                let c0 = self.c(0);
                self.replace_with_identity(c0);
                return;
            }
        } else if self.cv(1).has_float() && self.cv(1).as_float() == 1.0 {
            let c0 = self.c(0);
            self.replace_with_identity(c0);
            return;
        }
    }

    fn reduce_div(&mut self) {
        let k = const_div(self.cv(0), self.cv(1));
        if self.replace_with_konst(k) {
            return;
        }
        if self.me().is_fp() {
            if self.cv(1).has_float() {
                let divisor = self.cv(1).as_float();
                if divisor.to_bits() == (-1.0f32).to_bits() {
                    let neg_zero = self.konst(Some(Konst::F32(-0.0))).unwrap();
                    self.insertion_set.insert_value(self.index, neg_zero);
                    let c0 = self.c(0);
                    self.replace_with_new(Sub, &[neg_zero, c0]);
                    return;
                }
                if divisor.is_normal() && divisor.to_bits() & 0x007F_FFFF == 0 {
                    let reciprocal = self.konst(Some(Konst::F32(1.0 / divisor))).unwrap();
                    self.insertion_set.insert_value(self.index, reciprocal);
                    let c0 = self.c(0);
                    self.replace_with_new(Mul, &[c0, reciprocal]);
                    return;
                }
            }
            if self.cv(1).has_double() {
                let divisor = self.cv(1).as_double();
                if divisor.to_bits() == (-1.0f64).to_bits() {
                    let neg_zero = self.konst(Some(Konst::F64(-0.0))).unwrap();
                    self.insertion_set.insert_value(self.index, neg_zero);
                    let c0 = self.c(0);
                    self.replace_with_new(Sub, &[neg_zero, c0]);
                    return;
                }
                if divisor.is_normal() && divisor.to_bits() & 0x000F_FFFF_FFFF_FFFF == 0 {
                    let reciprocal = self.konst(Some(Konst::F64(1.0 / divisor))).unwrap();
                    self.insertion_set.insert_value(self.index, reciprocal);
                    let c0 = self.c(0);
                    self.replace_with_new(Mul, &[c0, reciprocal]);
                    return;
                }
            }
            return;
        }
        if !self.cv(1).has_int() {
            return;
        }
        match self.cv(1).as_int() {
            -1 => {
                let c0 = self.c(0);
                self.replace_with_new(Neg, &[c0]);
            }
            0 => {
                let c1 = self.c(1);
                self.replace_with_identity(c1);
            }
            1 => {
                let c0 = self.c(0);
                self.replace_with_identity(c0);
            }
            _ => {
                if self.ty() != Type::Int32 || self.proc.opt_level() < 2 {
                    return;
                }
                let divisor = self.cv(1).as_int32();
                let magic = compute_division_magic_i32(divisor);
                let dividend = self.c(0);
                let mut magic_quotient = None;
                if !(divisor > 0 && magic.magic_multiplier < 0) && !(divisor < 0 && magic.magic_multiplier > 0) {
                    let m = self.insert_const32(magic.magic_multiplier as i32);
                    magic_quotient = Some(self.insert(MulHigh, &[dividend, m]));
                }
                let mut q = match magic_quotient {
                    Some(q) => q,
                    None => {
                        let ext = self.insert(SExt32, &[dividend]);
                        let m = self.insert_const64(magic.magic_multiplier);
                        let product = self.insert(Mul, &[ext, m]);
                        let thirty_two = self.insert_const32(32);
                        let high = self.insert(ZShr, &[product, thirty_two]);
                        self.insert(Trunc, &[high])
                    }
                };
                if divisor > 0 && magic.magic_multiplier < 0 {
                    q = self.insert(Add, &[q, dividend]);
                } else if divisor < 0 && magic.magic_multiplier > 0 {
                    q = self.insert(Sub, &[q, dividend]);
                }
                if magic.shift > 0 {
                    let s = self.insert_const32(magic.shift as i32);
                    q = self.insert(SShr, &[q, s]);
                }
                let thirty_one = self.insert_const32(31);
                let sign = self.insert(ZShr, &[q, thirty_one]);
                let result = self.insert(Add, &[q, sign]);
                self.replace_with_identity(result);
            }
        }
    }

    fn reduce_mod(&mut self) {
        let k = const_mod(self.cv(0), self.cv(1));
        if self.replace_with_konst(k) {
            return;
        }
        if !self.cv(1).has_int() {
            return;
        }
        let d = self.cv(1).as_int();
        match d {
            0 => {
                let c1 = self.c(1);
                self.replace_with_identity(c1);
            }
            1 | -1 => {
                let me = self.value;
                let zero = self.proc.add_int_constant_like(me, 0);
                self.replace_with_new_value(Some(zero));
            }
            _ => {
                let min = if self.ty() == Type::Int32 { i32::MIN as i64 } else { i64::MIN };
                if d == min {
                    return;
                }
                let (c0, c1) = (self.c(0), self.c(1));
                let div = self.insert(chill(Div), &[c0, c1]);
                let product = self.insert(Mul, &[div, c1]);
                self.replace_with_new(Sub, &[c0, product]);
            }
        }
    }

    fn reduce_bit_and(&mut self) {
        self.handle_commutativity();
        let k = const_bit_and(self.cv(0), self.cv(1));
        if self.replace_with_konst(k) {
            return;
        }
        if self.op_of(self.c(0)) == BitAnd {
            if let Some(k) = const_bit_and(self.cv(1), self.gcv(0, 1)) {
                let new_constant = self.konst(Some(k)).unwrap();
                self.insertion_set.insert_value(self.index, new_constant);
                let inner = self.gc(0, 0);
                self.set_child(0, inner);
                self.set_child(1, new_constant);
                self.changed = true;
            }
        }
        if self.c(0) == self.c(1) {
            let c0 = self.c(0);
            self.replace_with_identity(c0);
            return;
        }
        if self.cv(1).is_int(0) {
            let c1 = self.c(1);
            self.replace_with_identity(c1);
            return;
        }
        if self.all_ones(self.c(1)) {
            let c0 = self.c(0);
            self.replace_with_identity(c0);
            return;
        }
        if self.cv(1).is_int64(0xffff_ffff) {
            let c0 = self.c(0);
            let trunc = self.insert(Trunc, &[c0]);
            let ext = self.insert(ZExt32, &[trunc]);
            self.replace_with_identity(ext);
            return;
        }
        if self.op_of(self.c(0)) == SExt8 && self.cv(1).has_int32() && self.cv(1).as_int32() as u32 & 0xffff_ff00 == 0 {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.changed = true;
            return;
        }
        if self.op_of(self.c(0)) == SExt16 && self.cv(1).has_int32() && self.cv(1).as_int32() as u32 & 0xffff_0000 == 0 {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.changed = true;
            return;
        }
        if self.op_of(self.c(0)) == SExt32 && self.cv(1).has_int64() && self.cv(1).as_int64() as u64 & 0xffff_ffff_0000_0000 == 0 {
            let inner = self.gc(0, 0);
            let ext = self.insert(ZExt32, &[inner]);
            self.set_child(0, ext);
            self.changed = true;
            return;
        }
        if self.cv(1).has_int() && matches!(self.op_of(self.c(0)), BitOr | BitXor) {
            let constant2 = self.cv(1).as_int();
            if self.gcv(0, 1).has_int() && self.gcv(0, 1).as_int() & constant2 == 0 {
                let inner = self.gc(0, 0);
                self.set_child(0, inner);
                self.changed = true;
                return;
            }
        }
        if self.op_of(self.c(0)) == BitXor && self.op_of(self.c(1)) == BitXor && self.all_ones(self.gc(0, 1)) && self.all_ones(self.gc(1, 1)) {
            let (x1, x2, ones) = (self.gc(0, 0), self.gc(1, 0), self.gc(1, 1));
            let or = self.insert(BitOr, &[x1, x2]);
            self.replace_with_new(BitXor, &[or, ones]);
            return;
        }
        if self.op_of(self.c(0)) == BitXor && self.cv(1).has_int() && self.all_ones(self.gc(0, 1)) {
            let k = const_bit_xor(self.cv(1), self.gcv(0, 1));
            let new_constant = self.konst(k).unwrap();
            self.insertion_set.insert_value(self.index, new_constant);
            let (x, ones) = (self.gc(0, 0), self.gc(0, 1));
            let or = self.insert(BitOr, &[x, new_constant]);
            self.replace_with_new(BitXor, &[or, ones]);
            return;
        }
        self.handle_bit_and_distributivity();
    }

    fn reduce_bit_or(&mut self) {
        self.handle_commutativity();
        let k = const_bit_or(self.cv(0), self.cv(1));
        if self.replace_with_konst(k) {
            return;
        }
        if self.op_of(self.c(0)) == BitOr {
            if let Some(k) = const_bit_or(self.cv(1), self.gcv(0, 1)) {
                let new_constant = self.konst(Some(k)).unwrap();
                self.insertion_set.insert_value(self.index, new_constant);
                let inner = self.gc(0, 0);
                self.set_child(0, inner);
                self.set_child(1, new_constant);
                self.changed = true;
            }
        }
        if self.c(0) == self.c(1) {
            let c0 = self.c(0);
            self.replace_with_identity(c0);
            return;
        }
        if self.cv(1).is_int(0) {
            let c0 = self.c(0);
            self.replace_with_identity(c0);
            return;
        }
        if self.all_ones(self.c(1)) {
            let c1 = self.c(1);
            self.replace_with_identity(c1);
            return;
        }
        if self.op_of(self.c(0)) == BitXor && self.op_of(self.c(1)) == BitXor && self.all_ones(self.gc(0, 1)) && self.all_ones(self.gc(1, 1)) {
            let (x1, x2, ones) = (self.gc(0, 0), self.gc(1, 0), self.gc(1, 1));
            let and = self.insert(BitAnd, &[x1, x2]);
            self.replace_with_new(BitXor, &[and, ones]);
            return;
        }
        if self.op_of(self.c(0)) == BitXor && self.cv(1).has_int() && self.all_ones(self.gc(0, 1)) {
            let k = const_bit_xor(self.cv(1), self.gcv(0, 1));
            let new_constant = self.konst(k).unwrap();
            self.insertion_set.insert_value(self.index, new_constant);
            let (x, ones) = (self.gc(0, 0), self.gc(0, 1));
            let and = self.insert(BitAnd, &[x, new_constant]);
            self.replace_with_new(BitXor, &[and, ones]);
            return;
        }
        if self.handle_bit_and_distributivity() {
            return;
        }
        self.handle_rotate_from_shift_xor_or();
    }

    fn handle_rotate_from_shift_xor_or(&mut self) -> bool {
        debug_assert!(matches!(self.me().opcode(), BitOr | BitXor));
        let width: u32 = match self.ty() {
            Type::Int32 => 32,
            Type::Int64 => 64,
            _ => return false,
        };
        let try_match = |this: &mut Self, shl: ValueId, shr: ValueId| -> bool {
            let proc = &*this.proc;
            if proc.opcode(shl) != Shl || proc.opcode(shr) != ZShr {
                return false;
            }
            if proc.child(shl, 0) != proc.child(shr, 0) {
                return false;
            }
            let (a, b) = (proc.value(proc.child(shl, 1)), proc.value(proc.child(shr, 1)));
            if !a.has_int32() || !b.has_int32() {
                return false;
            }
            let n = (a.as_int32() as u32) & (width - 1);
            let m = (b.as_int32() as u32) & (width - 1);
            if n == 0 || n + m != width {
                return false;
            }
            let source = proc.child(shl, 0);
            let amount = this.insert_const32(m as i32);
            this.replace_with_new(RotR, &[source, amount]);
            true
        };
        let (c0, c1) = (self.c(0), self.c(1));
        if try_match(self, c0, c1) {
            return true;
        }
        try_match(self, c1, c0)
    }

    fn try_reduce_with_ranges(&mut self) -> bool {
        if !self.proc.policy().reduces_with_ranges {
            return false;
        }
        let reduction = find_range_reduction(self.proc, self.value);
        match reduction.kind {
            RangeReductionKind::None => false,
            RangeReductionKind::Constant => {
                let me = self.value;
                let constant = self.proc.add_int_constant_like(me, reduction.constant);
                self.replace_with_new_value(Some(constant));
                true
            }
            RangeReductionKind::Value => {
                self.replace_with_identity(reduction.value.unwrap());
                true
            }
            RangeReductionKind::ZeroExtension => {
                self.replace_with_new(ZExt32, &[reduction.value.unwrap()]);
                true
            }
            RangeReductionKind::Comparison => {
                self.replace_with_new(reduction.opcode, &[reduction.value.unwrap(), reduction.right.unwrap()]);
                true
            }
            RangeReductionKind::ComparisonWithConstant => {
                let constant = self.insert_const32(reduction.constant as i32);
                self.replace_with_new(reduction.opcode, &[reduction.value.unwrap(), constant]);
                true
            }
        }
    }

    fn try_fold_sign_comparison(&mut self) -> bool {
        if !self.proc.policy().folds_implied_comparisons {
            return false;
        }
        let is_sign_test = |proc: &Procedure, value: ValueId| -> bool {
            matches!(proc.opcode(value), LessThan | GreaterEqual) && proc.value(proc.child(value, 0)).is_integer() && proc.value(proc.child(value, 1)).is_int(0)
        };
        let (left, right) = (self.c(0), self.c(1));
        if !is_sign_test(self.proc, left) || !is_sign_test(self.proc, right) || self.proc.ty(self.proc.child(left, 0)) != self.proc.ty(self.proc.child(right, 0)) {
            return false;
        }
        let is_true_for_different_signs = (self.me().opcode() == NotEqual) == (self.op_of(left) == self.op_of(right));
        let (a, b) = (self.proc.child(left, 0), self.proc.child(right, 0));
        let difference = self.insert(BitXor, &[a, b]);
        let zero = self.insert_int_constant_like(difference, 0);
        self.replace_with_new(if is_true_for_different_signs { LessThan } else { GreaterEqual }, &[difference, zero]);
        true
    }

    fn try_fold_comparison_to_equality(&mut self, opcode: Opcode, left: ValueId, right: ValueId) -> bool {
        match opcode {
            BelowEqual if self.proc.value(right).is_int(0) => {
                self.replace_with_new(Equal, &[left, right]);
                true
            }
            Below if self.proc.value(right).is_int(1) => {
                let zero = self.insert_int_constant_like(right, 0);
                self.replace_with_new(Equal, &[left, zero]);
                true
            }
            AboveEqual if self.proc.value(right).is_int(1) => {
                let zero = self.insert_int_constant_like(right, 0);
                self.replace_with_new(NotEqual, &[left, zero]);
                true
            }
            Above if self.proc.value(right).is_int(0) => {
                self.replace_with_new(NotEqual, &[left, right]);
                true
            }
            _ => false,
        }
    }

    fn reduce_relational_comparison(&mut self) {
        let op = self.me().opcode();
        let (opcode, a, b) = self.canonicalize_comparison();
        let state = const_compare(opcode, self.proc.value(a), self.proc.value(b));
        let origin = self.origin();
        if let Some(v) = self.proc.add_bool_constant(origin, state) {
            self.replace_with_new_value(Some(v));
            return;
        }
        if opcode != op {
            if !self.try_fold_comparison_to_equality(opcode, a, b) {
                self.replace_with_new(opcode, &[a, b]);
            }
            return;
        }
        let (c0, c1) = (self.c(0), self.c(1));
        if self.try_fold_comparison_to_equality(op, c0, c1) {
            return;
        }
        if self.cv(0).is_integer() && c0 == c1 {
            let state = match op {
                LessThan | GreaterThan | Above | Below => TriState::False,
                _ => TriState::True,
            };
            let v = self.proc.add_bool_constant(origin, state);
            self.replace_with_new_value(v);
            return;
        }
        if self.cv(1).has_int() && self.op_of(c0) == SShr && self.gcv(0, 1).has_int32() && matches!(op, Above | Below | AboveEqual | BelowEqual) {
            let shift_amount = self.gcv(0, 1).as_int32() as u32;
            let bits: u32 = if self.cv(1).has_int32() { 32 } else { 64 };
            let mask: u64 = if bits == 32 { u32::MAX as u64 } else { u64::MAX };
            let mut constant = (self.cv(1).as_int() as u64) & mask;
            let mut opcode = op;
            if opcode == AboveEqual {
                if constant == 0 {
                    return;
                }
                constant -= 1;
                opcode = Above;
            } else if opcode == BelowEqual {
                if constant == mask {
                    return;
                }
                constant += 1;
                opcode = Below;
            }
            if constant == 0 {
                return;
            }
            let bit = 63 - constant.leading_zeros();
            let remaining = bits - 1 - bit;
            if shift_amount >= remaining {
                return;
            }
            let mut shifted_constant = (constant << shift_amount) & mask;
            if opcode == Above {
                shifted_constant |= (1u64 << shift_amount) - 1;
            }
            let like = self.c(1);
            let new_constant = self.proc.add_int_constant_like(like, shifted_constant as i64);
            self.insertion_set.insert_value(self.index, new_constant);
            let source = self.gc(0, 0);
            self.replace_with_new(opcode, &[source, new_constant]);
        }
    }

    fn reduce_bit_xor(&mut self) {
        self.handle_commutativity();
        let k = const_bit_xor(self.cv(0), self.cv(1));
        if self.replace_with_konst(k) {
            return;
        }
        if self.op_of(self.c(0)) == BitXor {
            if let Some(k) = const_bit_xor(self.cv(1), self.gcv(0, 1)) {
                let new_constant = self.konst(Some(k)).unwrap();
                self.insertion_set.insert_value(self.index, new_constant);
                let inner = self.gc(0, 0);
                self.set_child(0, inner);
                self.set_child(1, new_constant);
                self.changed = true;
            }
        }
        if self.cv(1).is_int32(1) {
            let c0 = self.c(0);
            if let Some(inverted) = self.proc.inverted_compare(c0) {
                self.replace_with_new_value(Some(inverted));
                return;
            }
        }
        if self.c(0) == self.c(1) {
            let me = self.value;
            let zero = self.proc.add_int_constant_like(me, 0);
            self.replace_with_new_value(Some(zero));
            return;
        }
        if self.cv(1).is_int(0) {
            let c0 = self.c(0);
            self.replace_with_identity(c0);
            return;
        }
        if self.handle_bit_and_distributivity() {
            return;
        }
        self.handle_rotate_from_shift_xor_or();
    }

    fn reduce_shl(&mut self) {
        let k = const_shl(self.cv(0), self.cv(1));
        if self.replace_with_konst(k) {
            return;
        }
        if matches!(self.op_of(self.c(0)), SShr | ZShr)
            && self.gcv(0, 1).has_int()
            && self.cv(1).has_int()
            && self.gcv(0, 1).as_int() == self.cv(1).as_int()
        {
            let bits = if self.ty() == Type::Int32 { 32 } else { 64 };
            let shift_amount = self.cv(1).as_int() as u64;
            if shift_amount < bits {
                let x = self.gc(0, 0);
                let mask = if bits == 32 { ((u32::MAX << shift_amount) as i32) as i64 } else { (u64::MAX << shift_amount) as i64 };
                let constant = self.insert_int_constant_like(self.value, mask);
                self.replace_with_new(BitAnd, &[x, constant]);
                return;
            }
        }
        self.handle_shift_amount();
    }

    fn reduce_sshr(&mut self) {
        let k = const_sshr(self.cv(0), self.cv(1));
        if self.replace_with_konst(k) {
            return;
        }
        if self.cv(1).has_int32() && self.op_of(self.c(0)) == Shl && self.gcv(0, 1).has_int32() && self.cv(1).as_int32() == self.gcv(0, 1).as_int32() {
            let shift_amount = self.cv(1).as_int32();
            let x = self.gc(0, 0);
            let ty = self.ty();
            match (shift_amount, ty) {
                (16, Type::Int32) => {
                    self.replace_with_new(SExt16, &[x]);
                    return;
                }
                (24, Type::Int32) => {
                    self.replace_with_new(SExt8, &[x]);
                    return;
                }
                (32, Type::Int64) => {
                    let t = self.insert(Trunc, &[x]);
                    self.replace_with_new(SExt32, &[t]);
                    return;
                }
                (48, Type::Int64) => {
                    let t = self.insert(Trunc, &[x]);
                    self.replace_with_new(SExt16To64, &[t]);
                    return;
                }
                (56, Type::Int64) => {
                    let t = self.insert(Trunc, &[x]);
                    self.replace_with_new(SExt8To64, &[t]);
                    return;
                }
                _ => {}
            }
        }
        self.handle_shift_amount();
    }

    fn reduce_abs(&mut self) {
        let k = const_abs(self.cv(0));
        if self.replace_with_konst(k) {
            return;
        }
        if self.op_of(self.c(0)) == Abs {
            let c0 = self.c(0);
            self.replace_with_identity(c0);
            return;
        }
        if self.op_of(self.c(0)) == Neg {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.changed = true;
            return;
        }
        if self.op_of(self.c(0)) == BitwiseCast {
            let mask = if self.ty() == Type::Double { self.insert_const64(!(1i64 << 63)) } else { self.insert_const32(!(1i32 << 31)) };
            let inner = self.gc(0, 0);
            let and = self.insert(BitAnd, &[inner, mask]);
            let cast = self.insert(BitwiseCast, &[and]);
            self.replace_with_identity(cast);
        }
    }

    fn reduce_sext(&mut self, bits: u32) {
        let (sign_bit, low_mask) = if bits == 8 { (0x80i32, 0xffi32) } else { (0x8000, 0xffff) };
        if self.cv(0).has_int32() {
            let x = self.cv(0).as_int32();
            let r = if bits == 8 { x as i8 as i64 } else { x as i16 as i64 };
            let me = self.value;
            let v = self.proc.add_int_constant_like(me, r);
            self.replace_with_new_value(Some(v));
            return;
        }
        let child_op = self.op_of(self.c(0));
        if bits == 8 && (child_op == SExt8 || child_op == SExt16) {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.changed = true;
        }
        if bits == 16 && child_op == SExt16 {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.changed = true;
        }
        if bits == 16 && child_op == SExt8 {
            let c0 = self.c(0);
            self.replace_with_identity(c0);
            return;
        }
        if self.op_of(self.c(0)) == BitAnd && self.gcv(0, 1).has_int32() {
            let input = self.gc(0, 0);
            let mask = self.gcv(0, 1).as_int32();
            if mask & low_mask == low_mask {
                self.set_child(0, input);
                self.changed = true;
                return;
            }
            if mask & sign_bit == 0 {
                let constant = self.insert_const32(mask & (sign_bit - 1));
                self.replace_with_new(BitAnd, &[input, constant]);
                return;
            }
        }
        if !self.proc.has_quirks() {
            let c0 = self.c(0);
            let child = self.proc.value(c0);
            let width = if bits == 8 { crate::types::Width::W8 } else { crate::types::Width::W16 };
            if (is_atomic_xchg(child.opcode()) || child.opcode() == AtomicStrongCAS) && child.memory().map_or(false, |m| m.access_width == width) {
                self.replace_with_identity(c0);
            }
        }
    }

    fn reduce_trunc(&mut self) {
        if self.cv(0).has_int64() {
            let x = self.cv(0).as_int64();
            let v = self.konst(Some(Konst::I32(x as i32)));
            self.replace_with_new_value(v);
            return;
        }
        if self.cv(0).has_double() {
            let x = self.cv(0).as_double().to_bits();
            let v = self.konst(Some(Konst::F32(f32::from_bits(x as u32))));
            self.replace_with_new_value(v);
            return;
        }
        if matches!(self.op_of(self.c(0)), SExt32 | ZExt32) {
            let inner = self.gc(0, 0);
            self.replace_with_identity(inner);
            return;
        }
        if matches!(self.op_of(self.c(0)), Add | Sub | BitOr | BitXor) && self.gcv(0, 1).has_int64() && self.gcv(0, 1).as_int64() & 0xffff_ffff == 0 {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.changed = true;
        }
    }

    fn reduce_select(&mut self) {
        if self.cv(0).has_int32() {
            let target = if self.cv(0).as_int32() != 0 { self.c(1) } else { self.c(2) };
            self.replace_with_identity(target);
            return;
        }
        if self.op_of(self.c(0)) == Equal && self.gcv(0, 1).is_int(0) {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.swap_children(1, 2);
            self.changed = true;
            return;
        }
        if self.op_of(self.c(0)) == BitXor && self.gcv(0, 1).is_int32(1) && self.returns_bool(self.gc(0, 0)) {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.swap_children(1, 2);
            self.changed = true;
            return;
        }
        if self.op_of(self.c(0)) == BitAnd && self.gcv(0, 1).has_int() && self.gcv(0, 1).as_int() & 1 != 0 && self.returns_bool(self.gc(0, 0)) {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.changed = true;
            return;
        }
        if self.c(1) == self.c(2) {
            let c1 = self.c(1);
            self.replace_with_identity(c1);
        }
    }

    fn reduce_memory(&mut self) {
        let n = self.me().num_children();
        let mut address = self.c(n - 1);
        let memory_offset = self.me().memory().unwrap().offset as i64;
        if self.op_of(address) == Add && self.proc.value(self.proc.child(address, 1)).has_int_ptr() {
            let offset = self.proc.value(self.proc.child(address, 1)).as_int_ptr();
            if let Some(sum) = offset.checked_add(memory_offset) {
                if sum >= i32::MIN as i64 && sum <= i32::MAX as i64 {
                    address = self.proc.child(address, 0);
                    self.set_child(n - 1, address);
                    self.proc.value_mut(self.value).memory_mut().unwrap().offset = sum as i32;
                    self.changed = true;
                }
            }
        }
        let offset = self.me().memory().unwrap().offset;
        if offset != 0 && !self.me().traps() {
            if let Some(k) = const_add_i32(self.proc.value(address), offset) {
                let new_address = self.konst(Some(k)).unwrap();
                self.insertion_set.insert_value(self.index, new_address);
                self.set_child(n - 1, new_address);
                self.proc.value_mut(self.value).memory_mut().unwrap().offset = 0;
                self.changed = true;
            }
        }
        if self.me().opcode() == Store {
            let stored = self.cv(0);
            let origin = stored.origin;
            let bits = if stored.has_float() {
                Some((Type::Int32, stored.as_float().to_bits() as i32 as i64))
            } else if stored.has_double() {
                Some((Type::Int64, stored.as_double().to_bits() as i64))
            } else {
                None
            };
            if let Some((ty, bits)) = bits {
                let constant = self.insertion_set.insert_int_constant(self.proc, self.index, origin, ty, bits);
                self.set_child(0, constant);
                self.changed = true;
            }
        }
    }

    fn bulk_ranges(&self) -> (crate::heap::HeapRange, crate::heap::HeapRange, bool) {
        match &self.me().data {
            ValueData::BulkMemory { read_range, write_range, is_gc_safe } => (*read_range, *write_range, *is_gc_safe),
            _ => unreachable!(),
        }
    }

    fn reduce_memory_move(&mut self) {
        if !self.cv(2).has_int() {
            return;
        }
        let (read_range, write_range, is_gc_safe) = self.bulk_ranges();
        let mut count = self.cv(2).as_int() as u64;
        const THRESHOLD: u64 = 128;
        if count > THRESHOLD {
            return;
        }
        if is_gc_safe {
            assert!(count % 8 == 0);
        }
        let origin = self.origin();
        let (destination, source) = (self.c(0), self.c(1));
        let mut offset: i32 = 0;
        let mut loads: Vec<ValueId> = Vec::new();
        let mut emit = |this: &mut Self, kind: Opcode, ty: Type, size: u64, count: &mut u64, offset: &mut i32| {
            while *count >= size {
                let load = this.proc.add_load(kind, ty, origin, source, *offset, read_range);
                this.insertion_set.insert_value(this.index, load);
                loads.push(load);
                *offset += size as i32;
                *count -= size;
            }
        };
        if count >= 16 && crate::phases::lower_macros_after_optimizations::uses_simd(self.proc) {
            emit(self, Load, Type::V128, 16, &mut count, &mut offset);
        }
        emit(self, Load, Type::Int64, 8, &mut count, &mut offset);
        emit(self, Load, Type::Int32, 4, &mut count, &mut offset);
        emit(self, Load16Z, Type::Int32, 2, &mut count, &mut offset);
        emit(self, Load8Z, Type::Int32, 1, &mut count, &mut offset);
        for load in loads {
            let (width, load_offset) = {
                let m = self.proc.value(load).memory().unwrap();
                (m.access_width, m.offset)
            };
            let kind = match width {
                crate::types::Width::W16 => Store16,
                crate::types::Width::W8 => Store8,
                _ => Store,
            };
            let store = self.proc.add_store(kind, origin, load, destination, load_offset, write_range);
            self.insertion_set.insert_value(self.index, store);
        }
        self.proc.replace_with_nop(self.value);
        self.changed = true;
    }

    fn reduce_memory_fill(&mut self) {
        use crate::phases::lower_macros_after_optimizations::{splat_fill_pattern, widest_fill_store_width};
        use crate::types::{width_for_bytes, Bank, Width};
        if !self.cv(2).has_int() {
            return;
        }
        let (_, write_range, _) = self.bulk_ranges();
        let element_size = memory_fill_width(self.me().opcode()).bytes() as u64;
        let count = self.cv(2).as_int() as u64;
        const THRESHOLD: u64 = 128;
        if count > THRESHOLD / element_size {
            return;
        }
        let byte_count = (count * element_size) as i32;
        if byte_count != 0 {
            let floor = 1u32 << (31 - (byte_count as u32).leading_zeros());
            let store_width = widest_fill_store_width(self.proc, self.value).min(width_for_bytes(floor));
            let store_size = store_width.bytes() as i32;
            let index = self.index;
            let me = self.value;
            let insertion_set = &mut self.insertion_set;
            let pattern = splat_fill_pattern(self.proc, me, store_width, &mut |_proc, v| {
                insertion_set.insert_value(index, v);
            });
            let store = store_opcode(if store_width == Width::W128 { Bank::FP } else { Bank::GP }, store_width);
            let origin = self.origin();
            let destination = self.c(0);
            let mut offset = 0;
            while offset + store_size <= byte_count {
                let s = self.proc.add_store(store, origin, pattern, destination, offset, write_range);
                self.insertion_set.insert_value(self.index, s);
                offset += store_size;
            }
            if offset < byte_count {
                let s = self.proc.add_store(store, origin, pattern, destination, byte_count - store_size, write_range);
                self.insertion_set.insert_value(self.index, s);
            }
        }
        self.proc.replace_with_nop(self.value);
        self.changed = true;
    }

    fn reduce_ccall(&mut self) {
        use crate::relocatable::{RuntimeFunction, RUNTIME_FUNCTION_SPACE};
        if self.ty() != Type::Double || self.me().num_children() != 3 {
            return;
        }
        let callee = self.c(0);
        let callee_value = self.proc.value(callee);
        let is_fmod = match callee_value.opcode() {
            Relocatable => {
                let (symbol, addend) = callee_value.relocation();
                symbol.space == RUNTIME_FUNCTION_SPACE && symbol.index == RuntimeFunction::FmodDouble as u32 && addend == 0
            }
            _ => callee_value.has_int_ptr()
                && self
                    .proc
                    .policy()
                    .addressing
                    .runtime_functions
                    .as_ref()
                    .is_some_and(|f| f.address_of(RuntimeFunction::FmodDouble) as i64 == callee_value.as_int_ptr()),
        };
        if !is_fmod || self.proc.ty(self.c(1)) != Type::Double || self.proc.ty(self.c(2)) != Type::Double {
            return;
        }
        let k = const_mod(self.cv(1), self.cv(2));
        self.replace_with_konst(k);
    }

    fn reduce_check(&mut self) {
        if self.cv(0).is_like_zero() {
            self.proc.replace_with_nop(self.value);
            self.changed = true;
            return;
        }
        if self.cv(0).is_like_non_zero() {
            let origin = self.origin();
            let patchpoint = self.proc.add_patchpoint(Type::Void, origin);
            {
                let pp = self.proc.value_mut(patchpoint).stackmap_mut().unwrap();
                let data = pp.patchpoint.as_mut().unwrap();
                data.effects = Effects { reads: HeapSet::top(), exits_sideways: true, ..Effects::none() };
            }
            let n = self.me().num_children();
            for i in 1..n {
                let child = self.c(i);
                let rep = self.me().stackmap().unwrap().rep(i);
                self.proc.append_stackmap_child(patchpoint, ConstrainedValue::new(child, rep));
            }
            let generator = self.me().stackmap().unwrap().generator.clone();
            self.proc.value_mut(patchpoint).stackmap_mut().unwrap().generator = generator;
            self.insertion_set.insert_value(self.index, patchpoint);
            let size = self.proc.block(self.block).size();
            for i in self.index + 1..size - 1 {
                let v = self.proc.block(self.block).at(i);
                self.proc.replace_with_bottom(&mut self.insertion_set, self.index, v);
            }
            let last = self.proc.block(self.block).last();
            let successors = self.proc.successor_blocks(self.block);
            for s in successors {
                self.proc.block_mut(s).remove_predecessor(self.block);
            }
            self.proc.replace_with_oops(self.block, last);
            self.proc.value_mut(last).origin = origin;
            self.proc.replace_with_nop(self.value);
            self.changed_cfg = true;
            return;
        }
        if self.op_of(self.c(0)) == NotEqual && self.gcv(0, 1).is_int(0) {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.changed = true;
        }
    }

    fn reduce_branch(&mut self) {
        if self.op_of(self.c(0)) == NotEqual && self.gcv(0, 1).is_int(0) {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.changed = true;
        }
        if self.op_of(self.c(0)) == Equal && self.gcv(0, 1).is_int(0) {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.proc.block_mut(self.block).successors.swap(0, 1);
            self.changed = true;
        }
        if self.op_of(self.c(0)) == BitXor && self.gcv(0, 1).is_int32(1) && self.returns_bool(self.gc(0, 0)) {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.proc.block_mut(self.block).successors.swap(0, 1);
            self.changed = true;
        }
        if self.op_of(self.c(0)) == BitAnd && self.gcv(0, 1).has_int() && self.gcv(0, 1).as_int() & 1 != 0 && self.returns_bool(self.gc(0, 0)) {
            let inner = self.gc(0, 0);
            self.set_child(0, inner);
            self.changed = true;
        }
        let state = self.cv(0).as_tri_state();
        let (taken, not_taken) = (self.proc.block(self.block).taken(), self.proc.block(self.block).not_taken());
        if state == TriState::False {
            if taken.block != not_taken.block {
                self.proc.block_mut(taken.block).remove_predecessor(self.block);
            }
            self.proc.replace_with_jump(self.block, self.value, not_taken);
            self.changed_cfg = true;
            return;
        }
        if state == TriState::True {
            if taken.block != not_taken.block {
                self.proc.block_mut(not_taken.block).remove_predecessor(self.block);
            }
            self.proc.replace_with_jump(self.block, self.value, taken);
            self.changed_cfg = true;
            return;
        }
        if self.proc.opt_level() >= 2 {
            if let Some(dominators) = self.dominators.clone() {
                let key = ValueKey { kind: Kind::new(Check), ty: Type::Void, data: [self.c(0).0 as u64, 0, 0] };
                if self.pure_cse.find_match(self.proc, &key, self.block, &dominators).is_some() {
                    if taken.block != not_taken.block {
                        self.proc.block_mut(taken.block).remove_predecessor(self.block);
                    }
                    self.proc.replace_with_jump(self.block, self.value, not_taken);
                    self.changed_cfg = true;
                }
            }
        }
    }

    fn reduce_switch(&mut self) {
        if !self.cv(0).has_int() {
            return;
        }
        let value = self.cv(0).as_int();
        let cases = self.me().case_values().to_vec();
        let successors = self.proc.block(self.block).successors.clone();
        let mut target: FrequentedBlock = *successors.last().unwrap();
        for (i, &case) in cases.iter().enumerate() {
            let matches = if self.cv(0).ty() == Type::Int32 { case as i32 == value as i32 } else { case == value };
            if matches {
                target = successors[i];
                break;
            }
        }
        for s in &successors {
            if s.block != target.block {
                self.proc.block_mut(s.block).remove_predecessor(self.block);
            }
        }
        self.proc.replace_with_jump(self.block, self.value, target);
        self.changed_cfg = true;
    }

    fn reduce_constant(&mut self) {
        let key = match self.me().key() {
            Some(key) => key,
            None => return,
        };
        if let Some(&const_in_root) = self.value_for_constant.get(&key) {
            if const_in_root != self.value && self.proc.value_exists(const_in_root) && self.proc.opcode(const_in_root) == key.opcode() {
                self.proc.replace_with_identity(self.value, const_in_root);
                self.changed = true;
            }
            return;
        }
        if self.block == self.root {
            self.value_for_constant.insert(key, self.value);
            return;
        }
        let clone = self.proc.clone_value(self.value);
        let root = self.root;
        let size = self.proc.block(root).size();
        self.proc.block_mut(root).values.insert(size - 1, clone);
        self.proc.value_mut(clone).owner = Some(root);
        self.value_for_constant.insert(key, clone);
        self.proc.replace_with_identity(self.value, clone);
        self.changed = true;
    }

    fn simplify_cfg(&mut self) {
        for block in self.proc.blocks_in_post_order() {
            if !self.proc.block_exists(block) || self.proc.block(block).num_successors() == 0 {
                continue;
            }
            for i in 0..self.proc.block(block).num_successors() {
                let successor = self.proc.block(block).successor_block(i);
                if successor != block && self.proc.block(successor).size() == 1 && self.proc.opcode(self.proc.block(successor).last()) == Jump {
                    let new_successor = self.proc.block(successor).successor_block(0);
                    if new_successor != successor {
                        if !self.proc.block_mut(new_successor).replace_predecessor(successor, block) {
                            self.proc.block_mut(new_successor).add_predecessor(block);
                        } else if self.proc.block(successor).num_predecessors() > 1 {
                            self.proc.block_mut(new_successor).add_predecessor(successor);
                        }
                        self.proc.block_mut(block).successors[i].block = new_successor;
                        self.changed_cfg = true;
                    }
                }
            }
            if self.proc.block(block).num_successors() > 1 {
                let last = self.proc.block(block).last();
                let mut effects = self.proc.effects_of(last);
                effects.terminal = false;
                if !effects.must_execute() {
                    let first = self.proc.block(block).successor_block(0);
                    let all_same = self.proc.block(block).successor_blocks().all(|s| s == first);
                    if all_same {
                        self.proc.replace_with_jump(block, last, FrequentedBlock::new(first));
                        self.changed_cfg = true;
                    }
                }
            }
            if self.proc.block(block).num_successors() == 1 {
                let successor = self.proc.block(block).successor_block(0);
                if successor != block && self.proc.block(successor).num_predecessors() == 1 {
                    assert_eq!(self.proc.block(successor).predecessor(0), block);
                    let value = self.proc.block_mut(block).values.pop().unwrap();
                    let jump_origin = self.proc.value(value).origin;
                    assert!(self.proc.effects_of(value).terminal);
                    self.proc.delete_value(value);
                    let moved = std::mem::take(&mut self.proc.block_mut(successor).values);
                    for &v in &moved {
                        self.proc.value_mut(v).owner = Some(block);
                    }
                    self.proc.block_mut(block).values.extend(moved);
                    let successors = std::mem::take(&mut self.proc.block_mut(successor).successors);
                    self.proc.block_mut(block).successors = successors;
                    self.proc.append_typed(successor, Oops, Type::Void, jump_origin, &[]);
                    for new_successor in self.proc.successor_blocks(block) {
                        self.proc.block_mut(new_successor).replace_predecessor(successor, block);
                    }
                    self.changed_cfg = true;
                }
            }
        }
    }

    fn simplify_ssa(&mut self) {
        let phi_children = PhiChildren::new(self.proc);
        for &phi in phi_children.phis() {
            if !self.proc.value_exists(phi) || self.proc.opcode(phi) != Phi {
                continue;
            }
            let mut other_child: Option<ValueId> = None;
            let mut ok = true;
            for child in phi_children.values(self.proc, phi) {
                if child == phi || Some(child) == other_child {
                    continue;
                }
                if other_child.is_none() {
                    other_child = Some(child);
                    continue;
                }
                ok = false;
                break;
            }
            let other_child = match (ok, other_child) {
                (true, Some(c)) => c,
                _ => continue,
            };
            self.changed = true;
            for &upsilon in phi_children.upsilons(phi) {
                self.proc.replace_with_nop(upsilon);
            }
            self.proc.replace_with_identity(phi, other_child);
        }
    }
}

pub fn reduce_strength(proc: &mut Procedure) -> bool {
    reduce_strength_pass(proc, ReduceStrengthPass::Initial)
}

pub fn reduce_strength_pass(proc: &mut Procedure, _pass: ReduceStrengthPass) -> bool {
    proc.set_last_phase_name("reduceStrength");
    let root = proc.root();
    let mut phase = ReduceStrength {
        proc,
        insertion_set: InsertionSet::new(),
        root,
        value_for_constant: HashMap::default(),
        block: root,
        index: 0,
        value: ValueId(0),
        dominators: None,
        pure_cse: PureCSE::new(),
        changed: false,
        changed_cfg: false,
    };
    phase.run()
}
