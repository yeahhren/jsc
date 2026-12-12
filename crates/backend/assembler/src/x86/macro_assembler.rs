// Ported from JavaScriptCore assembler/MacroAssemblerX86_64.h and MacroAssemblerX86_64.cpp, BSD-2-Clause, Copyright Apple Inc.

#![allow(non_upper_case_globals)]

use super::assembler::{Condition, X86Assembler};
use super::registers::{RegisterID, XMMRegisterID};
use crate::abstract_masm::{
    self, Call, ConvertibleLoadLabel, DataLabel32, DataLabelCompact, DataLabelPtr, Jump, JumpLinker, JumpList, Label,
    PatchableJump, Scale, TrustedImm32, TrustedImm64, TrustedImmPtr,
};
use crate::buffer::AssemblerLabel;
use crate::cpu::CpuFeatures;
use crate::relocation::{ObjectRelocationKind, PCRelativeReach, RelocationKind};

type R = RegisterID;
type F = XMMRegisterID;
pub type FPRegisterID = XMMRegisterID;
pub type Address = abstract_masm::Address<RegisterID>;
pub type BaseIndex = abstract_masm::BaseIndex<RegisterID>;
pub type ExtendedAddress = abstract_masm::ExtendedAddress<RegisterID>;
pub use abstract_masm::AbsoluteAddress;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RelationalCondition(pub Condition);

impl RelationalCondition {
    pub const Equal: Self = Self(Condition::E);
    pub const NotEqual: Self = Self(Condition::NE);
    pub const Above: Self = Self(Condition::A);
    pub const AboveOrEqual: Self = Self(Condition::AE);
    pub const Below: Self = Self(Condition::B);
    pub const BelowOrEqual: Self = Self(Condition::BE);
    pub const GreaterThan: Self = Self(Condition::G);
    pub const GreaterThanOrEqual: Self = Self(Condition::GE);
    pub const LessThan: Self = Self(Condition::L);
    pub const LessThanOrEqual: Self = Self(Condition::LE);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResultCondition(pub Condition);

impl ResultCondition {
    pub const Overflow: Self = Self(Condition::O);
    pub const Signed: Self = Self(Condition::S);
    pub const PositiveOrZero: Self = Self(Condition::NS);
    pub const Zero: Self = Self(Condition::E);
    pub const NonZero: Self = Self(Condition::NE);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DoubleCondition(pub u8);

pub const DoubleConditionBitInvert: u8 = 0x10;
pub const DoubleConditionBitSpecial: u8 = 0x20;
pub const DoubleConditionBits: u8 = DoubleConditionBitInvert | DoubleConditionBitSpecial;

impl DoubleCondition {
    pub const DoubleEqualAndOrdered: Self = Self(Condition::E as u8 | DoubleConditionBitSpecial);
    pub const DoubleNotEqualAndOrdered: Self = Self(Condition::NE as u8);
    pub const DoubleGreaterThanAndOrdered: Self = Self(Condition::A as u8);
    pub const DoubleGreaterThanOrEqualAndOrdered: Self = Self(Condition::AE as u8);
    pub const DoubleLessThanAndOrdered: Self = Self(Condition::A as u8 | DoubleConditionBitInvert);
    pub const DoubleLessThanOrEqualAndOrdered: Self = Self(Condition::AE as u8 | DoubleConditionBitInvert);
    pub const DoubleEqualOrUnordered: Self = Self(Condition::E as u8);
    pub const DoubleNotEqualOrUnordered: Self = Self(Condition::NE as u8 | DoubleConditionBitSpecial);
    pub const DoubleGreaterThanOrUnordered: Self = Self(Condition::B as u8 | DoubleConditionBitInvert);
    pub const DoubleGreaterThanOrEqualOrUnordered: Self = Self(Condition::BE as u8 | DoubleConditionBitInvert);
    pub const DoubleLessThanOrUnordered: Self = Self(Condition::B as u8);
    pub const DoubleLessThanOrEqualOrUnordered: Self = Self(Condition::BE as u8);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusCondition {
    Success,
    Failure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchTruncateType {
    BranchIfTruncateFailed,
    BranchIfTruncateSuccessful,
}

#[derive(Clone, Copy, Debug)]
pub enum Mem {
    A(Address),
    B(BaseIndex),
}

impl From<Address> for Mem {
    fn from(a: Address) -> Mem {
        Mem::A(a)
    }
}

impl From<BaseIndex> for Mem {
    fn from(b: BaseIndex) -> Mem {
        Mem::B(b)
    }
}

impl Mem {
    pub fn with_offset(self, d: i32) -> Mem {
        match self {
            Mem::A(a) => Mem::A(a.with_offset(d)),
            Mem::B(b) => Mem::B(b.with_offset(d)),
        }
    }

    pub fn with_swapped_register(self, l: R, r: R) -> Mem {
        match self {
            Mem::A(a) => Mem::A(a.with_swapped_register(l, r)),
            Mem::B(b) => Mem::B(b.with_swapped_register(l, r)),
        }
    }
}

macro_rules! mem_op {
    ($s:ident, $mem:expr, $fa:ident, $fb:ident, [$($pre:expr),*], [$($post:expr),*]) => {
        match $mem {
            Mem::A(a) => $s.assembler.$fa($($pre,)* a.offset, a.base $(, $post)*),
            Mem::B(b) => $s.assembler.$fb($($pre,)* b.offset, b.base, b.index, b.scale as i32 $(, $post)*),
        }
    };
}

macro_rules! mem_forms {
    ($m:ident, $b:ident, $inner:ident, [$($pre:ident : $pty:ty),*], [$($arg:ident : $ty:ty),*] $(, $ret:ty)?) => {
        pub fn $m(&mut self, $($pre: $pty,)* address: Address $(, $arg: $ty)*) $(-> $ret)? {
            self.$inner($($pre,)* Mem::A(address) $(, $arg)*)
        }
        pub fn $b(&mut self, $($pre: $pty,)* address: BaseIndex $(, $arg: $ty)*) $(-> $ret)? {
            self.$inner($($pre,)* Mem::B(address) $(, $arg)*)
        }
    };
}

pub const REPATCH_OFFSET_CALL_R11: i32 = 3;
pub const REPATCH_OFFSET_CALL_R11_THROUGH_MEMORY: i32 = 3;
pub const PATCHABLE_NUMBER_PLACEHOLDER: i32 = 0x7fff_ffff;
pub const NEAR_JUMP_RANGE: i64 = 2 * 1024 * 1024 * 1024;
pub const SHORT_JUMP_REACH: i64 = 128;

#[derive(Clone, Debug)]
pub struct MacroAssemblerX86_64 {
    pub assembler: X86Assembler,
    pub features: CpuFeatures,
    allow_scratch_register: bool,
    pub records_process_addresses: bool,
    shortens_jumps: bool,
    link_tasks: crate::link_buffer::LinkTasks,
}

impl Default for MacroAssemblerX86_64 {
    fn default() -> Self {
        Self::new()
    }
}

impl JumpLinker for MacroAssemblerX86_64 {
    fn link_jump_to(&mut self, jump: &Jump, to: AssemblerLabel) {
        self.assembler.link_jump(jump.label, to);
    }

    fn current_label(&mut self) -> Label {
        self.label()
    }
}

impl MacroAssemblerX86_64 {
    pub const SCRATCH_REGISTER: R = R::R11;
    pub const STACK_POINTER_REGISTER: R = R::Esp;
    pub const FRAME_POINTER_REGISTER: R = R::Ebp;
    pub const FP_TEMP_REGISTER: F = F::Xmm15;
    pub const MAXIMUM_COMPACT_PTR_ALIGNED_ADDRESS_OFFSET: i32 = 127;
    pub const NUMBER_OF_REGISTERS: u32 = 16;
    pub const NUMBER_OF_FP_REGISTERS: u32 = 16;

    pub fn new() -> Self {
        Self::with_features(CpuFeatures::host())
    }

    pub fn with_features(features: CpuFeatures) -> Self {
        MacroAssemblerX86_64 { assembler: X86Assembler::new(), features, allow_scratch_register: true, records_process_addresses: false, shortens_jumps: false, link_tasks: Default::default() }
    }

    pub fn add_link_task(&mut self, task: crate::link_buffer::LinkTask) {
        self.link_tasks.0.push(task);
    }

    pub fn set_shortens_jumps(&mut self, shortens_jumps: bool) {
        self.shortens_jumps = shortens_jumps;
        self.assembler.set_records_jumps(shortens_jumps);
    }

    pub fn shortens_jumps(&self) -> bool {
        self.shortens_jumps
    }

    pub fn scratch_register(&self) -> R {
        debug_assert!(self.allow_scratch_register);
        Self::SCRATCH_REGISTER
    }

    pub fn set_allow_scratch_register(&mut self, allow: bool) -> bool {
        std::mem::replace(&mut self.allow_scratch_register, allow)
    }

    pub fn supports_avx(&self) -> bool {
        self.features.avx
    }

    pub fn supports_avx2(&self) -> bool {
        self.features.avx2
    }

    pub fn supports_sse4_1(&self) -> bool {
        self.features.sse4_1
    }

    pub fn supports_sse3(&self) -> bool {
        self.features.sse3
    }

    pub fn supports_supplemental_sse3(&self) -> bool {
        self.features.ssse3
    }

    pub fn supports_floating_point_rounding(&self) -> bool {
        self.features.sse4_1
    }

    pub fn supports_count_population(&self) -> bool {
        self.features.popcnt
    }

    pub fn supports_lzcnt(&self) -> bool {
        self.features.lzcnt
    }

    pub fn supports_bmi1(&self) -> bool {
        self.features.bmi1
    }

    pub fn supports_float16(&self) -> bool {
        self.features.f16c
    }

    pub fn is_compact_ptr_aligned_address_offset(value: isize) -> bool {
        (-128..=127).contains(&value)
    }

    pub fn code_size(&self) -> usize {
        self.assembler.code_size()
    }

    pub fn label(&mut self) -> Label {
        Label { label: self.assembler.label() }
    }

    pub fn label_ignoring_watchpoints(&self) -> Label {
        Label { label: self.assembler.label_ignoring_watchpoints() }
    }

    pub fn watchpoint_label(&mut self) -> Label {
        Label { label: self.assembler.label_for_watchpoint() }
    }

    pub fn align(&mut self) -> Label {
        Label { label: self.assembler.align(16) }
    }

    pub fn align_to(&mut self, alignment: usize) -> Label {
        Label { label: self.assembler.align(alignment) }
    }

    pub fn pad_before_patch(&mut self) {
        self.assembler.label();
    }

    pub fn difference_between(from: Label, to: Label) -> isize {
        to.label.offset() as isize - from.label.offset() as isize
    }

    pub fn x86_condition(cond: RelationalCondition) -> Condition {
        cond.0
    }

    pub fn x86_result_condition(cond: ResultCondition) -> Condition {
        cond.0
    }

    pub fn x86_status_condition(cond: StatusCondition) -> Condition {
        match cond {
            StatusCondition::Success => Condition::E,
            StatusCondition::Failure => Condition::NE,
        }
    }

    pub fn invert(cond: RelationalCondition) -> RelationalCondition {
        RelationalCondition(cond.0.invert())
    }

    pub fn invert_result(cond: ResultCondition) -> ResultCondition {
        ResultCondition(cond.0.invert())
    }

    pub fn invert_double(cond: DoubleCondition) -> DoubleCondition {
        DoubleCondition(cond.0 ^ 1)
    }

    pub fn is_invertible(cond: ResultCondition) -> bool {
        matches!(cond, ResultCondition::Zero | ResultCondition::NonZero | ResultCondition::Signed | ResultCondition::PositiveOrZero)
    }

    pub fn commute(cond: RelationalCondition) -> RelationalCondition {
        match cond {
            RelationalCondition::Above => RelationalCondition::Below,
            RelationalCondition::AboveOrEqual => RelationalCondition::BelowOrEqual,
            RelationalCondition::Below => RelationalCondition::Above,
            RelationalCondition::BelowOrEqual => RelationalCondition::AboveOrEqual,
            RelationalCondition::GreaterThan => RelationalCondition::LessThan,
            RelationalCondition::GreaterThanOrEqual => RelationalCondition::LessThanOrEqual,
            RelationalCondition::LessThan => RelationalCondition::GreaterThan,
            RelationalCondition::LessThanOrEqual => RelationalCondition::GreaterThanOrEqual,
            c => c,
        }
    }

    pub fn commute_compare_to_zero_into_test(cond: RelationalCondition) -> Option<ResultCondition> {
        match cond {
            RelationalCondition::Equal => Some(ResultCondition::Zero),
            RelationalCondition::NotEqual => Some(ResultCondition::NonZero),
            RelationalCondition::LessThan => Some(ResultCondition::Signed),
            RelationalCondition::GreaterThanOrEqual => Some(ResultCondition::PositiveOrZero),
            _ => None,
        }
    }

    pub(crate) fn jcc(&mut self, cond: Condition) -> Jump {
        Jump::new(self.assembler.j_cc(cond))
    }

    pub fn add32_rr(&mut self, src: R, dest: R) {
        self.assembler.addl_rr(src, dest);
    }

    pub fn add32_ir(&mut self, imm: TrustedImm32, dest: R) {
        if imm.0 == 1 {
            self.assembler.inc_r(dest);
        } else {
            self.assembler.addl_ir(imm.0, dest);
        }
    }

    pub fn add32_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.addl_im(imm.0, address.offset, address.base);
    }

    pub fn add32_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        self.assembler.addl_im_bi(imm.0, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn add32_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
        self.add32_im(imm, Address::new(Self::SCRATCH_REGISTER, 0));
    }

    pub fn add32_mr(&mut self, src: Address, dest: R) {
        self.assembler.addl_mr(src.offset, src.base, dest);
    }

    pub fn add32_br(&mut self, src: BaseIndex, dest: R) {
        self.assembler.addl_mr_bi(src.offset, src.base, src.index, src.scale as i32, dest);
    }

    pub fn add32_rm(&mut self, src: R, dest: Address) {
        self.assembler.addl_rm(src, dest.offset, dest.base);
    }

    pub fn add32_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.addl_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn add32_rrr(&mut self, a: R, b: R, dest: R) {
        self.x86_lea32_br(BaseIndex::new(a, b, Scale::TimesOne, 0), dest);
    }

    pub fn x86_lea32_br(&mut self, index: BaseIndex, dest: R) {
        if index.scale == Scale::TimesOne && index.offset == 0 {
            if index.base == dest {
                self.add32_rr(index.index, dest);
                return;
            }
            if index.index == dest {
                self.add32_rr(index.base, dest);
                return;
            }
        }
        self.assembler.leal_mr_bi(index.offset, index.base, index.index, index.scale as i32, dest);
    }

    pub fn add32_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if imm.0 == 0 {
            self.zero_extend32_to_word_rr(src, dest);
            return;
        }
        if src == dest {
            self.add32_ir(imm, dest);
            return;
        }
        self.assembler.leal_mr(imm.0, src, dest);
    }

    pub fn add32_mrr(&mut self, op1: Address, op2: R, dest: R) {
        if op2 == dest {
            self.add32_mr(op1, dest);
        } else if op1.base == dest {
            self.load32_mr(op1, dest);
            self.add32_rr(op2, dest);
        } else {
            self.zero_extend32_to_word_rr(op2, dest);
            self.add32_mr(op1, dest);
        }
    }

    pub fn add32_rmr(&mut self, op1: R, op2: Address, dest: R) {
        self.add32_mrr(op2, op1, dest);
    }

    pub fn add8_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        self.assembler.addb_im_bi(imm.0 as i8 as i32, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn add8_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.addb_im(imm.0 as i8 as i32, address.offset, address.base);
    }

    pub fn add8_rm(&mut self, src: R, address: Address) {
        self.assembler.addb_rm(src, address.offset, address.base);
    }

    pub fn add16_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.addw_im(imm.0 as i16 as i32, address.offset, address.base);
    }

    pub fn add16_rm(&mut self, src: R, address: Address) {
        self.assembler.addw_rm(src, address.offset, address.base);
    }

    pub fn and32_rr(&mut self, src: R, dest: R) {
        self.assembler.andl_rr(src, dest);
    }

    pub fn and32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.andl_ir(imm.0, dest);
    }

    pub fn and32_rm(&mut self, src: R, dest: Address) {
        self.assembler.andl_rm(src, dest.offset, dest.base);
    }

    pub fn and32_mr(&mut self, src: Address, dest: R) {
        self.assembler.andl_mr(src.offset, src.base, dest);
    }

    pub fn and32_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.andl_im(imm.0, address.offset, address.base);
    }

    pub fn and32_rrr(&mut self, op1: R, op2: R, dest: R) {
        if op1 == op2 {
            self.zero_extend32_to_word_rr(op1, dest);
        } else if op1 == dest {
            self.and32_rr(op2, dest);
        } else {
            self.move32_if_needed(op2, dest);
            self.and32_rr(op1, dest);
        }
    }

    pub fn and32_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        self.move32_if_needed(src, dest);
        self.and32_ir(imm, dest);
    }

    pub fn and16_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.andw_im(imm.0 as i16 as i32, address.offset, address.base);
    }

    pub fn and8_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.andb_im(imm.0 as i8 as i32, address.offset, address.base);
    }

    pub fn count_leading_zeros32_rr(&mut self, src: R, dst: R) {
        if self.supports_lzcnt() {
            self.assembler.lzcnt_rr(src, dst);
            return;
        }
        self.assembler.bsr_rr(src, dst);
        self.clz32_after_bsr(dst);
    }

    pub fn count_leading_zeros32_mr(&mut self, src: Address, dst: R) {
        if self.supports_lzcnt() {
            self.assembler.lzcnt_mr(src.offset, src.base, dst);
            return;
        }
        self.assembler.bsr_mr(src.offset, src.base, dst);
        self.clz32_after_bsr(dst);
    }

    fn clz32_after_bsr(&mut self, dst: R) {
        let src_is_non_zero = self.jcc(Condition::NE);
        self.move_ir(TrustedImm32(32), dst);
        let skip = self.jump();
        src_is_non_zero.link(self);
        self.xor32_ir(TrustedImm32(0x1f), dst);
        skip.link(self);
    }

    pub fn count_trailing_zeros32_rr(&mut self, src: R, dst: R) {
        if self.supports_bmi1() {
            self.assembler.tzcnt_rr(src, dst);
            return;
        }
        self.assembler.bsf_rr(src, dst);
        self.ctz_after_bsf(dst, 32);
    }

    fn ctz_after_bsf(&mut self, dst: R, bits: i32) {
        let src_is_non_zero = self.jcc(Condition::NE);
        self.move_ir(TrustedImm32(bits), dst);
        src_is_non_zero.link(self);
    }

    pub fn count_population32_rr(&mut self, src: R, dst: R) {
        self.assembler.popcnt_rr(src, dst);
    }

    pub fn count_population32_mr(&mut self, src: Address, dst: R) {
        self.assembler.popcnt_mr(src.offset, src.base, dst);
    }

    pub fn byte_swap32_r(&mut self, dst: R) {
        self.assembler.bswapl_r(dst);
    }

    pub fn byte_swap16_r(&mut self, dst: R) {
        self.assembler.rolw_i8r(8, dst);
        self.zero_extend16_to32_rr(dst, dst);
    }

    pub fn byte_swap64_r(&mut self, dst: R) {
        self.assembler.bswapq_r(dst);
    }

    pub fn illegal_instruction(&mut self) {
        self.assembler.illegal_instruction();
    }

    fn shift32_by_reg(&mut self, shift_amount: R, dest: R, emit: fn(&mut X86Assembler, R)) {
        if shift_amount == R::Ecx {
            emit(&mut self.assembler, dest);
        } else {
            debug_assert!(shift_amount != dest);
            self.swap_rr(shift_amount, R::Ecx);
            emit(&mut self.assembler, if dest == R::Ecx { shift_amount } else { dest });
            self.swap_rr(shift_amount, R::Ecx);
        }
    }

    fn shift32_3(&mut self, src: R, mut shift_amount: R, dest: R, emit: fn(&mut X86Assembler, R), w64: bool) {
        if shift_amount == dest {
            self.move_rr(shift_amount, Self::SCRATCH_REGISTER);
            shift_amount = Self::SCRATCH_REGISTER;
        }
        if w64 {
            self.move_rr(src, dest);
        } else {
            self.move32_if_needed(src, dest);
        }
        self.shift32_by_reg(shift_amount, dest, emit);
    }

    pub fn lshift32_rr(&mut self, shift_amount: R, dest: R) {
        self.shift32_by_reg(shift_amount, dest, X86Assembler::shll_cl_r);
    }

    pub fn lshift32_rrr(&mut self, src: R, shift_amount: R, dest: R) {
        self.shift32_3(src, shift_amount, dest, X86Assembler::shll_cl_r, false);
    }

    pub fn lshift32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.shll_i8r(imm.0, dest);
    }

    pub fn lshift32_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        if src != dest {
            self.move_rr(src, dest);
        }
        self.lshift32_ir(imm, dest);
    }

    pub fn rshift32_rr(&mut self, shift_amount: R, dest: R) {
        self.shift32_by_reg(shift_amount, dest, X86Assembler::sarl_cl_r);
    }

    pub fn rshift32_rrr(&mut self, src: R, shift_amount: R, dest: R) {
        self.shift32_3(src, shift_amount, dest, X86Assembler::sarl_cl_r, false);
    }

    pub fn rshift32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.sarl_i8r(imm.0, dest);
    }

    pub fn rshift32_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        self.move32_if_needed(src, dest);
        self.rshift32_ir(imm, dest);
    }

    pub fn urshift32_rr(&mut self, shift_amount: R, dest: R) {
        self.shift32_by_reg(shift_amount, dest, X86Assembler::shrl_cl_r);
    }

    pub fn urshift32_rrr(&mut self, src: R, shift_amount: R, dest: R) {
        self.shift32_3(src, shift_amount, dest, X86Assembler::shrl_cl_r, false);
    }

    pub fn urshift32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.shrl_i8r(imm.0, dest);
    }

    pub fn urshift32_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        self.move32_if_needed(src, dest);
        self.urshift32_ir(imm, dest);
    }

    pub fn rotate_right32_rr(&mut self, shift_amount: R, dest: R) {
        self.shift32_by_reg(shift_amount, dest, X86Assembler::rorl_cl_r);
    }

    pub fn rotate_right32_rrr(&mut self, src: R, shift_amount: R, dest: R) {
        self.shift32_3(src, shift_amount, dest, X86Assembler::rorl_cl_r, false);
    }

    pub fn rotate_right32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.rorl_i8r(imm.0, dest);
    }

    pub fn rotate_right32_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        self.move32_if_needed(src, dest);
        self.rotate_right32_ir(imm, dest);
    }

    pub fn rotate_left32_rr(&mut self, shift_amount: R, dest: R) {
        self.shift32_by_reg(shift_amount, dest, X86Assembler::roll_cl_r);
    }

    pub fn rotate_left32_rrr(&mut self, src: R, shift_amount: R, dest: R) {
        self.shift32_3(src, shift_amount, dest, X86Assembler::roll_cl_r, false);
    }

    pub fn rotate_left32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.roll_i8r(imm.0, dest);
    }

    pub fn rotate_left32_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        self.move32_if_needed(src, dest);
        self.rotate_left32_ir(imm, dest);
    }

    pub fn mul32_rr(&mut self, src: R, dest: R) {
        self.assembler.imull_rr(src, dest);
    }

    pub fn mul32_rrr(&mut self, src1: R, src2: R, dest: R) {
        if src2 == dest {
            self.assembler.imull_rr(src1, dest);
            return;
        }
        self.move32_if_needed(src1, dest);
        self.assembler.imull_rr(src2, dest);
    }

    pub fn mul32_mr(&mut self, src: Address, dest: R) {
        self.assembler.imull_mr(src.offset, src.base, dest);
    }

    pub fn mul32_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        self.assembler.imull_i32r(src, imm.0, dest);
    }

    pub fn x86_mul_high32_rrr(&mut self, src1: R, src2: R, dest: R) {
        debug_assert!(dest == R::Edx);
        if src1 == R::Eax {
            self.assembler.imull_r(src2);
        } else {
            self.move_rr(src1, R::Eax);
            self.assembler.imull_r(src2);
        }
    }

    pub fn x86_u_mul_high32_rrr(&mut self, src1: R, src2: R, dest: R) {
        debug_assert!(dest == R::Edx);
        if src1 != R::Eax {
            self.move_rr(src1, R::Eax);
        }
        self.assembler.mull_r(src2);
    }

    pub fn x86_mul_high64_rrr(&mut self, src1: R, src2: R, dest: R) {
        debug_assert!(dest == R::Edx);
        if src1 != R::Eax {
            self.move_rr(src1, R::Eax);
        }
        self.assembler.imulq_r(src2);
    }

    pub fn x86_u_mul_high64_rrr(&mut self, src1: R, src2: R, dest: R) {
        debug_assert!(dest == R::Edx);
        if src1 != R::Eax {
            self.move_rr(src1, R::Eax);
        }
        self.assembler.mulq_r(src2);
    }

    pub fn x86_convert_to_double_word32(&mut self) {
        self.assembler.cdq();
    }

    pub fn x86_convert_to_double_word32_rr(&mut self, eax: R, edx: R) {
        debug_assert!(eax == R::Eax && edx == R::Edx);
        self.assembler.cdq();
    }

    pub fn x86_div32_r(&mut self, denominator: R) {
        self.assembler.idivl_r(denominator);
    }

    pub fn x86_div32_rrr(&mut self, eax: R, edx: R, denominator: R) {
        debug_assert!(eax == R::Eax && edx == R::Edx);
        self.assembler.idivl_r(denominator);
    }

    pub fn x86_u_div32_r(&mut self, denominator: R) {
        self.assembler.divl_r(denominator);
    }

    pub fn x86_u_div32_rrr(&mut self, eax: R, edx: R, denominator: R) {
        debug_assert!(eax == R::Eax && edx == R::Edx);
        self.assembler.divl_r(denominator);
    }

    pub fn x86_convert_to_quad_word64(&mut self) {
        self.assembler.cqo();
    }

    pub fn x86_convert_to_quad_word64_rr(&mut self, rax: R, rdx: R) {
        debug_assert!(rax == R::Eax && rdx == R::Edx);
        self.assembler.cqo();
    }

    pub fn x86_div64_r(&mut self, denominator: R) {
        self.assembler.idivq_r(denominator);
    }

    pub fn x86_div64_rrr(&mut self, rax: R, rdx: R, denominator: R) {
        debug_assert!(rax == R::Eax && rdx == R::Edx);
        self.assembler.idivq_r(denominator);
    }

    pub fn x86_u_div64_r(&mut self, denominator: R) {
        self.assembler.divq_r(denominator);
    }

    pub fn x86_u_div64_rrr(&mut self, rax: R, rdx: R, denominator: R) {
        debug_assert!(rax == R::Eax && rdx == R::Edx);
        self.assembler.divq_r(denominator);
    }

    pub fn neg32_r(&mut self, src_dest: R) {
        self.assembler.negl_r(src_dest);
    }

    pub fn neg32_rr(&mut self, src: R, dest: R) {
        self.move32_if_needed(src, dest);
        self.assembler.negl_r(dest);
    }

    pub fn neg32_m(&mut self, src_dest: Address) {
        self.assembler.negl_m(src_dest.offset, src_dest.base);
    }

    pub fn neg16_m(&mut self, src_dest: Address) {
        self.assembler.negw_m(src_dest.offset, src_dest.base);
    }

    pub fn neg8_m(&mut self, src_dest: Address) {
        self.assembler.negb_m(src_dest.offset, src_dest.base);
    }

    pub fn or32_rr(&mut self, src: R, dest: R) {
        self.assembler.orl_rr(src, dest);
    }

    pub fn or32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.orl_ir(imm.0, dest);
    }

    pub fn or32_rm(&mut self, src: R, dest: Address) {
        self.assembler.orl_rm(src, dest.offset, dest.base);
    }

    pub fn or32_mr(&mut self, src: Address, dest: R) {
        self.assembler.orl_mr(src.offset, src.base, dest);
    }

    pub fn or32_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.orl_im(imm.0, address.offset, address.base);
    }

    pub fn or32_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
        self.or32_im(imm, Address::new(Self::SCRATCH_REGISTER, 0));
    }

    pub fn or32_rrr(&mut self, op1: R, op2: R, dest: R) {
        if op1 == op2 {
            self.zero_extend32_to_word_rr(op1, dest);
        } else if op1 == dest {
            self.or32_rr(op2, dest);
        } else {
            self.move32_if_needed(op2, dest);
            self.or32_rr(op1, dest);
        }
    }

    pub fn or32_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        self.move32_if_needed(src, dest);
        self.or32_ir(imm, dest);
    }

    pub fn or16_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.orw_im(imm.0 as i16 as i32, address.offset, address.base);
    }

    pub fn or8_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.orb_im(imm.0 as i8 as i32, address.offset, address.base);
    }

    pub fn or8_rm(&mut self, src: R, address: Address) {
        self.assembler.orb_rm(src, address.offset, address.base);
    }

    pub fn sub32_rr(&mut self, src: R, dest: R) {
        self.assembler.subl_rr(src, dest);
    }

    pub fn sub32_rrr(&mut self, left: R, right: R, dest: R) {
        if dest == right {
            self.neg32_r(dest);
            self.add32_rr(left, dest);
            return;
        }
        self.move32_if_needed(left, dest);
        self.sub32_rr(right, dest);
    }

    pub fn sub32_ir(&mut self, imm: TrustedImm32, dest: R) {
        if imm.0 == 1 {
            self.assembler.dec_r(dest);
        } else {
            self.assembler.subl_ir(imm.0, dest);
        }
    }

    pub fn sub32_rir(&mut self, left: R, right: TrustedImm32, dest: R) {
        self.add32_irr(TrustedImm32(right.0.wrapping_neg()), left, dest);
    }

    pub fn sub32_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.subl_im(imm.0, address.offset, address.base);
    }

    pub fn sub32_mr(&mut self, src: Address, dest: R) {
        self.assembler.subl_mr(src.offset, src.base, dest);
    }

    pub fn sub32_rm(&mut self, src: R, dest: Address) {
        self.assembler.subl_rm(src, dest.offset, dest.base);
    }

    pub fn sub16_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.subw_im(imm.0 as i16 as i32, address.offset, address.base);
    }

    pub fn sub8_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.subb_im(imm.0 as i8 as i32, address.offset, address.base);
    }

    pub fn xor32_rr(&mut self, src: R, dest: R) {
        self.assembler.xorl_rr(src, dest);
    }

    pub fn xor32_im(&mut self, imm: TrustedImm32, dest: Address) {
        if imm.0 == -1 {
            self.assembler.notl_m(dest.offset, dest.base);
        } else {
            self.assembler.xorl_im(imm.0, dest.offset, dest.base);
        }
    }

    pub fn xor32_ir(&mut self, imm: TrustedImm32, dest: R) {
        if imm.0 == -1 {
            self.assembler.notl_r(dest);
        } else {
            self.assembler.xorl_ir(imm.0, dest);
        }
    }

    pub fn xor32_rm(&mut self, src: R, dest: Address) {
        self.assembler.xorl_rm(src, dest.offset, dest.base);
    }

    pub fn xor32_mr(&mut self, src: Address, dest: R) {
        self.assembler.xorl_mr(src.offset, src.base, dest);
    }

    pub fn xor32_rrr(&mut self, op1: R, op2: R, dest: R) {
        if op1 == op2 {
            self.move_ir(TrustedImm32(0), dest);
        } else if op1 == dest {
            self.xor32_rr(op2, dest);
        } else {
            self.move32_if_needed(op2, dest);
            self.xor32_rr(op1, dest);
        }
    }

    pub fn xor32_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        self.move32_if_needed(src, dest);
        self.xor32_ir(imm, dest);
    }

    pub fn not32_r(&mut self, src_dest: R) {
        self.assembler.notl_r(src_dest);
    }

    pub fn not32_rr(&mut self, src: R, dest: R) {
        self.move32_if_needed(src, dest);
        self.assembler.notl_r(dest);
    }

    pub fn not32_m(&mut self, dest: Address) {
        self.assembler.notl_m(dest.offset, dest.base);
    }

    pub fn not16_m(&mut self, dest: Address) {
        self.assembler.notw_m(dest.offset, dest.base);
    }

    pub fn not8_m(&mut self, dest: Address) {
        self.assembler.notb_m(dest.offset, dest.base);
    }

    fn load32_mem(&mut self, address: Mem, dest: R) {
        mem_op!(self, address, movl_mr, movl_mr_bi, [], [dest]);
    }

    mem_forms!(load32_mr, load32_br, load32_mem, [], [dest: R]);

    pub fn load32_ar(&mut self, address: AbsoluteAddress, dest: R) {
        if dest == R::Eax {
            self.assembler.movl_m_eax(address.ptr);
        } else {
            self.move_pr(TrustedImmPtr(address.ptr), dest);
            self.load32_mr(Address::new(dest, 0), dest);
        }
    }

    pub fn load32_with_address_offset_patch(&mut self, address: Address, dest: R) -> DataLabel32 {
        self.pad_before_patch();
        self.assembler.movl_mr_disp32(address.offset, address.base, dest);
        DataLabel32 { label: self.assembler.label() }
    }

    pub fn load_compact_with_address_offset_patch(&mut self, address: Address, dest: R) -> DataLabelCompact {
        self.pad_before_patch();
        self.assembler.movl_mr_disp8(address.offset, address.base, dest);
        DataLabelCompact { label: self.assembler.label() }
    }

    fn load8_mem(&mut self, address: Mem, dest: R) {
        mem_op!(self, address, movzbl_mr, movzbl_mr_bi, [], [dest]);
    }

    mem_forms!(load8_mr, load8_br, load8_mem, [], [dest: R]);

    fn load8_signed_extend_to32_mem(&mut self, address: Mem, dest: R) {
        mem_op!(self, address, movsbl_mr, movsbl_mr_bi, [], [dest]);
    }

    mem_forms!(load8_signed_extend_to32_mr, load8_signed_extend_to32_br, load8_signed_extend_to32_mem, [], [dest: R]);

    fn load8_signed_extend_to64_mem(&mut self, address: Mem, dest: R) {
        mem_op!(self, address, movsbq_mr, movsbq_mr_bi, [], [dest]);
    }

    mem_forms!(load8_signed_extend_to64_mr, load8_signed_extend_to64_br, load8_signed_extend_to64_mem, [], [dest: R]);

    fn load16_mem(&mut self, address: Mem, dest: R) {
        mem_op!(self, address, movzwl_mr, movzwl_mr_bi, [], [dest]);
    }

    mem_forms!(load16_mr, load16_br, load16_mem, [], [dest: R]);

    fn load16_signed_extend_to32_mem(&mut self, address: Mem, dest: R) {
        mem_op!(self, address, movswl_mr, movswl_mr_bi, [], [dest]);
    }

    mem_forms!(load16_signed_extend_to32_mr, load16_signed_extend_to32_br, load16_signed_extend_to32_mem, [], [dest: R]);

    fn load16_signed_extend_to64_mem(&mut self, address: Mem, dest: R) {
        mem_op!(self, address, movswq_mr, movswq_mr_bi, [], [dest]);
    }

    mem_forms!(load16_signed_extend_to64_mr, load16_signed_extend_to64_br, load16_signed_extend_to64_mem, [], [dest: R]);

    fn load32_signed_extend_to64_mem(&mut self, address: Mem, dest: R) {
        mem_op!(self, address, movsxdq_mr, movsxdq_mr_bi, [], [dest]);
    }

    mem_forms!(load32_signed_extend_to64_mr, load32_signed_extend_to64_br, load32_signed_extend_to64_mem, [], [dest: R]);

    fn load64_mem(&mut self, address: Mem, dest: R) {
        mem_op!(self, address, movq_mr, movq_mr_bi, [], [dest]);
    }

    mem_forms!(load64_mr, load64_br, load64_mem, [], [dest: R]);

    pub fn load64_ar(&mut self, address: AbsoluteAddress, dest: R) {
        if dest == R::Eax {
            self.assembler.movq_m_eax(address.ptr);
        } else {
            self.move_pr(TrustedImmPtr(address.ptr), dest);
            self.load64_mr(Address::new(dest, 0), dest);
        }
    }

    pub fn load_ptr_mr(&mut self, address: Address, dest: R) {
        self.load64_mr(address, dest);
    }

    pub fn load_ptr_br(&mut self, address: BaseIndex, dest: R) {
        self.load64_br(address, dest);
    }

    pub fn load_pair32_rrr(&mut self, src: R, dest1: R, dest2: R) {
        self.load_pair32_rirr(src, TrustedImm32(0), dest1, dest2);
    }

    pub fn load_pair32_rirr(&mut self, src: R, offset: TrustedImm32, dest1: R, dest2: R) {
        debug_assert!(dest1 != dest2);
        if src == dest1 {
            self.load32_mr(Address::new(src, offset.0 + 4), dest2);
            self.load32_mr(Address::new(src, offset.0), dest1);
        } else {
            self.load32_mr(Address::new(src, offset.0), dest1);
            self.load32_mr(Address::new(src, offset.0 + 4), dest2);
        }
    }

    pub fn load_pair64_rrr(&mut self, src: R, dest1: R, dest2: R) {
        self.load_pair64_rirr(src, TrustedImm32(0), dest1, dest2);
    }

    pub fn load_pair64_rirr(&mut self, src: R, offset: TrustedImm32, dest1: R, dest2: R) {
        debug_assert!(dest1 != dest2);
        if src == dest1 {
            self.load64_mr(Address::new(src, offset.0 + 8), dest2);
            self.load64_mr(Address::new(src, offset.0), dest1);
        } else {
            self.load64_mr(Address::new(src, offset.0), dest1);
            self.load64_mr(Address::new(src, offset.0 + 8), dest2);
        }
    }

    pub fn load64_with_address_offset_patch(&mut self, address: Address, dest: R) -> DataLabel32 {
        self.pad_before_patch();
        self.assembler.movq_mr_disp32(address.offset, address.base, dest);
        DataLabel32 { label: self.assembler.label() }
    }

    pub fn load64_with_compact_address_offset_patch(&mut self, address: Address, dest: R) -> DataLabelCompact {
        self.pad_before_patch();
        self.assembler.movq_mr_disp8(address.offset, address.base, dest);
        DataLabelCompact { label: self.assembler.label() }
    }

    pub fn convertible_load_ptr(&mut self, address: Address, dest: R) -> ConvertibleLoadLabel {
        let result = ConvertibleLoadLabel { label: self.assembler.label() };
        self.assembler.movq_mr(address.offset, address.base, dest);
        result
    }

    pub fn zero_extend8_to32_rr(&mut self, src: R, dest: R) {
        self.assembler.movzbl_rr(src, dest);
    }

    pub fn sign_extend8_to32_rr(&mut self, src: R, dest: R) {
        self.assembler.movsbl_rr(src, dest);
    }

    pub fn zero_extend16_to32_rr(&mut self, src: R, dest: R) {
        self.assembler.movzwl_rr(src, dest);
    }

    pub fn sign_extend16_to32_rr(&mut self, src: R, dest: R) {
        self.assembler.movswl_rr(src, dest);
    }

    pub fn zero_extend8_to64_rr(&mut self, src: R, dest: R) {
        self.assembler.movzbl_rr(src, dest);
    }

    pub fn sign_extend8_to64_rr(&mut self, src: R, dest: R) {
        self.assembler.movsbq_rr(src, dest);
    }

    pub fn zero_extend16_to64_rr(&mut self, src: R, dest: R) {
        self.assembler.movzwl_rr(src, dest);
    }

    pub fn sign_extend16_to64_rr(&mut self, src: R, dest: R) {
        self.assembler.movswq_rr(src, dest);
    }

    pub fn sign_extend32_to64_rr(&mut self, src: R, dest: R) {
        self.assembler.movsxdq_rr(src, dest);
    }

    pub fn sign_extend32_to64_ir(&mut self, imm: TrustedImm32, dest: R) {
        if imm.0 == 0 {
            self.assembler.xorl_rr(dest, dest);
        } else {
            self.assembler.mov_i32r(imm.0, dest);
        }
    }

    pub fn sign_extend32_to_ptr_rr(&mut self, src: R, dest: R) {
        self.sign_extend32_to64_rr(src, dest);
    }

    pub fn zero_extend32_to_word_rr(&mut self, src: R, dest: R) {
        self.assembler.movl_rr(src, dest);
    }

    pub fn zero_extend32_to_word_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.move_ir(imm, dest);
    }

    fn store32_mem(&mut self, src: R, address: Mem) {
        mem_op!(self, address, movl_rm, movl_rm_bi, [src], []);
    }

    mem_forms!(store32_rm, store32_rb, store32_mem, [src: R], []);

    fn store32_imm_mem(&mut self, imm: TrustedImm32, address: Mem) {
        mem_op!(self, address, movl_i32m, movl_i32m_bi, [imm.0], []);
    }

    mem_forms!(store32_im, store32_ib, store32_imm_mem, [imm: TrustedImm32], []);

    pub fn store32_ra(&mut self, src: R, address: AbsoluteAddress) {
        if src == R::Eax {
            self.assembler.movl_eax_m(address.ptr);
        } else {
            self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
            self.store32_rm(src, Address::new(Self::SCRATCH_REGISTER, 0));
        }
    }

    pub fn store32_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
        self.store32_im(imm, Address::new(Self::SCRATCH_REGISTER, 0));
    }

    fn store8_mem(&mut self, src: R, address: Mem) {
        mem_op!(self, address, movb_rm, movb_rm_bi, [src], []);
    }

    mem_forms!(store8_rm, store8_rb, store8_mem, [src: R], []);

    fn store8_imm_mem(&mut self, imm: TrustedImm32, address: Mem) {
        mem_op!(self, address, movb_i8m, movb_i8m_bi, [imm.0 as i8 as i32], []);
    }

    mem_forms!(store8_im, store8_ib, store8_imm_mem, [imm: TrustedImm32], []);

    pub fn store8_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
        self.store8_im(imm, Address::new(Self::SCRATCH_REGISTER, 0));
    }

    pub fn store8_ra(&mut self, src: R, address: AbsoluteAddress) {
        self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
        self.store8_rm(src, Address::new(Self::SCRATCH_REGISTER, 0));
    }

    fn store16_mem(&mut self, src: R, address: Mem) {
        mem_op!(self, address, movw_rm, movw_rm_bi, [src], []);
    }

    mem_forms!(store16_rm, store16_rb, store16_mem, [src: R], []);

    fn store16_imm_mem(&mut self, imm: TrustedImm32, address: Mem) {
        mem_op!(self, address, movw_im, movw_im_bi, [imm.0 as i16 as i32], []);
    }

    mem_forms!(store16_im, store16_ib, store16_imm_mem, [imm: TrustedImm32], []);

    fn store64_mem(&mut self, src: R, address: Mem) {
        mem_op!(self, address, movq_rm, movq_rm_bi, [src], []);
    }

    mem_forms!(store64_rm, store64_rb, store64_mem, [src: R], []);

    fn store64_imm32_mem(&mut self, imm: TrustedImm32, address: Mem) {
        mem_op!(self, address, movq_i32m, movq_i32m_bi, [imm.0], []);
    }

    mem_forms!(store64_im, store64_ib, store64_imm32_mem, [imm: TrustedImm32], []);

    fn store64_imm64_mem(&mut self, imm: TrustedImm64, address: Mem) {
        if imm.0 == imm.0 as i32 as i64 {
            self.store64_imm32_mem(TrustedImm32(imm.0 as i32), address);
            return;
        }
        self.move_qr(imm, Self::SCRATCH_REGISTER);
        self.store64_mem(Self::SCRATCH_REGISTER, address);
    }

    mem_forms!(store64_qm, store64_qb, store64_imm64_mem, [imm: TrustedImm64], []);

    pub fn store64_ra(&mut self, src: R, address: AbsoluteAddress) {
        if src == R::Eax {
            self.assembler.movq_eax_m(address.ptr);
        } else {
            self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
            self.store64_rm(src, Address::new(Self::SCRATCH_REGISTER, 0));
        }
    }

    pub fn store64_with_address_offset_patch(&mut self, src: R, address: Address) -> DataLabel32 {
        self.pad_before_patch();
        self.assembler.movq_rm_disp32(src, address.offset, address.base);
        DataLabel32 { label: self.assembler.label() }
    }

    pub fn store_ptr_rm(&mut self, src: R, address: Address) {
        self.store64_rm(src, address);
    }

    pub fn store_ptr_pm(&mut self, imm: TrustedImmPtr, address: Address) {
        self.store64_qm(imm.as_imm64(), address);
    }

    pub fn store_pair32_rrr(&mut self, src1: R, src2: R, dest: R) {
        self.store_pair32_rrri(src1, src2, dest, TrustedImm32(0));
    }

    pub fn store_pair32_rrri(&mut self, src1: R, src2: R, dest: R, offset: TrustedImm32) {
        self.store32_rm(src1, Address::new(dest, offset.0));
        self.store32_rm(src2, Address::new(dest, offset.0 + 4));
    }

    pub fn store_pair64_rrr(&mut self, src1: R, src2: R, dest: R) {
        self.store_pair64_rrri(src1, src2, dest, TrustedImm32(0));
    }

    pub fn store_pair64_rrri(&mut self, src1: R, src2: R, dest: R, offset: TrustedImm32) {
        self.store64_rm(src1, Address::new(dest, offset.0));
        self.store64_rm(src2, Address::new(dest, offset.0 + 8));
    }

    pub fn transfer32_mm(&mut self, src: Address, dest: Address) {
        self.load32_mr(src, Self::SCRATCH_REGISTER);
        self.store32_rm(Self::SCRATCH_REGISTER, dest);
    }

    pub fn transfer64_mm(&mut self, src: Address, dest: Address) {
        self.load64_mr(src, Self::SCRATCH_REGISTER);
        self.store64_rm(Self::SCRATCH_REGISTER, dest);
    }

    pub fn transfer_ptr_mm(&mut self, src: Address, dest: Address) {
        self.transfer64_mm(src, dest);
    }

    pub fn pop_r(&mut self, dest: R) {
        self.assembler.pop_r(dest);
    }

    pub fn push_r(&mut self, src: R) {
        self.assembler.push_r(src);
    }

    pub fn push_m(&mut self, address: Address) {
        self.assembler.push_m(address.offset, address.base);
    }

    pub fn push_i(&mut self, imm: TrustedImm32) {
        self.assembler.push_i32(imm.0);
    }

    pub fn pop_pair_rr(&mut self, dest1: R, dest2: R) {
        self.pop_r(dest2);
        self.pop_r(dest1);
    }

    pub fn push_pair_rr(&mut self, src1: R, src2: R) {
        self.push_r(src1);
        self.push_r(src2);
    }

    pub fn move_rr(&mut self, src: R, dest: R) {
        if src != dest {
            self.assembler.movq_rr(src, dest);
        }
    }

    pub fn move_ir(&mut self, imm: TrustedImm32, dest: R) {
        if imm.0 == 0 {
            self.assembler.xorl_rr(dest, dest);
        } else {
            self.assembler.movl_i32r(imm.0, dest);
        }
    }

    pub fn move_qr(&mut self, imm: TrustedImm64, dest: R) {
        let value = imm.0;
        if value == 0 {
            self.assembler.xorl_rr(dest, dest);
        } else if value as u64 <= u32::MAX as u64 {
            self.assembler.movl_i32r(value as u32 as i32, dest);
        } else if value == value as i32 as i64 {
            self.assembler.mov_i32r(value as i32, dest);
        } else {
            self.assembler.movq_i64r(value, dest);
        }
    }

    pub fn move_pr(&mut self, imm: TrustedImmPtr, dest: R) {
        self.move_qr(imm.as_imm64(), dest);
    }

    pub fn move32_if_needed(&mut self, src: R, dest: R) {
        if src == dest {
            return;
        }
        self.assembler.movl_rr(src, dest);
    }

    pub fn move_without_clobbering_flags_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.movl_i32r(imm.0, dest);
    }

    pub fn move_without_clobbering_flags_qr(&mut self, imm: TrustedImm64, dest: R) {
        if imm.0 as u64 <= u32::MAX as u64 {
            self.assembler.movl_i32r(imm.0 as i32, dest);
        } else if imm.0 == imm.0 as i32 as i64 {
            self.assembler.mov_i32r(imm.0 as i32, dest);
        } else {
            self.assembler.movq_i64r(imm.0, dest);
        }
    }

    pub fn swap_rr(&mut self, reg1: R, reg2: R) {
        if reg1 != reg2 {
            self.assembler.xchgq_rr(reg1, reg2);
        }
    }

    pub fn swap32_rr(&mut self, reg1: R, reg2: R) {
        if reg1 != reg2 {
            self.assembler.xchgl_rr(reg1, reg2);
        }
    }

    pub fn swap64_rr(&mut self, reg1: R, reg2: R) {
        self.swap_rr(reg1, reg2);
    }

    pub fn move_with_patch_pr(&mut self, initial_value: TrustedImmPtr, dest: R) -> DataLabelPtr {
        self.pad_before_patch();
        self.assembler.movq_i64r(initial_value.0 as i64, dest);
        DataLabelPtr { label: self.assembler.label() }
    }

    pub fn move_with_patch_ir(&mut self, initial_value: TrustedImm32, dest: R) -> DataLabel32 {
        self.pad_before_patch();
        self.assembler.movl_i32r(initial_value.0, dest);
        DataLabel32 { label: self.assembler.label() }
    }

    pub fn add64_rr(&mut self, src: R, dest: R) {
        self.assembler.addq_rr(src, dest);
    }

    pub fn add64_mr(&mut self, src: Address, dest: R) {
        self.assembler.addq_mr(src.offset, src.base, dest);
    }

    pub fn add64_br(&mut self, src: BaseIndex, dest: R) {
        self.assembler.addq_mr_bi(src.offset, src.base, src.index, src.scale as i32, dest);
    }

    pub fn add64_rm(&mut self, src: R, dest: Address) {
        self.assembler.addq_rm(src, dest.offset, dest.base);
    }

    pub fn add64_rb(&mut self, src: R, dest: BaseIndex) {
        self.assembler.addq_rm_bi(src, dest.offset, dest.base, dest.index, dest.scale as i32);
    }

    pub fn add64_ma(&mut self, src: AbsoluteAddress, dest: R) {
        self.move_pr(TrustedImmPtr(src.ptr), Self::SCRATCH_REGISTER);
        self.add64_mr(Address::new(Self::SCRATCH_REGISTER, 0), dest);
    }

    pub fn add64_ir(&mut self, imm: TrustedImm32, src_dest: R) {
        if imm.0 == 1 {
            self.assembler.incq_r(src_dest);
        } else {
            self.assembler.addq_ir(imm.0, src_dest);
        }
    }

    pub fn add64_qr(&mut self, imm: TrustedImm64, dest: R) {
        if imm.0 == 1 {
            self.assembler.incq_r(dest);
        } else if imm.0 == imm.0 as i32 as i64 {
            self.assembler.addq_ir(imm.0 as i32, dest);
        } else {
            self.move_qr(imm, Self::SCRATCH_REGISTER);
            self.add64_rr(Self::SCRATCH_REGISTER, dest);
        }
    }

    pub fn add64_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if imm.0 == 0 {
            self.move_rr(src, dest);
            return;
        }
        if src == dest {
            self.add64_ir(imm, dest);
            return;
        }
        self.assembler.leaq_mr(imm.0, src, dest);
    }

    pub fn add64_qrr(&mut self, imm: TrustedImm64, src: R, dest: R) {
        if imm.0 == imm.0 as i32 as i64 {
            self.add64_irr(TrustedImm32(imm.0 as i32), src, dest);
            return;
        }
        self.move_qr(imm, Self::SCRATCH_REGISTER);
        self.add64_rrr(Self::SCRATCH_REGISTER, src, dest);
    }

    pub fn add64_rrr(&mut self, a: R, b: R, dest: R) {
        self.x86_lea64_br(BaseIndex::new(a, b, Scale::TimesOne, 0), dest);
    }

    pub fn x86_lea64_br(&mut self, index: BaseIndex, dest: R) {
        if index.scale == Scale::TimesOne && index.offset == 0 {
            if index.base == dest {
                self.add64_rr(index.index, dest);
                return;
            }
            if index.index == dest {
                self.add64_rr(index.base, dest);
                return;
            }
        }
        self.assembler.leaq_mr_bi(index.offset, index.base, index.index, index.scale as i32, dest);
    }

    pub fn get_effective_address(&mut self, address: BaseIndex, dest: R) {
        self.x86_lea64_br(address, dest);
    }

    pub fn lea64_mr(&mut self, address: Address, dest: R) {
        self.assembler.leaq_mr(address.offset, address.base, dest);
    }

    pub fn add64_im(&mut self, imm: TrustedImm32, address: Address) {
        if imm.0 == 1 {
            self.assembler.incq_m(address.offset, address.base);
        } else {
            self.assembler.addq_im(imm.0, address.offset, address.base);
        }
    }

    pub fn add64_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        self.assembler.addq_im_bi(imm.0, address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn add64_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
        self.add64_im(imm, Address::new(Self::SCRATCH_REGISTER, 0));
    }

    pub fn add_ptr_no_flags_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        self.assembler.leaq_mr(imm.0, src, dest);
    }

    pub fn add_carry64_rrr(&mut self, src: R, dest_lo: R, dest_hi_or_unused: R) {
        let _ = dest_hi_or_unused;
        self.assembler.adcq_rr(src, dest_lo);
    }

    pub fn sub_borrow64_rr(&mut self, src: R, dest: R) {
        self.assembler.sbbq_rr(src, dest);
    }

    pub fn and64_rr(&mut self, src: R, dest: R) {
        self.assembler.andq_rr(src, dest);
    }

    pub fn and64_mr(&mut self, src: Address, dest: R) {
        self.assembler.andq_mr(src.offset, src.base, dest);
    }

    pub fn and64_rm(&mut self, src: R, dest: Address) {
        self.assembler.andq_rm(src, dest.offset, dest.base);
    }

    pub fn and64_im(&mut self, imm: TrustedImm32, dest: Address) {
        self.assembler.andq_im(imm.0, dest.offset, dest.base);
    }

    pub fn and64_ir(&mut self, imm: TrustedImm32, src_dest: R) {
        self.assembler.andq_ir(imm.0, src_dest);
    }

    pub fn and64_qr(&mut self, imm: TrustedImm64, src_dest: R) {
        let value = imm.0;
        if value == value as i32 as i64 {
            self.and64_ir(TrustedImm32(value as i32), src_dest);
            return;
        }
        if value as u64 == u32::MAX as u64 {
            self.zero_extend32_to_word_rr(src_dest, src_dest);
            return;
        }
        self.move_qr(imm, Self::SCRATCH_REGISTER);
        self.and64_rr(Self::SCRATCH_REGISTER, src_dest);
    }

    pub fn and64_rrr(&mut self, op1: R, op2: R, dest: R) {
        if op1 == op2 && op1 != dest && op2 != dest {
            self.move_rr(op1, dest);
        } else if op1 == dest {
            self.and64_rr(op2, dest);
        } else {
            self.move_rr(op2, dest);
            self.and64_rr(op1, dest);
        }
    }

    pub fn and64_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        self.move_rr(src, dest);
        self.and64_ir(imm, dest);
    }

    pub fn and64_qrr(&mut self, imm: TrustedImm64, src: R, dest: R) {
        self.move_rr(src, dest);
        self.and64_qr(imm, dest);
    }

    pub fn count_leading_zeros64_rr(&mut self, src: R, dst: R) {
        if self.supports_lzcnt() {
            self.assembler.lzcntq_rr(src, dst);
            return;
        }
        self.assembler.bsrq_rr(src, dst);
        self.clz64_after_bsr(dst);
    }

    pub fn count_leading_zeros64_mr(&mut self, src: Address, dst: R) {
        if self.supports_lzcnt() {
            self.assembler.lzcntq_mr(src.offset, src.base, dst);
            return;
        }
        self.assembler.bsrq_mr(src.offset, src.base, dst);
        self.clz64_after_bsr(dst);
    }

    fn clz64_after_bsr(&mut self, dst: R) {
        let src_is_non_zero = self.jcc(Condition::NE);
        self.move_ir(TrustedImm32(64), dst);
        let skip = self.jump();
        src_is_non_zero.link(self);
        self.xor64_ir(TrustedImm32(0x3f), dst);
        skip.link(self);
    }

    pub fn count_trailing_zeros64_rr(&mut self, src: R, dst: R) {
        if self.supports_bmi1() {
            self.assembler.tzcntq_rr(src, dst);
            return;
        }
        self.assembler.bsfq_rr(src, dst);
        self.ctz_after_bsf(dst, 64);
    }

    pub fn count_trailing_zeros64_without_null_check_rr(&mut self, src: R, dst: R) {
        self.assembler.bsfq_rr(src, dst);
    }

    pub fn count_population64_rr(&mut self, src: R, dst: R) {
        self.assembler.popcntq_rr(src, dst);
    }

    pub fn count_population64_mr(&mut self, src: Address, dst: R) {
        self.assembler.popcntq_mr(src.offset, src.base, dst);
    }

    pub fn clear_bit64_rrr(&mut self, bit_to_clear: R, dst: R, _scratch: R) {
        self.assembler.btrq_rr(bit_to_clear, dst);
    }

    pub fn clear_bits64_with_mask_rr(&mut self, mask: R, dest: R) {
        self.move_rr(mask, Self::SCRATCH_REGISTER);
        self.assembler.notq_r(Self::SCRATCH_REGISTER);
        self.and64_rr(Self::SCRATCH_REGISTER, dest);
    }

    pub fn clear_bits64_with_mask_rrr(&mut self, src: R, mask: R, dest: R) {
        self.move_rr(mask, Self::SCRATCH_REGISTER);
        self.assembler.notq_r(Self::SCRATCH_REGISTER);
        self.move_rr(src, dest);
        self.and64_rr(Self::SCRATCH_REGISTER, dest);
    }

    fn shift64_by_reg(&mut self, shift_amount: R, dest: R, emit: fn(&mut X86Assembler, R)) {
        self.shift32_by_reg(shift_amount, dest, emit);
    }

    pub fn lshift64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.shlq_i8r(imm.0, dest);
    }

    pub fn lshift64_rr(&mut self, src: R, dest: R) {
        self.shift64_by_reg(src, dest, X86Assembler::shlq_cl_r);
    }

    pub fn lshift64_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        if imm.0 == 1 && src != dest {
            self.x86_lea64_br(BaseIndex::new(src, src, Scale::TimesOne, 0), dest);
            return;
        }
        self.move_rr(src, dest);
        self.lshift64_ir(imm, dest);
    }

    pub fn lshift64_rrr(&mut self, src: R, shift_amount: R, dest: R) {
        self.shift32_3(src, shift_amount, dest, X86Assembler::shlq_cl_r, true);
    }

    pub fn rshift64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.sarq_i8r(imm.0, dest);
    }

    pub fn rshift64_rr(&mut self, src: R, dest: R) {
        self.shift64_by_reg(src, dest, X86Assembler::sarq_cl_r);
    }

    pub fn rshift64_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        self.move_rr(src, dest);
        self.rshift64_ir(imm, dest);
    }

    pub fn rshift64_rrr(&mut self, src: R, shift_amount: R, dest: R) {
        self.shift32_3(src, shift_amount, dest, X86Assembler::sarq_cl_r, true);
    }

    pub fn urshift64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.shrq_i8r(imm.0, dest);
    }

    pub fn urshift64_rr(&mut self, src: R, dest: R) {
        self.shift64_by_reg(src, dest, X86Assembler::shrq_cl_r);
    }

    pub fn urshift64_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        self.move_rr(src, dest);
        self.urshift64_ir(imm, dest);
    }

    pub fn urshift64_rrr(&mut self, src: R, shift_amount: R, dest: R) {
        self.shift32_3(src, shift_amount, dest, X86Assembler::shrq_cl_r, true);
    }

    pub fn rotate_right64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.rorq_i8r(imm.0, dest);
    }

    pub fn rotate_right64_rr(&mut self, src: R, dest: R) {
        self.shift64_by_reg(src, dest, X86Assembler::rorq_cl_r);
    }

    pub fn rotate_right64_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        self.move_rr(src, dest);
        self.rotate_right64_ir(imm, dest);
    }

    pub fn rotate_right64_rrr(&mut self, src: R, shift_amount: R, dest: R) {
        self.shift32_3(src, shift_amount, dest, X86Assembler::rorq_cl_r, true);
    }

    pub fn rotate_left64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.assembler.rolq_i8r(imm.0, dest);
    }

    pub fn rotate_left64_rr(&mut self, src: R, dest: R) {
        self.shift64_by_reg(src, dest, X86Assembler::rolq_cl_r);
    }

    pub fn rotate_left64_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        self.move_rr(src, dest);
        self.rotate_left64_ir(imm, dest);
    }

    pub fn rotate_left64_rrr(&mut self, src: R, shift_amount: R, dest: R) {
        self.shift32_3(src, shift_amount, dest, X86Assembler::rolq_cl_r, true);
    }

    pub fn mul64_rr(&mut self, src: R, dest: R) {
        self.assembler.imulq_rr(src, dest);
    }

    pub fn mul64_rrr(&mut self, src1: R, src2: R, dest: R) {
        if src2 == dest {
            self.assembler.imulq_rr(src1, dest);
            return;
        }
        self.move_rr(src1, dest);
        self.assembler.imulq_rr(src2, dest);
    }

    pub fn mul64_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        self.assembler.imulq_i32r(src, imm.0, dest);
    }

    pub fn x86_repeat_move_string64(&mut self) {
        self.assembler.rep_movsq();
    }

    pub fn neg64_r(&mut self, dest: R) {
        self.assembler.negq_r(dest);
    }

    pub fn neg64_rr(&mut self, src: R, dest: R) {
        self.move_rr(src, dest);
        self.assembler.negq_r(dest);
    }

    pub fn neg64_m(&mut self, dest: Address) {
        self.assembler.negq_m(dest.offset, dest.base);
    }

    pub fn or64_rr(&mut self, src: R, dest: R) {
        self.assembler.orq_rr(src, dest);
    }

    pub fn or64_mr(&mut self, src: Address, dest: R) {
        self.assembler.orq_mr(src.offset, src.base, dest);
    }

    pub fn or64_rm(&mut self, src: R, dest: Address) {
        self.assembler.orq_rm(src, dest.offset, dest.base);
    }

    pub fn or64_im(&mut self, imm: TrustedImm32, dest: Address) {
        self.assembler.orq_im(imm.0, dest.offset, dest.base);
    }

    pub fn or64_ir(&mut self, imm: TrustedImm32, src_dest: R) {
        self.assembler.orq_ir(imm.0, src_dest);
    }

    pub fn or64_qr(&mut self, imm: TrustedImm64, src_dest: R) {
        if imm.0 == imm.0 as i32 as i64 {
            self.or64_ir(TrustedImm32(imm.0 as i32), src_dest);
            return;
        }
        self.move_qr(imm, Self::SCRATCH_REGISTER);
        self.or64_rr(Self::SCRATCH_REGISTER, src_dest);
    }

    pub fn or64_rrr(&mut self, op1: R, op2: R, dest: R) {
        if op1 == op2 {
            self.move_rr(op1, dest);
        } else if op1 == dest {
            self.or64_rr(op2, dest);
        } else {
            self.move_rr(op2, dest);
            self.or64_rr(op1, dest);
        }
    }

    pub fn or64_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        self.move_rr(src, dest);
        self.or64_ir(imm, dest);
    }

    pub fn or64_qrr(&mut self, imm: TrustedImm64, src: R, dest: R) {
        self.move_rr(src, dest);
        self.or64_qr(imm, dest);
    }

    pub fn sub64_rr(&mut self, src: R, dest: R) {
        self.assembler.subq_rr(src, dest);
    }

    pub fn sub64_rrr(&mut self, a: R, b: R, dest: R) {
        if b == dest {
            self.neg64_r(dest);
            self.add64_rr(a, dest);
            return;
        }
        self.move_rr(a, dest);
        self.sub64_rr(b, dest);
    }

    pub fn sub64_ir(&mut self, imm: TrustedImm32, dest: R) {
        if imm.0 == 1 {
            self.assembler.decq_r(dest);
        } else {
            self.assembler.subq_ir(imm.0, dest);
        }
    }

    pub fn sub64_qr(&mut self, imm: TrustedImm64, dest: R) {
        if imm.0 == 1 {
            self.assembler.decq_r(dest);
        } else if imm.0 == imm.0 as i32 as i64 {
            self.assembler.subq_ir(imm.0 as i32, dest);
        } else {
            self.move_qr(imm, Self::SCRATCH_REGISTER);
            self.sub64_rr(Self::SCRATCH_REGISTER, dest);
        }
    }

    pub fn sub64_rir(&mut self, a: R, imm: TrustedImm32, dest: R) {
        self.add64_irr(TrustedImm32(imm.0.wrapping_neg()), a, dest);
    }

    pub fn sub64_im(&mut self, imm: TrustedImm32, address: Address) {
        self.assembler.subq_im(imm.0, address.offset, address.base);
    }

    pub fn sub64_mr(&mut self, src: Address, dest: R) {
        self.assembler.subq_mr(src.offset, src.base, dest);
    }

    pub fn sub64_rm(&mut self, src: R, dest: Address) {
        self.assembler.subq_rm(src, dest.offset, dest.base);
    }

    pub fn xor64_rr(&mut self, src: R, dest: R) {
        self.assembler.xorq_rr(src, dest);
    }

    pub fn xor64_rrr(&mut self, op1: R, op2: R, dest: R) {
        if op1 == op2 {
            self.move_ir(TrustedImm32(0), dest);
        } else if op1 == dest {
            self.xor64_rr(op2, dest);
        } else {
            self.move_rr(op2, dest);
            self.xor64_rr(op1, dest);
        }
    }

    pub fn xor64_rm(&mut self, src: R, dest: Address) {
        self.assembler.xorq_rm(src, dest.offset, dest.base);
    }

    pub fn xor64_mr(&mut self, src: Address, dest: R) {
        self.assembler.xorq_mr(src.offset, src.base, dest);
    }

    pub fn xor64_im(&mut self, imm: TrustedImm32, dest: Address) {
        self.assembler.xorq_im(imm.0, dest.offset, dest.base);
    }

    pub fn xor64_ir(&mut self, imm: TrustedImm32, src_dest: R) {
        if imm.0 == -1 {
            self.assembler.notq_r(src_dest);
        } else {
            self.assembler.xorq_ir(imm.0, src_dest);
        }
    }

    pub fn xor64_qr(&mut self, imm: TrustedImm64, src_dest: R) {
        if imm.0 == imm.0 as i32 as i64 {
            self.xor64_ir(TrustedImm32(imm.0 as i32), src_dest);
            return;
        }
        self.move_qr(imm, Self::SCRATCH_REGISTER);
        self.xor64_rr(Self::SCRATCH_REGISTER, src_dest);
    }

    pub fn xor64_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        self.move_rr(src, dest);
        self.xor64_ir(imm, dest);
    }

    pub fn not64_r(&mut self, src_dest: R) {
        self.assembler.notq_r(src_dest);
    }

    pub fn not64_rr(&mut self, src: R, dest: R) {
        self.move_rr(src, dest);
        self.assembler.notq_r(dest);
    }

    pub fn not64_m(&mut self, dest: Address) {
        self.assembler.notq_m(dest.offset, dest.base);
    }

    pub fn add_unsigned_right_shift32_rrir(&mut self, src1: R, src2: R, amount: TrustedImm32, dest: R) {
        self.move32_if_needed(src2, Self::SCRATCH_REGISTER);
        self.urshift32_ir(amount, Self::SCRATCH_REGISTER);
        self.add32_rrr(src1, Self::SCRATCH_REGISTER, dest);
    }

    pub fn set32(&mut self, cond: Condition, dest: R) {
        self.assembler.set_cc_r(cond, dest);
        self.assembler.movzbl_rr(dest, dest);
    }

    pub fn cmov(&mut self, cond: Condition, src: R, dest: R) {
        self.assembler.cmovq_rr(cond, src, dest);
    }

    pub fn compare32_rrr(&mut self, cond: RelationalCondition, left: R, right: R, dest: R) {
        self.assembler.cmpl_rr(right, left);
        self.set32(cond.0, dest);
    }

    pub fn compare32_rir(&mut self, cond: RelationalCondition, left: R, right: TrustedImm32, dest: R) {
        if right.0 == 0 {
            if let Some(rc) = Self::commute_compare_to_zero_into_test(cond) {
                self.test32_rrr(rc, left, left, dest);
                return;
            }
        }
        self.assembler.cmpl_ir(right.0, left);
        self.set32(cond.0, dest);
    }

    pub fn compare32_mrr(&mut self, cond: RelationalCondition, left: Address, right: R, dest: R) {
        self.assembler.cmpl_rm(right, left.offset, left.base);
        self.set32(cond.0, dest);
    }

    pub fn compare8_mir(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm32, dest: R) {
        self.assembler.cmpb_im(right.0 as i8 as i32, left.offset, left.base);
        self.set32(cond.0, dest);
    }

    pub fn compare64_rrr(&mut self, cond: RelationalCondition, left: R, right: R, dest: R) {
        self.assembler.cmpq_rr(right, left);
        self.set32(cond.0, dest);
    }

    pub fn compare64_rir(&mut self, cond: RelationalCondition, left: R, right: TrustedImm32, dest: R) {
        if right.0 == 0 {
            if let Some(rc) = Self::commute_compare_to_zero_into_test(cond) {
                self.test64_rrr(rc, left, left, dest);
                return;
            }
        }
        self.assembler.cmpq_ir(right.0, left);
        self.set32(cond.0, dest);
    }

    pub fn compare64_rqr(&mut self, cond: RelationalCondition, left: R, right: TrustedImm64, dest: R) {
        if right.0 == right.0 as i32 as i64 {
            self.compare64_rir(cond, left, TrustedImm32(right.0 as i32), dest);
            return;
        }
        self.move_qr(right, Self::SCRATCH_REGISTER);
        self.compare64_rrr(cond, left, Self::SCRATCH_REGISTER, dest);
    }

    pub fn test8_mir(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32, dest: R) {
        let m = mask.0 as i8;
        if m == -1 {
            self.assembler.cmpb_im(0, address.offset, address.base);
        } else {
            self.assembler.testb_im(m as i32, address.offset, address.base);
        }
        self.set32(cond.0, dest);
    }

    fn generate_test32_r(&mut self, reg: R, mask: TrustedImm32) {
        if mask.0 == -1 {
            self.assembler.testl_rr(reg, reg);
        } else if mask.0 & !0xff == 0 && (reg as u8) < (R::Esp as u8) {
            self.assembler.testb_i8r(mask.0, reg);
        } else {
            self.assembler.testl_i32r(mask.0, reg);
        }
    }

    fn generate_test32_m(&mut self, address: Address, mask: TrustedImm32) {
        let m = mask.0;
        if m == -1 {
            self.assembler.cmpl_im(0, address.offset, address.base);
        } else if m & !0xff == 0 {
            self.assembler.testb_im(m, address.offset, address.base);
        } else if m & !0xff00 == 0 {
            self.assembler.testb_im(m >> 8, address.offset + 1, address.base);
        } else if m & !0xff0000 == 0 {
            self.assembler.testb_im(m >> 16, address.offset + 2, address.base);
        } else if (m as u32) & !0xff00_0000 == 0 {
            self.assembler.testb_im(((m as u32) >> 24) as i32, address.offset + 3, address.base);
        } else {
            self.assembler.testl_i32m(m, address.offset, address.base);
        }
    }

    pub fn test32_rr(&mut self, reg: R, mask: R) {
        self.assembler.testl_rr(mask, reg);
    }

    pub fn test32_ri(&mut self, reg: R, mask: TrustedImm32) {
        self.generate_test32_r(reg, mask);
    }

    pub fn test32_rrr(&mut self, cond: ResultCondition, reg: R, mask: R, dest: R) {
        self.assembler.testl_rr(mask, reg);
        self.set32(cond.0, dest);
    }

    pub fn test32_rir(&mut self, cond: ResultCondition, reg: R, mask: TrustedImm32, dest: R) {
        self.generate_test32_r(reg, mask);
        self.set32(cond.0, dest);
    }

    pub fn test32_mir(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32, dest: R) {
        self.generate_test32_m(address, mask);
        self.set32(cond.0, dest);
    }

    fn generate_test64_r(&mut self, reg: R, mask: TrustedImm32) {
        if mask.0 == -1 {
            self.assembler.testq_rr(reg, reg);
        } else if mask.0 & !0xff == 0 && (reg as u8) < (R::Esp as u8) {
            self.assembler.testb_i8r(mask.0, reg);
        } else if mask.0 >= 0 {
            self.assembler.testl_i32r(mask.0, reg);
        } else {
            self.assembler.testq_i32r(mask.0, reg);
        }
    }

    pub fn test64_rrr(&mut self, cond: ResultCondition, reg: R, mask: R, dest: R) {
        self.assembler.testq_rr(mask, reg);
        self.set32(cond.0, dest);
    }

    pub fn test64_rir(&mut self, cond: ResultCondition, reg: R, mask: TrustedImm32, dest: R) {
        self.generate_test64_r(reg, mask);
        self.set32(cond.0, dest);
    }

    pub fn set_carry_r(&mut self, dest: R) {
        self.set32(Condition::C, dest);
    }

    pub fn move_conditionally32_rrrr(&mut self, cond: RelationalCondition, left: R, right: R, src: R, dest: R) {
        self.assembler.cmpl_rr(right, left);
        self.cmov(cond.0, src, dest);
    }

    pub fn move_conditionally32_rrrrr(&mut self, cond: RelationalCondition, left: R, right: R, then_case: R, else_case: R, dest: R) {
        self.assembler.cmpl_rr(right, left);
        self.move_conditionally_after_compare(cond.0, then_case, else_case, dest);
    }

    pub fn move_conditionally32_rirrr(&mut self, cond: RelationalCondition, left: R, right: TrustedImm32, then_case: R, else_case: R, dest: R) {
        if right.0 == 0 {
            if let Some(rc) = Self::commute_compare_to_zero_into_test(cond) {
                self.move_conditionally_test32_rrrrr(rc, left, left, then_case, else_case, dest);
                return;
            }
        }
        self.assembler.cmpl_ir(right.0, left);
        self.move_conditionally_after_compare(cond.0, then_case, else_case, dest);
    }

    fn move_conditionally_after_compare(&mut self, cond: Condition, then_case: R, mut else_case: R, dest: R) {
        if then_case != dest && else_case != dest {
            self.move_rr(else_case, dest);
            else_case = dest;
        }
        if else_case == dest {
            self.cmov(cond, then_case, dest);
        } else {
            self.cmov(cond.invert(), else_case, dest);
        }
    }

    pub fn move_conditionally_test32_rrrr(&mut self, cond: ResultCondition, test_reg: R, mask: R, src: R, dest: R) {
        self.assembler.testl_rr(test_reg, mask);
        self.cmov(cond.0, src, dest);
    }

    pub fn move_conditionally_test32_rrrrr(&mut self, cond: ResultCondition, left: R, right: R, then_case: R, else_case: R, dest: R) {
        self.assembler.testl_rr(right, left);
        self.move_conditionally_after_compare(cond.0, then_case, else_case, dest);
    }

    pub fn move_conditionally_test32_rirr(&mut self, cond: ResultCondition, test_reg: R, mask: TrustedImm32, src: R, dest: R) {
        self.generate_test32_r(test_reg, mask);
        self.cmov(cond.0, src, dest);
    }

    pub fn move_conditionally_test32_rirrr(&mut self, cond: ResultCondition, test_reg: R, mask: TrustedImm32, then_case: R, else_case: R, dest: R) {
        self.generate_test32_r(test_reg, mask);
        self.move_conditionally_after_compare(cond.0, then_case, else_case, dest);
    }

    pub fn move_conditionally64_rrrr(&mut self, cond: RelationalCondition, left: R, right: R, src: R, dest: R) {
        self.assembler.cmpq_rr(right, left);
        self.cmov(cond.0, src, dest);
    }

    pub fn move_conditionally64_rrrrr(&mut self, cond: RelationalCondition, left: R, right: R, then_case: R, else_case: R, dest: R) {
        self.assembler.cmpq_rr(right, left);
        self.move_conditionally_after_compare(cond.0, then_case, else_case, dest);
    }

    pub fn move_conditionally64_rirrr(&mut self, cond: RelationalCondition, left: R, right: TrustedImm32, then_case: R, else_case: R, dest: R) {
        if right.0 == 0 {
            if let Some(rc) = Self::commute_compare_to_zero_into_test(cond) {
                self.move_conditionally_test64_rrrrr(rc, left, left, then_case, else_case, dest);
                return;
            }
        }
        self.assembler.cmpq_ir(right.0, left);
        self.move_conditionally_after_compare(cond.0, then_case, else_case, dest);
    }

    pub fn move_conditionally_test64_rrrr(&mut self, cond: ResultCondition, test_reg: R, mask: R, src: R, dest: R) {
        self.assembler.testq_rr(test_reg, mask);
        self.cmov(cond.0, src, dest);
    }

    pub fn move_conditionally_test64_rrrrr(&mut self, cond: ResultCondition, left: R, right: R, then_case: R, else_case: R, dest: R) {
        self.assembler.testq_rr(right, left);
        self.move_conditionally_after_compare(cond.0, then_case, else_case, dest);
    }

    pub fn move_conditionally_test64_rirr(&mut self, cond: ResultCondition, test_reg: R, mask: TrustedImm32, src: R, dest: R) {
        self.generate_test64_r(test_reg, mask);
        self.cmov(cond.0, src, dest);
    }

    pub fn move_conditionally_test64_rirrr(&mut self, cond: ResultCondition, test_reg: R, mask: TrustedImm32, then_case: R, else_case: R, dest: R) {
        self.generate_test64_r(test_reg, mask);
        self.move_conditionally_after_compare(cond.0, then_case, else_case, dest);
    }

    pub fn compare_on_flags32_rr(&mut self, left: R, right: R) {
        self.assembler.cmpl_rr(right, left);
    }

    pub fn compare_on_flags32_ri(&mut self, left: R, right: TrustedImm32) {
        self.assembler.cmpl_ir(right.0, left);
    }

    pub fn compare_on_flags64_rr(&mut self, left: R, right: R) {
        self.assembler.cmpq_rr(right, left);
    }

    pub fn compare_on_flags64_ri(&mut self, left: R, right: TrustedImm32) {
        self.assembler.cmpq_ir(right.0, left);
    }

    pub fn test_on_flags32_rr(&mut self, left: R, right: R) {
        self.assembler.testl_rr(right, left);
    }

    pub fn test_on_flags64_rr(&mut self, left: R, right: R) {
        self.assembler.testq_rr(right, left);
    }

    pub fn branch_on_flags(&mut self, cond: Condition) -> Jump {
        self.jcc(cond)
    }

    pub fn move_conditionally_on_flags64_rr(&mut self, cond: RelationalCondition, src: R, dest: R) {
        self.cmov(Self::x86_condition(cond), src, dest);
    }

    pub fn branch8_mi(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm32) -> Jump {
        self.assembler.cmpb_im(right.0 as i8 as i32, left.offset, left.base);
        self.jcc(cond.0)
    }

    pub fn branch8_bi(&mut self, cond: RelationalCondition, left: BaseIndex, right: TrustedImm32) -> Jump {
        self.assembler.cmpb_im_bi(right.0 as i8 as i32, left.offset, left.base, left.index, left.scale as i32);
        self.jcc(cond.0)
    }

    pub fn branch8_ai(&mut self, cond: RelationalCondition, left: AbsoluteAddress, right: TrustedImm32) -> Jump {
        self.move_pr(TrustedImmPtr(left.ptr), Self::SCRATCH_REGISTER);
        self.branch8_mi(cond, Address::new(Self::SCRATCH_REGISTER, 0), right)
    }

    pub fn branch16_mi(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm32) -> Jump {
        self.assembler.cmpw_im(right.0 as i16 as i32, left.offset, left.base);
        self.jcc(cond.0)
    }

    pub fn branch16_bi(&mut self, cond: RelationalCondition, left: BaseIndex, right: TrustedImm32) -> Jump {
        self.assembler.cmpw_im_bi(right.0 as i16 as i32, left.offset, left.base, left.index, left.scale as i32);
        self.jcc(cond.0)
    }

    pub fn branch32_rr(&mut self, cond: RelationalCondition, left: R, right: R) -> Jump {
        self.assembler.cmpl_rr(right, left);
        self.jcc(cond.0)
    }

    pub fn branch32_ri(&mut self, cond: RelationalCondition, left: R, right: TrustedImm32) -> Jump {
        if right.0 == 0 {
            if let Some(rc) = Self::commute_compare_to_zero_into_test(cond) {
                return self.branch_test32_rr(rc, left, left);
            }
        }
        self.assembler.cmpl_ir(right.0, left);
        self.jcc(cond.0)
    }

    pub fn branch32_rm(&mut self, cond: RelationalCondition, left: R, right: Address) -> Jump {
        self.assembler.cmpl_mr(right.offset, right.base, left);
        self.jcc(cond.0)
    }

    pub fn branch32_mr(&mut self, cond: RelationalCondition, left: Address, right: R) -> Jump {
        self.assembler.cmpl_rm(right, left.offset, left.base);
        self.jcc(cond.0)
    }

    pub fn branch32_mi(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm32) -> Jump {
        self.assembler.cmpl_im(right.0, left.offset, left.base);
        self.jcc(cond.0)
    }

    pub fn branch32_bi(&mut self, cond: RelationalCondition, left: BaseIndex, right: TrustedImm32) -> Jump {
        self.assembler.cmpl_im_bi(right.0, left.offset, left.base, left.index, left.scale as i32);
        self.jcc(cond.0)
    }

    pub fn branch32_br(&mut self, cond: RelationalCondition, left: BaseIndex, right: R) -> Jump {
        self.assembler.cmpl_rm_bi(right, left.offset, left.base, left.index, left.scale as i32);
        self.jcc(cond.0)
    }

    pub fn branch32_ar(&mut self, cond: RelationalCondition, left: AbsoluteAddress, right: R) -> Jump {
        self.move_pr(TrustedImmPtr(left.ptr), Self::SCRATCH_REGISTER);
        self.branch32_mr(cond, Address::new(Self::SCRATCH_REGISTER, 0), right)
    }

    pub fn branch32_ai(&mut self, cond: RelationalCondition, left: AbsoluteAddress, right: TrustedImm32) -> Jump {
        self.move_pr(TrustedImmPtr(left.ptr), Self::SCRATCH_REGISTER);
        self.branch32_mi(cond, Address::new(Self::SCRATCH_REGISTER, 0), right)
    }

    pub fn branch32_with_unaligned_half_words_bi(&mut self, cond: RelationalCondition, left: BaseIndex, right: TrustedImm32) -> Jump {
        self.branch32_bi(cond, left, right)
    }

    pub fn branch_test32_rr(&mut self, cond: ResultCondition, reg: R, mask: R) -> Jump {
        self.assembler.testl_rr(reg, mask);
        self.jcc(cond.0)
    }

    pub fn branch_test32_ri(&mut self, cond: ResultCondition, reg: R, mask: TrustedImm32) -> Jump {
        self.generate_test32_r(reg, mask);
        self.jcc(cond.0)
    }

    pub fn branch_test32_mi(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32) -> Jump {
        self.generate_test32_m(address, mask);
        self.jcc(cond.0)
    }

    pub fn branch_test32_bi(&mut self, cond: ResultCondition, address: BaseIndex, mask: TrustedImm32) -> Jump {
        if mask.0 == -1 {
            self.assembler.cmpl_im_bi(0, address.offset, address.base, address.index, address.scale as i32);
        } else {
            self.assembler.testl_i32m_bi(mask.0, address.offset, address.base, address.index, address.scale as i32);
        }
        self.jcc(cond.0)
    }

    pub fn branch_test32_ai(&mut self, cond: ResultCondition, address: AbsoluteAddress, mask: TrustedImm32) -> Jump {
        self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
        self.branch_test32_mi(cond, Address::new(Self::SCRATCH_REGISTER, 0), mask)
    }

    pub fn branch_test_bit32_ri(&mut self, cond: ResultCondition, test_value: R, bit: TrustedImm32) -> Jump {
        self.assembler.bt_ir(bit.0 % 32, test_value);
        self.branch_after_bt(cond)
    }

    pub fn branch_test_bit32_mi(&mut self, cond: ResultCondition, test_value: Address, bit: TrustedImm32) -> Jump {
        self.assembler.bt_im(bit.0 % 32, test_value.offset, test_value.base);
        self.branch_after_bt(cond)
    }

    pub fn branch_test_bit32_rr(&mut self, cond: ResultCondition, reg: R, bit: R) -> Jump {
        self.assembler.bt_rr(bit, reg);
        self.branch_after_bt(cond)
    }

    pub(crate) fn branch_after_bt(&mut self, cond: ResultCondition) -> Jump {
        if cond == ResultCondition::NonZero {
            self.jcc(Condition::B)
        } else {
            self.jcc(Condition::AE)
        }
    }

    pub fn branch_test8_mi(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32) -> Jump {
        let m = mask.0 as i8;
        if m == -1 {
            self.assembler.cmpb_im(0, address.offset, address.base);
        } else {
            self.assembler.testb_im(m as i32, address.offset, address.base);
        }
        self.jcc(cond.0)
    }

    pub fn branch_test8_bi(&mut self, cond: ResultCondition, address: BaseIndex, mask: TrustedImm32) -> Jump {
        let m = mask.0 as i8;
        if m == -1 {
            self.assembler.cmpb_im_bi(0, address.offset, address.base, address.index, address.scale as i32);
        } else {
            self.assembler.testb_im_bi(m as i32, address.offset, address.base, address.index, address.scale as i32);
        }
        self.jcc(cond.0)
    }

    pub fn branch_test8_ai(&mut self, cond: ResultCondition, address: AbsoluteAddress, mask: TrustedImm32) -> Jump {
        self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
        self.branch_test8_mi(cond, Address::new(Self::SCRATCH_REGISTER, 0), mask)
    }

    pub fn branch_test16_mi(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32) -> Jump {
        let m = mask.0 as i16;
        if m == -1 {
            self.assembler.cmpw_im(0, address.offset, address.base);
        } else {
            self.assembler.testw_im(m as i32, address.offset, address.base);
        }
        self.jcc(cond.0)
    }

    pub fn branch64_rr(&mut self, cond: RelationalCondition, left: R, right: R) -> Jump {
        self.assembler.cmpq_rr(right, left);
        self.jcc(cond.0)
    }

    pub fn branch64_ri(&mut self, cond: RelationalCondition, left: R, right: TrustedImm32) -> Jump {
        if right.0 == 0 {
            if let Some(rc) = Self::commute_compare_to_zero_into_test(cond) {
                return self.branch_test64_rr(rc, left, left);
            }
        }
        self.assembler.cmpq_ir(right.0, left);
        self.jcc(cond.0)
    }

    pub fn branch64_rq(&mut self, cond: RelationalCondition, left: R, right: TrustedImm64) -> Jump {
        if right.0 == right.0 as i32 as i64 {
            return self.branch64_ri(cond, left, TrustedImm32(right.0 as i32));
        }
        self.move_qr(right, Self::SCRATCH_REGISTER);
        self.branch64_rr(cond, left, Self::SCRATCH_REGISTER)
    }

    pub fn branch64_rm(&mut self, cond: RelationalCondition, left: R, right: Address) -> Jump {
        self.assembler.cmpq_mr(right.offset, right.base, left);
        self.jcc(cond.0)
    }

    pub fn branch64_mr(&mut self, cond: RelationalCondition, left: Address, right: R) -> Jump {
        self.assembler.cmpq_rm(right, left.offset, left.base);
        self.jcc(cond.0)
    }

    pub fn branch64_mi(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm32) -> Jump {
        self.assembler.cmpq_im(right.0, left.offset, left.base);
        self.jcc(cond.0)
    }

    pub fn branch64_mq(&mut self, cond: RelationalCondition, left: Address, right: TrustedImm64) -> Jump {
        if right.0 == right.0 as i32 as i64 {
            return self.branch64_mi(cond, left, TrustedImm32(right.0 as i32));
        }
        self.move_qr(right, Self::SCRATCH_REGISTER);
        self.branch64_mr(cond, left, Self::SCRATCH_REGISTER)
    }

    pub fn branch64_br(&mut self, cond: RelationalCondition, left: BaseIndex, right: R) -> Jump {
        self.assembler.cmpq_rm_bi(right, left.offset, left.base, left.index, left.scale as i32);
        self.jcc(cond.0)
    }

    pub fn branch64_ar(&mut self, cond: RelationalCondition, left: AbsoluteAddress, right: R) -> Jump {
        self.move_pr(TrustedImmPtr(left.ptr), Self::SCRATCH_REGISTER);
        self.branch64_mr(cond, Address::new(Self::SCRATCH_REGISTER, 0), right)
    }

    pub fn branch_ptr_rr(&mut self, cond: RelationalCondition, left: R, right: R) -> Jump {
        self.branch64_rr(cond, left, right)
    }

    pub fn branch_ptr_rp(&mut self, cond: RelationalCondition, left: R, right: TrustedImmPtr) -> Jump {
        self.branch64_rq(cond, left, right.as_imm64())
    }

    pub fn branch_ptr_mr(&mut self, cond: RelationalCondition, left: Address, right: R) -> Jump {
        self.branch64_mr(cond, left, right)
    }

    pub fn branch_test64_rr(&mut self, cond: ResultCondition, reg: R, mask: R) -> Jump {
        self.assembler.testq_rr(reg, mask);
        self.jcc(cond.0)
    }

    pub fn branch_test64_ri(&mut self, cond: ResultCondition, reg: R, mask: TrustedImm32) -> Jump {
        self.generate_test64_r(reg, mask);
        self.jcc(cond.0)
    }

    pub fn branch_test64_rq(&mut self, cond: ResultCondition, reg: R, mask: TrustedImm64) -> Jump {
        if mask.0 == mask.0 as i32 as i64 {
            return self.branch_test64_ri(cond, reg, TrustedImm32(mask.0 as i32));
        }
        self.move_qr(mask, Self::SCRATCH_REGISTER);
        self.branch_test64_rr(cond, reg, Self::SCRATCH_REGISTER)
    }

    pub fn branch_test64_mr(&mut self, cond: ResultCondition, address: Address, reg: R) -> Jump {
        self.assembler.testq_rm(reg, address.offset, address.base);
        self.jcc(cond.0)
    }

    pub fn branch_test64_mi(&mut self, cond: ResultCondition, address: Address, mask: TrustedImm32) -> Jump {
        if mask.0 == -1 {
            self.assembler.cmpq_im(0, address.offset, address.base);
        } else {
            self.assembler.testq_i32m(mask.0, address.offset, address.base);
        }
        self.jcc(cond.0)
    }

    pub fn branch_test64_bi(&mut self, cond: ResultCondition, address: BaseIndex, mask: TrustedImm32) -> Jump {
        if mask.0 == -1 {
            self.assembler.cmpq_im_bi(0, address.offset, address.base, address.index, address.scale as i32);
        } else {
            self.assembler.testq_i32m_bi(mask.0, address.offset, address.base, address.index, address.scale as i32);
        }
        self.jcc(cond.0)
    }

    pub fn branch_test64_ai(&mut self, cond: ResultCondition, address: AbsoluteAddress, mask: TrustedImm32) -> Jump {
        self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
        self.branch_test64_mi(cond, Address::new(Self::SCRATCH_REGISTER, 0), mask)
    }

    pub fn branch_test_bit64_ri(&mut self, cond: ResultCondition, test_value: R, bit: TrustedImm32) -> Jump {
        self.assembler.bt_ir(bit.0 % 64, test_value);
        self.branch_after_bt(cond)
    }

    pub fn branch_test_bit64_rr(&mut self, cond: ResultCondition, reg: R, bit: R) -> Jump {
        self.assembler.btq_rr(bit, reg);
        self.branch_after_bt(cond)
    }

    pub fn branch_add32_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.add32_rr(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_add32_ir(&mut self, cond: ResultCondition, imm: TrustedImm32, dest: R) -> Jump {
        self.assembler.addl_ir(imm.0, dest);
        self.jcc(cond.0)
    }

    pub fn branch_add32_im(&mut self, cond: ResultCondition, src: TrustedImm32, dest: Address) -> Jump {
        self.add32_im(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_add32_rm(&mut self, cond: ResultCondition, src: R, dest: Address) -> Jump {
        self.add32_rm(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_add32_mr(&mut self, cond: ResultCondition, src: Address, dest: R) -> Jump {
        self.add32_mr(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_add32_rrr(&mut self, cond: ResultCondition, src1: R, src2: R, dest: R) -> Jump {
        if src1 == dest {
            return self.branch_add32_rr(cond, src2, dest);
        }
        self.move32_if_needed(src2, dest);
        self.branch_add32_rr(cond, src1, dest)
    }

    pub fn branch_add32_rmr(&mut self, cond: ResultCondition, op1: R, op2: Address, dest: R) -> Jump {
        if op1 == dest {
            return self.branch_add32_mr(cond, op2, dest);
        }
        if op2.base == dest {
            self.load32_mr(op2, dest);
            return self.branch_add32_rr(cond, op1, dest);
        }
        self.zero_extend32_to_word_rr(op1, dest);
        self.branch_add32_mr(cond, op2, dest)
    }

    pub fn branch_add32_mrr(&mut self, cond: ResultCondition, src1: Address, src2: R, dest: R) -> Jump {
        self.branch_add32_rmr(cond, src2, src1, dest)
    }

    pub fn branch_add32_rir(&mut self, cond: ResultCondition, src: R, imm: TrustedImm32, dest: R) -> Jump {
        self.move32_if_needed(src, dest);
        self.branch_add32_ir(cond, imm, dest)
    }

    pub fn branch_mul32_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.mul32_rr(src, dest);
        if cond != ResultCondition::Overflow {
            self.assembler.testl_rr(dest, dest);
        }
        self.jcc(cond.0)
    }

    pub fn branch_mul32_mr(&mut self, cond: ResultCondition, src: Address, dest: R) -> Jump {
        self.mul32_mr(src, dest);
        if cond != ResultCondition::Overflow {
            self.assembler.testl_rr(dest, dest);
        }
        self.jcc(cond.0)
    }

    pub fn branch_mul32_rir(&mut self, cond: ResultCondition, src: R, imm: TrustedImm32, dest: R) -> Jump {
        self.mul32_irr(imm, src, dest);
        if cond != ResultCondition::Overflow {
            self.assembler.testl_rr(dest, dest);
        }
        self.jcc(cond.0)
    }

    pub fn branch_mul32_rrr(&mut self, cond: ResultCondition, src1: R, src2: R, dest: R) -> Jump {
        if src1 == dest {
            return self.branch_mul32_rr(cond, src2, dest);
        }
        self.move32_if_needed(src2, dest);
        self.branch_mul32_rr(cond, src1, dest)
    }

    pub fn branch_sub32_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.sub32_rr(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_sub32_ir(&mut self, cond: ResultCondition, imm: TrustedImm32, dest: R) -> Jump {
        self.assembler.subl_ir(imm.0, dest);
        self.jcc(cond.0)
    }

    pub fn branch_sub32_im(&mut self, cond: ResultCondition, imm: TrustedImm32, dest: Address) -> Jump {
        self.sub32_im(imm, dest);
        self.jcc(cond.0)
    }

    pub fn branch_sub32_rm(&mut self, cond: ResultCondition, src: R, dest: Address) -> Jump {
        self.sub32_rm(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_sub32_mr(&mut self, cond: ResultCondition, src: Address, dest: R) -> Jump {
        self.sub32_mr(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_sub32_rrr(&mut self, cond: ResultCondition, src1: R, src2: R, dest: R) -> Jump {
        debug_assert!(src1 == dest || src2 != dest);
        self.move32_if_needed(src1, dest);
        self.branch_sub32_rr(cond, src2, dest)
    }

    pub fn branch_sub32_rir(&mut self, cond: ResultCondition, src1: R, src2: TrustedImm32, dest: R) -> Jump {
        self.move32_if_needed(src1, dest);
        self.branch_sub32_ir(cond, src2, dest)
    }

    pub fn branch_neg32_r(&mut self, cond: ResultCondition, src_dest: R) -> Jump {
        self.neg32_r(src_dest);
        self.jcc(cond.0)
    }

    pub fn branch_or32_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.or32_rr(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_add64_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.add64_rr(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_add64_ir(&mut self, cond: ResultCondition, src: TrustedImm32, dest: R) -> Jump {
        self.assembler.addq_ir(src.0, dest);
        self.jcc(cond.0)
    }

    pub fn branch_add64_rrr(&mut self, cond: ResultCondition, src1: R, src2: R, dest: R) -> Jump {
        if src1 == dest {
            return self.branch_add64_rr(cond, src2, dest);
        }
        self.move_rr(src2, dest);
        self.branch_add64_rr(cond, src1, dest)
    }

    pub fn branch_add64_rir(&mut self, cond: ResultCondition, src: R, imm: TrustedImm32, dest: R) -> Jump {
        self.move_rr(src, dest);
        self.branch_add64_ir(cond, imm, dest)
    }

    pub fn branch_add64_mr(&mut self, cond: ResultCondition, src: Address, dest: R) -> Jump {
        self.add64_mr(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_mul64_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.mul64_rr(src, dest);
        if cond != ResultCondition::Overflow {
            self.assembler.testq_rr(dest, dest);
        }
        self.jcc(cond.0)
    }

    pub fn branch_mul64_rrr(&mut self, cond: ResultCondition, src1: R, src2: R, dest: R) -> Jump {
        if src1 == dest {
            return self.branch_mul64_rr(cond, src2, dest);
        }
        self.move_rr(src2, dest);
        self.branch_mul64_rr(cond, src1, dest)
    }

    pub fn branch_sub64_rr(&mut self, cond: ResultCondition, src: R, dest: R) -> Jump {
        self.sub64_rr(src, dest);
        self.jcc(cond.0)
    }

    pub fn branch_sub64_ir(&mut self, cond: ResultCondition, imm: TrustedImm32, dest: R) -> Jump {
        self.assembler.subq_ir(imm.0, dest);
        self.jcc(cond.0)
    }

    pub fn branch_sub64_rir(&mut self, cond: ResultCondition, src1: R, src2: TrustedImm32, dest: R) -> Jump {
        self.move_rr(src1, dest);
        self.branch_sub64_ir(cond, src2, dest)
    }

    pub fn branch_sub64_rrr(&mut self, cond: ResultCondition, src1: R, src2: R, dest: R) -> Jump {
        debug_assert!(src1 == dest || src2 != dest);
        self.move_rr(src1, dest);
        self.branch_sub64_rr(cond, src2, dest)
    }

    pub fn branch_neg64_r(&mut self, cond: ResultCondition, src_dest: R) -> Jump {
        self.neg64_r(src_dest);
        self.jcc(cond.0)
    }

    pub fn jump(&mut self) -> Jump {
        Jump::new(self.assembler.jmp())
    }

    pub fn jump_to(&mut self, target: Label) {
        let j = self.jump();
        j.link_to(target, self);
    }

    pub fn far_jump_r(&mut self, target: R) {
        self.assembler.jmp_r(target);
    }

    pub fn far_jump_m(&mut self, address: Address) {
        self.assembler.jmp_m(address.offset, address.base);
    }

    pub fn far_jump_b(&mut self, address: BaseIndex) {
        self.assembler.jmp_m_bi(address.offset, address.base, address.index, address.scale as i32);
    }

    pub fn far_jump_p(&mut self, target: TrustedImmPtr) {
        self.move_pr(target, Self::SCRATCH_REGISTER);
        self.assembler.jmp_r(Self::SCRATCH_REGISTER);
    }

    pub fn far_jump_a(&mut self, address: AbsoluteAddress) {
        self.move_pr(TrustedImmPtr(address.ptr), Self::SCRATCH_REGISTER);
        self.assembler.jmp_m(0, Self::SCRATCH_REGISTER);
    }

    pub fn jump_r(&mut self, target: R) {
        self.far_jump_r(target);
    }

    pub fn breakpoint(&mut self, _imm: u16) {
        self.assembler.int3();
    }

    pub fn is_breakpoint(address: *const u8) -> bool {
        X86Assembler::is_int3(address)
    }

    pub fn near_call(&mut self) -> Call {
        Call::new(self.assembler.call(), Call::LINKABLE_NEAR)
    }

    pub fn near_tail_call(&mut self) -> Call {
        Call::new(self.assembler.jmp(), Call::LINKABLE_NEAR_TAIL)
    }

    pub fn thread_safe_patchable_near_call(&mut self) -> Call {
        let call_opcode_size = 1;
        while (self.code_size() + call_opcode_size) % 4 != 0 {
            self.assembler.nop();
        }
        self.near_call()
    }

    pub fn thread_safe_patchable_near_tail_call(&mut self) -> Call {
        let jmp_opcode_size = 1;
        while (self.code_size() + jmp_opcode_size) % 4 != 0 {
            self.assembler.nop();
        }
        self.near_tail_call()
    }

    pub fn call(&mut self) -> Call {
        let _label = self.move_with_patch_pr(TrustedImmPtr(0), Self::SCRATCH_REGISTER);
        Call::new(self.assembler.call_r(Self::SCRATCH_REGISTER), Call::LINKABLE)
    }

    pub fn call_r(&mut self, target: R) -> Call {
        Call::new(self.assembler.call_r(target), Call::NONE)
    }

    pub fn call_m(&mut self, address: Address) {
        self.assembler.call_m(address.offset, address.base);
    }

    pub fn call_p(&mut self, function: TrustedImmPtr) -> Call {
        self.move_pr(function, Self::SCRATCH_REGISTER);
        self.call_r(Self::SCRATCH_REGISTER)
    }

    pub fn call_operation(&mut self, function: TrustedImmPtr) -> Call {
        self.call_p(function)
    }

    pub fn ret(&mut self) {
        self.assembler.ret();
    }

    pub fn ret_and_pop(&mut self, bytes: u16) {
        self.assembler.ret_iw(bytes);
    }

    pub fn nop(&mut self) {
        self.assembler.nop();
    }

    pub fn emit_nops(&mut self, size: usize) {
        self.assembler.emit_nops(size);
    }

    pub fn memory_fence(&mut self) {
        self.assembler.mfence();
    }

    pub fn store_fence(&mut self) {}

    pub fn load_fence(&mut self) {}

    pub fn lfence(&mut self) {
        self.assembler.lfence();
    }

    pub fn mfence(&mut self) {
        self.assembler.mfence();
    }

    pub fn sfence(&mut self) {
        self.assembler.sfence();
    }

    pub fn rdtsc(&mut self) {
        self.assembler.rdtsc();
    }

    pub fn pause(&mut self) {
        self.assembler.pause();
    }

    pub fn cpuid(&mut self) {
        self.assembler.cpuid();
    }

    pub fn prefetch_m(&mut self, address: Address) {
        self.assembler.prefetcht0(address.offset, address.base);
    }

    pub fn abort_with_reason(&mut self, reason: i32) {
        self.move_ir(TrustedImm32(reason), Self::SCRATCH_REGISTER);
        self.breakpoint(0);
    }

    pub fn abort_with_reason_and_misc(&mut self, reason: i32, misc: i64) {
        self.move_qr(TrustedImm64(misc), R::R10);
        self.abort_with_reason(reason);
    }

    pub fn branch_ptr_with_patch_rd(&mut self, cond: RelationalCondition, left: R, data_label: &mut DataLabelPtr, initial_right_value: TrustedImmPtr) -> Jump {
        *data_label = self.move_with_patch_pr(initial_right_value, Self::SCRATCH_REGISTER);
        self.branch64_rr(cond, left, Self::SCRATCH_REGISTER)
    }

    pub fn branch_ptr_with_patch_md(&mut self, cond: RelationalCondition, left: Address, data_label: &mut DataLabelPtr, initial_right_value: TrustedImmPtr) -> Jump {
        *data_label = self.move_with_patch_pr(initial_right_value, Self::SCRATCH_REGISTER);
        self.branch64_mr(cond, left, Self::SCRATCH_REGISTER)
    }

    pub fn branch32_with_patch_md(&mut self, cond: RelationalCondition, left: Address, data_label: &mut DataLabel32, initial_right_value: TrustedImm32) -> Jump {
        self.pad_before_patch();
        self.assembler.cmpl_im_force32(initial_right_value.0, left.offset, left.base);
        *data_label = DataLabel32 { label: self.assembler.label() };
        self.jcc(cond.0)
    }

    pub fn store_ptr_with_patch_pm(&mut self, initial_value: TrustedImmPtr, address: Address) -> DataLabelPtr {
        let label = self.move_with_patch_pr(initial_value, Self::SCRATCH_REGISTER);
        self.store64_rm(Self::SCRATCH_REGISTER, address);
        label
    }

    pub fn patchable_jump(&mut self) -> PatchableJump {
        PatchableJump::new(self.jump())
    }

    pub fn patchable_branch32_ri(&mut self, cond: RelationalCondition, reg: R, imm: TrustedImm32) -> PatchableJump {
        self.pad_before_patch();
        self.assembler.cmpl_ir_force32(imm.0, reg);
        PatchableJump::new(self.jcc(cond.0))
    }

    pub fn patchable_branch32_mi(&mut self, cond: RelationalCondition, address: Address, imm: TrustedImm32) -> PatchableJump {
        self.pad_before_patch();
        self.assembler.cmpl_im_force32(imm.0, address.offset, address.base);
        PatchableJump::new(self.jcc(cond.0))
    }

    pub fn patchable_branch64_rr(&mut self, cond: RelationalCondition, reg: R, right: R) -> PatchableJump {
        PatchableJump::new(self.branch64_rr(cond, reg, right))
    }

    pub fn patchable_branch64_rq(&mut self, cond: RelationalCondition, reg: R, right: TrustedImm64) -> PatchableJump {
        self.move_with_patch_pr(TrustedImmPtr(right.0 as usize), Self::SCRATCH_REGISTER);
        PatchableJump::new(self.branch64_rr(cond, reg, Self::SCRATCH_REGISTER))
    }

    pub fn patchable_branch_test32_ri(&mut self, cond: ResultCondition, reg: R, mask: TrustedImm32) -> PatchableJump {
        self.pad_before_patch();
        self.assembler.testl_i32r(mask.0, reg);
        PatchableJump::new(self.jcc(cond.0))
    }

    pub fn branch_atomic_strong_cas_after(&mut self, cond: StatusCondition) -> Jump {
        self.jcc(Self::x86_status_condition(cond))
    }

    pub fn load_from_tls32(&mut self, offset: u32, dst: R) {
        self.assembler.gs();
        self.assembler.movl_mr_addr(offset, dst);
    }

    pub fn load_from_tls64(&mut self, offset: u32, dst: R) {
        self.assembler.gs();
        self.assembler.movq_mr_addr(offset, dst);
    }

    pub fn store_to_tls32(&mut self, src: R, offset: u32) {
        self.assembler.gs();
        self.assembler.movl_rm_addr(src, offset);
    }

    pub fn store_to_tls64(&mut self, src: R, offset: u32) {
        self.assembler.gs();
        self.assembler.movq_rm_addr(src, offset);
    }



}

impl MacroAssemblerX86_64 {
    pub unsafe fn link_jump(code: *mut u8, jump: Jump, target: *const u8) {
        X86Assembler::link_jump_raw(code, jump.label, target);
    }

    pub unsafe fn link_call(code: *mut u8, call: Call, function: *const u8) {
        if call.is_flag_set(Call::NEAR) {
            X86Assembler::link_call_raw(code, call.label, function);
        } else {
            X86Assembler::link_pointer_raw(code, call.label.label_at_offset(-REPATCH_OFFSET_CALL_R11), function as usize);
        }
    }

    pub unsafe fn link_pointer(code: *mut u8, label: AssemblerLabel, value: usize) {
        X86Assembler::link_pointer_raw(code, label, value);
    }

    pub fn get_linker_call_return_offset(call: Call) -> u32 {
        call.label.offset()
    }

    pub fn far_call_pointer_label(call: Call) -> AssemblerLabel {
        call.label.label_at_offset(-REPATCH_OFFSET_CALL_R11)
    }

    pub unsafe fn read_call_target(call: *const u8, near: bool) -> *const u8 {
        if near {
            X86Assembler::read_call_target(call)
        } else {
            X86Assembler::read_pointer(call.sub(REPATCH_OFFSET_CALL_R11 as usize)) as *const u8
        }
    }

    pub unsafe fn repatch_call(call: *mut u8, near: bool, destination: *const u8) {
        if near {
            X86Assembler::relink_call(call, destination);
        } else {
            X86Assembler::repatch_pointer(call.sub(REPATCH_OFFSET_CALL_R11 as usize), destination as usize);
        }
    }

    pub unsafe fn repatch_near_call(call: *mut u8, destination: *const u8) {
        X86Assembler::relink_call(call, destination);
    }

    pub unsafe fn repatch_jump(jump: *mut u8, destination: *const u8) {
        X86Assembler::relink_jump(jump, destination);
    }

    pub unsafe fn repatch_pointer(where_: *mut u8, value: usize) {
        X86Assembler::repatch_pointer(where_, value);
    }

    pub unsafe fn repatch_int32(where_: *mut u8, value: i32) {
        X86Assembler::repatch_int32(where_, value);
    }

    pub unsafe fn repatch_compact(where_: *mut u8, value: i32) {
        debug_assert!(Self::is_compact_ptr_aligned_address_offset(value as isize));
        X86Assembler::repatch_int8(where_, value as i8);
    }

    pub unsafe fn read_pointer(where_: *const u8) -> usize {
        X86Assembler::read_pointer(where_)
    }

    pub unsafe fn replace_with_vm_halt(instruction_start: *mut u8) {
        X86Assembler::replace_with_hlt(instruction_start);
    }

    pub unsafe fn replace_with_jump(instruction_start: *mut u8, destination: *const u8) {
        X86Assembler::replace_with_jump(instruction_start, destination);
    }

    pub unsafe fn replace_with_nops(instruction_start: *mut u8, size: usize) {
        X86Assembler::replace_with_nops(instruction_start, size);
    }

    pub const fn max_jump_replacement_size() -> usize {
        X86Assembler::max_jump_replacement_size()
    }

    pub const fn patchable_jump_size() -> usize {
        X86Assembler::patchable_jump_size()
    }

    pub fn can_jump_replace_patchable_branch_ptr_with_patch() -> bool {
        true
    }

    pub fn can_jump_replace_patchable_branch32_with_patch() -> bool {
        true
    }

    pub fn start_of_branch_ptr_with_patch_on_register(label: *const u8) -> *const u8 {
        let rex_bytes = 1;
        let opcode_bytes = 1;
        let immediate_bytes = 8;
        unsafe { label.sub(rex_bytes + opcode_bytes + immediate_bytes) }
    }

    pub fn start_of_patchable_branch_ptr_with_patch_on_address(label: *const u8) -> *const u8 {
        Self::start_of_branch_ptr_with_patch_on_register(label)
    }

    pub fn start_of_branch32_with_patch_on_register(label: *const u8) -> *const u8 {
        let rex_bytes = 1;
        let opcode_bytes = 1;
        let immediate_bytes = 4;
        unsafe { label.sub(rex_bytes + opcode_bytes + immediate_bytes) }
    }

    pub fn start_of_patchable_branch32_with_patch_on_address(label: *const u8) -> *const u8 {
        Self::start_of_branch32_with_patch_on_register(label)
    }

    pub unsafe fn revert_jump_replacement_to_patchable_branch_ptr_with_patch(instruction_start: *mut u8, _address: Address, initial_value: usize) {
        X86Assembler::revert_jump_to_movq_i64r(instruction_start, initial_value as i64, Self::SCRATCH_REGISTER);
    }

    pub unsafe fn revert_jump_replacement_to_patchable_branch32_with_patch(instruction_start: *mut u8, _address: Address, initial_value: i32) {
        X86Assembler::revert_jump_to_movl_i32r(instruction_start, initial_value, Self::SCRATCH_REGISTER);
    }

    pub unsafe fn revert_jump_replacement_to_branch_ptr_with_patch(instruction_start: *mut u8, _reg: R, initial_value: usize) {
        X86Assembler::revert_jump_to_movq_i64r(instruction_start, initial_value as i64, Self::SCRATCH_REGISTER);
    }
}

impl MacroAssemblerX86_64 {
    pub fn move_pc_relative_address(&mut self, dest: R, _reach: PCRelativeReach) -> Label {
        let start = self.label();
        self.assembler.leaq_rip(dest);
        start
    }

    pub fn load_pc_relative64(&mut self, dest: R) -> Label {
        let start = self.label();
        self.assembler.movq_rip(dest);
        start
    }

    pub fn compare_pc_relative64(&mut self, left: R) -> Label {
        let start = self.label();
        self.assembler.cmpq_rip(left);
        start
    }

    fn pc_relative_load_label(&mut self) -> Label {
        Label { label: self.assembler.buffer().label().label_at_offset(-(Self::relocation_size(RelocationKind::Load64) as i32)) }
    }

    pub fn load_pc_relative_double(&mut self, dest: F) -> Label {
        self.assembler.movsd_rip(dest);
        self.pc_relative_load_label()
    }

    pub fn add_pc_relative_double(&mut self, dest: F) -> Label {
        self.assembler.addsd_rip(dest);
        self.pc_relative_load_label()
    }

    pub fn sub_pc_relative_double(&mut self, dest: F) -> Label {
        self.assembler.subsd_rip(dest);
        self.pc_relative_load_label()
    }

    pub fn mul_pc_relative_double(&mut self, dest: F) -> Label {
        self.assembler.mulsd_rip(dest);
        self.pc_relative_load_label()
    }

    pub fn div_pc_relative_double(&mut self, dest: F) -> Label {
        self.assembler.divsd_rip(dest);
        self.pc_relative_load_label()
    }

    pub fn move_instance_address(&mut self, instance: R, dest: R) -> Label {
        assert!(instance != R::Esp && instance != R::R12);
        let start = self.label();
        self.assembler.leaq_mr_disp32(0, instance, dest);
        start
    }

    fn zero_and_label_patchable_number(&mut self) -> Label {
        let size = self.assembler.code_size();
        self.assembler.buffer_mut().write_i32(size - 4, 0);
        Label { label: AssemblerLabel::new((size - 4) as u32) }
    }

    pub fn move_number32_with_patch(&mut self, dest: R) -> Label {
        self.assembler.movl_i32r(PATCHABLE_NUMBER_PLACEHOLDER, dest);
        self.zero_and_label_patchable_number()
    }

    pub fn load_instance_word8(&mut self, instance: R, dest: R) -> Label {
        self.assembler.movzbl_mr(PATCHABLE_NUMBER_PLACEHOLDER, instance, dest);
        self.zero_and_label_patchable_number()
    }

    pub fn load_instance_word32(&mut self, instance: R, dest: R) -> Label {
        self.assembler.movl_mr_disp32(PATCHABLE_NUMBER_PLACEHOLDER, instance, dest);
        self.zero_and_label_patchable_number()
    }

    pub fn load_instance_word64(&mut self, instance: R, dest: R) -> Label {
        self.assembler.movq_mr_disp32(PATCHABLE_NUMBER_PLACEHOLDER, instance, dest);
        self.zero_and_label_patchable_number()
    }

    pub fn load_instance_double(&mut self, instance: R, dest: F) -> Label {
        self.assembler.movsd_mr(PATCHABLE_NUMBER_PLACEHOLDER, instance, dest);
        self.zero_and_label_patchable_number()
    }

    pub fn store_instance_word8(&mut self, source: R, instance: R) -> Label {
        self.assembler.movb_rm(source, PATCHABLE_NUMBER_PLACEHOLDER, instance);
        self.zero_and_label_patchable_number()
    }

    pub fn store_instance_word32(&mut self, source: R, instance: R) -> Label {
        self.assembler.movl_rm_disp32(source, PATCHABLE_NUMBER_PLACEHOLDER, instance);
        self.zero_and_label_patchable_number()
    }

    pub fn store_instance_word64(&mut self, source: R, instance: R) -> Label {
        self.assembler.movq_rm_disp32(source, PATCHABLE_NUMBER_PLACEHOLDER, instance);
        self.zero_and_label_patchable_number()
    }

    pub fn store_instance_double(&mut self, source: F, instance: R) -> Label {
        self.assembler.movsd_rm(source, PATCHABLE_NUMBER_PLACEHOLDER, instance);
        self.zero_and_label_patchable_number()
    }

    pub const fn relocation_size(kind: RelocationKind) -> u32 {
        match kind {
            RelocationKind::Call | RelocationKind::Jump => 5,
            RelocationKind::ShortJump | RelocationKind::ShortConditionalJump => 2,
            RelocationKind::ConditionalJump => 6,
            RelocationKind::AddressNear | RelocationKind::AddressFar | RelocationKind::Load64 | RelocationKind::InstanceOffset => 7,
            RelocationKind::Distance32 | RelocationKind::Number32 | RelocationKind::InstanceAccess | RelocationKind::NumberWord => 4,
            RelocationKind::ConditionalJumpThenNop
            | RelocationKind::TestBitJump
            | RelocationKind::TestBitJumpThenNop
            | RelocationKind::InvertedJumpThenJump => 0,
        }
    }

    pub const fn relocation_reach(kind: RelocationKind) -> i64 {
        match kind {
            RelocationKind::Call
            | RelocationKind::Jump
            | RelocationKind::ConditionalJump
            | RelocationKind::AddressNear
            | RelocationKind::AddressFar
            | RelocationKind::Load64
            | RelocationKind::Distance32
            | RelocationKind::InstanceOffset
            | RelocationKind::InstanceAccess => NEAR_JUMP_RANGE,
            RelocationKind::ShortJump | RelocationKind::ShortConditionalJump => SHORT_JUMP_REACH,
            _ => 0,
        }
    }

    fn add_to_distance32(instructions: &mut [u8], distance: i64) -> bool {
        let current = i32::from_le_bytes(instructions[0..4].try_into().unwrap()) as i64;
        let sum = current + distance;
        if sum != sum as i32 as i64 {
            return false;
        }
        instructions[0..4].copy_from_slice(&(sum as i32).to_le_bytes());
        true
    }

    pub fn set_relocation_distance(kind: RelocationKind, instructions: &mut [u8], distance: i64) -> bool {
        assert!(instructions.len() == Self::relocation_size(kind) as usize);
        let displacement = distance - instructions.len() as i64;
        let n = instructions.len();
        match kind {
            RelocationKind::Call
            | RelocationKind::Jump
            | RelocationKind::ConditionalJump
            | RelocationKind::AddressNear
            | RelocationKind::AddressFar
            | RelocationKind::Load64 => {
                if displacement != displacement as i32 as i64 {
                    return false;
                }
                instructions[n - 4..].copy_from_slice(&(displacement as i32).to_le_bytes());
                true
            }
            RelocationKind::ShortJump | RelocationKind::ShortConditionalJump => {
                if displacement != displacement as i8 as i64 {
                    return false;
                }
                instructions[n - 1] = displacement as i8 as u8;
                true
            }
            RelocationKind::Distance32 => Self::add_to_distance32(instructions, distance),
            _ => panic!("relocation kind has no distance"),
        }
    }

    pub fn apply_relocation(kind: RelocationKind, code: &mut [u8], site: usize, target: usize) -> bool {
        let size = Self::relocation_size(kind) as usize;
        assert!(size != 0 && size <= code.len() && site <= code.len() - size);
        let instructions = &mut code[site..site + size];
        match kind {
            RelocationKind::InstanceOffset | RelocationKind::Number32 | RelocationKind::InstanceAccess | RelocationKind::NumberWord => {
                if target as u64 > u32::MAX as u64 {
                    return false;
                }
                instructions[size - 4..].copy_from_slice(&(target as u32).to_le_bytes());
                true
            }
            _ => Self::set_relocation_distance(kind, instructions, target as i64 - site as i64),
        }
    }

    pub fn jump_list_link(&mut self, list: &JumpList) {
        list.link(self);
    }
}

impl crate::link_buffer::LinkableMacroAssembler for MacroAssemblerX86_64 {
    fn take_linked_code(&mut self) -> crate::link_buffer::LinkedCode {
        let mut shifts = Vec::new();
        if self.shortens_jumps {
            self.assembler.assign_jump_kinds();
            shifts = self.assembler.shorten_jumps().into_iter().map(|s| (s.from, s.shift)).collect();
        }
        crate::link_buffer::LinkedCode { bytes: self.assembler.take_code(), shifts, branch_out_of_reach: false }
    }

    fn take_link_tasks(&mut self) -> Vec<crate::link_buffer::LinkTask> {
        std::mem::take(&mut self.link_tasks.0)
    }

    unsafe fn link_jump_raw(code: *mut u8, jump: Jump, target: *const u8) {
        X86Assembler::link_jump_raw(code, jump.label, target);
    }

    unsafe fn link_call_raw(code: *mut u8, call: Call, target: *const u8) {
        Self::link_call(code, call, target);
    }

    unsafe fn link_pointer_raw(code: *mut u8, label: AssemblerLabel, value: usize) {
        X86Assembler::link_pointer_raw(code, label, value);
    }

    fn call_object_relocations(call: Call, out: &mut Vec<(u32, ObjectRelocationKind)>) {
        if call.is_flag_set(Call::NEAR) {
            out.push((call.label.offset() - 4, ObjectRelocationKind::X86Rel32));
        } else {
            out.push((call.label.offset() - REPATCH_OFFSET_CALL_R11 as u32 - 8, ObjectRelocationKind::X86Abs64));
        }
    }

    fn jump_object_relocations(jump: Jump, out: &mut Vec<(u32, ObjectRelocationKind)>) {
        out.push((jump.label.offset() - 4, ObjectRelocationKind::X86Rel32));
    }

    fn pointer_object_relocations(label: AssemblerLabel, out: &mut Vec<(u32, ObjectRelocationKind)>) {
        out.push((label.offset() - 8, ObjectRelocationKind::X86Abs64));
    }

    fn relocation_size_of(kind: RelocationKind) -> u32 {
        Self::relocation_size(kind)
    }

    fn apply_relocation_in(kind: RelocationKind, code: &mut [u8], site: usize, target: usize) -> bool {
        Self::apply_relocation(kind, code, site, target)
    }

    fn relocation_object_kinds(kind: RelocationKind, site: u32, out: &mut Vec<(u32, ObjectRelocationKind)>) {
        let size = Self::relocation_size(kind);
        match kind {
            RelocationKind::Call
            | RelocationKind::Jump
            | RelocationKind::ConditionalJump
            | RelocationKind::AddressNear
            | RelocationKind::AddressFar
            | RelocationKind::Load64 => out.push((site + size - 4, ObjectRelocationKind::X86RipRelative32)),
            RelocationKind::InstanceOffset | RelocationKind::Number32 | RelocationKind::InstanceAccess | RelocationKind::NumberWord => {
                out.push((site + size - 4, ObjectRelocationKind::Abs32))
            }
            RelocationKind::Distance32 => out.push((site, ObjectRelocationKind::X86Rel32)),
            _ => panic!("relocation kind cannot reference a symbol on x86-64"),
        }
    }
}