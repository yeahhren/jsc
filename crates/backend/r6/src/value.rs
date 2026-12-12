// Ported from JavaScriptCore b3/B3Value.h, B3Value.cpp, B3ValueInlines.h and the B3*Value.h subclasses, BSD-2-Clause, Copyright Apple Inc. and Oven, Inc.

use crate::effects::{Effects, Mutability};
use crate::heap::{HeapRange, HeapSet};
use crate::opcode::*;
use crate::origin::Origin;
use crate::relocatable::RelocationSymbol;
use crate::stackmap::StackmapData;
use crate::types::{pointer_type, Type, Width};
use crate::value_rep::Reg;
use std::ops::{Deref, DerefMut};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct ValueId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct BlockId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct VariableId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct StackSlotId(pub u32);

impl ValueId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl BlockId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl VariableId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl StackSlotId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TriState {
    False,
    True,
    Indeterminate,
}

pub fn tri_state(value: bool) -> TriState {
    if value { TriState::True } else { TriState::False }
}

const INLINE_CHILDREN: usize = 3;

#[derive(Clone, Debug)]
pub enum ChildList {
    Inline { len: u8, items: [ValueId; INLINE_CHILDREN] },
    Heap(Vec<ValueId>),
}

impl Default for ChildList {
    fn default() -> ChildList {
        ChildList::Inline { len: 0, items: [ValueId(0); INLINE_CHILDREN] }
    }
}

impl ChildList {
    pub fn from_slice(children: &[ValueId]) -> ChildList {
        if children.len() <= INLINE_CHILDREN {
            let mut items = [ValueId(0); INLINE_CHILDREN];
            items[..children.len()].copy_from_slice(children);
            ChildList::Inline { len: children.len() as u8, items }
        } else {
            ChildList::Heap(children.to_vec())
        }
    }
    pub fn push(&mut self, child: ValueId) {
        match self {
            ChildList::Inline { len, items } => {
                if (*len as usize) < INLINE_CHILDREN {
                    items[*len as usize] = child;
                    *len += 1;
                } else {
                    let mut vec = items.to_vec();
                    vec.push(child);
                    *self = ChildList::Heap(vec);
                }
            }
            ChildList::Heap(vec) => vec.push(child),
        }
    }
    pub fn truncate(&mut self, new_len: usize) {
        match self {
            ChildList::Inline { len, .. } => *len = (*len).min(new_len as u8),
            ChildList::Heap(vec) => vec.truncate(new_len),
        }
    }
    pub fn clear(&mut self) {
        *self = ChildList::default();
    }
    pub fn remove(&mut self, index: usize) -> ValueId {
        let mut vec = self.to_vec();
        let result = vec.remove(index);
        *self = ChildList::from_slice(&vec);
        result
    }
}

impl Deref for ChildList {
    type Target = [ValueId];
    fn deref(&self) -> &[ValueId] {
        match self {
            ChildList::Inline { len, items } => &items[..*len as usize],
            ChildList::Heap(vec) => vec,
        }
    }
}

impl DerefMut for ChildList {
    fn deref_mut(&mut self) -> &mut [ValueId] {
        match self {
            ChildList::Inline { len, items } => &mut items[..*len as usize],
            ChildList::Heap(vec) => vec,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemoryData {
    pub offset: i32,
    pub range: HeapRange,
    pub fence_range: HeapRange,
    pub reads_mutability: Mutability,
    pub control_dependent: bool,
    pub access_width: Width,
}

impl MemoryData {
    pub fn new(access_width: Width, offset: i32) -> MemoryData {
        MemoryData {
            offset,
            range: HeapRange::top(),
            fence_range: HeapRange::empty(),
            reads_mutability: Mutability::Mutable,
            control_dependent: true,
            access_width,
        }
    }
    pub fn has_fence(&self) -> bool {
        self.fence_range.is_set()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WasmBoundsType {
    Pinned(Reg),
    Maximum(u64),
}

#[derive(Clone, Debug)]
pub enum ValueData {
    None,
    Const32(i32),
    Const64(i64),
    ConstDouble(f64),
    ConstFloat(f32),
    Const128(u128),
    ArgumentReg(Reg),
    SlotBase(StackSlotId),
    Variable(VariableId),
    Upsilon(Option<ValueId>),
    Memory(MemoryData),
    Fence { read: HeapRange, write: HeapRange },
    CCall(Effects),
    Stackmap(Box<StackmapData>),
    Switch(Vec<i64>),
    Extract(i32),
    WasmAddress(Reg),
    WasmBoundsCheck { offset: u64, bounds: WasmBoundsType },
    BulkMemory { read_range: HeapRange, write_range: HeapRange, is_gc_safe: bool },
    Relocatable { symbol: RelocationSymbol, addend: i64 },
}

#[derive(Clone, Debug)]
pub struct Value {
    pub(crate) index: u32,
    pub(crate) kind: Kind,
    pub(crate) ty: Type,
    pub origin: Origin,
    pub owner: Option<BlockId>,
    pub children: ChildList,
    pub data: ValueData,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Konst {
    I32(i32),
    I64(i64),
    F64(f64),
    F32(f32),
}

impl Konst {
    pub fn ty(self) -> Type {
        match self {
            Konst::I32(_) => Type::Int32,
            Konst::I64(_) => Type::Int64,
            Konst::F64(_) => Type::Double,
            Konst::F32(_) => Type::Float,
        }
    }
}

pub fn chill_div_i32(n: i32, d: i32) -> i32 {
    if d == 0 { 0 } else if d == -1 && n == i32::MIN { n } else { n / d }
}
pub fn chill_mod_i32(n: i32, d: i32) -> i32 {
    if d == 0 || (d == -1 && n == i32::MIN) { 0 } else { n % d }
}
pub fn chill_div_i64(n: i64, d: i64) -> i64 {
    if d == 0 { 0 } else if d == -1 && n == i64::MIN { n } else { n / d }
}
pub fn chill_mod_i64(n: i64, d: i64) -> i64 {
    if d == 0 || (d == -1 && n == i64::MIN) { 0 } else { n % d }
}
pub fn chill_udiv_u32(n: u32, d: u32) -> u32 {
    if d == 0 { 0 } else { n / d }
}
pub fn chill_umod_u32(n: u32, d: u32) -> u32 {
    if d == 0 { 0 } else { n % d }
}
pub fn chill_udiv_u64(n: u64, d: u64) -> u64 {
    if d == 0 { 0 } else { n / d }
}
pub fn chill_umod_u64(n: u64, d: u64) -> u64 {
    if d == 0 { 0 } else { n % d }
}

pub fn wasm_fmin_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return a + b;
    }
    if a == 0.0 && b == 0.0 {
        return if a.is_sign_negative() { a } else { b };
    }
    a.min(b)
}
pub fn wasm_fmax_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return a + b;
    }
    if a == 0.0 && b == 0.0 {
        return if a.is_sign_negative() { b } else { a };
    }
    a.max(b)
}
pub fn wasm_fmin_f32(a: f32, b: f32) -> f32 {
    wasm_fmin_f64(a as f64, b as f64) as f32
}
pub fn wasm_fmax_f32(a: f32, b: f32) -> f32 {
    wasm_fmax_f64(a as f64, b as f64) as f32
}

pub fn purify_nan_f64(v: f64) -> f64 {
    if v.is_nan() { f64::from_bits(0x7ff8_0000_0000_0000) } else { v }
}
pub fn purify_nan_f32(v: f32) -> f32 {
    if v.is_nan() { f32::from_bits(0x7fc0_0000) } else { v }
}

impl Value {
    pub(crate) fn new(kind: Kind, ty: Type, origin: Origin, children: &[ValueId], data: ValueData) -> Value {
        Value { index: u32::MAX, kind, ty, origin, owner: None, children: ChildList::from_slice(children), data }
    }

    pub fn id(&self) -> ValueId {
        ValueId(self.index)
    }
    pub fn index(&self) -> usize {
        self.index as usize
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }
    pub fn set_kind_unsafely(&mut self, kind: Kind) {
        self.kind = kind;
    }
    pub fn set_opcode_unsafely(&mut self, opcode: Opcode) {
        self.kind.set_opcode(opcode);
    }
    pub fn opcode(&self) -> Opcode {
        self.kind.opcode()
    }
    pub fn is_chill(&self) -> bool {
        self.kind.is_chill()
    }
    pub fn traps(&self) -> bool {
        self.kind.traps()
    }
    pub fn ty(&self) -> Type {
        self.ty
    }
    pub fn set_type(&mut self, ty: Type) {
        self.ty = ty;
    }
    pub fn num_children(&self) -> usize {
        self.children.len()
    }
    pub fn child(&self, index: usize) -> ValueId {
        self.children[index]
    }
    pub fn set_child(&mut self, index: usize, value: ValueId) {
        self.children[index] = value;
    }
    pub fn last_child(&self) -> ValueId {
        self.children[self.children.len() - 1]
    }

    pub fn is_constant(&self) -> bool {
        is_constant(self.opcode())
    }
    pub fn is_integer(&self) -> bool {
        self.ty.is_int()
    }
    pub fn is_fp(&self) -> bool {
        self.ty.is_float()
    }

    pub fn has_int32(&self) -> bool {
        matches!(self.data, ValueData::Const32(_)) && self.opcode() == Const32
    }
    pub fn as_int32(&self) -> i32 {
        match self.data {
            ValueData::Const32(v) => v,
            _ => panic!("not Const32"),
        }
    }
    pub fn is_int32(&self, value: i32) -> bool {
        self.has_int32() && self.as_int32() == value
    }
    pub fn has_int64(&self) -> bool {
        matches!(self.data, ValueData::Const64(_)) && self.opcode() == Const64
    }
    pub fn as_int64(&self) -> i64 {
        match self.data {
            ValueData::Const64(v) => v,
            _ => panic!("not Const64"),
        }
    }
    pub fn is_int64(&self, value: i64) -> bool {
        self.has_int64() && self.as_int64() == value
    }
    pub fn has_int(&self) -> bool {
        self.has_int32() || self.has_int64()
    }
    pub fn as_int(&self) -> i64 {
        if self.has_int32() { self.as_int32() as i64 } else { self.as_int64() }
    }
    pub fn is_int(&self, value: i64) -> bool {
        self.has_int() && self.as_int() == value
    }
    pub fn has_int_ptr(&self) -> bool {
        self.has_int64()
    }
    pub fn as_int_ptr(&self) -> i64 {
        self.as_int64()
    }
    pub fn is_int_ptr(&self, value: i64) -> bool {
        self.is_int64(value)
    }
    pub fn has_double(&self) -> bool {
        matches!(self.data, ValueData::ConstDouble(_)) && self.opcode() == ConstDouble
    }
    pub fn as_double(&self) -> f64 {
        match self.data {
            ValueData::ConstDouble(v) => v,
            _ => panic!("not ConstDouble"),
        }
    }
    pub fn is_equal_to_double(&self, value: f64) -> bool {
        self.has_double() && self.as_double() == value
    }
    pub fn has_float(&self) -> bool {
        matches!(self.data, ValueData::ConstFloat(_)) && self.opcode() == ConstFloat
    }
    pub fn as_float(&self) -> f32 {
        match self.data {
            ValueData::ConstFloat(v) => v,
            _ => panic!("not ConstFloat"),
        }
    }
    pub fn has_v128(&self) -> bool {
        matches!(self.data, ValueData::Const128(_)) && self.opcode() == Const128
    }
    pub fn as_v128(&self) -> u128 {
        match self.data {
            ValueData::Const128(v) => v,
            _ => panic!("not Const128"),
        }
    }
    pub fn has_number(&self) -> bool {
        self.has_int() || self.has_double() || self.has_float()
    }
    pub fn as_number_f64(&self) -> f64 {
        if self.has_int() {
            self.as_int() as f64
        } else if self.has_double() {
            self.as_double()
        } else {
            self.as_float() as f64
        }
    }
    pub fn is_negative_zero(&self) -> bool {
        if self.has_double() {
            let v = self.as_double();
            return v == 0.0 && v.is_sign_negative();
        }
        if self.has_float() {
            let v = self.as_float();
            return v == 0.0 && v.is_sign_negative();
        }
        false
    }
    pub fn is_rounded(&self) -> bool {
        match self.opcode() {
            Floor | Ceil | FTrunc | IToD | IToF => true,
            ConstDouble => {
                let v = self.as_double();
                v.is_finite() && v == v.ceil()
            }
            ConstFloat => {
                let v = self.as_float();
                v.is_finite() && v == v.ceil()
            }
            _ => false,
        }
    }
    pub fn as_tri_state(&self) -> TriState {
        match self.opcode() {
            Const32 => tri_state(self.as_int32() != 0),
            Const64 => tri_state(self.as_int64() != 0),
            ConstDouble => tri_state(self.as_double() != 0.0),
            ConstFloat => tri_state(self.as_float() != 0.0),
            _ => TriState::Indeterminate,
        }
    }
    pub fn is_like_zero(&self) -> bool {
        self.as_tri_state() == TriState::False
    }
    pub fn is_like_non_zero(&self) -> bool {
        self.as_tri_state() == TriState::True
    }
    pub fn as_konst(&self) -> Option<Konst> {
        match (self.opcode(), &self.data) {
            (Const32, ValueData::Const32(v)) => Some(Konst::I32(*v)),
            (Const64, ValueData::Const64(v)) => Some(Konst::I64(*v)),
            (ConstDouble, ValueData::ConstDouble(v)) => Some(Konst::F64(*v)),
            (ConstFloat, ValueData::ConstFloat(v)) => Some(Konst::F32(*v)),
            _ => None,
        }
    }

    pub fn is_free(&self) -> bool {
        matches!(self.opcode(), Const32 | Const64 | ConstDouble | ConstFloat | Identity | Opaque | Nop)
    }

    pub fn memory(&self) -> Option<&MemoryData> {
        match &self.data {
            ValueData::Memory(m) => Some(m),
            _ => None,
        }
    }
    pub fn memory_mut(&mut self) -> Option<&mut MemoryData> {
        match &mut self.data {
            ValueData::Memory(m) => Some(m),
            _ => None,
        }
    }
    pub fn stackmap(&self) -> Option<&StackmapData> {
        match &self.data {
            ValueData::Stackmap(s) => Some(s),
            _ => None,
        }
    }
    pub fn stackmap_mut(&mut self) -> Option<&mut StackmapData> {
        match &mut self.data {
            ValueData::Stackmap(s) => Some(s),
            _ => None,
        }
    }
    pub fn variable(&self) -> VariableId {
        match self.data {
            ValueData::Variable(v) => v,
            _ => panic!("not a variable value"),
        }
    }
    pub fn slot(&self) -> StackSlotId {
        match self.data {
            ValueData::SlotBase(s) => s,
            _ => panic!("not a SlotBase"),
        }
    }
    pub fn phi(&self) -> Option<ValueId> {
        match self.data {
            ValueData::Upsilon(p) => p,
            _ => panic!("not an Upsilon"),
        }
    }
    pub fn set_phi(&mut self, phi: ValueId) {
        match &mut self.data {
            ValueData::Upsilon(p) => *p = Some(phi),
            _ => panic!("not an Upsilon"),
        }
    }
    pub fn case_values(&self) -> &[i64] {
        match &self.data {
            ValueData::Switch(v) => v,
            _ => panic!("not a Switch"),
        }
    }
    pub fn case_values_mut(&mut self) -> &mut Vec<i64> {
        match &mut self.data {
            ValueData::Switch(v) => v,
            _ => panic!("not a Switch"),
        }
    }
    pub fn extract_index(&self) -> i32 {
        match self.data {
            ValueData::Extract(i) => i,
            _ => panic!("not an Extract"),
        }
    }
    pub fn argument_reg(&self) -> Reg {
        match self.data {
            ValueData::ArgumentReg(r) => r,
            _ => panic!("not an ArgumentReg"),
        }
    }
    pub fn relocation(&self) -> (RelocationSymbol, i64) {
        match self.data {
            ValueData::Relocatable { symbol, addend } => (symbol, addend),
            _ => panic!("not a Relocatable"),
        }
    }

    pub fn effects(&self) -> Effects {
        let mut result = Effects::none();
        match self.opcode() {
            Load8Z | Load8S | Load16Z | Load16S | Load => {
                let m = self.memory().unwrap();
                result.reads = HeapSet::from(m.range);
                if m.has_fence() {
                    result.writes = HeapSet::from(m.fence_range);
                    result.fence = true;
                }
                result.control_dependent = m.control_dependent;
                result.reads_mutability = m.reads_mutability;
            }
            Store8 | Store16 | Store => {
                let m = self.memory().unwrap();
                result.writes = HeapSet::from(m.range);
                if m.has_fence() {
                    result.reads = HeapSet::from(m.fence_range);
                    result.fence = true;
                }
                result.control_dependent = m.control_dependent;
            }
            MemoryMove => {
                if let ValueData::BulkMemory { read_range, write_range, .. } = &self.data {
                    result.reads = HeapSet::from(*read_range);
                    result.writes = HeapSet::from(*write_range);
                }
                result.control_dependent = true;
            }
            MemoryFill8 | MemoryFill16 | MemoryFill32 | MemoryFill64 | MemoryFill128 => {
                if let ValueData::BulkMemory { write_range, .. } = &self.data {
                    result.writes = HeapSet::from(*write_range);
                }
                result.control_dependent = true;
            }
            AtomicWeakCAS | AtomicStrongCAS | AtomicXchgAdd | AtomicXchgAnd | AtomicXchgOr | AtomicXchgSub | AtomicXchgXor | AtomicXchg => {
                let m = self.memory().unwrap();
                let both = m.range | m.fence_range;
                result.reads = HeapSet::from(both);
                result.writes = HeapSet::from(both);
                if m.has_fence() {
                    result.fence = true;
                }
                result.control_dependent = true;
            }
            Fence => {
                if let ValueData::Fence { read, write } = &self.data {
                    result.reads = HeapSet::from(*read);
                    result.writes = HeapSet::from(*write);
                }
                result.fence = true;
            }
            CCall => {
                if let ValueData::CCall(effects) = &self.data {
                    result = effects.clone();
                }
            }
            Patchpoint => {
                result = self.stackmap().and_then(|s| s.patchpoint.as_ref()).map(|p| p.effects.clone()).unwrap_or_else(Effects::for_call);
            }
            WasmBoundsCheck => {
                if let ValueData::WasmBoundsCheck { bounds: WasmBoundsType::Pinned(_), .. } = self.data {
                    result.reads_pinned = true;
                }
                result.exits_sideways = true;
                result.reads = HeapSet::top();
            }
            Div | UDiv | Mod | UMod => result.control_dependent = true,
            WasmAddress => result.reads_pinned = true,
            CheckAdd | CheckSub | CheckMul | Check => result = Effects::for_check(),
            Upsilon | Set => result.writes_local_state = true,
            Phi | Get => result.reads_local_state = true,
            Jump | Branch | Switch | Return | Oops | EntrySwitch => result.terminal = true,
            _ => {}
        }
        if self.kind.has_traps() && self.traps() {
            result.exits_sideways = true;
            result.reads = HeapSet::top();
        }
        result
    }

    pub fn key(&self) -> Option<ValueKey> {
        let c = |i: usize| self.children[i].0 as u64;
        let k = |data: [u64; 3]| Some(ValueKey { kind: self.kind, ty: self.ty, data });
        match self.opcode() {
            FramePointer => k([0, 0, 0]),
            Identity | Opaque | Abs | Ceil | Floor | FTrunc | Sqrt | SExt8 | SExt16 | SExt8To64 | SExt16To64 | SExt32 | ZExt32 | Clz | PopCount
            | Trunc | IToD | IToF | FloatToDouble | DoubleToFloat | Check | BitwiseCast | Neg | PurifyNaN | Depend => k([c(0), 0, 0]),
            Add | Sub | Mul | MulHigh | UMulHigh | Div | UDiv | Mod | UMod | FMax | FMin | BitAnd | BitOr | BitXor | Shl | SShr | ZShr | RotR
            | RotL | Equal | NotEqual | LessThan | LessEqual | GreaterThan | GreaterEqual | Above | Below | AboveEqual | BelowEqual
            | EqualOrUnordered | CheckAdd | CheckSub | CheckMul => k([c(0), c(1), 0]),
            Select => k([c(0), c(1), c(2)]),
            Const32 => k([self.as_int32() as i64 as u64, 0, 0]),
            Const64 => k([self.as_int64() as u64, 0, 0]),
            Const128 => {
                let v = self.as_v128();
                k([v as u64, (v >> 64) as u64, 0])
            }
            ConstDouble => k([self.as_double().to_bits(), 0, 0]),
            ConstFloat => k([self.as_float().to_bits() as u64, 0, 0]),
            BottomTuple => k([0, 0, 0]),
            ArgumentReg => k([self.argument_reg().index() as u64, 0, 0]),
            SlotBase => k([self.slot().0 as u64, 0, 0]),
            Relocatable => {
                let (symbol, addend) = self.relocation();
                k([symbol.index as u64 | ((symbol.space as u64) << 32), addend as u64, 0])
            }
            Extract => k([c(0), self.extract_index() as u32 as u64, 0]),
            _ => None,
        }
    }

    pub fn type_for(kind: Kind, first_child: Option<Type>, second_child: Option<Type>) -> Type {
        let first = || first_child.expect("typeFor needs a child");
        match kind.opcode() {
            Identity | Opaque | Add | Sub | Mul | MulHigh | UMulHigh | Div | UDiv | Mod | UMod | FMax | FMin | Neg | PurifyNaN | BitAnd | BitOr
            | BitXor | Shl | SShr | ZShr | RotR | RotL | Clz | PopCount | Abs | Ceil | Floor | FTrunc | Sqrt | CheckAdd | CheckSub | CheckMul
            | Depend => first(),
            FramePointer | Relocatable => pointer_type(),
            SExt8 | SExt16 | Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual
            | EqualOrUnordered => Type::Int32,
            Trunc => {
                if first() == Type::Int64 { Type::Int32 } else { Type::Float }
            }
            SExt8To64 | SExt16To64 | SExt32 | ZExt32 => Type::Int64,
            FloatToDouble | IToD => Type::Double,
            DoubleToFloat | IToF => Type::Float,
            BitwiseCast => match first() {
                Type::Int64 => Type::Double,
                Type::Double => Type::Int64,
                Type::Int32 => Type::Float,
                Type::Float => Type::Int32,
                _ => Type::Void,
            },
            Nop | Jump | Branch | Return | Oops | EntrySwitch | WasmBoundsCheck | Check => Type::Void,
            Select => second_child.expect("Select needs children"),
            op => panic!("typeFor: bad opcode {}", op),
        }
    }

    pub fn num_children_is_valid(kind: Kind, num: usize) -> bool {
        match kind.opcode() {
            FramePointer | Nop | Phi | Jump | Oops | EntrySwitch => num == 0,
            Return => num <= 1,
            Identity | Opaque | Neg | PurifyNaN | Clz | PopCount | Abs | Ceil | Floor | FTrunc | Sqrt | SExt8 | SExt16 | Trunc | SExt8To64
            | SExt16To64 | SExt32 | ZExt32 | FloatToDouble | IToD | DoubleToFloat | IToF | BitwiseCast | Branch | Depend => num == 1,
            Add | Sub | Mul | MulHigh | UMulHigh | Div | UDiv | Mod | UMod | FMin | FMax | BitAnd | BitOr | BitXor | Shl | SShr | ZShr | RotR
            | RotL | Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual
            | EqualOrUnordered => num == 2,
            Select | MemoryMove | MemoryFill8 | MemoryFill16 | MemoryFill32 | MemoryFill64 | MemoryFill128 => num == 3,
            _ => true,
        }
    }
}

pub fn const_add(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(x.wrapping_add(y)),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(x.wrapping_add(y)),
        (Konst::F64(x), Konst::F64(y)) => Konst::F64(x + y),
        (Konst::F32(x), Konst::F32(y)) => Konst::F32(x + y),
        _ => return None,
    })
}
pub fn const_add_i32(a: &Value, other: i32) -> Option<Konst> {
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::I32(x.wrapping_add(other)),
        Konst::I64(x) => Konst::I64(x.wrapping_add(other as i64)),
        Konst::F64(x) => Konst::F64(x + other as f64),
        Konst::F32(x) => Konst::F32(x + other as f32),
    })
}
pub fn const_sub(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(x.wrapping_sub(y)),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(x.wrapping_sub(y)),
        (Konst::F64(x), Konst::F64(y)) => Konst::F64(x - y),
        (Konst::F32(x), Konst::F32(y)) => Konst::F32(x - y),
        _ => return None,
    })
}
pub fn const_mul(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(x.wrapping_mul(y)),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(x.wrapping_mul(y)),
        (Konst::F64(x), Konst::F64(y)) => Konst::F64(x * y),
        (Konst::F32(x), Konst::F32(y)) => Konst::F32(x * y),
        _ => return None,
    })
}
pub fn const_mul_high(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(((x as i64 * y as i64) >> 32) as i32),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(((x as i128 * y as i128) >> 64) as i64),
        _ => return None,
    })
}
pub fn const_umul_high(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(((x as u32 as u64 * y as u32 as u64) >> 32) as i32),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(((x as u64 as u128 * y as u64 as u128) >> 64) as i64),
        _ => return None,
    })
}
pub fn const_check_add(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(x.checked_add(y)?),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(x.checked_add(y)?),
        _ => return None,
    })
}
pub fn const_check_sub(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(x.checked_sub(y)?),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(x.checked_sub(y)?),
        _ => return None,
    })
}
pub fn const_check_mul(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(x.checked_mul(y)?),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(x.checked_mul(y)?),
        _ => return None,
    })
}
pub fn const_check_neg(a: &Value) -> Option<Konst> {
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::I32(x.checked_neg()?),
        Konst::I64(x) => Konst::I64(x.checked_neg()?),
        _ => return None,
    })
}
pub fn const_neg(a: &Value) -> Option<Konst> {
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::I32(x.wrapping_neg()),
        Konst::I64(x) => Konst::I64(x.wrapping_neg()),
        Konst::F64(x) => Konst::F64(-x),
        Konst::F32(x) => Konst::F32(-x),
    })
}
pub fn const_div(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(chill_div_i32(x, y)),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(chill_div_i64(x, y)),
        (Konst::F64(x), Konst::F64(y)) => Konst::F64(x / y),
        (Konst::F32(x), Konst::F32(y)) => Konst::F32(x / y),
        _ => return None,
    })
}
pub fn const_udiv(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(chill_udiv_u32(x as u32, y as u32) as i32),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(chill_udiv_u64(x as u64, y as u64) as i64),
        _ => return None,
    })
}
pub fn const_mod(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(chill_mod_i32(x, y)),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(chill_mod_i64(x, y)),
        (Konst::F64(x), Konst::F64(y)) => Konst::F64(x % y),
        (Konst::F32(x), Konst::F32(y)) => Konst::F32(x % y),
        _ => return None,
    })
}
pub fn const_umod(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(chill_umod_u32(x as u32, y as u32) as i32),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(chill_umod_u64(x as u64, y as u64) as i64),
        _ => return None,
    })
}
pub fn const_fmin(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::F64(x), Konst::F64(y)) => Konst::F64(wasm_fmin_f64(x, y)),
        (Konst::F32(x), Konst::F32(y)) => Konst::F32(wasm_fmin_f32(x, y)),
        _ => return None,
    })
}
pub fn const_fmax(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::F64(x), Konst::F64(y)) => Konst::F64(wasm_fmax_f64(x, y)),
        (Konst::F32(x), Konst::F32(y)) => Konst::F32(wasm_fmax_f32(x, y)),
        _ => return None,
    })
}
pub fn const_bit_and(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(x & y),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(x & y),
        (Konst::F64(x), Konst::F64(y)) => Konst::F64(f64::from_bits(x.to_bits() & y.to_bits())),
        (Konst::F32(x), Konst::F32(y)) => Konst::F32(f32::from_bits(x.to_bits() & y.to_bits())),
        _ => return None,
    })
}
pub fn const_bit_or(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(x | y),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(x | y),
        (Konst::F64(x), Konst::F64(y)) => Konst::F64(f64::from_bits(x.to_bits() | y.to_bits())),
        (Konst::F32(x), Konst::F32(y)) => Konst::F32(f32::from_bits(x.to_bits() | y.to_bits())),
        _ => return None,
    })
}
pub fn const_bit_xor(a: &Value, b: &Value) -> Option<Konst> {
    Some(match (a.as_konst()?, b.as_konst()?) {
        (Konst::I32(x), Konst::I32(y)) => Konst::I32(x ^ y),
        (Konst::I64(x), Konst::I64(y)) => Konst::I64(x ^ y),
        (Konst::F64(x), Konst::F64(y)) => Konst::F64(f64::from_bits(x.to_bits() ^ y.to_bits())),
        (Konst::F32(x), Konst::F32(y)) => Konst::F32(f32::from_bits(x.to_bits() ^ y.to_bits())),
        _ => return None,
    })
}
fn shift_amount(b: &Value) -> Option<u32> {
    if b.has_int32() { Some(b.as_int32() as u32) } else { None }
}
pub fn const_shl(a: &Value, b: &Value) -> Option<Konst> {
    let s = shift_amount(b)?;
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::I32(x.wrapping_shl(s & 31)),
        Konst::I64(x) => Konst::I64(x.wrapping_shl(s & 63)),
        _ => return None,
    })
}
pub fn const_sshr(a: &Value, b: &Value) -> Option<Konst> {
    let s = shift_amount(b)?;
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::I32(x >> (s & 31)),
        Konst::I64(x) => Konst::I64(x >> (s & 63)),
        _ => return None,
    })
}
pub fn const_zshr(a: &Value, b: &Value) -> Option<Konst> {
    let s = shift_amount(b)?;
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::I32(((x as u32) >> (s & 31)) as i32),
        Konst::I64(x) => Konst::I64(((x as u64) >> (s & 63)) as i64),
        _ => return None,
    })
}
pub fn const_rotr(a: &Value, b: &Value) -> Option<Konst> {
    let s = shift_amount(b)?;
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::I32((x as u32).rotate_right(s & 31) as i32),
        Konst::I64(x) => Konst::I64((x as u64).rotate_right(s & 63) as i64),
        _ => return None,
    })
}
pub fn const_rotl(a: &Value, b: &Value) -> Option<Konst> {
    let s = shift_amount(b)?;
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::I32((x as u32).rotate_left(s & 31) as i32),
        Konst::I64(x) => Konst::I64((x as u64).rotate_left(s & 63) as i64),
        _ => return None,
    })
}
pub fn const_bitwise_cast(a: &Value) -> Option<Konst> {
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::F32(f32::from_bits(x as u32)),
        Konst::I64(x) => Konst::F64(f64::from_bits(x as u64)),
        Konst::F64(x) => Konst::I64(x.to_bits() as i64),
        Konst::F32(x) => Konst::I32(x.to_bits() as i32),
    })
}
pub fn const_itod(a: &Value) -> Option<Konst> {
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::F64(x as f64),
        Konst::I64(x) => Konst::F64(x as f64),
        _ => return None,
    })
}
pub fn const_itof(a: &Value) -> Option<Konst> {
    Some(match a.as_konst()? {
        Konst::I32(x) => Konst::F32(x as f32),
        Konst::I64(x) => Konst::F32(x as f32),
        _ => return None,
    })
}
pub fn const_double_to_float(a: &Value) -> Option<Konst> {
    match a.as_konst()? {
        Konst::F64(x) => Some(Konst::F32(x as f32)),
        _ => None,
    }
}
pub fn const_float_to_double(a: &Value) -> Option<Konst> {
    match a.as_konst()? {
        Konst::F32(x) => Some(Konst::F64(x as f64)),
        _ => None,
    }
}
fn float_unary(a: &Value, f64op: fn(f64) -> f64, f32op: fn(f32) -> f32) -> Option<Konst> {
    match a.as_konst()? {
        Konst::F64(x) => Some(Konst::F64(f64op(x))),
        Konst::F32(x) => Some(Konst::F32(f32op(x))),
        _ => None,
    }
}
pub fn const_abs(a: &Value) -> Option<Konst> {
    float_unary(a, f64::abs, f32::abs)
}
pub fn const_ceil(a: &Value) -> Option<Konst> {
    float_unary(a, f64::ceil, f32::ceil)
}
pub fn const_floor(a: &Value) -> Option<Konst> {
    float_unary(a, f64::floor, f32::floor)
}
pub fn const_ftrunc(a: &Value) -> Option<Konst> {
    float_unary(a, f64::trunc, f32::trunc)
}
pub fn const_sqrt(a: &Value) -> Option<Konst> {
    float_unary(a, f64::sqrt, f32::sqrt)
}
pub fn const_purify_nan(a: &Value) -> Option<Konst> {
    float_unary(a, purify_nan_f64, purify_nan_f32)
}

fn compare(a: &Value, b: &Value, int_op: fn(i64, i64) -> bool, f_op: fn(f64, f64) -> bool) -> TriState {
    match (a.as_konst(), b.as_konst()) {
        (Some(Konst::I32(x)), Some(Konst::I32(y))) => tri_state(int_op(x as i64, y as i64)),
        (Some(Konst::I64(x)), Some(Konst::I64(y))) => tri_state(int_op(x, y)),
        (Some(Konst::F64(x)), Some(Konst::F64(y))) => tri_state(f_op(x, y)),
        (Some(Konst::F32(x)), Some(Konst::F32(y))) => tri_state(f_op(x as f64, y as f64)),
        _ => TriState::Indeterminate,
    }
}
fn ucompare(a: &Value, b: &Value, op: fn(u64, u64) -> bool) -> TriState {
    match (a.as_konst(), b.as_konst()) {
        (Some(Konst::I32(x)), Some(Konst::I32(y))) => tri_state(op(x as u32 as u64, y as u32 as u64)),
        (Some(Konst::I64(x)), Some(Konst::I64(y))) => tri_state(op(x as u64, y as u64)),
        _ => TriState::Indeterminate,
    }
}
pub fn const_equal(a: &Value, b: &Value) -> TriState {
    compare(a, b, |x, y| x == y, |x, y| x == y)
}
pub fn const_not_equal(a: &Value, b: &Value) -> TriState {
    compare(a, b, |x, y| x != y, |x, y| x != y)
}
pub fn const_less_than(a: &Value, b: &Value) -> TriState {
    compare(a, b, |x, y| x < y, |x, y| x < y)
}
pub fn const_greater_than(a: &Value, b: &Value) -> TriState {
    compare(a, b, |x, y| x > y, |x, y| x > y)
}
pub fn const_less_equal(a: &Value, b: &Value) -> TriState {
    compare(a, b, |x, y| x <= y, |x, y| x <= y)
}
pub fn const_greater_equal(a: &Value, b: &Value) -> TriState {
    compare(a, b, |x, y| x >= y, |x, y| x >= y)
}
pub fn const_above(a: &Value, b: &Value) -> TriState {
    ucompare(a, b, |x, y| x > y)
}
pub fn const_below(a: &Value, b: &Value) -> TriState {
    ucompare(a, b, |x, y| x < y)
}
pub fn const_above_equal(a: &Value, b: &Value) -> TriState {
    ucompare(a, b, |x, y| x >= y)
}
pub fn const_below_equal(a: &Value, b: &Value) -> TriState {
    ucompare(a, b, |x, y| x <= y)
}
pub fn const_equal_or_unordered(a: &Value, b: &Value) -> TriState {
    match (a.as_konst(), b.as_konst()) {
        (Some(Konst::F64(x)), Some(Konst::F64(y))) => tri_state(x.is_nan() || y.is_nan() || x == y),
        (Some(Konst::F32(x)), Some(Konst::F32(y))) => tri_state(x.is_nan() || y.is_nan() || x == y),
        _ => TriState::Indeterminate,
    }
}

pub fn const_compare(opcode: Opcode, a: &Value, b: &Value) -> TriState {
    match opcode {
        Equal => const_equal(a, b),
        NotEqual => const_not_equal(a, b),
        LessThan => const_less_than(a, b),
        GreaterThan => const_greater_than(a, b),
        LessEqual => const_less_equal(a, b),
        GreaterEqual => const_greater_equal(a, b),
        Above => const_above(a, b),
        Below => const_below(a, b),
        AboveEqual => const_above_equal(a, b),
        BelowEqual => const_below_equal(a, b),
        EqualOrUnordered => const_equal_or_unordered(a, b),
        _ => TriState::Indeterminate,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ValueKey {
    pub kind: Kind,
    pub ty: Type,
    pub data: [u64; 3],
}

impl ValueKey {
    pub fn constant(ty: Type, bits: u64) -> ValueKey {
        ValueKey { kind: Kind::new(opcode_for_constant(ty)), ty, data: [bits, 0, 0] }
    }
    pub fn opcode(&self) -> Opcode {
        self.kind.opcode()
    }
    pub fn is_constant(&self) -> bool {
        is_constant(self.opcode())
    }
    pub fn value(&self) -> i64 {
        self.data[0] as i64
    }
    pub fn child(&self, index: usize) -> ValueId {
        ValueId(self.data[index] as u32)
    }
}
