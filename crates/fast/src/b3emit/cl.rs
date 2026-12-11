use overture_b3::block::{FrequencyClass, FrequentedBlock};
use overture_b3::relocatable::RelocationSymbol;
use overture_b3::{BlockId, Effects, Origin, Procedure, Reg, StackSlotId, Type as BType, ValueId, VariableId};
use std::sync::{Arc, Mutex};

pub const SYM_SPACE: u32 = 3;

#[derive(Default)]
pub struct Syms {
    pub names: Vec<String>,
    pub insts: usize,
    pub pcs: Vec<(overture_air::masm::Label, u32)>,
    pub jit: bool,
}

impl Syms {
    pub fn intern(&mut self, name: &str) -> u32 {
        if let Some(i) = self.names.iter().position(|n| n == name) {
            return i as u32;
        }
        self.names.push(name.to_string());
        self.names.len() as u32 - 1
    }
}

pub mod entity {
    pub trait EntityRef: Copy {
        fn new(i: usize) -> Self;
        fn index(self) -> usize;
    }
}

pub mod isa {
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum CallConv {
        SystemV,
        WindowsFastcall,
    }

    impl CallConv {
        pub fn host() -> CallConv {
            if cfg!(windows) {
                CallConv::WindowsFastcall
            } else {
                CallConv::SystemV
            }
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct TargetFrontendConfig {
        pub default_call_conv: CallConv,
    }

    impl TargetFrontendConfig {
        pub fn host() -> Self {
            TargetFrontendConfig { default_call_conv: CallConv::host() }
        }
    }
}

pub mod ir {
    use super::entity::EntityRef;
    use super::isa::CallConv;

    macro_rules! entity {
        ($n:ident) => {
            #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
            pub struct $n(pub(crate) u32);
            impl EntityRef for $n {
                fn new(i: usize) -> Self {
                    $n(i as u32)
                }
                fn index(self) -> usize {
                    self.0 as usize
                }
            }
            impl $n {
                pub fn from_u32(x: u32) -> Self {
                    $n(x)
                }
                pub fn as_u32(self) -> u32 {
                    self.0
                }
            }
        };
    }

    entity!(Value);
    entity!(Block);
    entity!(Inst);
    entity!(StackSlot);
    entity!(FuncRef);
    entity!(GlobalValue);
    entity!(SigRef);
    entity!(JumpTable);

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct BlockCall {
        pub block: Block,
    }
    impl BlockCall {
        pub fn new(block: Block) -> Self {
            BlockCall { block }
        }
    }

    #[derive(Clone, Debug)]
    pub struct JumpTableData {
        pub default: BlockCall,
        pub table: Vec<BlockCall>,
    }
    impl JumpTableData {
        pub fn new(default: BlockCall, table: &[BlockCall]) -> Self {
            JumpTableData { default, table: table.to_vec() }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
    pub enum Type {
        I8,
        I16,
        I32,
        I64,
        F32,
        F64,
    }

    impl Type {
        pub fn bits(self) -> u32 {
            match self {
                Type::I8 => 8,
                Type::I16 => 16,
                Type::I32 | Type::F32 => 32,
                Type::I64 | Type::F64 => 64,
            }
        }
        pub fn bytes(self) -> u32 {
            self.bits() / 8
        }
        pub fn is_int(self) -> bool {
            matches!(self, Type::I8 | Type::I16 | Type::I32 | Type::I64)
        }
        pub fn is_float(self) -> bool {
            !self.is_int()
        }
        pub fn narrow(self) -> bool {
            matches!(self, Type::I8 | Type::I16)
        }
        pub fn mask(self) -> i64 {
            match self {
                Type::I8 => 0xff,
                Type::I16 => 0xffff,
                Type::I32 | Type::F32 => 0xffff_ffff,
                _ => -1,
            }
        }
    }

    pub mod types {
        pub use super::Type;
        pub const I8: Type = Type::I8;
        pub const I16: Type = Type::I16;
        pub const I32: Type = Type::I32;
        pub const I64: Type = Type::I64;
        pub const F32: Type = Type::F32;
        pub const F64: Type = Type::F64;
    }

    pub mod condcodes {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum IntCC {
            Equal,
            NotEqual,
            SignedLessThan,
            SignedGreaterThanOrEqual,
            SignedGreaterThan,
            SignedLessThanOrEqual,
            UnsignedLessThan,
            UnsignedGreaterThanOrEqual,
            UnsignedGreaterThan,
            UnsignedLessThanOrEqual,
        }

        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum FloatCC {
            Ordered,
            Unordered,
            Equal,
            NotEqual,
            OrderedNotEqual,
            UnorderedOrEqual,
            LessThan,
            LessThanOrEqual,
            GreaterThan,
            GreaterThanOrEqual,
            UnorderedOrLessThan,
            UnorderedOrLessThanOrEqual,
            UnorderedOrGreaterThan,
            UnorderedOrGreaterThanOrEqual,
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Imm64(i64);
    impl Imm64 {
        pub fn bits(self) -> i64 {
            self.0
        }
    }
    impl From<i64> for Imm64 {
        fn from(x: i64) -> Self {
            Imm64(x)
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Ieee64(u64);
    impl Ieee64 {
        pub fn bits(self) -> u64 {
            self.0
        }
        pub fn with_bits(b: u64) -> Self {
            Ieee64(b)
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Ieee32(u32);
    impl Ieee32 {
        pub fn bits(self) -> u32 {
            self.0
        }
        pub fn with_bits(b: u32) -> Self {
            Ieee32(b)
        }
    }
    impl From<f32> for Ieee32 {
        fn from(x: f32) -> Self {
            Ieee32(x.to_bits())
        }
    }

    pub type AliasRegion = u8;
    impl From<f64> for Ieee64 {
        fn from(x: f64) -> Self {
            Ieee64(x.to_bits())
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Offset32(pub i32);
    impl From<i32> for Offset32 {
        fn from(x: i32) -> Self {
            Offset32(x)
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub struct MemFlagsData {
        pub readonly: bool,
        pub can_move: bool,
        pub heap: Option<(u64, u64)>,
    }
    pub type MemFlags = MemFlagsData;
    impl MemFlagsData {
        pub const fn new() -> Self {
            MemFlagsData { readonly: false, can_move: false, heap: None }
        }
        pub const fn with_heap(mut self, begin: u64, end: u64) -> Self {
            self.heap = Some((begin, end));
            self
        }
        pub fn range(&self) -> overture_b3::HeapRange {
            match self.heap {
                Some((b, e)) => overture_b3::HeapRange::new(b, e),
                None => overture_b3::HeapRange::top(),
            }
        }
        pub const fn trusted() -> Self {
            MemFlagsData::new()
        }
        pub const fn with_readonly(mut self, v: bool) -> Self {
            self.readonly = v;
            self
        }
        pub const fn with_can_move(mut self, v: bool) -> Self {
            self.can_move = v;
            self
        }
        pub const fn with_notrap(self) -> Self {
            self
        }
        pub const fn with_aligned(self, _v: bool) -> Self {
            self
        }
        pub const fn with_alias_region(mut self, r: Option<AliasRegion>) -> Self {
            if let Some(r) = r {
                self.heap = Some((r as u64 + 1 << 40, (r as u64 + 2) << 40));
            }
            self
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct TrapCode(pub u8);
    impl TrapCode {
        pub const fn unwrap_user(x: u8) -> TrapCode {
            TrapCode(x)
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum StackSlotKind {
        ExplicitSlot,
    }

    #[derive(Clone, Copy, Debug)]
    pub struct StackSlotData {
        pub size: u32,
        pub align_shift: u8,
    }
    impl StackSlotData {
        pub fn new(_kind: StackSlotKind, size: u32, align_shift: u8) -> Self {
            StackSlotData { size, align_shift }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct AbiParam {
        pub value_type: Type,
    }
    impl AbiParam {
        pub fn new(value_type: Type) -> Self {
            AbiParam { value_type }
        }
    }

    #[derive(Clone, PartialEq, Eq, Debug)]
    pub struct Signature {
        pub params: Vec<AbiParam>,
        pub returns: Vec<AbiParam>,
        pub call_conv: CallConv,
    }
    impl Signature {
        pub fn new(call_conv: CallConv) -> Self {
            Signature { params: Vec::new(), returns: Vec::new(), call_conv }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum BlockArg {
        Value(Value),
    }
    impl From<Value> for BlockArg {
        fn from(v: Value) -> Self {
            BlockArg::Value(v)
        }
    }
    impl BlockArg {
        pub fn value(self) -> Value {
            match self {
                BlockArg::Value(v) => v,
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct SourceLoc(pub u32);
    impl SourceLoc {
        pub fn new(x: u32) -> Self {
            SourceLoc(x)
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Opcode {
        Call,
        CallIndirect,
        Return,
        Other,
    }
    impl Opcode {
        pub fn is_call(self) -> bool {
            matches!(self, Opcode::Call | Opcode::CallIndirect)
        }
        pub fn is_return(self) -> bool {
            self == Opcode::Return
        }
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    pub enum InstructionData {
        UnaryImm { imm: Imm64 },
        UnaryIeee64 { imm: Ieee64 },
        Call { func_ref: FuncRef },
        CallIndirect { sig_ref: SigRef },
        Return,
        Other,
    }
    impl InstructionData {
        pub fn opcode(&self) -> Opcode {
            match self {
                InstructionData::Call { .. } => Opcode::Call,
                InstructionData::CallIndirect { .. } => Opcode::CallIndirect,
                InstructionData::Return => Opcode::Return,
                _ => Opcode::Other,
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum ValueDef {
        Result(Inst, usize),
        Param(Block, usize),
    }

    pub struct Insts(pub(crate) Vec<InstructionData>);
    impl std::ops::Index<Inst> for Insts {
        type Output = InstructionData;
        fn index(&self, i: Inst) -> &InstructionData {
            &self.0[i.0 as usize]
        }
    }

    #[derive(Clone, Copy)]
    pub(crate) struct ValInfo {
        pub id: overture_b3::ValueId,
        pub ty: Type,
        pub def: ValueDef,
    }

    pub struct DataFlowGraph {
        pub(crate) vals: Vec<ValInfo>,
        pub insts: Insts,
        pub(crate) results: Vec<Vec<Value>>,
    }
    impl DataFlowGraph {
        pub fn value_type(&self, v: Value) -> Type {
            self.vals[v.0 as usize].ty
        }
        pub fn value_def(&self, v: Value) -> ValueDef {
            self.vals[v.0 as usize].def
        }
        pub fn num_insts(&self) -> usize {
            self.insts.0.len()
        }
        pub fn inst_results(&self, i: Inst) -> &[Value] {
            &self.results[i.0 as usize]
        }
    }

    pub struct Layout {
        pub(crate) inserted: Vec<bool>,
    }
    impl Layout {
        pub fn is_block_inserted(&self, b: Block) -> bool {
            self.inserted.get(b.0 as usize).copied().unwrap_or(false)
        }
    }

    pub struct Function {
        pub dfg: DataFlowGraph,
        pub layout: Layout,
        pub signature: Signature,
    }

    pub trait InstBuilder<'b>: Sized {
        fn fb(&mut self) -> &mut super::frontend::FunctionBuilder<'b>;

        fn iconst(mut self, ty: Type, imm: impl Into<Imm64>) -> Value {
            self.fb().iconst(ty, imm.into().bits())
        }
        fn f64const(mut self, x: impl Into<Ieee64>) -> Value {
            self.fb().f64const(x.into())
        }
        fn f32const(mut self, x: impl Into<Ieee32>) -> Value {
            self.fb().f32const(f32::from_bits(x.into().bits()))
        }
        fn iadd(mut self, a: Value, b: Value) -> Value {
            self.fb().ibin(overture_b3::Opcode::Add, a, b)
        }
        fn isub(mut self, a: Value, b: Value) -> Value {
            self.fb().ibin(overture_b3::Opcode::Sub, a, b)
        }
        fn imul(mut self, a: Value, b: Value) -> Value {
            self.fb().ibin(overture_b3::Opcode::Mul, a, b)
        }
        fn band(mut self, a: Value, b: Value) -> Value {
            self.fb().ibin(overture_b3::Opcode::BitAnd, a, b)
        }
        fn bor(mut self, a: Value, b: Value) -> Value {
            self.fb().ibin(overture_b3::Opcode::BitOr, a, b)
        }
        fn bxor(mut self, a: Value, b: Value) -> Value {
            self.fb().ibin(overture_b3::Opcode::BitXor, a, b)
        }
        fn srem(mut self, a: Value, b: Value) -> Value {
            self.fb().ibin(overture_b3::Opcode::Mod, a, b)
        }
        fn sdiv(mut self, a: Value, b: Value) -> Value {
            self.fb().ibin(overture_b3::Opcode::Div, a, b)
        }
        fn udiv(mut self, a: Value, b: Value) -> Value {
            self.fb().ibin(overture_b3::Opcode::UDiv, a, b)
        }
        fn urem(mut self, a: Value, b: Value) -> Value {
            self.fb().ibin(overture_b3::Opcode::UMod, a, b)
        }
        fn ishl(mut self, a: Value, b: Value) -> Value {
            self.fb().shift(overture_b3::Opcode::Shl, a, b)
        }
        fn ushr(mut self, a: Value, b: Value) -> Value {
            self.fb().shift(overture_b3::Opcode::ZShr, a, b)
        }
        fn sshr(mut self, a: Value, b: Value) -> Value {
            self.fb().shift(overture_b3::Opcode::SShr, a, b)
        }
        fn umin(mut self, a: Value, b: Value) -> Value {
            self.fb().umin(a, b)
        }
        fn iadd_imm(mut self, a: Value, imm: impl Into<Imm64>) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::Add, a, imm.into().bits())
        }
        fn iadd_imm_s(mut self, a: Value, imm: i64) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::Add, a, imm)
        }
        fn imul_imm(mut self, a: Value, imm: impl Into<Imm64>) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::Mul, a, imm.into().bits())
        }
        fn imul_imm_s(mut self, a: Value, imm: i64) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::Mul, a, imm)
        }
        fn band_imm(mut self, a: Value, imm: impl Into<Imm64>) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::BitAnd, a, imm.into().bits())
        }
        fn band_imm_s(mut self, a: Value, imm: i64) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::BitAnd, a, imm)
        }
        fn bor_imm(mut self, a: Value, imm: impl Into<Imm64>) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::BitOr, a, imm.into().bits())
        }
        fn bor_imm_s(mut self, a: Value, imm: i64) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::BitOr, a, imm)
        }
        fn bxor_imm(mut self, a: Value, imm: impl Into<Imm64>) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::BitXor, a, imm.into().bits())
        }
        fn bxor_imm_u(mut self, a: Value, imm: u64) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::BitXor, a, imm as i64)
        }
        fn ishl_imm(mut self, a: Value, imm: impl Into<Imm64>) -> Value {
            self.fb().shift_imm(overture_b3::Opcode::Shl, a, imm.into().bits())
        }
        fn ishl_imm_u(mut self, a: Value, imm: u64) -> Value {
            self.fb().shift_imm(overture_b3::Opcode::Shl, a, imm as i64)
        }
        fn ushr_imm(mut self, a: Value, imm: impl Into<Imm64>) -> Value {
            self.fb().shift_imm(overture_b3::Opcode::ZShr, a, imm.into().bits())
        }
        fn ushr_imm_s(mut self, a: Value, imm: i64) -> Value {
            self.fb().shift_imm(overture_b3::Opcode::ZShr, a, imm)
        }
        fn sshr_imm(mut self, a: Value, imm: impl Into<Imm64>) -> Value {
            self.fb().shift_imm(overture_b3::Opcode::SShr, a, imm.into().bits())
        }
        fn rotl_imm(mut self, a: Value, imm: impl Into<Imm64>) -> Value {
            self.fb().shift_imm(overture_b3::Opcode::RotL, a, imm.into().bits())
        }
        fn icmp(mut self, cc: condcodes::IntCC, a: Value, b: Value) -> Value {
            self.fb().icmp(cc, a, b)
        }
        fn icmp_imm(mut self, cc: condcodes::IntCC, a: Value, imm: impl Into<Imm64>) -> Value {
            self.fb().icmp_imm(cc, a, imm.into().bits())
        }
        fn icmp_imm_s(mut self, cc: condcodes::IntCC, a: Value, imm: i64) -> Value {
            self.fb().icmp_imm(cc, a, imm)
        }
        fn fcmp(mut self, cc: condcodes::FloatCC, a: Value, b: Value) -> Value {
            self.fb().fcmp(cc, a, b)
        }
        fn uextend(mut self, ty: Type, x: Value) -> Value {
            self.fb().uextend(ty, x)
        }
        fn sextend(mut self, ty: Type, x: Value) -> Value {
            self.fb().sextend(ty, x)
        }
        fn ireduce(mut self, ty: Type, x: Value) -> Value {
            self.fb().ireduce(ty, x)
        }
        fn bitcast(mut self, ty: Type, _flags: MemFlagsData, x: Value) -> Value {
            self.fb().bitcast(ty, x)
        }
        fn fcvt_from_sint(mut self, ty: Type, x: Value) -> Value {
            self.fb().fcvt_from_sint(ty, x)
        }
        fn fcvt_from_uint(mut self, ty: Type, x: Value) -> Value {
            self.fb().fcvt_from_uint(ty, x)
        }
        fn fcvt_to_sint_sat(mut self, ty: Type, x: Value) -> Value {
            self.fb().fcvt_to_sint_sat(ty, x)
        }
        fn fpromote(mut self, _ty: Type, x: Value) -> Value {
            self.fb().unary(overture_b3::Opcode::FloatToDouble, Type::F64, x)
        }
        fn fdemote(mut self, _ty: Type, x: Value) -> Value {
            self.fb().unary(overture_b3::Opcode::DoubleToFloat, Type::F32, x)
        }
        fn fadd(mut self, a: Value, b: Value) -> Value {
            self.fb().fbin(overture_b3::Opcode::Add, a, b)
        }
        fn fsub(mut self, a: Value, b: Value) -> Value {
            self.fb().fbin(overture_b3::Opcode::Sub, a, b)
        }
        fn fmul(mut self, a: Value, b: Value) -> Value {
            self.fb().fbin(overture_b3::Opcode::Mul, a, b)
        }
        fn fdiv(mut self, a: Value, b: Value) -> Value {
            self.fb().fbin(overture_b3::Opcode::Div, a, b)
        }
        fn fmin(mut self, a: Value, b: Value) -> Value {
            self.fb().fbin(overture_b3::Opcode::FMin, a, b)
        }
        fn fmax(mut self, a: Value, b: Value) -> Value {
            self.fb().fbin(overture_b3::Opcode::FMax, a, b)
        }
        fn fabs(mut self, x: Value) -> Value {
            self.fb().funary(overture_b3::Opcode::Abs, x)
        }
        fn fneg(mut self, x: Value) -> Value {
            self.fb().funary(overture_b3::Opcode::Neg, x)
        }
        fn sqrt(mut self, x: Value) -> Value {
            self.fb().funary(overture_b3::Opcode::Sqrt, x)
        }
        fn floor(mut self, x: Value) -> Value {
            self.fb().funary(overture_b3::Opcode::Floor, x)
        }
        fn ceil(mut self, x: Value) -> Value {
            self.fb().funary(overture_b3::Opcode::Ceil, x)
        }
        fn trunc(mut self, x: Value) -> Value {
            self.fb().funary(overture_b3::Opcode::FTrunc, x)
        }
        fn fcopysign(mut self, a: Value, b: Value) -> Value {
            self.fb().fcopysign(a, b)
        }
        fn select(mut self, c: Value, a: Value, b: Value) -> Value {
            self.fb().select(c, a, b)
        }
        fn bswap(mut self, x: Value) -> Value {
            self.fb().bswap(x)
        }
        fn smul_overflow(mut self, a: Value, b: Value) -> (Value, Value) {
            self.fb().smul_overflow(a, b)
        }
        fn load(mut self, ty: Type, flags: MemFlagsData, p: Value, off: impl Into<Offset32>) -> Value {
            self.fb().load(ty, ty, flags, p, off.into().0)
        }
        fn uload8(mut self, ty: Type, flags: MemFlagsData, p: Value, off: impl Into<Offset32>) -> Value {
            self.fb().load(ty, Type::I8, flags, p, off.into().0)
        }
        fn uload16(mut self, ty: Type, flags: MemFlagsData, p: Value, off: impl Into<Offset32>) -> Value {
            self.fb().load(ty, Type::I16, flags, p, off.into().0)
        }
        fn uload32(mut self, flags: MemFlagsData, p: Value, off: impl Into<Offset32>) -> Value {
            self.fb().load(Type::I64, Type::I32, flags, p, off.into().0)
        }
        fn store(mut self, flags: MemFlagsData, v: Value, p: Value, off: impl Into<Offset32>) -> Inst {
            self.fb().store_with(flags, v, p, off.into().0)
        }
        fn istore8(mut self, flags: MemFlagsData, v: Value, p: Value, off: impl Into<Offset32>) -> Inst {
            let n = self.fb().ireduce(Type::I8, v);
            self.fb().store_with(flags, n, p, off.into().0)
        }
        fn stack_addr(mut self, _ty: Type, ss: StackSlot, off: impl Into<Offset32>) -> Value {
            self.fb().stack_addr(ss, off.into().0)
        }
        fn stack_store(mut self, _ty: Type, v: Value, ss: StackSlot, off: impl Into<Offset32>) -> Inst {
            let p = self.fb().stack_addr(ss, 0);
            self.fb().store(v, p, off.into().0)
        }
        fn stack_load(mut self, ty: Type, ss: StackSlot, off: impl Into<Offset32>) -> Value {
            let p = self.fb().stack_addr(ss, 0);
            self.fb().load(ty, ty, MemFlagsData::new(), p, off.into().0)
        }
        fn symbol_value(mut self, _ty: Type, gv: GlobalValue) -> Value {
            self.fb().symbol_value(gv)
        }
        fn func_addr(mut self, _ty: Type, f: FuncRef) -> Value {
            self.fb().func_addr(f)
        }
        fn get_stack_pointer(mut self, _ty: Type) -> Value {
            self.fb().stack_pointer()
        }
        fn call(mut self, f: FuncRef, args: &[Value]) -> Inst {
            self.fb().call(f, args)
        }
        fn call_indirect(mut self, sig: SigRef, callee: Value, args: &[Value]) -> Inst {
            self.fb().call_indirect(sig, callee, args)
        }
        fn jump(mut self, b: Block, args: &[BlockArg]) -> Inst {
            self.fb().jump(b, args)
        }
        fn brif(mut self, c: Value, t: Block, ta: &[BlockArg], f: Block, fa: &[BlockArg]) -> Inst {
            self.fb().brif(c, t, ta, f, fa)
        }
        fn return_(mut self, vals: &[Value]) -> Inst {
            self.fb().ret(vals)
        }
        fn trap(mut self, code: TrapCode) -> Inst {
            self.fb().trap(code)
        }
        fn sload8(mut self, ty: Type, flags: MemFlagsData, p: Value, off: impl Into<Offset32>) -> Value {
            self.fb().load_signed(ty, Type::I8, flags, p, off.into().0)
        }
        fn sload16(mut self, ty: Type, flags: MemFlagsData, p: Value, off: impl Into<Offset32>) -> Value {
            self.fb().load_signed(ty, Type::I16, flags, p, off.into().0)
        }
        fn sload32(mut self, flags: MemFlagsData, p: Value, off: impl Into<Offset32>) -> Value {
            self.fb().load_signed(Type::I64, Type::I32, flags, p, off.into().0)
        }
        fn istore16(mut self, flags: MemFlagsData, v: Value, p: Value, off: impl Into<Offset32>) -> Inst {
            let n = self.fb().ireduce(Type::I16, v);
            self.fb().store_with(flags, n, p, off.into().0)
        }
        fn istore32(mut self, flags: MemFlagsData, v: Value, p: Value, off: impl Into<Offset32>) -> Inst {
            let n = self.fb().ireduce(Type::I32, v);
            self.fb().store_with(flags, n, p, off.into().0)
        }
        fn bnot(mut self, x: Value) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::BitXor, x, -1)
        }
        fn ineg(mut self, x: Value) -> Value {
            let ty = self.fb().value_type(x);
            let z = self.fb().iconst(ty, 0);
            self.fb().ibin(overture_b3::Opcode::Sub, z, x)
        }
        fn bxor_imm_s(mut self, a: Value, imm: i64) -> Value {
            self.fb().ibin_imm(overture_b3::Opcode::BitXor, a, imm)
        }
        fn ishl_imm_s(mut self, a: Value, imm: i64) -> Value {
            self.fb().shift_imm(overture_b3::Opcode::Shl, a, imm)
        }
        fn ushr_imm_u(mut self, a: Value, imm: u64) -> Value {
            self.fb().shift_imm(overture_b3::Opcode::ZShr, a, imm as i64)
        }
        fn sshr_imm_s(mut self, a: Value, imm: i64) -> Value {
            self.fb().shift_imm(overture_b3::Opcode::SShr, a, imm)
        }
        fn rotl(mut self, a: Value, b: Value) -> Value {
            self.fb().shift(overture_b3::Opcode::RotL, a, b)
        }
        fn rotr(mut self, a: Value, b: Value) -> Value {
            self.fb().shift(overture_b3::Opcode::RotR, a, b)
        }
        fn clz(mut self, x: Value) -> Value {
            self.fb().iunary(overture_b3::Opcode::Clz, x)
        }
        fn fcvt_to_uint_sat(mut self, ty: Type, x: Value) -> Value {
            self.fb().fcvt_to_uint_sat(ty, x)
        }
        fn ctz(mut self, x: Value) -> Value {
            self.fb().ctz(x)
        }
        fn popcnt(mut self, x: Value) -> Value {
            self.fb().popcnt(x)
        }
        fn nearest(mut self, x: Value) -> Value {
            self.fb().nearest(x)
        }
        fn br_table(mut self, idx: Value, jt: JumpTable) -> Inst {
            self.fb().br_table(idx, jt)
        }
    }

}

pub mod frontend {
    use super::ir::*;
    use overture_b3::Opcode;
    use super::*;

    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
    pub struct Variable(u32);

    impl super::entity::EntityRef for Variable {
        fn new(i: usize) -> Self {
            Variable(i as u32)
        }
        fn index(self) -> usize {
            self.0 as usize
        }
    }

    pub struct Ins<'a, 'b>(&'a mut FunctionBuilder<'b>);

    impl<'a, 'b> InstBuilder<'b> for Ins<'a, 'b> {
        fn fb(&mut self) -> &mut FunctionBuilder<'b> {
            self.0
        }
    }

    struct BlockInfo {
        id: BlockId,
        params: Vec<(VariableId, ValueId)>,
        values: Vec<Value>,
        placed: usize,
        cold: bool,
    }

    struct ExtFunc {
        sym: u32,
        sig: Signature,
    }

    pub struct FunctionBuilder<'b> {
        pub func: Function,
        pub proc: &'b mut Procedure,
        syms: Arc<Mutex<Syms>>,
        cur: Option<Block>,
        origin: Origin,
        blocks: Vec<BlockInfo>,
        vars: Vec<(VariableId, Type)>,
        slots: Vec<StackSlotId>,
        funcs: Vec<ExtFunc>,
        sigs: Vec<Signature>,
        globals: Vec<u32>,
        root: BlockId,
        entry: Option<Block>,
        b01: overture_air::fx::HashSet<Value>,
        kcache: overture_air::fx::HashMap<(u8, u64), ValueId>,
        scache: overture_air::fx::HashMap<(BlockId, u32, i32), ValueId>,
        jump_tables: Vec<JumpTableData>,
    }

    extern "C" fn nearest_f64(x: f64) -> f64 {
        x.round_ties_even()
    }

    extern "C" fn nearest_f32(x: f32) -> f32 {
        x.round_ties_even()
    }

    pub(crate) fn bty(t: Type) -> BType {
        match t {
            Type::I8 | Type::I16 | Type::I32 => BType::Int32,
            Type::I64 => BType::Int64,
            Type::F32 => BType::Float,
            Type::F64 => BType::Double,
        }
    }

    impl<'b> FunctionBuilder<'b> {
        pub fn new(proc: &'b mut Procedure, signature: Signature, syms: Arc<Mutex<Syms>>) -> Self {
            let root = proc.add_block(1.0);
            FunctionBuilder {
                func: Function {
                    dfg: DataFlowGraph { vals: Vec::new(), insts: Insts(Vec::new()), results: Vec::new() },
                    layout: Layout { inserted: Vec::new() },
                    signature,
                },
                proc,
                syms,
                cur: None,
                origin: Origin::default(),
                blocks: Vec::new(),
                vars: Vec::new(),
                slots: Vec::new(),
                funcs: Vec::new(),
                sigs: Vec::new(),
                globals: Vec::new(),
                root,
                entry: None,
                b01: overture_air::fx::HashSet::default(),
                kcache: overture_air::fx::HashMap::default(),
                scache: overture_air::fx::HashMap::default(),
                jump_tables: Vec::new(),
            }
        }

        fn is_b01(&self, v: Value) -> bool {
            self.b01.contains(&v)
        }

        fn mark_b01(&mut self, v: Value) -> Value {
            self.b01.insert(v);
            v
        }

        fn bool_op(op: Opcode) -> bool {
            matches!(op, Opcode::BitAnd | Opcode::BitOr | Opcode::BitXor)
        }

        pub fn ins<'a>(&'a mut self) -> Ins<'a, 'b> {
            Ins(self)
        }

        pub fn declare_func(&mut self, name: &str, sig: Signature) -> FuncRef {
            let sym = self.syms.lock().unwrap().intern(name);
            self.funcs.push(ExtFunc { sym, sig });
            FuncRef(self.funcs.len() as u32 - 1)
        }

        pub fn declare_data(&mut self, name: &str) -> GlobalValue {
            let sym = self.syms.lock().unwrap().intern(name);
            self.globals.push(sym);
            GlobalValue(self.globals.len() as u32 - 1)
        }

        pub fn num_values(&self) -> usize {
            self.proc.num_value_slots()
        }

        fn blk(&self) -> BlockId {
            let b = self.cur.expect("no current block");
            self.blocks[b.0 as usize].id
        }

        fn ty(&self, v: Value) -> Type {
            self.func.dfg.vals[v.0 as usize].ty
        }

        fn id(&self, v: Value) -> ValueId {
            self.func.dfg.vals[v.0 as usize].id
        }

        fn push_inst(&mut self, data: InstructionData, results: Vec<Value>) -> Inst {
            self.func.dfg.insts.0.push(data);
            self.func.dfg.results.push(results);
            Inst(self.func.dfg.insts.0.len() as u32 - 1)
        }

        fn new_val(&mut self, id: ValueId, ty: Type, def: ValueDef) -> Value {
            self.func.dfg.vals.push(ValInfo { id, ty, def });
            Value(self.func.dfg.vals.len() as u32 - 1)
        }

        fn out(&mut self, id: ValueId, ty: Type, data: InstructionData) -> Value {
            let n = self.func.dfg.insts.0.len() as u32;
            let v = self.new_val(id, ty, ValueDef::Result(Inst(n), 0));
            self.push_inst(data, vec![v]);
            v
        }

        fn raw(&mut self, op: Opcode, ty: BType, ch: &[ValueId]) -> ValueId {
            let b = self.blk();
            let o = self.origin;
            self.proc.append_typed(b, op, ty, o, ch)
        }

        fn hoisted(&mut self, key: (u8, u64), make: impl FnOnce(&mut Procedure, Origin) -> ValueId) -> ValueId {
            if let Some(v) = self.kcache.get(&key) {
                return *v;
            }
            let o = self.origin;
            let v = make(self.proc, o);
            let root = self.root;
            let v = self.proc.append(root, v);
            self.kcache.insert(key, v);
            v
        }

        fn k32(&mut self, x: i32) -> ValueId {
            self.hoisted((0, x as u32 as u64), |p, o| p.add_const32(o, x))
        }

        fn k64(&mut self, x: i64) -> ValueId {
            self.hoisted((1, x as u64), |p, o| p.add_const64(o, x))
        }

        fn kd(&mut self, x: f64) -> ValueId {
            self.hoisted((2, x.to_bits()), |p, o| p.add_const_double(o, x))
        }

        fn kty(&mut self, ty: Type, x: i64) -> ValueId {
            match ty {
                Type::I64 => self.k64(x),
                _ => self.k32((x & ty.mask()) as i32),
            }
        }

        fn canon(&mut self, ty: Type, x: ValueId) -> ValueId {
            if ty.narrow() {
                let m = self.k32(ty.mask() as i32);
                self.raw(Opcode::BitAnd, BType::Int32, &[x, m])
            } else {
                x
            }
        }

        fn sext_narrow(&mut self, ty: Type, x: ValueId) -> ValueId {
            match ty {
                Type::I8 => self.raw(Opcode::SExt8, BType::Int32, &[x]),
                Type::I16 => self.raw(Opcode::SExt16, BType::Int32, &[x]),
                _ => x,
            }
        }

        pub fn iconst(&mut self, ty: Type, x: i64) -> Value {
            let id = self.kty(ty, x);
            let bits = if ty == Type::I64 { x } else { x & ty.mask() };
            let v = self.out(id, ty, InstructionData::UnaryImm { imm: Imm64::from(bits) });
            if ty == Type::I8 && (bits == 0 || bits == 1) {
                self.mark_b01(v);
            }
            v
        }

        pub fn f64const(&mut self, x: Ieee64) -> Value {
            let id = self.kd(f64::from_bits(x.bits()));
            self.out(id, Type::F64, InstructionData::UnaryIeee64 { imm: x })
        }

        pub fn f32const(&mut self, x: f32) -> Value {
            let id = self.hoisted((3, x.to_bits() as u64), |p, o| p.add_const_float(o, x));
            self.out(id, Type::F32, InstructionData::Other)
        }

        pub fn ibin(&mut self, op: Opcode, a: Value, b: Value) -> Value {
            let ty = self.ty(a);
            let (x, y) = (self.id(a), self.id(b));
            let y = self.coerce(y, self.ty(b), ty);
            let narrow_signed = ty.narrow() && matches!(op, Opcode::Div | Opcode::Mod);
            let (x, y) = if narrow_signed { (self.sext_narrow(ty, x), self.sext_narrow(ty, y)) } else { (x, y) };
            let r = self.raw(op, bty(ty), &[x, y]);
            let bools = ty == Type::I8 && Self::bool_op(op) && self.is_b01(a) && self.is_b01(b);
            let r = if bools || matches!(op, Opcode::BitAnd | Opcode::ZShr | Opcode::UDiv | Opcode::UMod) { r } else { self.canon(ty, r) };
            let v = self.out(r, ty, InstructionData::Other);
            if bools {
                self.mark_b01(v);
            }
            v
        }

        fn coerce(&mut self, v: ValueId, from: Type, to: Type) -> ValueId {
            match (from, to) {
                (Type::I64, Type::I8 | Type::I16 | Type::I32) => {
                    let t = self.raw(Opcode::Trunc, BType::Int32, &[v]);
                    self.canon(to, t)
                }
                (Type::I8 | Type::I16 | Type::I32, Type::I64) => self.raw(Opcode::ZExt32, BType::Int64, &[v]),
                _ => v,
            }
        }

        pub fn ibin_imm(&mut self, op: Opcode, a: Value, imm: i64) -> Value {
            let ty = self.ty(a);
            let k = self.kty(ty, imm);
            let x = self.id(a);
            let narrow_signed = ty.narrow() && matches!(op, Opcode::Div | Opcode::Mod);
            let (x, k) = if narrow_signed { (self.sext_narrow(ty, x), self.sext_narrow(ty, k)) } else { (x, k) };
            let r = self.raw(op, bty(ty), &[x, k]);
            let bools = ty == Type::I8 && Self::bool_op(op) && self.is_b01(a) && (imm & 0xff == 0 || imm & 0xff == 1);
            let r = if bools || matches!(op, Opcode::BitAnd | Opcode::ZShr) { r } else { self.canon(ty, r) };
            let v = self.out(r, ty, InstructionData::Other);
            if bools {
                self.mark_b01(v);
            }
            v
        }

        pub fn shift(&mut self, op: Opcode, a: Value, b: Value) -> Value {
            let ty = self.ty(a);
            let mut amt = self.id(b);
            if self.ty(b) == Type::I64 {
                amt = self.raw(Opcode::Trunc, BType::Int32, &[amt]);
            }
            if ty.narrow() {
                let m = self.k32(ty.bits() as i32 - 1);
                amt = self.raw(Opcode::BitAnd, BType::Int32, &[amt, m]);
            }
            self.shift_with(op, ty, a, amt)
        }

        pub fn shift_imm(&mut self, op: Opcode, a: Value, imm: i64) -> Value {
            let ty = self.ty(a);
            let amt = self.k32((imm & (ty.bits() as i64 - 1)) as i32);
            self.shift_with(op, ty, a, amt)
        }

        fn shift_with(&mut self, op: Opcode, ty: Type, a: Value, amt: ValueId) -> Value {
            let mut x = self.id(a);
            if ty.narrow() && op == Opcode::SShr {
                x = self.sext_narrow(ty, x);
            }
            let r = if ty.narrow() && matches!(op, Opcode::RotL | Opcode::RotR) {
                let bits = self.k32(ty.bits() as i32);
                let inv = self.raw(Opcode::Sub, BType::Int32, &[bits, amt]);
                let (l, r) = if op == Opcode::RotL { (amt, inv) } else { (inv, amt) };
                let hi = self.raw(Opcode::Shl, BType::Int32, &[x, l]);
                let lo = self.raw(Opcode::ZShr, BType::Int32, &[x, r]);
                self.raw(Opcode::BitOr, BType::Int32, &[hi, lo])
            } else {
                self.raw(op, bty(ty), &[x, amt])
            };
            let r = if op == Opcode::ZShr { r } else { self.canon(ty, r) };
            self.out(r, ty, InstructionData::Other)
        }

        pub fn umin(&mut self, a: Value, b: Value) -> Value {
            let ty = self.ty(a);
            let (x, y) = (self.id(a), self.id(b));
            let c = self.raw(Opcode::Below, BType::Int32, &[x, y]);
            let r = self.raw(Opcode::Select, bty(ty), &[c, x, y]);
            self.out(r, ty, InstructionData::Other)
        }

        fn cmp_op(cc: condcodes::IntCC) -> (Opcode, bool) {
            use condcodes::IntCC::*;
            match cc {
                Equal => (Opcode::Equal, false),
                NotEqual => (Opcode::NotEqual, false),
                SignedLessThan => (Opcode::LessThan, true),
                SignedGreaterThanOrEqual => (Opcode::GreaterEqual, true),
                SignedGreaterThan => (Opcode::GreaterThan, true),
                SignedLessThanOrEqual => (Opcode::LessEqual, true),
                UnsignedLessThan => (Opcode::Below, false),
                UnsignedGreaterThanOrEqual => (Opcode::AboveEqual, false),
                UnsignedGreaterThan => (Opcode::Above, false),
                UnsignedLessThanOrEqual => (Opcode::BelowEqual, false),
            }
        }

        pub fn icmp(&mut self, cc: condcodes::IntCC, a: Value, b: Value) -> Value {
            let ty = self.ty(a);
            let (op, signed) = Self::cmp_op(cc);
            let mut x = self.id(a);
            let y = self.id(b);
            let mut y = self.coerce(y, self.ty(b), ty);
            if signed && ty.narrow() {
                x = self.sext_narrow(ty, x);
                y = self.sext_narrow(ty, y);
            }
            let r = self.raw(op, BType::Int32, &[x, y]);
            let v = self.out(r, Type::I8, InstructionData::Other);
            self.mark_b01(v)
        }

        pub fn icmp_imm(&mut self, cc: condcodes::IntCC, a: Value, imm: i64) -> Value {
            let ty = self.ty(a);
            let (op, signed) = Self::cmp_op(cc);
            let mut x = self.id(a);
            let mut k = self.kty(ty, imm);
            if signed && ty.narrow() {
                x = self.sext_narrow(ty, x);
                k = self.sext_narrow(ty, k);
            }
            let r = self.raw(op, BType::Int32, &[x, k]);
            let v = self.out(r, Type::I8, InstructionData::Other);
            self.mark_b01(v)
        }

        pub fn fcmp(&mut self, cc: condcodes::FloatCC, a: Value, b: Value) -> Value {
            use condcodes::FloatCC::*;
            let (x, y) = (self.id(a), self.id(b));
            let i = BType::Int32;
            let r = match cc {
                Equal => self.raw(Opcode::Equal, i, &[x, y]),
                NotEqual => self.raw(Opcode::NotEqual, i, &[x, y]),
                LessThan => self.raw(Opcode::LessThan, i, &[x, y]),
                LessThanOrEqual => self.raw(Opcode::LessEqual, i, &[x, y]),
                GreaterThan => self.raw(Opcode::GreaterThan, i, &[x, y]),
                GreaterThanOrEqual => self.raw(Opcode::GreaterEqual, i, &[x, y]),
                UnorderedOrEqual => self.raw(Opcode::EqualOrUnordered, i, &[x, y]),
                OrderedNotEqual => {
                    let l = self.raw(Opcode::LessThan, i, &[x, y]);
                    let g = self.raw(Opcode::GreaterThan, i, &[x, y]);
                    self.raw(Opcode::BitOr, i, &[l, g])
                }
                Ordered => {
                    let l = self.raw(Opcode::Equal, i, &[x, x]);
                    let g = self.raw(Opcode::Equal, i, &[y, y]);
                    self.raw(Opcode::BitAnd, i, &[l, g])
                }
                Unordered => {
                    let l = self.raw(Opcode::NotEqual, i, &[x, x]);
                    let g = self.raw(Opcode::NotEqual, i, &[y, y]);
                    self.raw(Opcode::BitOr, i, &[l, g])
                }
                UnorderedOrLessThan | UnorderedOrLessThanOrEqual | UnorderedOrGreaterThan | UnorderedOrGreaterThanOrEqual => {
                    let op = match cc {
                        UnorderedOrLessThan => Opcode::GreaterEqual,
                        UnorderedOrLessThanOrEqual => Opcode::GreaterThan,
                        UnorderedOrGreaterThan => Opcode::LessEqual,
                        _ => Opcode::LessThan,
                    };
                    let c = self.raw(op, i, &[x, y]);
                    let z = self.k32(0);
                    self.raw(Opcode::Equal, i, &[c, z])
                }
            };
            let v = self.out(r, Type::I8, InstructionData::Other);
            self.mark_b01(v)
        }

        pub fn uextend(&mut self, ty: Type, x: Value) -> Value {
            let from = self.ty(x);
            let v = self.id(x);
            let r = if ty == Type::I64 && from != Type::I64 { self.raw(Opcode::ZExt32, BType::Int64, &[v]) } else { v };
            self.out(r, ty, InstructionData::Other)
        }

        pub fn sextend(&mut self, ty: Type, x: Value) -> Value {
            let from = self.ty(x);
            let v = self.id(x);
            let r = match (from, ty) {
                (Type::I32, Type::I64) => self.raw(Opcode::SExt32, BType::Int64, &[v]),
                (Type::I8, Type::I64) => self.raw(Opcode::SExt8To64, BType::Int64, &[v]),
                (Type::I16, Type::I64) => self.raw(Opcode::SExt16To64, BType::Int64, &[v]),
                (Type::I8, Type::I32) => self.raw(Opcode::SExt8, BType::Int32, &[v]),
                (Type::I16, Type::I32) => self.raw(Opcode::SExt16, BType::Int32, &[v]),
                (Type::I8, Type::I16) => {
                    let s = self.raw(Opcode::SExt8, BType::Int32, &[v]);
                    self.canon(Type::I16, s)
                }
                _ => v,
            };
            self.out(r, ty, InstructionData::Other)
        }

        pub fn ireduce(&mut self, ty: Type, x: Value) -> Value {
            let from = self.ty(x);
            let v = self.id(x);
            let r = if from == Type::I64 { self.raw(Opcode::Trunc, BType::Int32, &[v]) } else { v };
            let r = if ty.bits() < from.bits() { self.canon(ty, r) } else { r };
            self.out(r, ty, InstructionData::Other)
        }

        pub fn bitcast(&mut self, ty: Type, x: Value) -> Value {
            let from = self.ty(x);
            let v = self.id(x);
            let r = if from.is_float() != ty.is_float() { self.raw(Opcode::BitwiseCast, bty(ty), &[v]) } else { v };
            self.out(r, ty, InstructionData::Other)
        }

        pub fn fcvt_from_sint(&mut self, ty: Type, x: Value) -> Value {
            let from = self.ty(x);
            let mut v = self.id(x);
            if from.narrow() {
                v = self.sext_narrow(from, v);
            }
            let op = if ty == Type::F32 { Opcode::IToF } else { Opcode::IToD };
            let r = self.raw(op, bty(ty), &[v]);
            self.out(r, ty, InstructionData::Other)
        }

        pub fn fcvt_from_uint(&mut self, ty: Type, x: Value) -> Value {
            let from = self.ty(x);
            let v = self.id(x);
            let op = if ty == Type::F32 { Opcode::IToF } else { Opcode::IToD };
            let r = if from == Type::I64 {
                let one = self.k64(1);
                let h = self.k32(1);
                let half = self.raw(Opcode::ZShr, BType::Int64, &[v, h]);
                let low = self.raw(Opcode::BitAnd, BType::Int64, &[v, one]);
                let odd = self.raw(Opcode::BitOr, BType::Int64, &[half, low]);
                let big = self.raw(op, bty(ty), &[odd]);
                let twice = self.raw(Opcode::Add, bty(ty), &[big, big]);
                let small = self.raw(op, bty(ty), &[v]);
                let z = self.k64(0);
                let neg = self.raw(Opcode::LessThan, BType::Int32, &[v, z]);
                self.raw(Opcode::Select, bty(ty), &[neg, twice, small])
            } else {
                let w = self.raw(Opcode::ZExt32, BType::Int64, &[v]);
                self.raw(op, bty(ty), &[w])
            };
            self.out(r, ty, InstructionData::Other)
        }

        fn fcvt_to_sint_sat_late(&mut self, ty: Type, x: Value) -> Value {
            use overture_air::masm::{MacroAssembler, RelationalCondition, TrustedImm32, TrustedImm64};
            use overture_b3::stackmap::{ConstrainedValue, StackmapGenerationParams, StackmapGenerator};
            use overture_b3::value_rep::{ValueRep, ValueRepKind};
            let v = self.id(x);
            let o = self.origin;
            let wide = ty != Type::I32;
            let sym = self.syms.lock().unwrap().intern(if wide { "ov_b3_f2i" } else { "ov_b3_f2i32" });
            let syms = self.syms.clone();
            let pp = self.proc.add_patchpoint(if wide { BType::Int64 } else { BType::Int32 }, o);
            {
                let sm = self.proc.value_mut(pp).stackmap_mut().unwrap();
                let p = sm.patchpoint.as_mut().unwrap();
                p.effects = Effects::none();
                p.result_constraints = vec![ValueRep::new(ValueRepKind::SomeRegister)];
                p.num_gp_scratch_registers = wide as u8;
                let g: StackmapGenerator = Arc::new(move |jit: &mut dyn MacroAssembler, params: &mut StackmapGenerationParams<'_>| {
                    let dest = params.get(0).get_reg().to_air().gpr();
                    let src = params.get(1).get_reg().to_air().fpr();
                    let slow = if wide {
                        let k = params.gp_scratch(0).to_air().gpr();
                        jit.truncate_double_to_int64(src, dest);
                        jit.move_i64_r(TrustedImm64(i64::MIN), k);
                        jit.branch64_rc_r_r(RelationalCondition::Equal, dest, k)
                    } else {
                        jit.truncate_double_to_int32(src, dest);
                        jit.branch32_rc_r_i32(RelationalCondition::Equal, dest, TrustedImm32(i32::MIN))
                    };
                    let done = jit.label();
                    let syms = syms.clone();
                    params.add_late_path(move |jit: &mut dyn MacroAssembler, _ctx| {
                        slow.link(jit);
                        late_c_call(jit, &syms, sym, src.into(), Some((dest, wide)));
                        let back = jit.jump();
                        back.link_to(done, jit);
                    });
                });
                sm.generator = Some(g);
            }
            self.proc.append_stackmap_child(pp, ConstrainedValue::new(v, ValueRep::new(ValueRepKind::SomeRegister)));
            let b = self.blk();
            self.proc.append(b, pp);
            let r = match ty {
                Type::I64 | Type::I32 => pp,
                _ => self.raw(Opcode::Trunc, BType::Int32, &[pp]),
            };
            self.out(r, ty, InstructionData::Other)
        }

        pub fn test8_late_call(&mut self, p: Value, off: i32, mask: u8, f: FuncRef) -> bool {
            use overture_air::masm::{Address, MacroAssembler, ResultCondition, TrustedImm32};
            use overture_b3::stackmap::{ConstrainedValue, StackmapGenerationParams, StackmapGenerator};
            use overture_b3::value_rep::{ValueRep, ValueRepKind};
            if !cfg!(target_arch = "x86_64") || self.funcs[f.0 as usize].sig.params.len() != 1 {
                return false;
            }
            let sym = self.funcs[f.0 as usize].sym;
            let syms = self.syms.clone();
            let ptr = self.id(p);
            let o = self.origin;
            let pp = self.proc.add_patchpoint(BType::Void, o);
            {
                let sm = self.proc.value_mut(pp).stackmap_mut().unwrap();
                let g: StackmapGenerator = Arc::new(move |jit: &mut dyn MacroAssembler, params: &mut StackmapGenerationParams<'_>| {
                    let base = params.get(0).get_reg().to_air().gpr();
                    let slow = jit.branch_test8_res_a_i32(ResultCondition::NonZero, Address { base, offset: off }, TrustedImm32(mask as i32));
                    let done = jit.label();
                    let syms = syms.clone();
                    params.add_late_path(move |jit: &mut dyn MacroAssembler, _ctx| {
                        slow.link(jit);
                        late_c_call(jit, &syms, sym, base.into(), None);
                        let back = jit.jump();
                        back.link_to(done, jit);
                    });
                });
                sm.generator = Some(g);
            }
            self.proc.append_stackmap_child(pp, ConstrainedValue::new(ptr, ValueRep::new(ValueRepKind::SomeRegister)));
            let b = self.blk();
            self.proc.append(b, pp);
            self.push_inst(InstructionData::Other, Vec::new());
            true
        }

        pub fn func_sym(&self, f: FuncRef) -> u32 {
            self.funcs[f.0 as usize].sym
        }

        pub fn syms_handle(&self) -> Arc<Mutex<Syms>> {
            self.syms.clone()
        }

        pub fn ic_patchpoint(
            &mut self,
            result: bool,
            inputs: &[(Value, overture_b3::value_rep::ValueRepKind)],
            gp_scratch: u8,
            succs: &[Block],
            clobbers: &[(usize, overture_b3::value_rep::RegisterSet)],
            gen: overture_b3::stackmap::StackmapGenerator,
        ) -> Option<Value> {
            use overture_b3::stackmap::ConstrainedValue;
            use overture_b3::value_rep::{ValueRep, ValueRepKind};
            let o = self.origin;
            let pp = self.proc.add_patchpoint(if result { BType::Int64 } else { BType::Void }, o);
            self.proc.value_mut(pp).set_kind_unsafely(overture_b3::opcode::cloning_forbidden(Opcode::Patchpoint));
            {
                let sm = self.proc.value_mut(pp).stackmap_mut().unwrap();
                sm.generator = Some(gen);
                sm.clobber(&overture_b3::value_rep::RegisterSet::from_air(&overture_air::reg::RegisterSet::macro_clobbered_gprs()));
                let p = sm.patchpoint.as_mut().unwrap();
                let mut e = Effects::for_call();
                e.terminal = true;
                p.effects = e;
                if result {
                    p.result_constraints = vec![ValueRep::new(ValueRepKind::SomeRegister)];
                }
                p.num_gp_scratch_registers = gp_scratch;
                for (i, set) in clobbers {
                    p.clobber_late_on_successor(*i, set);
                }
            }
            for &(v, k) in inputs {
                let id = self.id(v);
                self.proc.append_stackmap_child(pp, ConstrainedValue::new(id, ValueRep::new(k)));
            }
            let b = self.blk();
            self.proc.append(b, pp);
            let targets: Vec<FrequentedBlock> = succs.iter().map(|s| self.target(*s)).collect();
            self.proc.set_successors(b, &targets);
            self.proc.set_needs_used_registers(true);
            if result {
                Some(self.out(pp, Type::I64, InstructionData::Other))
            } else {
                self.push_inst(InstructionData::Other, Vec::new());
                None
            }
        }

        pub fn fcvt_to_sint_sat(&mut self, ty: Type, x: Value) -> Value {
            if cfg!(target_arch = "x86_64") {
                return self.fcvt_to_sint_sat_late(ty, x);
            }
            let v = self.id(x);
            let i64t = BType::Int64;
            let var = self.proc.add_variable(i64t);
            let o = self.origin;
            let wide = ty != Type::I32;
            let truncated = self.proc.add_patchpoint(if wide { i64t } else { BType::Int32 }, o);
            {
                use overture_b3::value_rep::{ValueRep, ValueRepKind};
                let sm = self.proc.value_mut(truncated).stackmap_mut().unwrap();
                let p = sm.patchpoint.as_mut().unwrap();
                p.effects = Effects::none();
                p.result_constraints = vec![ValueRep::new(ValueRepKind::SomeRegister)];
                let g: overture_b3::stackmap::StackmapGenerator = std::sync::Arc::new(
                    move |jit: &mut dyn overture_air::masm::MacroAssembler, params: &mut overture_b3::stackmap::StackmapGenerationParams<'_>| {
                        let dest = params.get(0).get_reg().to_air().gpr();
                        let src = params.get(1).get_reg().to_air().fpr();
                        if wide {
                            jit.truncate_double_to_int64(src, dest);
                        } else {
                            jit.truncate_double_to_int32(src, dest);
                        }
                    },
                );
                sm.generator = Some(g);
            }
            self.proc.append_stackmap_child(
                truncated,
                overture_b3::stackmap::ConstrainedValue::new(v, overture_b3::value_rep::ValueRep::new(overture_b3::value_rep::ValueRepKind::SomeRegister)),
            );
            let b = self.blk();
            self.proc.append(b, truncated);
            let (fast, ok) = if wide {
                let failed = self.k64(i64::MIN);
                let ok = self.raw(Opcode::NotEqual, BType::Int32, &[truncated, failed]);
                (truncated, ok)
            } else {
                let failed = self.k32(i32::MIN);
                let ok = self.raw(Opcode::NotEqual, BType::Int32, &[truncated, failed]);
                (self.raw(Opcode::SExt32, i64t, &[truncated]), ok)
            };
            let set = self.proc.add_set(o, var, fast);
            let b = self.blk();
            self.proc.append(b, set);
            let slow = self.create_block();
            self.set_cold_block(slow);
            let join = self.create_block();
            let (sid, jid) = (self.blocks[slow.0 as usize].id, self.blocks[join.0 as usize].id);
            self.proc.append_branch(b, o, ok, FrequentedBlock::new(jid), FrequentedBlock::with(sid, FrequencyClass::Rare));
            self.switch_to_block(slow);
            let sym = self.syms.lock().unwrap().intern(if ty == Type::I32 { "ov_b3_f2i32" } else { "ov_b3_f2i" });
            let callee = self.sym_addr(sym);
            let c = self.proc.add_ccall(i64t, o, Effects::none(), &[callee, v]);
            let sb = self.blk();
            self.proc.append(sb, c);
            let set = self.proc.add_set(o, var, c);
            self.proc.append(sb, set);
            self.proc.append_jump(sb, o, FrequentedBlock::new(jid));
            self.switch_to_block(join);
            let jb = self.blk();
            let g = self.proc.add_get(o, var);
            self.proc.append(jb, g);
            let r = if ty == Type::I64 { g } else { self.raw(Opcode::Trunc, BType::Int32, &[g]) };
            self.out(r, ty, InstructionData::Other)
        }

        pub fn unary(&mut self, op: Opcode, ty: Type, x: Value) -> Value {
            let v = self.id(x);
            let r = self.raw(op, bty(ty), &[v]);
            self.out(r, ty, InstructionData::Other)
        }

        pub fn funary(&mut self, op: Opcode, x: Value) -> Value {
            let ty = self.ty(x);
            self.unary(op, ty, x)
        }

        pub fn fbin(&mut self, op: Opcode, a: Value, b: Value) -> Value {
            let ty = self.ty(a);
            let (x, y) = (self.id(a), self.id(b));
            let r = self.raw(op, bty(ty), &[x, y]);
            self.out(r, ty, InstructionData::Other)
        }

        pub fn fcopysign(&mut self, a: Value, b: Value) -> Value {
            let ty = self.ty(a);
            let it = if ty == Type::F32 { BType::Int32 } else { BType::Int64 };
            let (x, y) = (self.id(a), self.id(b));
            let xi = self.raw(Opcode::BitwiseCast, it, &[x]);
            let yi = self.raw(Opcode::BitwiseCast, it, &[y]);
            let (sign, rest) = if ty == Type::F32 { (self.k32(i32::MIN), self.k32(i32::MAX)) } else { (self.k64(i64::MIN), self.k64(i64::MAX)) };
            let m = self.raw(Opcode::BitAnd, it, &[xi, rest]);
            let s = self.raw(Opcode::BitAnd, it, &[yi, sign]);
            let o = self.raw(Opcode::BitOr, it, &[m, s]);
            let r = self.raw(Opcode::BitwiseCast, bty(ty), &[o]);
            self.out(r, ty, InstructionData::Other)
        }

        pub fn select(&mut self, c: Value, a: Value, b: Value) -> Value {
            let ty = self.ty(a);
            let (c, x, y) = (self.id(c), self.id(a), self.id(b));
            let r = self.raw(Opcode::Select, bty(ty), &[c, x, y]);
            self.out(r, ty, InstructionData::Other)
        }

        pub fn bswap(&mut self, x: Value) -> Value {
            let ty = self.ty(x);
            let v = self.id(x);
            let n = ty.bytes() as i32;
            let t = bty(ty);
            let mut acc: Option<ValueId> = None;
            for i in 0..n {
                let sh = self.k32(i * 8);
                let byte = self.raw(Opcode::ZShr, t, &[v, sh]);
                let m = self.kty(if ty == Type::I64 { Type::I64 } else { Type::I32 }, 0xff);
                let byte = self.raw(Opcode::BitAnd, t, &[byte, m]);
                let back = self.k32((n - 1 - i) * 8);
                let placed = self.raw(Opcode::Shl, t, &[byte, back]);
                acc = Some(match acc {
                    None => placed,
                    Some(a) => self.raw(Opcode::BitOr, t, &[a, placed]),
                });
            }
            let r = acc.unwrap_or(v);
            self.out(r, ty, InstructionData::Other)
        }

        pub fn smul_overflow(&mut self, a: Value, b: Value) -> (Value, Value) {
            let ty = self.ty(a);
            let (x, y) = (self.id(a), self.id(b));
            let (r, of) = if ty == Type::I64 {
                let r = self.raw(Opcode::Mul, BType::Int64, &[x, y]);
                let hi = self.raw(Opcode::MulHigh, BType::Int64, &[x, y]);
                let k = self.k32(63);
                let sg = self.raw(Opcode::SShr, BType::Int64, &[r, k]);
                (r, self.raw(Opcode::NotEqual, BType::Int32, &[hi, sg]))
            } else {
                let wx = self.raw(Opcode::SExt32, BType::Int64, &[x]);
                let wy = self.raw(Opcode::SExt32, BType::Int64, &[y]);
                let w = self.raw(Opcode::Mul, BType::Int64, &[wx, wy]);
                let r = self.raw(Opcode::Trunc, BType::Int32, &[w]);
                let back = self.raw(Opcode::SExt32, BType::Int64, &[r]);
                (r, self.raw(Opcode::NotEqual, BType::Int32, &[w, back]))
            };
            let n = self.func.dfg.insts.0.len() as u32;
            let rv = self.new_val(r, ty, ValueDef::Result(Inst(n), 0));
            let ov = self.new_val(of, Type::I8, ValueDef::Result(Inst(n), 1));
            self.push_inst(InstructionData::Other, vec![rv, ov]);
            (rv, ov)
        }

        fn stackmap_live(&mut self, check: ValueId, live: &[Value], gen: overture_b3::stackmap::StackmapGenerator) {
            use overture_b3::stackmap::ConstrainedValue;
            use overture_b3::value_rep::{ValueRep, ValueRepKind};
            for &v in live {
                let id = self.id(v);
                self.proc.append_stackmap_child(check, ConstrainedValue::new(id, ValueRep::new(ValueRepKind::ColdAny)));
            }
            self.proc.value_mut(check).stackmap_mut().unwrap().generator = Some(gen);
        }

        pub fn check_exit(&mut self, fail: Value, live: &[Value], gen: overture_b3::stackmap::StackmapGenerator) {
            let c = self.id(fail);
            let o = self.origin;
            let check = self.proc.add_check(Opcode::Check, o, &[c]);
            self.stackmap_live(check, live, gen);
            let b = self.blk();
            self.proc.append(b, check);
        }

        pub fn check_arith(&mut self, op: Opcode, a: Value, b: Value, live: &[Value], gen: overture_b3::stackmap::StackmapGenerator) -> Value {
            let ty = self.ty(a);
            let (x, y) = (self.id(a), self.id(b));
            let o = self.origin;
            let check = self.proc.add_check(op, o, &[x, y]);
            self.stackmap_live(check, live, gen);
            let blk = self.blk();
            self.proc.append(blk, check);
            self.out(check, ty, InstructionData::Other)
        }

        pub fn load(&mut self, ty: Type, mem: Type, flags: MemFlagsData, p: Value, off: i32) -> Value {
            let ptr = self.id(p);
            let b = self.blk();
            let o = self.origin;
            let (op, t) = match mem {
                Type::I8 => (Opcode::Load8Z, BType::Int32),
                Type::I16 => (Opcode::Load16Z, BType::Int32),
                _ => (Opcode::Load, bty(mem)),
            };
            let r = self.proc.add_load(op, t, o, ptr, off, flags.range());
            if let Some(m) = self.proc.value_mut(r).memory_mut() {
                if flags.readonly {
                    m.reads_mutability = overture_b3::Mutability::Immutable;
                }
                if flags.can_move {
                    m.control_dependent = false;
                }
            }
            let r = self.proc.append(b, r);
            let r = if ty == Type::I64 && mem != Type::I64 { self.raw(Opcode::ZExt32, BType::Int64, &[r]) } else { r };
            self.out(r, ty, InstructionData::Other)
        }

        pub fn store(&mut self, v: Value, p: Value, off: i32) -> Inst {
            self.store_with(MemFlagsData::new(), v, p, off)
        }

        pub fn store_with(&mut self, flags: MemFlagsData, v: Value, p: Value, off: i32) -> Inst {
            let ty = self.ty(v);
            let (x, ptr) = (self.id(v), self.id(p));
            let b = self.blk();
            let o = self.origin;
            let op = match ty {
                Type::I8 => Opcode::Store8,
                Type::I16 => Opcode::Store16,
                _ => Opcode::Store,
            };
            let s = self.proc.add_store(op, o, x, ptr, off, flags.range());
            self.proc.append(b, s);
            self.push_inst(InstructionData::Other, Vec::new())
        }

        pub fn stack_addr(&mut self, ss: StackSlot, off: i32) -> Value {
            let r = self.slot_addr(ss.0, off);
            self.out(r, Type::I64, InstructionData::Other)
        }

        fn slot_addr(&mut self, ss: u32, off: i32) -> ValueId {
            let b = self.blk();
            if let Some(v) = self.scache.get(&(b, ss, off)) {
                return *v;
            }
            let r = if off == 0 {
                let slot = self.slots[ss as usize];
                let o = self.origin;
                let base = self.proc.add_slot_base(o, slot);
                self.proc.append(b, base)
            } else {
                let base = self.slot_addr(ss, 0);
                let k = self.k64(off as i64);
                self.raw(Opcode::Add, BType::Int64, &[base, k])
            };
            self.scache.insert((b, ss, off), r);
            r
        }

        fn sym_addr(&mut self, sym: u32) -> ValueId {
            self.hoisted((4, sym as u64), |p, o| p.add_relocatable(o, RelocationSymbol { space: SYM_SPACE, index: sym }, 0))
        }

        pub fn symbol_value(&mut self, gv: GlobalValue) -> Value {
            let s = self.globals[gv.0 as usize];
            let r = self.sym_addr(s);
            self.out(r, Type::I64, InstructionData::Other)
        }

        pub fn func_addr(&mut self, f: FuncRef) -> Value {
            let s = self.funcs[f.0 as usize].sym;
            let r = self.sym_addr(s);
            self.out(r, Type::I64, InstructionData::Other)
        }

        pub fn stack_pointer(&mut self) -> Value {
            let b = self.blk();
            let o = self.origin;
            let fp = self.proc.add_frame_pointer(o);
            let r = self.proc.append(b, fp);
            self.out(r, Type::I64, InstructionData::Other)
        }

        fn emit_call(&mut self, callee: ValueId, sig: &Signature, args: &[Value], data: InstructionData) -> Inst {
            let ret = sig.returns.first().map(|r| r.value_type);
            let mut ch = vec![callee];
            for (i, a) in args.iter().enumerate() {
                let mut v = self.id(*a);
                if let Some(p) = sig.params.get(i) {
                    v = self.coerce(v, self.ty(*a), p.value_type);
                }
                ch.push(v);
            }
            let b = self.blk();
            let o = self.origin;
            let c = self.proc.add_ccall(ret.map(bty).unwrap_or(BType::Void), o, Effects::for_call(), &ch);
            let c = self.proc.append(b, c);
            let n = self.func.dfg.insts.0.len() as u32;
            let results = match ret {
                Some(t) => {
                    let r = self.canon(t, c);
                    vec![self.new_val(r, t, ValueDef::Result(Inst(n), 0))]
                }
                None => Vec::new(),
            };
            self.push_inst(data, results)
        }

        pub fn call(&mut self, f: FuncRef, args: &[Value]) -> Inst {
            let sym = self.funcs[f.0 as usize].sym;
            let sig = self.funcs[f.0 as usize].sig.clone();
            let callee = self.sym_addr(sym);
            self.emit_call(callee, &sig, args, InstructionData::Call { func_ref: f })
        }

        pub fn call_indirect(&mut self, s: SigRef, callee: Value, args: &[Value]) -> Inst {
            let sig = self.sigs[s.0 as usize].clone();
            let c = self.id(callee);
            self.emit_call(c, &sig, args, InstructionData::CallIndirect { sig_ref: s })
        }

        fn edge(&mut self, b: Block, args: &[BlockArg]) {
            let o = self.origin;
            let cb = self.blk();
            let params: Vec<(VariableId, ValueId)> = self.blocks[b.0 as usize].params.clone();
            let ptys: Vec<Type> = self.blocks[b.0 as usize].values.iter().map(|v| self.ty(*v)).collect();
            for (i, a) in args.iter().enumerate() {
                let v = a.value();
                let x = self.id(v);
                let x = self.coerce(x, self.ty(v), ptys[i]);
                let s = self.proc.add_set(o, params[i].0, x);
                self.proc.append(cb, s);
            }
        }

        fn target(&self, b: Block) -> FrequentedBlock {
            let bi = &self.blocks[b.0 as usize];
            if bi.cold {
                FrequentedBlock::with(bi.id, FrequencyClass::Rare)
            } else {
                FrequentedBlock::new(bi.id)
            }
        }

        pub fn jump(&mut self, b: Block, args: &[BlockArg]) -> Inst {
            self.edge(b, args);
            let cb = self.blk();
            let o = self.origin;
            let t = self.target(b);
            self.proc.append_jump(cb, o, t);
            self.push_inst(InstructionData::Other, Vec::new())
        }

        pub fn brif(&mut self, c: Value, t: Block, ta: &[BlockArg], f: Block, fa: &[BlockArg]) -> Inst {
            let cond = self.id(c);
            let cb = self.cur.unwrap();
            if t == f && ta != fa {
                let a = self.create_block();
                let b = self.create_block();
                let o = self.origin;
                let (aa, bb) = (self.target(a), self.target(b));
                let blk = self.blocks[cb.0 as usize].id;
                self.proc.append_branch(blk, o, cond, aa, bb);
                self.switch_to_block(a);
                self.jump(t, ta);
                self.switch_to_block(b);
                self.jump(t, fa);
                self.cur = Some(cb);
                return self.push_inst(InstructionData::Other, Vec::new());
            }
            self.edge(t, ta);
            if f != t {
                self.edge(f, fa);
            }
            let o = self.origin;
            let (tt, ff) = (self.target(t), self.target(f));
            let blk = self.blocks[cb.0 as usize].id;
            self.proc.append_branch(blk, o, cond, tt, ff);
            self.push_inst(InstructionData::Other, Vec::new())
        }

        pub fn ret(&mut self, vals: &[Value]) -> Inst {
            let cb = self.blk();
            let o = self.origin;
            let v = match vals.first() {
                Some(v) => {
                    let want = self.func.signature.returns.first().map(|r| r.value_type);
                    let x = self.id(*v);
                    Some(match want {
                        Some(t) => self.coerce(x, self.ty(*v), t),
                        None => x,
                    })
                }
                None => None,
            };
            self.proc.append_return(cb, o, v);
            self.push_inst(InstructionData::Return, Vec::new())
        }

        pub fn trap_unless(&mut self, ok: Value, _code: TrapCode) {
            let x = self.id(ok);
            let z = self.kty(self.ty(ok), 0);
            let fail = self.raw(Opcode::Equal, BType::Int32, &[x, z]);
            let cb = self.blk();
            let o = self.origin;
            let c = self.proc.add_check(Opcode::Check, o, &[fail]);
            if let Some(sm) = self.proc.value_mut(c).stackmap_mut() {
                sm.generator = Some(Arc::new(|jit: &mut dyn overture_air::masm::MacroAssembler, _p: &mut overture_b3::stackmap::StackmapGenerationParams<'_>| {
                    jit.breakpoint();
                }));
            }
            self.proc.append(cb, c);
            self.push_inst(InstructionData::Other, Vec::new());
        }

        pub fn trap(&mut self, _code: TrapCode) -> Inst {
            let cb = self.blk();
            let o = self.origin;
            self.proc.append_typed(cb, Opcode::Oops, BType::Void, o, &[]);
            self.push_inst(InstructionData::Other, Vec::new())
        }

        pub fn create_block(&mut self) -> Block {
            let id = self.proc.add_block(1.0);
            self.blocks.push(BlockInfo { id, params: Vec::new(), values: Vec::new(), placed: 0, cold: false });
            self.func.layout.inserted.push(false);
            Block(self.blocks.len() as u32 - 1)
        }

        pub fn set_cold_block(&mut self, b: Block) {
            let id = self.blocks[b.0 as usize].id;
            self.blocks[b.0 as usize].cold = true;
            self.proc.block_mut(id).frequency = 0.0;
        }

        pub fn current_block(&self) -> Option<Block> {
            self.cur
        }

        pub fn switch_to_block(&mut self, b: Block) {
            self.cur = Some(b);
            if !self.func.layout.inserted[b.0 as usize] {
                self.func.layout.inserted[b.0 as usize] = true;
                self.place_params(b);
                if self.origin.0 != 0 && crate::pcmap::enabled() {
                    self.mark_pc((self.origin.0 - 1) as u32);
                }
            }
        }

        fn place_params(&mut self, b: Block) {
            let bi = &self.blocks[b.0 as usize];
            let id = bi.id;
            let todo: Vec<ValueId> = bi.params[bi.placed..].iter().map(|p| p.1).collect();
            let start = bi.placed;
            for (k, g) in todo.into_iter().enumerate() {
                self.proc.value_mut(g).owner = Some(id);
                self.proc.block_mut(id).values.insert(start + k, g);
            }
            let bi = &mut self.blocks[b.0 as usize];
            bi.placed = bi.params.len();
        }

        pub fn append_block_param(&mut self, b: Block, ty: Type) -> Value {
            let var = self.proc.add_variable(bty(ty));
            let g = self.proc.add_get(Origin::default(), var);
            let idx = self.blocks[b.0 as usize].params.len();
            self.blocks[b.0 as usize].params.push((var, g));
            let v = self.new_val(g, ty, ValueDef::Param(b, idx));
            self.blocks[b.0 as usize].values.push(v);
            if self.func.layout.inserted[b.0 as usize] {
                self.place_params(b);
            }
            v
        }

        pub fn block_params(&self, b: Block) -> &[Value] {
            &self.blocks[b.0 as usize].values
        }

        pub fn append_block_params_for_function_params(&mut self, b: Block) {
            let tys: Vec<Type> = self.func.signature.params.iter().map(|p| p.value_type).collect();
            for t in tys {
                self.append_block_param(b, t);
            }
            self.entry = Some(b);
        }

        pub fn declare_var(&mut self, ty: Type) -> Variable {
            let id = self.proc.add_variable(bty(ty));
            self.vars.push((id, ty));
            Variable(self.vars.len() as u32 - 1)
        }

        pub fn def_var(&mut self, var: Variable, x: Value) {
            let (id, ty) = self.vars[var.0 as usize];
            let v = self.id(x);
            let v = self.coerce(v, self.ty(x), ty);
            let cb = self.blk();
            let o = self.origin;
            let s = self.proc.add_set(o, id, v);
            self.proc.append(cb, s);
        }

        pub fn use_var(&mut self, var: Variable) -> Value {
            let (id, ty) = self.vars[var.0 as usize];
            let cb = self.blk();
            let o = self.origin;
            let g = self.proc.add_get(o, id);
            let g = self.proc.append(cb, g);
            self.out(g, ty, InstructionData::Other)
        }

        pub fn inst_results(&self, i: Inst) -> &[Value] {
            self.func.dfg.inst_results(i)
        }

        pub fn import_signature(&mut self, sig: Signature) -> SigRef {
            self.sigs.push(sig);
            SigRef(self.sigs.len() as u32 - 1)
        }

        pub fn create_sized_stack_slot(&mut self, data: StackSlotData) -> StackSlot {
            let id = self.proc.add_stack_slot(data.size.max(8) as u64);
            self.slots.push(id);
            StackSlot(self.slots.len() as u32 - 1)
        }

        pub fn set_srcloc(&mut self, loc: SourceLoc) {
            self.origin = Origin::new(loc.0 as u64 + 1);
            if self.cur.is_none() || !crate::pcmap::enabled() {
                return;
            }
            self.mark_pc(loc.0);
        }

        fn mark_pc(&mut self, pc: u32) {
            let loc = SourceLoc(pc);
            let b = self.blk();
            let pp = self.proc.add_patchpoint(BType::Void, self.origin);
            if let Some(sm) = self.proc.value_mut(pp).stackmap_mut() {
                if let Some(p) = sm.patchpoint.as_mut() {
                    let mut e = Effects::none();
                    e.writes_pinned = true;
                    e.reads_pinned = true;
                    p.effects = e;
                }
                let syms = self.syms.clone();
                let pc = loc.0;
                sm.generator = Some(Arc::new(move |jit: &mut dyn overture_air::masm::MacroAssembler, _p: &mut overture_b3::stackmap::StackmapGenerationParams<'_>| {
                    let l = jit.label();
                    if let Ok(mut s) = syms.lock() {
                        s.pcs.push((l, pc));
                    }
                }));
            }
            self.proc.append(b, pp);
        }

        pub fn seal_all_blocks(&mut self) {}

        pub fn seal_block(&mut self, _b: Block) {}

        pub fn create_jump_table(&mut self, data: JumpTableData) -> JumpTable {
            self.jump_tables.push(data);
            JumpTable(self.jump_tables.len() as u32 - 1)
        }

        pub fn br_table(&mut self, idx: Value, jt: JumpTable) -> Inst {
            let data = self.jump_tables[jt.0 as usize].clone();
            let mut sw = Switch::new();
            for (k, c) in data.table.iter().enumerate() {
                sw.set_entry(k as u128, c.block);
            }
            let x = if self.ty(idx) == Type::I64 { idx } else { self.uextend(Type::I64, idx) };
            sw.emit(self, x, data.default.block);
            Inst(self.func.dfg.insts.0.len() as u32 - 1)
        }

        pub fn value_type(&self, v: Value) -> Type {
            self.ty(v)
        }

        pub fn iunary(&mut self, op: Opcode, x: Value) -> Value {
            let ty = self.ty(x);
            let v = self.id(x);
            let r = self.raw(op, bty(ty), &[v]);
            self.out(r, ty, InstructionData::Other)
        }

        pub fn ctz(&mut self, x: Value) -> Value {
            let ty = self.ty(x);
            let w = ty.bits() as i64;
            let z = self.iconst(ty, 0);
            let neg = self.ibin(Opcode::Sub, z, x);
            let low = self.ibin(Opcode::BitAnd, x, neg);
            let c = self.iunary(Opcode::Clz, low);
            let top = self.iconst(ty, w - 1);
            let r = self.ibin(Opcode::Sub, top, c);
            let is_zero = self.icmp_imm(condcodes::IntCC::Equal, x, 0);
            let wv = self.iconst(ty, w);
            self.select(is_zero, wv, r)
        }

        pub fn popcnt(&mut self, x: Value) -> Value {
            let ty = self.ty(x);
            let wide = ty == Type::I64;
            let m = |v: u64| if wide { v as i64 } else { (v as u32) as i32 as i64 };
            let s1 = self.shift_imm(Opcode::ZShr, x, 1);
            let a1 = self.ibin_imm(Opcode::BitAnd, s1, m(0x5555_5555_5555_5555));
            let x1 = self.ibin(Opcode::Sub, x, a1);
            let lo = self.ibin_imm(Opcode::BitAnd, x1, m(0x3333_3333_3333_3333));
            let s2 = self.shift_imm(Opcode::ZShr, x1, 2);
            let hi = self.ibin_imm(Opcode::BitAnd, s2, m(0x3333_3333_3333_3333));
            let x2 = self.ibin(Opcode::Add, lo, hi);
            let s4 = self.shift_imm(Opcode::ZShr, x2, 4);
            let x3 = self.ibin(Opcode::Add, x2, s4);
            let x4 = self.ibin_imm(Opcode::BitAnd, x3, m(0x0f0f_0f0f_0f0f_0f0f));
            let x5 = self.ibin_imm(Opcode::Mul, x4, m(0x0101_0101_0101_0101));
            self.shift_imm(Opcode::ZShr, x5, if wide { 56 } else { 24 })
        }

        pub fn nearest(&mut self, x: Value) -> Value {
            let ty = self.ty(x);
            let mut sig = Signature::new(super::isa::CallConv::host());
            sig.params.push(AbiParam::new(ty));
            sig.returns.push(AbiParam::new(ty));
            let sr = self.import_signature(sig);
            let addr = if ty == Type::F32 { nearest_f32 as *const () as i64 } else { nearest_f64 as *const () as i64 };
            let f = self.iconst(Type::I64, addr);
            let c = self.call_indirect(sr, f, &[x]);
            self.func.dfg.inst_results(c)[0]
        }

        pub fn fcvt_to_uint_sat(&mut self, ty: Type, x: Value) -> Value {
            let x = if self.ty(x) == Type::F32 { self.unary(Opcode::FloatToDouble, Type::F64, x) } else { x };
            let zero = self.f64const(Ieee64::from(0.0));
            let neg = self.fcmp(condcodes::FloatCC::UnorderedOrLessThanOrEqual, x, zero);
            if ty == Type::I32 {
                let w = self.fcvt_to_sint_sat(Type::I64, x);
                let max = self.iconst(Type::I64, u32::MAX as i64);
                let big = self.icmp(condcodes::IntCC::SignedGreaterThan, w, max);
                let c = self.select(big, max, w);
                let z = self.iconst(Type::I64, 0);
                let r = self.select(neg, z, c);
                return self.ireduce(Type::I32, r);
            }
            let two63 = self.f64const(Ieee64::from(9223372036854775808.0));
            let big = self.fcmp(condcodes::FloatCC::GreaterThanOrEqual, x, two63);
            let lo = self.fcvt_to_sint_sat(Type::I64, x);
            let shifted = self.fbin(Opcode::Sub, x, two63);
            let hi0 = self.fcvt_to_sint_sat(Type::I64, shifted);
            let hi = self.ibin_imm(Opcode::BitXor, hi0, i64::MIN);
            let r = self.select(big, hi, lo);
            let z = self.iconst(Type::I64, 0);
            self.select(neg, z, r)
        }

        pub fn load_signed(&mut self, ty: Type, mem: Type, flags: MemFlagsData, p: Value, off: i32) -> Value {
            let ptr = self.id(p);
            let b = self.blk();
            let o = self.origin;
            let (op, t) = match mem {
                Type::I8 => (Opcode::Load8S, BType::Int32),
                Type::I16 => (Opcode::Load16S, BType::Int32),
                _ => (Opcode::Load, bty(mem)),
            };
            let r = self.proc.add_load(op, t, o, ptr, off, flags.range());
            if let Some(m) = self.proc.value_mut(r).memory_mut() {
                if flags.readonly {
                    m.reads_mutability = overture_b3::Mutability::Immutable;
                }
                if flags.can_move {
                    m.control_dependent = false;
                }
            }
            let r = self.proc.append(b, r);
            let r = if ty == Type::I64 && mem != Type::I64 { self.raw(Opcode::SExt32, BType::Int64, &[r]) } else { r };
            self.out(r, ty, InstructionData::Other)
        }

        pub fn finalize(&mut self, _frontend: super::isa::TargetFrontendConfig) {
            if let Ok(mut s) = self.syms.lock() {
                s.insts = self.func.dfg.insts.0.len();
            }
            for i in 0..self.blocks.len() {
                if !self.func.layout.inserted[i] {
                    let gets: Vec<ValueId> = self.blocks[i].params.iter().map(|p| p.1).collect();
                    for g in gets {
                        if self.proc.value(g).owner.is_none() {
                            self.proc.delete_value(g);
                        }
                    }
                }
            }
            let Some(entry) = self.entry else { return };
            let root = self.root;
            let o = Origin::default();
            let params: Vec<(VariableId, ValueId)> = self.blocks[entry.0 as usize].params.clone();
            let tys: Vec<Type> = self.func.signature.params.iter().map(|p| p.value_type).collect();
            let locs = arg_locations(&tys);
            for (i, loc) in locs.into_iter().enumerate() {
                let ty = tys[i];
                let v = match loc {
                    ArgLoc::Gpr(r) => {
                        let a = self.proc.add_argument_reg(o, Reg::gpr(r));
                        let a = self.proc.append(root, a);
                        if ty == Type::I64 {
                            a
                        } else {
                            let t = self.proc.append_typed(root, Opcode::Trunc, BType::Int32, o, &[a]);
                            if ty.narrow() {
                                let m = self.proc.append_const32(root, o, ty.mask() as i32);
                                self.proc.append_typed(root, Opcode::BitAnd, BType::Int32, o, &[t, m])
                            } else {
                                t
                            }
                        }
                    }
                    ArgLoc::Fpr(r) => {
                        let a = self.proc.add_argument_reg(o, Reg::fpr(r));
                        let a = self.proc.append(root, a);
                        if ty == Type::F32 {
                            let bits = self.proc.append_typed(root, Opcode::BitwiseCast, BType::Int64, o, &[a]);
                            let low = self.proc.append_typed(root, Opcode::Trunc, BType::Int32, o, &[bits]);
                            self.proc.append_typed(root, Opcode::BitwiseCast, BType::Float, o, &[low])
                        } else {
                            a
                        }
                    }
                    ArgLoc::Stack(off) => {
                        let fp = self.proc.add_frame_pointer(o);
                        let fp = self.proc.append(root, fp);
                        let mem = if ty.narrow() { Type::I32 } else { ty };
                        let l = self.proc.append_load(root, Opcode::Load, bty(mem), o, fp, off);
                        if ty.narrow() {
                            let m = self.proc.append_const32(root, o, ty.mask() as i32);
                            self.proc.append_typed(root, Opcode::BitAnd, BType::Int32, o, &[l, m])
                        } else {
                            l
                        }
                    }
                };
                let s = self.proc.add_set(o, params[i].0, v);
                self.proc.append(root, s);
            }
            let t = FrequentedBlock::new(self.blocks[entry.0 as usize].id);
            self.proc.append_jump(root, o, t);
        }
    }

    fn late_c_call(jit: &mut dyn overture_air::masm::MacroAssembler, syms: &Arc<Mutex<Syms>>, sym: u32, arg: overture_air::reg::Reg, ret: Option<(overture_air::reg::GPRReg, bool)>) {
        use overture_air::masm::{Address, TrustedImm32};
        use overture_air::reg::{x86, FPRReg, GPRInfo, GPRReg, Reg as AReg, STACK_POINTER_REGISTER};
        use overture_air::width::Width;
        let gprs: &[GPRReg] = if cfg!(windows) {
            &[x86::EAX, x86::ECX, x86::EDX, x86::R8, x86::R9, x86::R10, x86::R11]
        } else {
            &[x86::EAX, x86::ECX, x86::EDX, x86::ESI, x86::EDI, x86::R8, x86::R9, x86::R10, x86::R11]
        };
        let fprs: u8 = if cfg!(windows) { 6 } else { 16 };
        let mut saves: Vec<AReg> = gprs.iter().filter(|r| ret.is_none_or(|(d, _)| d != **r)).map(|r| AReg::from(*r)).collect();
        saves.extend((0..fprs).map(|i| AReg::from(FPRReg(i))));
        let shadow: i32 = if cfg!(windows) { 32 } else { 0 };
        let area = shadow + ((saves.len() as i32 * 8 + 15) & !15);
        let slot = |i: usize| Address { base: STACK_POINTER_REGISTER, offset: shadow + 8 * i as i32 };
        jit.sub_ptr_imm(TrustedImm32(area), STACK_POINTER_REGISTER);
        for (i, r) in saves.iter().enumerate() {
            jit.store_width(Width::W64, *r, slot(i));
        }
        if arg.is_fpr() {
            if arg.fpr() != FPRReg(0) {
                jit.move_double_reg(arg.fpr(), FPRReg(0));
            }
        } else if arg.gpr() != GPRInfo::ARGUMENT_GPRS[0] {
            jit.move_reg(arg.gpr(), GPRInfo::ARGUMENT_GPRS[0]);
        }
        if crate::b3emit::backend::symbol_address_into(jit, syms, sym, x86::EAX) {
            jit.call_reg(x86::EAX);
        } else {
            jit.breakpoint();
        }
        match ret {
            Some((dest, true)) => jit.move_reg(x86::EAX, dest),
            Some((dest, false)) => jit.zero_extend32_to_word_r_r(x86::EAX, dest),
            None => {}
        }
        for (i, r) in saves.iter().enumerate() {
            jit.load_width(Width::W64, slot(i), *r);
        }
        jit.add_ptr_imm(TrustedImm32(area), STACK_POINTER_REGISTER);
    }

    pub enum ArgLoc {
        Gpr(u8),
        Fpr(u8),
        Stack(i32),
    }

    pub fn arg_locations(tys: &[Type]) -> Vec<ArgLoc> {
        let mut out = Vec::with_capacity(tys.len());
        if cfg!(windows) {
            const G: [u8; 4] = [1, 2, 8, 9];
            for (i, t) in tys.iter().enumerate() {
                out.push(if i < 4 {
                    if t.is_float() {
                        ArgLoc::Fpr(i as u8)
                    } else {
                        ArgLoc::Gpr(G[i])
                    }
                } else {
                    ArgLoc::Stack(16 + 8 * i as i32)
                });
            }
        } else {
            const G: [u8; 6] = [7, 6, 2, 1, 8, 9];
            let (mut gi, mut fi, mut si) = (0usize, 0u8, 0i32);
            for t in tys {
                if t.is_float() && fi < 8 {
                    out.push(ArgLoc::Fpr(fi));
                    fi += 1;
                } else if !t.is_float() && gi < 6 {
                    out.push(ArgLoc::Gpr(G[gi]));
                    gi += 1;
                } else {
                    out.push(ArgLoc::Stack(16 + 8 * si));
                    si += 1;
                }
            }
        }
        out
    }

    pub struct Switch {
        entries: Vec<(u128, Block)>,
    }

    impl Default for Switch {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Switch {
        pub fn new() -> Self {
            Switch { entries: Vec::new() }
        }

        pub fn set_entry(&mut self, k: u128, b: Block) {
            self.entries.push((k, b));
        }

        pub fn emit(self, fb: &mut FunctionBuilder, val: Value, default: Block) {
            let x = fb.id(val);
            let cb = fb.blk();
            let o = fb.origin;
            fb.proc.append_switch(cb, o, x);
            for (k, b) in &self.entries {
                let t = fb.target(*b);
                fb.proc.switch_append_case(cb, *k as i64, t);
            }
            let d = fb.target(default);
            fb.proc.switch_set_fall_through(cb, d);
            fb.push_inst(InstructionData::Other, Vec::new());
        }
    }
}
