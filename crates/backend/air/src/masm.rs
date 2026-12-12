// Ported from JavaScriptCore assembler/MacroAssembler.h, AbstractMacroAssembler.h and MacroAssemblerX86Common.h, BSD-2-Clause, Copyright Apple Inc.

use crate::reg::{FPRReg, GPRReg, Reg, RegisterAtOffsetList};

pub type RegisterID = GPRReg;
pub type FPRegisterID = FPRReg;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct TrustedImm32(pub i32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct TrustedImm64(pub i64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct TrustedImmPtr(pub usize);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct V128 {
    pub u64x2: [u64; 2],
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Address {
    pub base: RegisterID,
    pub offset: i32,
}

impl Address {
    pub fn new(base: RegisterID, offset: i32) -> Self {
        Address { base, offset }
    }

    pub fn with_offset(self, additional: i32) -> Self {
        Address { base: self.base, offset: self.offset + additional }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum Scale {
    #[default]
    TimesOne = 0,
    TimesTwo = 1,
    TimesFour = 2,
    TimesEight = 3,
}

impl Scale {
    pub fn from_log(log: u32) -> Scale {
        match log {
            0 => Scale::TimesOne,
            1 => Scale::TimesTwo,
            2 => Scale::TimesFour,
            3 => Scale::TimesEight,
            _ => panic!("bad scale"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum Extend {
    ZExt32 = 0,
    SExt32 = 1,
    #[default]
    None = 2,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct BaseIndex {
    pub base: RegisterID,
    pub index: RegisterID,
    pub scale: Scale,
    pub offset: i32,
    pub extend: Extend,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PreIndexAddress {
    pub base: RegisterID,
    pub index: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PostIndexAddress {
    pub base: RegisterID,
    pub index: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum RelationalCondition {
    Equal,
    NotEqual,
    Above,
    AboveOrEqual,
    Below,
    BelowOrEqual,
    GreaterThan,
    GreaterThanOrEqual,
    LessThan,
    LessThanOrEqual,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum ResultCondition {
    Overflow,
    Signed,
    PositiveOrZero,
    Zero,
    NonZero,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum DoubleCondition {
    DoubleEqualAndOrdered,
    DoubleNotEqualAndOrdered,
    DoubleGreaterThanAndOrdered,
    DoubleGreaterThanOrEqualAndOrdered,
    DoubleLessThanAndOrdered,
    DoubleLessThanOrEqualAndOrdered,
    DoubleEqualOrUnordered,
    DoubleNotEqualOrUnordered,
    DoubleGreaterThanOrUnordered,
    DoubleGreaterThanOrEqualOrUnordered,
    DoubleLessThanOrUnordered,
    DoubleLessThanOrEqualOrUnordered,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum StatusCondition {
    Success,
    Failure,
}

impl RelationalCondition {
    pub fn from_u8(v: u8) -> Self {
        use RelationalCondition::*;
        [Equal, NotEqual, Above, AboveOrEqual, Below, BelowOrEqual, GreaterThan, GreaterThanOrEqual, LessThan, LessThanOrEqual]
            [v as usize]
    }
}

impl ResultCondition {
    pub fn from_u8(v: u8) -> Self {
        use ResultCondition::*;
        [Overflow, Signed, PositiveOrZero, Zero, NonZero][v as usize]
    }
}

impl DoubleCondition {
    pub fn from_u8(v: u8) -> Self {
        use DoubleCondition::*;
        [
            DoubleEqualAndOrdered,
            DoubleNotEqualAndOrdered,
            DoubleGreaterThanAndOrdered,
            DoubleGreaterThanOrEqualAndOrdered,
            DoubleLessThanAndOrdered,
            DoubleLessThanOrEqualAndOrdered,
            DoubleEqualOrUnordered,
            DoubleNotEqualOrUnordered,
            DoubleGreaterThanOrUnordered,
            DoubleGreaterThanOrEqualOrUnordered,
            DoubleLessThanOrUnordered,
            DoubleLessThanOrEqualOrUnordered,
        ][v as usize]
    }
}

impl StatusCondition {
    pub fn from_u8(v: u8) -> Self {
        if v == 0 {
            StatusCondition::Success
        } else {
            StatusCondition::Failure
        }
    }
}

pub fn invert_relational(cond: RelationalCondition) -> RelationalCondition {
    use RelationalCondition::*;
    match cond {
        Equal => NotEqual,
        NotEqual => Equal,
        Above => BelowOrEqual,
        AboveOrEqual => Below,
        Below => AboveOrEqual,
        BelowOrEqual => Above,
        GreaterThan => LessThanOrEqual,
        GreaterThanOrEqual => LessThan,
        LessThan => GreaterThanOrEqual,
        LessThanOrEqual => GreaterThan,
    }
}

pub fn flip_relational(cond: RelationalCondition) -> RelationalCondition {
    use RelationalCondition::*;
    match cond {
        Equal | NotEqual => cond,
        Above => Below,
        AboveOrEqual => BelowOrEqual,
        Below => Above,
        BelowOrEqual => AboveOrEqual,
        GreaterThan => LessThan,
        GreaterThanOrEqual => LessThanOrEqual,
        LessThan => GreaterThan,
        LessThanOrEqual => GreaterThanOrEqual,
    }
}

pub fn is_signed(cond: RelationalCondition) -> bool {
    use RelationalCondition::*;
    matches!(cond, GreaterThan | GreaterThanOrEqual | LessThan | LessThanOrEqual)
}

pub fn is_unsigned(cond: RelationalCondition) -> bool {
    use RelationalCondition::*;
    matches!(cond, Above | AboveOrEqual | Below | BelowOrEqual)
}

pub fn is_invertible(cond: ResultCondition) -> bool {
    matches!(cond, ResultCondition::Zero | ResultCondition::NonZero | ResultCondition::Signed | ResultCondition::PositiveOrZero)
}

pub fn invert_result(cond: ResultCondition) -> ResultCondition {
    use ResultCondition::*;
    match cond {
        Zero => NonZero,
        NonZero => Zero,
        Signed => PositiveOrZero,
        PositiveOrZero => Signed,
        Overflow => panic!("cannot invert Overflow"),
    }
}

pub fn invert_double(cond: DoubleCondition) -> DoubleCondition {
    use DoubleCondition::*;
    match cond {
        DoubleEqualAndOrdered => DoubleNotEqualOrUnordered,
        DoubleNotEqualAndOrdered => DoubleEqualOrUnordered,
        DoubleGreaterThanAndOrdered => DoubleLessThanOrEqualOrUnordered,
        DoubleGreaterThanOrEqualAndOrdered => DoubleLessThanOrUnordered,
        DoubleLessThanAndOrdered => DoubleGreaterThanOrEqualOrUnordered,
        DoubleLessThanOrEqualAndOrdered => DoubleGreaterThanOrUnordered,
        DoubleEqualOrUnordered => DoubleNotEqualAndOrdered,
        DoubleNotEqualOrUnordered => DoubleEqualAndOrdered,
        DoubleGreaterThanOrUnordered => DoubleLessThanOrEqualAndOrdered,
        DoubleGreaterThanOrEqualOrUnordered => DoubleLessThanAndOrdered,
        DoubleLessThanOrUnordered => DoubleGreaterThanOrEqualAndOrdered,
        DoubleLessThanOrEqualOrUnordered => DoubleGreaterThanAndOrdered,
    }
}

pub fn invert_status(cond: StatusCondition) -> StatusCondition {
    match cond {
        StatusCondition::Success => StatusCondition::Failure,
        StatusCondition::Failure => StatusCondition::Success,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum SimdLane {
    #[default]
    V128,
    I8x16,
    I16x8,
    I32x4,
    I64x2,
    F32x4,
    F64x2,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum SimdSignMode {
    #[default]
    None,
    Signed,
    Unsigned,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct SimdInfo {
    pub lane: SimdLane,
    pub sign_mode: SimdSignMode,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Label {
    pub offset: u32,
}

impl Default for Label {
    fn default() -> Self {
        Label { offset: u32::MAX }
    }
}

impl Label {
    pub fn is_set(&self) -> bool {
        self.offset != u32::MAX
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Jump {
    pub id: u32,
}

impl Default for Jump {
    fn default() -> Self {
        Jump { id: u32::MAX }
    }
}

impl Jump {
    pub fn is_set(&self) -> bool {
        self.id != u32::MAX
    }

    pub fn link(self, jit: &mut dyn MacroAssembler) {
        jit.link_jump(self);
    }

    pub fn link_to(self, label: Label, jit: &mut dyn MacroAssembler) {
        jit.link_jump_to(self, label);
    }
}

#[derive(Clone, Default, Debug)]
pub struct JumpList {
    pub jumps: Vec<Jump>,
}

impl JumpList {
    pub fn append(&mut self, jump: Jump) {
        if jump.is_set() {
            self.jumps.push(jump);
        }
    }

    pub fn link(&mut self, jit: &mut dyn MacroAssembler) {
        for jump in self.jumps.drain(..) {
            jit.link_jump(jump);
        }
    }

    pub fn link_to(&mut self, label: Label, jit: &mut dyn MacroAssembler) {
        for jump in self.jumps.drain(..) {
            jit.link_jump_to(jump, label);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.jumps.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct DataLabelPtr {
    pub offset: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Call {
    pub offset: u32,
    pub flags: u8,
}

pub use overture_assembler::link_buffer::{LinkTask, Linker};
pub use overture_assembler::relocation::{RelocationKind, Symbol};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct CpuFeatureSet {
    pub avx: bool,
    pub lse: bool,
    pub sha3: bool,
}

impl CpuFeatureSet {
    pub fn supports_avx(&self) -> bool {
        self.avx
    }

    pub fn supports_lse(&self) -> bool {
        self.lse
    }

    pub fn supports_sha3(&self) -> bool {
        self.sha3
    }
}

include!(concat!(env!("OUT_DIR"), "/air_masm_ops.rs"));

pub trait MacroAssembler: MacroAssemblerOps {
    fn label(&mut self) -> Label;
    fn label_ignoring_watchpoints(&mut self) -> Label {
        self.label()
    }
    fn link_jump(&mut self, jump: Jump);
    fn link_jump_to(&mut self, jump: Jump, label: Label);
    fn ret(&mut self);
    fn emit_function_prologue(&mut self);
    fn push_frame_record(&mut self);
    fn emit_function_epilogue(&mut self);
    fn emit_function_epilogue_with_empty_frame(&mut self);
    fn add_ptr_imm(&mut self, imm: TrustedImm32, dest: RegisterID);
    fn sub_ptr_imm(&mut self, imm: TrustedImm32, dest: RegisterID);
    fn add_ptr_imm_rr(&mut self, imm: TrustedImm32, src: RegisterID, dest: RegisterID);
    fn emit_save(&mut self, list: &RegisterAtOffsetList);
    fn emit_restore(&mut self, list: &RegisterAtOffsetList);
    fn call_reg(&mut self, target: RegisterID);
    fn call_address(&mut self, target: Address);
    fn move_imm_ptr(&mut self, imm: TrustedImmPtr, dest: RegisterID);
    fn move_reg(&mut self, src: RegisterID, dest: RegisterID);
    fn move_double_reg(&mut self, src: FPRegisterID, dest: FPRegisterID);
    fn move_vector_reg(&mut self, src: FPRegisterID, dest: FPRegisterID);
    fn swap_reg(&mut self, a: RegisterID, b: RegisterID);
    fn swap_double_reg(&mut self, a: FPRegisterID, b: FPRegisterID);
    fn load_width(&mut self, width: crate::width::Width, src: Address, dest: Reg);
    fn store_width(&mut self, width: crate::width::Width, src: Reg, dest: Address);
    fn store_imm_width(&mut self, width: crate::width::Width, imm: TrustedImm64, dest: Address);
    fn load_ptr(&mut self, src: Address, dest: RegisterID);
    fn store_ptr(&mut self, src: RegisterID, dest: Address);
    fn push_reg(&mut self, reg: RegisterID);
    fn pop_reg(&mut self, reg: RegisterID);
    fn breakpoint(&mut self);
    fn move_with_patch_ptr(&mut self, initial: TrustedImmPtr, dest: RegisterID) -> DataLabelPtr;
    fn move_pc_relative_address(&mut self, dest: RegisterID) -> Label;
    fn move_pc_relative_address_far(&mut self, dest: RegisterID) -> Label;
    fn near_call(&mut self) -> Call;
    fn near_tail_call(&mut self) -> Call;
    fn far_jump_reg(&mut self, target: RegisterID);
    fn far_jump_base_index(&mut self, target: BaseIndex);
    fn add_link_task(&mut self, task: LinkTask);
    fn truncate_double_to_int32(&mut self, src: FPRegisterID, dest: RegisterID);
    fn truncate_double_to_int64(&mut self, src: FPRegisterID, dest: RegisterID);
    fn truncate_float_to_int32(&mut self, src: FPRegisterID, dest: RegisterID);
    fn truncate_float_to_int64(&mut self, src: FPRegisterID, dest: RegisterID);
    fn branch_truncate_double_to_int32(&mut self, src: FPRegisterID, dest: RegisterID, branch_if_failed: bool) -> Jump;
}

pub fn data_label_ptr_to_asm(label: DataLabelPtr) -> overture_assembler::DataLabelPtr {
    overture_assembler::DataLabelPtr { label: overture_assembler::buffer::AssemblerLabel::new(label.offset) }
}

pub fn call_to_asm(call: Call) -> overture_assembler::Call {
    overture_assembler::Call::new(overture_assembler::buffer::AssemblerLabel::new(call.offset), call.flags)
}

pub fn label_to_asm(label: Label) -> overture_assembler::Label {
    overture_assembler::Label { label: overture_assembler::buffer::AssemblerLabel::new(label.offset) }
}
