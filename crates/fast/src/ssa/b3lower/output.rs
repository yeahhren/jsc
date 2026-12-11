// Ported from JavaScriptCore ftl/FTLOutput.h, ftl/FTLOutput.cpp, ftl/FTLWeight.h and ftl/FTLWeightedTarget.h, BSD-2-Clause, Copyright Apple Inc.
use super::abstract_heap::{AbstractHeapRepository, HeapId, TypedPointer};
use overture_b3::opcode::*;
use overture_b3::stackmap::{ConstrainedValue, StackmapGenerationParams, StackmapGenerator};
use overture_b3::value_rep::{ValueRep, ValueRepKind};
use overture_b3::{BlockId, Effects, FrequencyClass, FrequentedBlock, Origin, Procedure, StackSlotId, Type, ValueId, VariableId};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WeightedTarget {
    pub block: BlockId,
    pub frequency: FrequencyClass,
}

impl WeightedTarget {
    pub fn frequented_block(&self) -> FrequentedBlock {
        FrequentedBlock::with(self.block, self.frequency)
    }
}

pub fn unsure(block: BlockId) -> WeightedTarget {
    WeightedTarget { block, frequency: FrequencyClass::Normal }
}

pub fn usually(block: BlockId) -> WeightedTarget {
    WeightedTarget { block, frequency: FrequencyClass::Normal }
}

pub fn rarely(block: BlockId) -> WeightedTarget {
    WeightedTarget { block, frequency: FrequencyClass::Rare }
}

pub struct Output<'a> {
    pub proc: &'a mut Procedure,
    pub heaps: AbstractHeapRepository,
    block: Option<BlockId>,
    origin: Origin,
    frequency: f64,
}

impl<'a> Output<'a> {
    pub fn new(proc: &'a mut Procedure, heaps: AbstractHeapRepository) -> Output<'a> {
        Output { proc, heaps, block: None, origin: Origin::default(), frequency: 1.0 }
    }

    pub fn set_origin(&mut self, origin: Origin) {
        self.origin = origin;
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    pub fn set_frequency(&mut self, frequency: f64) {
        self.frequency = frequency;
    }

    pub fn new_block(&mut self) -> BlockId {
        self.proc.add_block(self.frequency)
    }

    pub fn append_to(&mut self, block: BlockId) {
        self.block = Some(block);
    }

    pub fn current_block(&self) -> BlockId {
        self.block.expect("output has no current block")
    }

    pub fn insert(&mut self, value: ValueId) -> ValueId {
        let b = self.current_block();
        self.proc.append(b, value)
    }

    fn op(&mut self, opcode: Opcode, children: &[ValueId]) -> ValueId {
        let v = self.proc.new_value(opcode, self.origin, children);
        self.insert(v)
    }

    fn typed(&mut self, opcode: Opcode, ty: Type, children: &[ValueId]) -> ValueId {
        let v = self.proc.new_typed_value(opcode, ty, self.origin, children);
        self.insert(v)
    }

    pub fn type_of(&self, v: ValueId) -> Type {
        self.proc.ty(v)
    }

    pub fn const_bool(&mut self, value: bool) -> ValueId {
        self.const_int32(value as i32)
    }

    pub fn const_int32(&mut self, value: i32) -> ValueId {
        let v = self.proc.add_const32(self.origin, value);
        self.insert(v)
    }

    pub fn const_int64(&mut self, value: i64) -> ValueId {
        let v = self.proc.add_const64(self.origin, value);
        self.insert(v)
    }

    pub fn const_int_ptr(&mut self, value: usize) -> ValueId {
        self.const_int64(value as i64)
    }

    pub fn const_double(&mut self, value: f64) -> ValueId {
        let v = self.proc.add_const_double(self.origin, value);
        self.insert(v)
    }

    pub fn int32_zero(&mut self) -> ValueId {
        self.const_int32(0)
    }

    pub fn int32_one(&mut self) -> ValueId {
        self.const_int32(1)
    }

    pub fn int64_zero(&mut self) -> ValueId {
        self.const_int64(0)
    }

    pub fn boolean_true(&mut self) -> ValueId {
        self.const_bool(true)
    }

    pub fn boolean_false(&mut self) -> ValueId {
        self.const_bool(false)
    }

    pub fn phi(&mut self, ty: Type) -> ValueId {
        let v = self.proc.add_phi(ty, self.origin);
        self.insert(v)
    }

    pub fn detached_phi(&mut self, ty: Type) -> ValueId {
        self.proc.add_phi(ty, self.origin)
    }

    pub fn anchor(&mut self, value: ValueId) -> ValueId {
        let v = self.proc.add_upsilon(self.origin, value, None);
        self.insert(v)
    }

    pub fn add_incoming_to_phi(&mut self, phi: ValueId, upsilon: ValueId) {
        self.proc.value_mut(upsilon).set_phi(phi);
    }

    pub fn upsilon(&mut self, value: ValueId, phi: ValueId) -> ValueId {
        let v = self.proc.add_upsilon(self.origin, value, Some(phi));
        self.insert(v)
    }

    pub fn opaque(&mut self, value: ValueId) -> ValueId {
        self.op(Opaque, &[value])
    }

    pub fn add(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(Add, &[l, r])
    }

    pub fn sub(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(Sub, &[l, r])
    }

    pub fn mul(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(Mul, &[l, r])
    }

    pub fn div(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(Div, &[l, r])
    }

    pub fn chill_div(&mut self, l: ValueId, r: ValueId) -> ValueId {
        let k = chill(Div);
        let v = self.proc.new_value(k, self.origin, &[l, r]);
        self.insert(v)
    }

    pub fn chill_mod(&mut self, l: ValueId, r: ValueId) -> ValueId {
        let k = chill(Mod);
        let v = self.proc.new_value(k, self.origin, &[l, r]);
        self.insert(v)
    }

    pub fn mul_high(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(MulHigh, &[l, r])
    }

    pub fn neg(&mut self, v: ValueId) -> ValueId {
        self.op(Neg, &[v])
    }

    pub fn double_add(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.add(l, r)
    }

    pub fn double_sub(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.sub(l, r)
    }

    pub fn double_mul(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.mul(l, r)
    }

    pub fn double_div(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.div(l, r)
    }

    pub fn double_neg(&mut self, v: ValueId) -> ValueId {
        self.neg(v)
    }

    pub fn double_abs(&mut self, v: ValueId) -> ValueId {
        self.op(Abs, &[v])
    }

    pub fn double_sqrt(&mut self, v: ValueId) -> ValueId {
        self.op(Sqrt, &[v])
    }

    pub fn double_floor(&mut self, v: ValueId) -> ValueId {
        self.op(Floor, &[v])
    }

    pub fn double_ceil(&mut self, v: ValueId) -> ValueId {
        self.op(Ceil, &[v])
    }

    pub fn double_trunc(&mut self, v: ValueId) -> ValueId {
        self.op(FTrunc, &[v])
    }

    pub fn bit_and(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(BitAnd, &[l, r])
    }

    pub fn bit_or(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(BitOr, &[l, r])
    }

    pub fn bit_xor(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(BitXor, &[l, r])
    }

    pub fn bit_not(&mut self, v: ValueId) -> ValueId {
        let m = match self.type_of(v) {
            Type::Int64 => self.const_int64(-1),
            _ => self.const_int32(-1),
        };
        self.bit_xor(v, m)
    }

    pub fn shl(&mut self, l: ValueId, r: ValueId) -> ValueId {
        let r = self.cast_to_int32(r);
        self.op(Shl, &[l, r])
    }

    pub fn a_shr(&mut self, l: ValueId, r: ValueId) -> ValueId {
        let r = self.cast_to_int32(r);
        self.op(SShr, &[l, r])
    }

    pub fn l_shr(&mut self, l: ValueId, r: ValueId) -> ValueId {
        let r = self.cast_to_int32(r);
        self.op(ZShr, &[l, r])
    }

    pub fn shl_imm(&mut self, l: ValueId, amount: i32) -> ValueId {
        let r = self.const_int32(amount);
        self.op(Shl, &[l, r])
    }

    pub fn a_shr_imm(&mut self, l: ValueId, amount: i32) -> ValueId {
        let r = self.const_int32(amount);
        self.op(SShr, &[l, r])
    }

    pub fn l_shr_imm(&mut self, l: ValueId, amount: i32) -> ValueId {
        let r = self.const_int32(amount);
        self.op(ZShr, &[l, r])
    }

    pub fn add_imm(&mut self, l: ValueId, imm: i64) -> ValueId {
        let r = self.const_like(l, imm);
        self.add(l, r)
    }

    pub fn bit_and_imm(&mut self, l: ValueId, imm: i64) -> ValueId {
        let r = self.const_like(l, imm);
        self.bit_and(l, r)
    }

    pub fn bit_or_imm(&mut self, l: ValueId, imm: i64) -> ValueId {
        let r = self.const_like(l, imm);
        self.bit_or(l, r)
    }

    pub fn bit_xor_imm(&mut self, l: ValueId, imm: i64) -> ValueId {
        let r = self.const_like(l, imm);
        self.bit_xor(l, r)
    }

    pub fn const_like(&mut self, like: ValueId, imm: i64) -> ValueId {
        match self.type_of(like) {
            Type::Int64 => self.const_int64(imm),
            _ => self.const_int32(imm as i32),
        }
    }

    pub fn z_ext32(&mut self, v: ValueId) -> ValueId {
        self.op(ZExt32, &[v])
    }

    pub fn s_ext32(&mut self, v: ValueId) -> ValueId {
        self.op(SExt32, &[v])
    }

    pub fn z_ext_ptr(&mut self, v: ValueId) -> ValueId {
        self.z_ext32(v)
    }

    pub fn cast_to_int32(&mut self, v: ValueId) -> ValueId {
        match self.type_of(v) {
            Type::Int64 => self.op(Trunc, &[v]),
            _ => v,
        }
    }

    pub fn int_to_double(&mut self, v: ValueId) -> ValueId {
        self.typed(IToD, Type::Double, &[v])
    }

    pub fn unsigned_to_double(&mut self, v: ValueId) -> ValueId {
        let w = self.z_ext32(v);
        self.int_to_double(w)
    }

    pub fn bitwise_cast(&mut self, v: ValueId, ty: Type) -> ValueId {
        self.typed(BitwiseCast, ty, &[v])
    }

    pub fn double_to_int(&mut self, v: ValueId) -> ValueId {
        self.truncate_double(v, false)
    }

    pub fn double_to_int64(&mut self, v: ValueId) -> ValueId {
        self.truncate_double(v, true)
    }

    fn truncate_double(&mut self, v: ValueId, wide: bool) -> ValueId {
        let result = self.patchpoint(if wide { Type::Int64 } else { Type::Int32 });
        self.proc.append_stackmap_child(result, ConstrainedValue::new(v, ValueRep::new(ValueRepKind::SomeRegister)));
        let generator: StackmapGenerator = Arc::new(move |jit: &mut dyn overture_air::masm::MacroAssembler, params: &mut StackmapGenerationParams<'_>| {
            let dest = params.get(0).get_reg().to_air().gpr();
            let src = params.get(1).get_reg().to_air().fpr();
            if wide {
                jit.truncate_double_to_int64(src, dest);
            } else {
                jit.truncate_double_to_int32(src, dest);
            }
        });
        let sm = self.proc.value_mut(result).stackmap_mut().unwrap();
        sm.generator = Some(generator);
        sm.patchpoint.as_mut().unwrap().effects = Effects::none();
        result
    }

    pub fn patchpoint(&mut self, ty: Type) -> ValueId {
        let v = self.proc.add_patchpoint(ty, self.origin);
        self.insert(v)
    }

    pub fn select(&mut self, cond: ValueId, taken: ValueId, not_taken: ValueId) -> ValueId {
        self.op(Select, &[cond, taken, not_taken])
    }

    pub fn equal(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(Equal, &[l, r])
    }

    pub fn not_equal(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(NotEqual, &[l, r])
    }

    pub fn above(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(Above, &[l, r])
    }

    pub fn above_or_equal(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(AboveEqual, &[l, r])
    }

    pub fn below(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(Below, &[l, r])
    }

    pub fn below_or_equal(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(BelowEqual, &[l, r])
    }

    pub fn greater_than(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(GreaterThan, &[l, r])
    }

    pub fn greater_than_or_equal(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(GreaterEqual, &[l, r])
    }

    pub fn less_than(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(LessThan, &[l, r])
    }

    pub fn less_than_or_equal(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(LessEqual, &[l, r])
    }

    pub fn double_equal(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.equal(l, r)
    }

    pub fn double_equal_or_unordered(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.op(EqualOrUnordered, &[l, r])
    }

    pub fn double_not_equal_or_unordered(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.not_equal(l, r)
    }

    pub fn double_not_equal_and_ordered(&mut self, l: ValueId, r: ValueId) -> ValueId {
        let lt = self.less_than(l, r);
        let gt = self.greater_than(l, r);
        self.bit_or(lt, gt)
    }

    pub fn double_less_than(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.less_than(l, r)
    }

    pub fn double_less_than_or_equal(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.less_than_or_equal(l, r)
    }

    pub fn double_greater_than(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.greater_than(l, r)
    }

    pub fn double_greater_than_or_equal(&mut self, l: ValueId, r: ValueId) -> ValueId {
        self.greater_than_or_equal(l, r)
    }

    pub fn is_zero32(&mut self, v: ValueId) -> ValueId {
        let z = self.int32_zero();
        self.equal(v, z)
    }

    pub fn not_zero32(&mut self, v: ValueId) -> ValueId {
        let z = self.int32_zero();
        self.not_equal(v, z)
    }

    pub fn is_zero64(&mut self, v: ValueId) -> ValueId {
        let z = self.int64_zero();
        self.equal(v, z)
    }

    pub fn not_zero64(&mut self, v: ValueId) -> ValueId {
        let z = self.int64_zero();
        self.not_equal(v, z)
    }

    pub fn equal_imm(&mut self, l: ValueId, imm: i64) -> ValueId {
        let r = self.const_like(l, imm);
        self.equal(l, r)
    }

    pub fn not_equal_imm(&mut self, l: ValueId, imm: i64) -> ValueId {
        let r = self.const_like(l, imm);
        self.not_equal(l, r)
    }

    pub fn below_imm(&mut self, l: ValueId, imm: i64) -> ValueId {
        let r = self.const_like(l, imm);
        self.below(l, r)
    }

    pub fn above_or_equal_imm(&mut self, l: ValueId, imm: i64) -> ValueId {
        let r = self.const_like(l, imm);
        self.above_or_equal(l, r)
    }

    pub fn less_than_imm(&mut self, l: ValueId, imm: i64) -> ValueId {
        let r = self.const_like(l, imm);
        self.less_than(l, r)
    }

    pub fn test_is_zero64(&mut self, v: ValueId, mask: i64) -> ValueId {
        let a = self.bit_and_imm(v, mask);
        self.is_zero64(a)
    }

    pub fn test_non_zero64(&mut self, v: ValueId, mask: i64) -> ValueId {
        let a = self.bit_and_imm(v, mask);
        self.not_zero64(a)
    }

    pub fn address(&mut self, heap: HeapId, base: ValueId, offset: i32) -> TypedPointer {
        let total = self.heaps.offset(heap) + offset;
        TypedPointer::new(heap, base, total)
    }

    pub fn absolute(&mut self, address: usize) -> TypedPointer {
        let p = self.const_int_ptr(address);
        TypedPointer::new(self.heaps.absolute, p, 0)
    }

    pub fn load(&mut self, pointer: TypedPointer, ty: Type) -> ValueId {
        self.load_kind(Load, ty, pointer)
    }

    fn load_kind(&mut self, opcode: Opcode, ty: Type, pointer: TypedPointer) -> ValueId {
        let range = self.heaps.range(pointer.heap);
        let v = self.proc.add_load(opcode, ty, self.origin, pointer.value, pointer.offset, range);
        self.insert(v)
    }

    pub fn load8_zero_ext32(&mut self, pointer: TypedPointer) -> ValueId {
        self.load_kind(Load8Z, Type::Int32, pointer)
    }

    pub fn load16_zero_ext32(&mut self, pointer: TypedPointer) -> ValueId {
        self.load_kind(Load16Z, Type::Int32, pointer)
    }

    pub fn load32(&mut self, pointer: TypedPointer) -> ValueId {
        self.load(pointer, Type::Int32)
    }

    pub fn load64(&mut self, pointer: TypedPointer) -> ValueId {
        self.load(pointer, Type::Int64)
    }

    pub fn load_ptr(&mut self, pointer: TypedPointer) -> ValueId {
        self.load64(pointer)
    }

    pub fn load_double(&mut self, pointer: TypedPointer) -> ValueId {
        self.load(pointer, Type::Double)
    }

    pub fn store(&mut self, value: ValueId, pointer: TypedPointer) -> ValueId {
        self.store_kind(Store, value, pointer)
    }

    fn store_kind(&mut self, opcode: Opcode, value: ValueId, pointer: TypedPointer) -> ValueId {
        let range = self.heaps.range(pointer.heap);
        let v = self.proc.add_store(opcode, self.origin, value, pointer.value, pointer.offset, range);
        self.insert(v)
    }

    pub fn store8(&mut self, value: ValueId, pointer: TypedPointer) -> ValueId {
        let value = self.cast_to_int32(value);
        self.store_kind(Store8, value, pointer)
    }

    pub fn store32(&mut self, value: ValueId, pointer: TypedPointer) -> ValueId {
        self.store(value, pointer)
    }

    pub fn store64(&mut self, value: ValueId, pointer: TypedPointer) -> ValueId {
        self.store(value, pointer)
    }

    pub fn store_ptr(&mut self, value: ValueId, pointer: TypedPointer) -> ValueId {
        self.store(value, pointer)
    }

    pub fn store_double(&mut self, value: ValueId, pointer: TypedPointer) -> ValueId {
        self.store(value, pointer)
    }

    pub fn locked_stack_slot(&mut self, bytes: usize) -> StackSlotId {
        self.proc.add_stack_slot(bytes.max(8) as u64)
    }

    pub fn slot_base(&mut self, slot: StackSlotId) -> ValueId {
        let v = self.proc.add_slot_base(self.origin, slot);
        self.insert(v)
    }

    pub fn frame_pointer(&mut self) -> ValueId {
        let v = self.proc.add_frame_pointer(self.origin);
        self.insert(v)
    }

    pub fn argument_reg(&mut self, reg: overture_b3::Reg) -> ValueId {
        let v = self.proc.add_argument_reg(self.origin, reg);
        self.insert(v)
    }

    pub fn new_variable(&mut self, ty: Type) -> VariableId {
        self.proc.add_variable(ty)
    }

    pub fn get(&mut self, variable: VariableId) -> ValueId {
        let v = self.proc.add_get(self.origin, variable);
        self.insert(v)
    }

    pub fn set(&mut self, variable: VariableId, value: ValueId) -> ValueId {
        let v = self.proc.add_set(self.origin, variable, value);
        self.insert(v)
    }

    pub fn call(&mut self, ty: Type, function: ValueId, args: &[ValueId]) -> ValueId {
        let mut children = Vec::with_capacity(args.len() + 1);
        children.push(function);
        children.extend_from_slice(args);
        let v = self.proc.add_ccall(ty, self.origin, Effects::for_call(), &children);
        self.insert(v)
    }

    pub fn call_with_effects(&mut self, ty: Type, effects: Effects, function: ValueId, args: &[ValueId]) -> ValueId {
        let mut children = Vec::with_capacity(args.len() + 1);
        children.push(function);
        children.extend_from_slice(args);
        let v = self.proc.add_ccall(ty, self.origin, effects, &children);
        self.insert(v)
    }

    pub fn operation(&mut self, address: usize) -> ValueId {
        let k = self.const_int_ptr(address);
        self.opaque(k)
    }

    pub fn jump(&mut self, destination: BlockId) {
        let b = self.current_block();
        self.proc.append_jump(b, self.origin, FrequentedBlock::new(destination));
    }

    pub fn branch(&mut self, condition: ValueId, taken: WeightedTarget, not_taken: WeightedTarget) {
        let b = self.current_block();
        self.proc.append_branch(b, self.origin, condition, taken.frequented_block(), not_taken.frequented_block());
    }

    pub fn check(&mut self, condition: ValueId, taken: WeightedTarget, not_taken: BlockId) {
        self.branch(condition, taken, unsure(not_taken));
    }

    pub fn ret(&mut self, value: Option<ValueId>) {
        let b = self.current_block();
        self.proc.append_return(b, self.origin, value);
    }

    pub fn unreachable(&mut self) {
        self.typed(Oops, Type::Void, &[]);
    }

    pub fn speculate(&mut self, value: ValueId) -> ValueId {
        let v = self.proc.add_check(Check, self.origin, &[value]);
        self.insert(v)
    }

    pub fn speculate_add(&mut self, l: ValueId, r: ValueId) -> ValueId {
        let v = self.proc.add_check(CheckAdd, self.origin, &[l, r]);
        self.insert(v)
    }

    pub fn speculate_sub(&mut self, l: ValueId, r: ValueId) -> ValueId {
        let v = self.proc.add_check(CheckSub, self.origin, &[l, r]);
        self.insert(v)
    }

    pub fn speculate_mul(&mut self, l: ValueId, r: ValueId) -> ValueId {
        let v = self.proc.add_check(CheckMul, self.origin, &[l, r]);
        self.insert(v)
    }

    pub fn append_cold_anys(&mut self, stackmap: ValueId, values: &[ValueId]) {
        self.proc.append_stackmap_children(stackmap, values, ValueRep::new(ValueRepKind::ColdAny));
    }

    pub fn set_generator(&mut self, stackmap: ValueId, generator: StackmapGenerator) {
        self.proc.value_mut(stackmap).stackmap_mut().unwrap().generator = Some(generator);
    }
}
