// Ported from JavaScriptCore b3/B3LowerMacrosAfterOptimizations.cpp, B3BulkMemoryValue.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::block::FrequentedBlock;
use crate::effects::Effects;
use crate::heap::HeapRange;
use crate::insertion_set::{BlockInsertionSet, InsertionSet};
use crate::opcode::*;
use crate::origin::Origin;
use crate::procedure::Procedure;
use crate::relocatable::{address_of, RuntimeFunction};
use crate::types::{pointer_type, width_for_bytes, Bank, Type, Width};
use crate::value::{BlockId, ValueData, ValueId};

fn is_x86() -> bool {
    cfg!(target_arch = "x86_64") || cfg!(target_arch = "x86")
}

fn is_arm64() -> bool {
    cfg!(target_arch = "aarch64")
}

fn is_lowered_by_lower_macros_after_optimizations(opcode: Opcode) -> bool {
    matches!(
        opcode,
        Abs | Ceil | Floor | FTrunc | Neg | PurifyNaN | RotL | PopCount | MemoryMove | MemoryFill8 | MemoryFill16 | MemoryFill32 | MemoryFill64 | MemoryFill128
    )
}

pub(crate) fn uses_simd(proc: &Procedure) -> bool {
    let _ = proc;
    false
}

fn bulk_memory_data(proc: &Procedure, value: ValueId) -> (HeapRange, HeapRange, bool) {
    match &proc.value(value).data {
        ValueData::BulkMemory { read_range, write_range, is_gc_safe } => (*read_range, *write_range, *is_gc_safe),
        _ => panic!("not a bulk memory value"),
    }
}

pub(crate) fn widest_fill_store_width(proc: &Procedure, value: ValueId) -> Width {
    if memory_fill_width(proc.opcode(value)) == Width::W128 || uses_simd(proc) {
        return Width::W128;
    }
    Width::W64
}

pub(crate) fn splat_fill_pattern(proc: &mut Procedure, value: ValueId, store_width: Width, insert: &mut dyn FnMut(&mut Procedure, ValueId)) -> ValueId {
    let element_width = memory_fill_width(proc.opcode(value));
    debug_assert!(store_width >= element_width);
    let pattern = proc.child(value, 1);
    if store_width == element_width {
        return pattern;
    }
    let origin = proc.value(value).origin;
    let mut add = |proc: &mut Procedure, v: ValueId| {
        insert(proc, v);
        v
    };
    debug_assert!(element_width <= Width::W64);
    let element_mask = element_width.mask();
    let splat_multiplier = u64::MAX / element_mask;
    if proc.value(pattern).has_int() {
        let splat = (proc.value(pattern).as_int() as u64 & element_mask).wrapping_mul(splat_multiplier);
        if store_width == Width::W128 {
            let c = proc.add_const128(origin, splat as u128 | ((splat as u128) << 64));
            return add(proc, c);
        }
        let ty = if store_width == Width::W64 { Type::Int64 } else { Type::Int32 };
        let c = proc.add_int_constant(origin, ty, if ty == Type::Int32 { splat as u32 as i32 as i64 } else { splat as i64 });
        return add(proc, c);
    }
    assert!(store_width != Width::W128, "vector splat is not available without SIMD opcodes");
    debug_assert_eq!(proc.ty(pattern), Type::Int32);
    let mut element = pattern;
    if element_width < Width::W32 {
        let m = proc.add_int_constant(origin, Type::Int32, element_mask as i64);
        let m = add(proc, m);
        let and = proc.new_value(BitAnd, origin, &[pattern, m]);
        element = add(proc, and);
    }
    if store_width == Width::W64 {
        let z = proc.new_value(ZExt32, origin, &[element]);
        let z = add(proc, z);
        let m = proc.add_int_constant(origin, Type::Int64, splat_multiplier as i64);
        let m = add(proc, m);
        let mul = proc.new_value(Mul, origin, &[z, m]);
        return add(proc, mul);
    }
    let m = proc.add_int_constant(origin, Type::Int32, splat_multiplier as u32 as i32 as i64);
    let m = add(proc, m);
    let mul = proc.new_value(Mul, origin, &[element, m]);
    add(proc, mul)
}

struct LowerMacrosAfterOptimizations<'a> {
    proc: &'a mut Procedure,
    block_insertion_set: BlockInsertionSet,
    insertion_set: InsertionSet,
    block: BlockId,
    index: usize,
    value: ValueId,
    origin: Origin,
    changed: bool,
    did_insert_values: bool,
}

impl<'a> LowerMacrosAfterOptimizations<'a> {
    fn run(&mut self) -> bool {
        let may_find_work = self.proc.has_ever_added_any(is_lowered_by_lower_macros_after_optimizations);
        if !may_find_work && !self.proc.policy().validates_after_each_phase {
            return false;
        }
        for block in self.proc.block_order().to_vec() {
            self.block = block;
            self.process_current_block();
        }
        self.changed |= self.block_insertion_set.execute(self.proc);
        assert!(may_find_work || (!self.changed && !self.did_insert_values));
        if self.changed {
            self.proc.reset_reachability();
            self.proc.invalidate_cfg();
        }
        self.changed
    }

    fn ins(&mut self, kind: impl Into<Kind>, children: &[ValueId]) -> ValueId {
        let origin = self.origin;
        self.insertion_set.insert(self.proc, self.index, kind, origin, children)
    }

    fn ins_value(&mut self, value: ValueId) -> ValueId {
        self.insertion_set.insert_value(self.index, value)
    }

    fn ins_runtime_call(&mut self, double_fn: RuntimeFunction, float_fn: RuntimeFunction) {
        let ty = self.proc.ty(self.value);
        let function = match ty {
            Type::Double => double_fn,
            Type::Float => float_fn,
            _ => unreachable!(),
        };
        let origin = self.origin;
        let address = address_of(self.proc, function, origin);
        let function_address = self.ins_value(address);
        let c0 = self.proc.child(self.value, 0);
        let call = self.proc.add_ccall(ty, origin, Effects::none(), &[function_address, c0]);
        let result = self.ins_value(call);
        self.proc.replace_with_identity(self.value, result);
    }

    fn process_current_block(&mut self) {
        self.index = 0;
        while self.index < self.proc.block(self.block).size() {
            self.value = self.proc.block(self.block).at(self.index);
            self.origin = self.proc.value(self.value).origin;
            let ty = self.proc.ty(self.value);
            let origin = self.origin;
            match self.proc.opcode(self.value) {
                Abs => {
                    if !is_arm64() {
                        let mask = match ty {
                            Type::Double => self.proc.add_const_double(origin, f64::from_bits(!(1u64 << 63))),
                            Type::Float => self.proc.add_const_float(origin, f32::from_bits(!(1u32 << 31))),
                            _ => unreachable!(),
                        };
                        let mask = self.ins_value(mask);
                        let c0 = self.proc.child(self.value, 0);
                        let result = self.ins(BitAnd, &[c0, mask]);
                        self.proc.replace_with_identity(self.value, result);
                    }
                }
                Ceil => {
                    if !self.proc.policy().supports_floating_point_rounding {
                        self.ins_runtime_call(RuntimeFunction::CeilDouble, RuntimeFunction::CeilFloat);
                    }
                }
                Floor => {
                    if !self.proc.policy().supports_floating_point_rounding {
                        self.ins_runtime_call(RuntimeFunction::FloorDouble, RuntimeFunction::FloorFloat);
                    }
                }
                FTrunc => {
                    if !self.proc.policy().supports_floating_point_rounding {
                        self.ins_runtime_call(RuntimeFunction::TruncDouble, RuntimeFunction::TruncFloat);
                    }
                }
                Neg => {
                    if ty.is_float() && is_x86() {
                        let mask = if ty == Type::Double {
                            self.proc.add_const_double(origin, -0.0)
                        } else {
                            assert_eq!(ty, Type::Float);
                            self.proc.add_const_float(origin, -0.0)
                        };
                        let mask = self.ins_value(mask);
                        let c0 = self.proc.child(self.value, 0);
                        let result = self.ins(BitXor, &[c0, mask]);
                        self.proc.replace_with_identity(self.value, result);
                    }
                }
                PurifyNaN => {
                    let pure_nan = if ty == Type::Double {
                        self.proc.add_const_double(origin, f64::from_bits(0x7ff8_0000_0000_0000))
                    } else {
                        self.proc.add_const_float(origin, f64::from_bits(0x7ff8_0000_0000_0000) as f32)
                    };
                    let pure_nan = self.ins_value(pure_nan);
                    let c0 = self.proc.child(self.value, 0);
                    let compare = self.ins(Equal, &[c0, c0]);
                    let result = self.ins(Select, &[compare, c0, pure_nan]);
                    self.proc.replace_with_identity(self.value, result);
                }
                RotL => {
                    if is_arm64() {
                        let (c0, c1) = (self.proc.child(self.value, 0), self.proc.child(self.value, 1));
                        let new_shift = self.ins(Neg, &[c1]);
                        let rotate = self.ins(RotR, &[c0, new_shift]);
                        self.proc.replace_with_identity(self.value, rotate);
                    }
                }
                PopCount => {
                    if !self.proc.policy().supports_count_population {
                        self.lower_pop_count(ty);
                    }
                }
                MemoryMove => self.lower_memory_move(),
                MemoryFill8 | MemoryFill16 | MemoryFill32 | MemoryFill64 | MemoryFill128 => self.lower_memory_fill(),
                opcode => assert!(!is_lowered_by_lower_macros_after_optimizations(opcode)),
            }
            self.index += 1;
        }
        self.did_insert_values |= !self.insertion_set.is_empty();
        let block = self.block;
        self.insertion_set.execute(self.proc, block);
    }

    fn lower_pop_count(&mut self, ty: Type) {
        let constant = |this: &mut Self, bits: u64| -> ValueId {
            let origin = this.origin;
            let v = if ty == Type::Int32 { bits as u32 as i32 as i64 } else { bits as i64 };
            this.insertion_set.insert_int_constant(this.proc, this.index, origin, ty, v)
        };
        let shifted_right = |this: &mut Self, value: ValueId, amount: i32| -> ValueId {
            let origin = this.origin;
            let a = this.insertion_set.insert_int_constant(this.proc, this.index, origin, Type::Int32, amount as i64);
            this.ins(ZShr, &[value, a])
        };
        let bits = self.proc.child(self.value, 0);
        let s1 = shifted_right(self, bits, 1);
        let c55 = constant(self, 0x5555555555555555);
        let a1 = self.ins(BitAnd, &[s1, c55]);
        let pairs = self.ins(Sub, &[bits, a1]);
        let c33 = constant(self, 0x3333333333333333);
        let lo = self.ins(BitAnd, &[pairs, c33]);
        let s2 = shifted_right(self, pairs, 2);
        let c33b = constant(self, 0x3333333333333333);
        let hi = self.ins(BitAnd, &[s2, c33b]);
        let nibbles = self.ins(Add, &[lo, hi]);
        let s4 = shifted_right(self, nibbles, 4);
        let sum = self.ins(Add, &[nibbles, s4]);
        let c0f = constant(self, 0x0f0f0f0f0f0f0f0f);
        let bytes = self.ins(BitAnd, &[sum, c0f]);
        let c01 = constant(self, 0x0101010101010101);
        let mul = self.ins(Mul, &[bytes, c01]);
        let result = shifted_right(self, mul, if ty == Type::Int32 { 24 } else { 56 });
        self.proc.replace_with_identity(self.value, result);
    }

    fn append_jump(&mut self, block: BlockId, target: BlockId) {
        let origin = self.origin;
        self.proc.append_typed(block, Jump, Type::Void, origin, &[]);
        self.proc.set_successors(block, &[FrequentedBlock::new(target)]);
    }

    fn append_store(&mut self, block: BlockId, width: Width, value: ValueId, pointer: ValueId, offset: i32, range: HeapRange) {
        let origin = self.origin;
        let bank = if width == Width::W128 { Bank::FP } else { Bank::GP };
        let store = self.proc.add_store(store_opcode(bank, width), origin, value, pointer, offset, range);
        self.proc.append(block, store);
    }

    fn branch_on_byte_count(&mut self, block: BlockId, byte_count: ValueId, limit: u64, done: BlockId, below_target: Option<BlockId>) -> (Option<BlockId>, Option<BlockId>) {
        if self.proc.value(byte_count).has_int() {
            if self.proc.value(byte_count).as_int() as u64 >= limit {
                return (Some(block), None);
            }
            match below_target {
                None => return (None, Some(block)),
                Some(target) => {
                    self.append_jump(block, target);
                    return (None, None);
                }
            }
        }
        let at_least = self.block_insertion_set.insert_before(self.proc, done, None);
        let below = match below_target {
            Some(target) => target,
            None => self.block_insertion_set.insert_before(self.proc, done, None),
        };
        let origin = self.origin;
        let limit_constant = self.proc.append_int_constant(block, origin, pointer_type(), limit as i64);
        let condition = self.proc.append_new(block, AboveEqual, origin, &[byte_count, limit_constant]);
        self.proc.append_typed(block, Branch, Type::Void, origin, &[condition]);
        self.proc.set_successors(block, &[FrequentedBlock::new(at_least), FrequentedBlock::new(below)]);
        (Some(at_least), if below_target.is_some() { None } else { Some(below) })
    }

    fn split_before(&mut self) -> BlockId {
        let block = self.block;
        let mut index = self.index;
        let before = self.block_insertion_set.split_forward(self.proc, block, &mut index, Some(&mut self.insertion_set), None);
        self.index = index;
        let origin = self.origin;
        let nop = self.proc.new_typed_value(Nop, Type::Void, origin, &[]);
        self.proc.replace_last_with_new(before, nop);
        before
    }

    fn lower_memory_move(&mut self) {
        const MAX_INLINE_BYTE_COUNT: u64 = 32;
        let memory_move = self.value;
        let destination = self.proc.child(memory_move, 0);
        let source = self.proc.child(memory_move, 1);
        let byte_count = self.proc.child(memory_move, 2);
        let (read_range, write_range, is_gc_safe) = bulk_memory_data(self.proc, memory_move);
        let uses_vectors = uses_simd(self.proc);
        let element_size: u64 = if is_gc_safe { 8 } else { 1 };
        if is_gc_safe && self.proc.value(byte_count).has_int() {
            assert!((self.proc.value(byte_count).as_int() as u64) % 8 == 0);
        }
        let before = self.split_before();
        let done = self.block;
        let origin = self.origin;

        let load = |this: &mut Self, block: BlockId, width: Width, pointer: ValueId, offset: i32| -> ValueId {
            let (kind, ty) = match width {
                Width::W8 => (Load8Z, Type::Int32),
                Width::W16 => (Load16Z, Type::Int32),
                Width::W32 => (Load, Type::Int32),
                Width::W64 => (Load, Type::Int64),
                Width::W128 => (Load, Type::V128),
            };
            let l = this.proc.add_load(kind, ty, origin, pointer, offset, read_range);
            this.proc.append(block, l)
        };

        let (call_block, inline_block) = self.branch_on_byte_count(before, byte_count, MAX_INLINE_BYTE_COUNT + 1, done, None);
        if let Some(call_block) = call_block {
            let function = if is_gc_safe { RuntimeFunction::GCSafeMemoryMove } else { RuntimeFunction::MemoryMove };
            let function_address = address_of(self.proc, function, origin);
            self.proc.append(call_block, function_address);
            let effects = self.proc.effects_of(memory_move);
            let call = self.proc.add_ccall(Type::Void, origin, effects, &[function_address, destination, source, byte_count]);
            self.proc.append(call_block, call);
            self.append_jump(call_block, done);
        }
        if let Some(inline_block) = inline_block {
            let source_end = self.proc.append_new(inline_block, Add, origin, &[source, byte_count]);
            let destination_end = self.proc.append_new(inline_block, Add, origin, &[destination, byte_count]);
            let mut check = Some(inline_block);
            let mut size: u64 = 16;
            while let Some(c) = check {
                if size < element_size {
                    break;
                }
                let below = if size > element_size { None } else { Some(done) };
                let (size_block, next) = self.branch_on_byte_count(c, byte_count, size, done, below);
                if let Some(size_block) = size_block {
                    let mut width = width_for_bytes(size as u32);
                    let mut heads: Vec<(i32, ValueId)> = Vec::new();
                    let mut tails: Vec<(i32, ValueId)> = Vec::new();
                    if size == 16 && !uses_vectors {
                        for offset in [0i32, 8] {
                            heads.push((offset, load(self, size_block, Width::W64, source, offset)));
                            tails.push((offset - 16, load(self, size_block, Width::W64, source_end, offset - 16)));
                        }
                        width = Width::W64;
                    } else {
                        heads.push((0, load(self, size_block, width, source, 0)));
                        if size > element_size {
                            tails.push((-(size as i32), load(self, size_block, width, source_end, -(size as i32))));
                        }
                    }
                    for (offset, value) in heads {
                        self.append_store(size_block, width, value, destination, offset, write_range);
                    }
                    for (offset, value) in tails {
                        self.append_store(size_block, width, value, destination_end, offset, write_range);
                    }
                    self.append_jump(size_block, done);
                }
                check = next;
                size /= 2;
            }
            debug_assert!(check.is_none());
        }
        self.proc.replace_with_nop(memory_move);
        self.proc.update_predecessors_after(before);
        self.changed = true;
    }

    fn lower_memory_fill(&mut self) {
        const MAX_INLINE_BYTE_COUNT: u64 = 512;
        let memory_fill = self.value;
        let destination = self.proc.child(memory_fill, 0);
        let count = self.proc.child(memory_fill, 2);
        let (_, range, _) = bulk_memory_data(self.proc, memory_fill);
        let element_size = memory_fill_width(self.proc.opcode(memory_fill)).bytes() as u64;
        let unit_width = widest_fill_store_width(self.proc, memory_fill);
        let unit_size = unit_width.bytes() as i32;
        let before = self.split_before();
        let done = self.block;
        let origin = self.origin;

        let mut byte_count = count;
        if self.proc.value(count).has_int() && (self.proc.value(count).as_int() as u64) <= u64::MAX / element_size {
            let bytes = (self.proc.value(count).as_int() as u64).wrapping_mul(element_size);
            byte_count = self.proc.append_int_constant(before, origin, pointer_type(), bytes as i64);
        } else if element_size > 1 {
            let amount = self.proc.append_const32(before, origin, element_size.trailing_zeros() as i32);
            byte_count = self.proc.append_new(before, Shl, origin, &[count, amount]);
        }

        let splat = |this: &mut Self, block: BlockId, width: Width| -> ValueId {
            splat_fill_pattern(this.proc, memory_fill, width, &mut |proc: &mut Procedure, v: ValueId| {
                proc.append(block, v);
            })
        };

        let (call_block, inline_block) = self.branch_on_byte_count(before, byte_count, MAX_INLINE_BYTE_COUNT + 1, done, None);
        if let Some(call_block) = call_block {
            self.emit_memory_fill_call(call_block, memory_fill, byte_count);
            self.append_jump(call_block, done);
        }
        if let Some(inline_block) = inline_block {
            let end = self.proc.append_new(inline_block, Add, origin, &[destination, byte_count]);
            let below = if element_size < unit_size as u64 { None } else { Some(done) };
            let (wide_block, narrow_block) = self.branch_on_byte_count(inline_block, byte_count, unit_size as u64, done, below);
            if let Some(wide_block) = wide_block {
                let pattern = splat(self, wide_block, unit_width);
                let (loop_preheader, pair_block) = self.branch_on_byte_count(wide_block, byte_count, 2 * unit_size as u64, done, None);
                if let Some(pair_block) = pair_block {
                    self.append_store(pair_block, unit_width, pattern, destination, 0, range);
                    self.append_store(pair_block, unit_width, pattern, end, -unit_size, range);
                    self.append_jump(pair_block, done);
                }
                if let Some(loop_preheader) = loop_preheader {
                    let loop_body = self.block_insertion_set.insert_before(self.proc, done, None);
                    let loop_exit = self.block_insertion_set.insert_before(self.proc, done, None);
                    let two_units = self.proc.append_int_constant(loop_preheader, origin, pointer_type(), 2 * unit_size as i64);
                    let last = self.proc.append_new(loop_preheader, Sub, origin, &[end, two_units]);
                    let initial_cursor = self.proc.add_upsilon(origin, destination, None);
                    self.proc.append(loop_preheader, initial_cursor);
                    self.append_jump(loop_preheader, loop_body);
                    let cursor = self.proc.append_phi(loop_body, pointer_type(), origin);
                    self.proc.value_mut(initial_cursor).set_phi(cursor);
                    self.append_store(loop_body, unit_width, pattern, cursor, 0, range);
                    self.append_store(loop_body, unit_width, pattern, cursor, unit_size, range);
                    let step = self.proc.append_int_constant(loop_body, origin, pointer_type(), 2 * unit_size as i64);
                    let next_cursor = self.proc.append_new(loop_body, Add, origin, &[cursor, step]);
                    let upsilon = self.proc.add_upsilon(origin, next_cursor, Some(cursor));
                    self.proc.append(loop_body, upsilon);
                    let below = self.proc.append_new(loop_body, Below, origin, &[next_cursor, last]);
                    self.proc.append_typed(loop_body, Branch, Type::Void, origin, &[below]);
                    self.proc.set_successors(loop_body, &[FrequentedBlock::new(loop_body), FrequentedBlock::new(loop_exit)]);
                    self.append_store(loop_exit, unit_width, pattern, last, 0, range);
                    self.append_store(loop_exit, unit_width, pattern, last, unit_size, range);
                    self.append_jump(loop_exit, done);
                }
            }
            let mut check = narrow_block;
            let mut size = (unit_size / 2) as u64;
            while let Some(c) = check {
                if size < element_size {
                    break;
                }
                let width = width_for_bytes(size as u32);
                let below = if size > element_size { None } else { Some(done) };
                let (size_block, next) = self.branch_on_byte_count(c, byte_count, size, done, below);
                if let Some(size_block) = size_block {
                    let pattern = splat(self, size_block, width);
                    self.append_store(size_block, width, pattern, destination, 0, range);
                    if size > element_size {
                        self.append_store(size_block, width, pattern, end, -(size as i32), range);
                    }
                    self.append_jump(size_block, done);
                }
                check = next;
                size /= 2;
            }
            debug_assert!(check.is_none());
        }
        self.proc.replace_with_nop(memory_fill);
        self.proc.update_predecessors_after(before);
        self.changed = true;
    }

    fn emit_memory_fill_call(&mut self, block: BlockId, memory_fill: ValueId, byte_count: ValueId) {
        let destination = self.proc.child(memory_fill, 0);
        let pattern = self.proc.child(memory_fill, 1);
        let count = self.proc.child(memory_fill, 2);
        let (_, _, is_gc_safe) = bulk_memory_data(self.proc, memory_fill);
        let origin = self.origin;
        let effects = self.proc.effects_of(memory_fill);
        let call = |this: &mut Self, function: RuntimeFunction, arguments: &[ValueId]| {
            let function_address = address_of(this.proc, function, origin);
            this.proc.append(block, function_address);
            let mut children = vec![function_address, destination];
            children.extend_from_slice(arguments);
            let c = this.proc.add_ccall(Type::Void, origin, effects, &children);
            this.proc.append(block, c);
        };
        let fill_width = memory_fill_width(self.proc.opcode(memory_fill));
        if fill_width > Width::W8 && !is_gc_safe {
            if let Some(byte) = repeated_fill_byte(self.proc, memory_fill) {
                let b = self.proc.append_int_constant(block, origin, Type::Int32, byte as i64);
                call(self, RuntimeFunction::MemoryFill8, &[b, byte_count]);
                return;
            }
        }
        match self.proc.opcode(memory_fill) {
            MemoryFill8 => call(self, RuntimeFunction::MemoryFill8, &[pattern, count]),
            MemoryFill16 => call(self, RuntimeFunction::MemoryFill16, &[pattern, count]),
            MemoryFill32 => call(self, RuntimeFunction::MemoryFill32, &[pattern, count]),
            MemoryFill64 => {
                let f = if is_gc_safe { RuntimeFunction::GCSafeMemoryFill64 } else { RuntimeFunction::MemoryFill64 };
                call(self, f, &[pattern, count])
            }
            MemoryFill128 => {
                assert!(self.proc.value(pattern).has_v128(), "lane extraction is not available without SIMD opcodes");
                let v = self.proc.value(pattern).as_v128();
                let lane0 = self.proc.append_int_constant(block, origin, Type::Int64, v as u64 as i64);
                let lane1 = self.proc.append_int_constant(block, origin, Type::Int64, (v >> 64) as u64 as i64);
                call(self, RuntimeFunction::MemoryFill128, &[lane0, lane1, count]);
            }
            _ => unreachable!(),
        }
    }
}

fn repeated_fill_byte(proc: &Procedure, memory_fill: ValueId) -> Option<u8> {
    let pattern = proc.child(memory_fill, 1);
    let mut width = memory_fill_width(proc.opcode(memory_fill));
    let bits: u64;
    if proc.value(pattern).has_v128() {
        let v = proc.value(pattern).as_v128();
        if v as u64 != (v >> 64) as u64 {
            return None;
        }
        bits = v as u64;
        width = Width::W64;
    } else if proc.value(pattern).has_int() {
        bits = proc.value(pattern).as_int() as u64;
    } else {
        return None;
    }
    let byte = bits as u8;
    if (bits & width.mask()) != ((byte as u64).wrapping_mul(0x0101010101010101) & width.mask()) {
        return None;
    }
    Some(byte)
}

fn lower_macros_impl(proc: &mut Procedure) -> bool {
    let root = proc.root();
    let mut lower = LowerMacrosAfterOptimizations {
        proc,
        block_insertion_set: BlockInsertionSet::new(),
        insertion_set: InsertionSet::new(),
        block: root,
        index: 0,
        value: ValueId(0),
        origin: Origin::default(),
        changed: false,
        did_insert_values: false,
    };
    lower.run()
}

pub fn lower_macros_after_optimizations(proc: &mut Procedure) -> bool {
    proc.set_last_phase_name("lowerMacrosAfterOptimizations");
    let result = lower_macros_impl(proc);
    if proc.policy().validates_after_each_phase {
        assert!(!lower_macros_impl(proc));
    }
    result
}
