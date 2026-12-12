// Ported from JavaScriptCore assembler/MacroAssemblerARM64.h and MacroAssemblerARM64.cpp, BSD-2-Clause, Copyright Apple Inc.
#![allow(non_upper_case_globals)]
use super::assembler::{
    ARM64Assembler, Condition, ExtendType, JumpType, LinkRecord, LogicalImmediate, ShiftType, UInt12, S,
};
use super::registers::{FPRegisterID, RegisterID};
use crate::abstract_masm::{
    self, Jump, JumpLinker, Label, TrustedImm32, TrustedImm64, TrustedImmPtr,
};
use crate::buffer::AssemblerLabel;
use crate::common::is_uint12;
use crate::cpu::CpuFeatures;
use crate::simd::SIMDLane;

type R = RegisterID;
type F = FPRegisterID;
pub type Address = abstract_masm::Address<RegisterID>;
pub type BaseIndex = abstract_masm::BaseIndex<RegisterID>;
pub type ExtendedAddress = abstract_masm::ExtendedAddress<RegisterID>;
pub type PreIndexAddress = abstract_masm::PreIndexAddress<RegisterID>;
pub type PostIndexAddress = abstract_masm::PostIndexAddress<RegisterID>;
pub use abstract_masm::AbsoluteAddress;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RelationalCondition(pub Condition);
impl RelationalCondition {
    pub const Equal: Self = Self(Condition::EQ);
    pub const NotEqual: Self = Self(Condition::NE);
    pub const Above: Self = Self(Condition::HI);
    pub const AboveOrEqual: Self = Self(Condition::HS);
    pub const Below: Self = Self(Condition::LO);
    pub const BelowOrEqual: Self = Self(Condition::LS);
    pub const GreaterThan: Self = Self(Condition::GT);
    pub const GreaterThanOrEqual: Self = Self(Condition::GE);
    pub const LessThan: Self = Self(Condition::LT);
    pub const LessThanOrEqual: Self = Self(Condition::LE);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResultCondition(pub Condition);
impl ResultCondition {
    pub const Carry: Self = Self(Condition::HS);
    pub const Overflow: Self = Self(Condition::VS);
    pub const Signed: Self = Self(Condition::MI);
    pub const PositiveOrZero: Self = Self(Condition::PL);
    pub const Zero: Self = Self(Condition::EQ);
    pub const NonZero: Self = Self(Condition::NE);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ZeroCondition(pub Condition);
impl ZeroCondition {
    pub const IsZero: Self = Self(Condition::EQ);
    pub const IsNonZero: Self = Self(Condition::NE);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DoubleCondition(pub Condition);
impl DoubleCondition {
    pub const DoubleEqualAndOrdered: Self = Self(Condition::EQ);
    pub const DoubleNotEqualAndOrdered: Self = Self(Condition::VC);
    pub const DoubleGreaterThanAndOrdered: Self = Self(Condition::GT);
    pub const DoubleGreaterThanOrEqualAndOrdered: Self = Self(Condition::GE);
    pub const DoubleLessThanAndOrdered: Self = Self(Condition::LO);
    pub const DoubleLessThanOrEqualAndOrdered: Self = Self(Condition::LS);
    pub const DoubleEqualOrUnordered: Self = Self(Condition::VS);
    pub const DoubleNotEqualOrUnordered: Self = Self(Condition::NE);
    pub const DoubleGreaterThanOrUnordered: Self = Self(Condition::HI);
    pub const DoubleGreaterThanOrEqualOrUnordered: Self = Self(Condition::HS);
    pub const DoubleLessThanOrUnordered: Self = Self(Condition::LT);
    pub const DoubleLessThanOrEqualOrUnordered: Self = Self(Condition::LE);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusCondition {
    Success,
    Failure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CachedTemp {
    Data,
    Memory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClearBitsAttributes {
    OKToClobberMask,
    MustPreserveMask,
}

pub const INSTRUCTION_SIZE: isize = 4;
pub const REPATCH_OFFSET_CALL_TO_POINTER: isize =
    -((ARM64Assembler::NUMBER_OF_ADDRESS_ENCODING_INSTRUCTIONS + 1) * INSTRUCTION_SIZE);
const KB: i64 = 1024;
const MB: i64 = 1024 * KB;
const GB: i64 = 1024 * MB;

pub struct MacroAssemblerARM64 {
    pub assembler: ARM64Assembler,
    pub features: CpuFeatures,
    allow_scratch_register: bool,
    temp_registers_valid_bits: u32,
    data_temp_value: i64,
    memory_temp_value: i64,
    pub(crate) make_jump_patchable: bool,
    pub records_process_addresses: bool,
    pub traps_with_illegal_instruction: bool,
    pub return_address_signing: bool,
    pub link_tasks: crate::link_buffer::LinkTasks,
    pub jump_table: Vec<Jump>,
}

impl Default for MacroAssemblerARM64 {
    fn default() -> Self {
        Self::new()
    }
}

impl JumpLinker for MacroAssemblerARM64 {
    fn link_jump_to(&mut self, jump: &Jump, to: AssemblerLabel) {
        self.invalidate_all_temp_registers();
        self.link_jump_at(jump, to);
    }

    fn current_label(&mut self) -> Label {
        self.label()
    }
}

impl MacroAssemblerARM64 {
    pub const numGPRs: u32 = 32;
    pub const numFPRs: u32 = 32;
    pub const nearJumpRange: i64 = 128 * MB;
    pub const farAddressReachInBuffer: i64 = 16 * MB;
    pub const nearAddressReach: i64 = MB;
    pub const farAddressReach: i64 = 4 * GB;
    pub const loadLiteralReach: i64 = MB;
    pub const conditionalJumpReach: i64 = MB;
    pub const testBitJumpReach: i64 = 32 * KB;
    pub const distance32Reach: i64 = 2 * GB;
    pub const dataTempRegister: R = R::X16;
    pub const memoryTempRegister: R = R::X17;
    pub const fpTempRegister: F = F::Q31;
    pub const STACK_POINTER_REGISTER: R = R::Sp;
    pub const FRAME_POINTER_REGISTER: R = R::Fp;
    pub const LINK_REGISTER: R = R::Lr;
    pub const DefaultCondition: Condition = Condition::Invalid;
    pub const DefaultJump: JumpType = JumpType::JumpNoConditionFixedSize;

    pub fn new() -> Self {
        Self::with_features(CpuFeatures::host())
    }

    pub fn with_features(features: CpuFeatures) -> Self {
        MacroAssemblerARM64 {
            assembler: ARM64Assembler::new(),
            features,
            allow_scratch_register: true,
            temp_registers_valid_bits: 0,
            data_temp_value: 0,
            memory_temp_value: 0,
            make_jump_patchable: false,
            records_process_addresses: false,
            traps_with_illegal_instruction: false,
            return_address_signing: false,
            link_tasks: Default::default(),
            jump_table: Vec::new(),
        }
    }

    pub fn scratch_register(&mut self) -> R {
        assert!(self.allow_scratch_register);
        self.get_cached_data_temp_register_id_and_invalidate()
    }

    pub fn set_allow_scratch_register(&mut self, allow: bool) -> bool {
        std::mem::replace(&mut self.allow_scratch_register, allow)
    }

    pub fn allow_scratch_register(&self) -> bool {
        self.allow_scratch_register
    }

    pub fn makes_constants_in_registers(&self) -> bool {
        !self.records_process_addresses
    }

    pub fn should_blind_for_specific_arch32(value: u32) -> bool {
        value >= 0x00ffffff
    }

    pub fn should_blind_for_specific_arch64(value: u64) -> bool {
        value >= 0x00ffffff
    }

    pub fn is_compact_ptr_aligned_address_offset(value: isize) -> bool {
        value & !0x3ff8 == 0
    }

    pub fn jumps_to_link(&mut self) -> &mut Vec<LinkRecord> {
        self.assembler.jumps_to_link()
    }

    pub fn can_compact(jump_type: JumpType) -> bool {
        ARM64Assembler::can_compact(jump_type)
    }

    pub fn invalidate_all_temp_registers(&mut self) {
        self.temp_registers_valid_bits = 0;
    }

    pub(crate) fn cached_register(which: CachedTemp) -> R {
        match which {
            CachedTemp::Data => Self::dataTempRegister,
            CachedTemp::Memory => Self::memoryTempRegister,
        }
    }

    fn cached_bit(which: CachedTemp) -> u32 {
        1 << (Self::cached_register(which) as u32)
    }

    pub(crate) fn cached_value(&self, which: CachedTemp) -> Option<i64> {
        if self.temp_registers_valid_bits & Self::cached_bit(which) == 0 {
            return None;
        }
        Some(match which {
            CachedTemp::Data => self.data_temp_value,
            CachedTemp::Memory => self.memory_temp_value,
        })
    }

    pub(crate) fn cached_set_value(&mut self, which: CachedTemp, value: i64) {
        match which {
            CachedTemp::Data => self.data_temp_value = value,
            CachedTemp::Memory => self.memory_temp_value = value,
        }
        self.temp_registers_valid_bits |= Self::cached_bit(which);
    }

    pub(crate) fn cached_invalidate(&mut self, which: CachedTemp) {
        self.temp_registers_valid_bits &= !Self::cached_bit(which);
    }

    pub fn get_cached_data_temp_register_id_and_invalidate(&mut self) -> R {
        assert!(self.allow_scratch_register);
        self.cached_invalidate(CachedTemp::Data);
        Self::dataTempRegister
    }

    pub fn get_cached_memory_temp_register_id_and_invalidate(&mut self) -> R {
        assert!(self.allow_scratch_register);
        self.cached_invalidate(CachedTemp::Memory);
        Self::memoryTempRegister
    }

    pub fn label(&mut self) -> Label {
        let label = self.assembler.label();
        self.invalidate_all_temp_registers();
        Label { label }
    }

    pub fn label_ignoring_watchpoints(&mut self) -> Label {
        let label = self.assembler.label_ignoring_watchpoints();
        self.invalidate_all_temp_registers();
        Label { label }
    }

    pub fn watchpoint_label(&mut self) -> Label {
        let label = self.assembler.label_for_watchpoint();
        self.invalidate_all_temp_registers();
        Label { label }
    }

    pub fn align_to(&mut self, alignment: i32) -> Label {
        let label = self.assembler.align(alignment);
        self.invalidate_all_temp_registers();
        Label { label }
    }

    pub fn pad_before_patch(&mut self) {
        self.label();
    }

    pub fn code_size(&self) -> usize {
        self.assembler.code_size()
    }

    pub fn debug_offset(&self) -> u32 {
        self.assembler.debug_offset()
    }

    pub fn difference_between(from: Label, to: Label) -> isize {
        to.label.offset() as isize - from.label.offset() as isize
    }

    pub fn set_make_jump_patchable(&mut self, patchable: bool) -> bool {
        std::mem::replace(&mut self.make_jump_patchable, patchable)
    }

    pub fn link_jump_at(&mut self, jump: &Jump, to: AssemblerLabel) {
        let jump_type = JumpType::from_u8(jump.jump_type);
        let condition = Condition::from_u8(jump.condition);
        match jump_type {
            JumpType::JumpCompareAndBranch | JumpType::JumpCompareAndBranchFixedSize => self.assembler.link_jump_compare(
                jump.label,
                to,
                jump_type,
                condition,
                jump.is_64bit,
                R::from_index(jump.compare_register),
            ),
            JumpType::JumpTestBit | JumpType::JumpTestBitFixedSize => self.assembler.link_jump_test_bit(
                jump.label,
                to,
                jump_type,
                condition,
                jump.bit_number as u32,
                R::from_index(jump.compare_register),
            ),
            _ => self.assembler.link_jump(jump.label, to, jump_type, condition),
        }
    }

    pub(crate) fn make_jump(label: AssemblerLabel, jump_type: JumpType, condition: Condition) -> Jump {
        Jump::with_type(label, jump_type as u8, condition as u8)
    }

    pub(crate) fn try_extract_shifted_imm(immediate: i64) -> Option<(UInt12, i32, bool)> {
        if is_uint12(immediate) {
            return Some((UInt12(immediate as i32), 0, false));
        }
        let negated = immediate.wrapping_neg();
        if is_uint12(negated) {
            return Some((UInt12(negated as i32), 0, true));
        }
        let shifted = immediate >> 12;
        if shifted << 12 == immediate {
            if is_uint12(shifted) {
                return Some((UInt12(shifted as i32), 12, false));
            }
            let negated_shifted = shifted.wrapping_neg();
            if is_uint12(negated_shifted) {
                return Some((UInt12(negated_shifted as i32), 12, true));
            }
        }
        None
    }

    pub(crate) fn try_add_sub_imm<const D: i32, const SF: bool>(&mut self, dest: R, src: R, immediate: i64) -> bool {
        match Self::try_extract_shifted_imm(immediate) {
            Some((u12, shift, false)) => {
                self.assembler.add_imm::<D, SF>(dest, src, u12, shift);
                true
            }
            Some((u12, shift, true)) => {
                self.assembler.sub_imm::<D, SF>(dest, src, u12, shift);
                true
            }
            None => false,
        }
    }

    pub(crate) fn try_sub_add_imm<const D: i32, const SF: bool>(&mut self, dest: R, src: R, immediate: i64) -> bool {
        match Self::try_extract_shifted_imm(immediate) {
            Some((u12, shift, false)) => {
                self.assembler.sub_imm::<D, SF>(dest, src, u12, shift);
                true
            }
            Some((u12, shift, true)) => {
                self.assembler.add_imm::<D, SF>(dest, src, u12, shift);
                true
            }
            None => false,
        }
    }

    pub fn add32_rrr(&mut self, mut a: R, mut b: R, dest: R) {
        debug_assert!(a != R::Sp || b != R::Sp);
        if b == R::Sp {
            std::mem::swap(&mut a, &mut b);
        }
        self.assembler.add::<32, false>(dest, a, b);
    }

    pub fn add32_rr(&mut self, src: R, dest: R) {
        if src == R::Sp {
            self.assembler.add::<32, false>(dest, src, dest);
        } else {
            self.assembler.add::<32, false>(dest, dest, src);
        }
    }

    pub fn add32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.add32_irr(imm, dest, dest);
    }

    pub fn add32_and_set_flags_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.add32_and_set_flags_irr(imm, dest, dest);
    }

    pub fn add32_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if imm.0 == 0 {
            self.zero_extend32_to_word_rr(src, dest);
            return;
        }
        if self.try_add_sub_imm::<32, false>(dest, src, imm.0 as i64) {
            return;
        }
        if src != dest {
            self.move_ir(imm, dest);
            self.add32_rr(src, dest);
        } else {
            let t = self.get_cached_data_temp_register_id_and_invalidate();
            self.move_ir(imm, t);
            self.assembler.add::<32, false>(dest, src, Self::dataTempRegister);
        }
    }

    pub fn add32_and_set_flags_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if self.try_add_sub_imm::<32, S>(dest, src, imm.0 as i64) {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, t);
        self.assembler.add::<32, S>(dest, src, Self::dataTempRegister);
    }

    fn add_imm_to_data_temp<const D: i32>(&mut self, imm: TrustedImm32) {
        let d = Self::dataTempRegister;
        if self.try_add_sub_imm::<D, false>(d, d, imm.0 as i64) {
            return;
        }
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        if D == 32 {
            self.move_ir(imm, m);
        } else {
            self.sign_extend32_to_ptr_ir(imm, m);
        }
        self.assembler.add::<D, false>(d, d, Self::memoryTempRegister);
    }

    pub fn add32_im(&mut self, imm: TrustedImm32, address: Address) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(address, d);
        self.add_imm_to_data_temp::<32>(imm);
        self.store32_rm(Self::dataTempRegister, address);
    }

    pub fn add32_rm(&mut self, src: R, address: Address) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(address, d);
        self.assembler.add::<32, false>(d, d, src);
        self.store32_rm(d, address);
    }

    pub fn add32_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<32>(address.ptr, d);
        self.add_imm_to_data_temp::<32>(imm);
        self.store_abs::<32>(Self::dataTempRegister, address.ptr);
    }

    pub fn add32_mr(&mut self, src: Address, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(src, d);
        self.add32_rr(d, dest);
    }

    pub fn add32_ar(&mut self, src: AbsoluteAddress, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<32>(src.ptr, d);
        self.add32_rr(d, dest);
    }

    pub fn add64_rrr(&mut self, mut a: R, mut b: R, dest: R) {
        debug_assert!(a != R::Sp || b != R::Sp);
        if b == R::Sp {
            std::mem::swap(&mut a, &mut b);
        }
        self.assembler.add::<64, false>(dest, a, b);
    }

    pub fn add64_rr(&mut self, src: R, dest: R) {
        if src == R::Sp {
            self.assembler.add::<64, false>(dest, src, dest);
        } else {
            self.assembler.add::<64, false>(dest, dest, src);
        }
    }

    pub fn add64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.add64_irr(imm, dest, dest);
    }

    pub fn add64_and_set_flags_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.add64_and_set_flags_irr(imm, dest, dest);
    }

    pub fn add64_and_set_flags_rrr(&mut self, a: R, b: R, dest: R) {
        self.assembler.add::<64, S>(dest, a, b);
    }

    pub fn add_carry64_rrr(&mut self, a: R, b: R, dest: R) {
        self.assembler.adc::<64, false>(dest, a, b);
    }

    pub fn add64_qr(&mut self, imm: TrustedImm64, dest: R) {
        self.add64_qrr(imm, dest, dest);
    }

    pub fn add64_and_set_flags_qr(&mut self, imm: TrustedImm64, dest: R) {
        self.add64_and_set_flags_qrr(imm, dest, dest);
    }

    pub fn add64_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if imm.0 == 0 {
            self.move_rr(src, dest);
            return;
        }
        if self.try_add_sub_imm::<64, false>(dest, src, imm.0 as i64) {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(imm, t);
        self.assembler.add::<64, false>(dest, src, t);
    }

    pub fn add64_and_set_flags_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if self.try_add_sub_imm::<64, S>(dest, src, imm.0 as i64) {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(imm, t);
        self.assembler.add::<64, S>(dest, src, t);
    }

    pub fn add64_qrr(&mut self, imm: TrustedImm64, src: R, dest: R) {
        if imm.0 == 0 {
            self.move_rr(src, dest);
            return;
        }
        if self.try_add_sub_imm::<64, false>(dest, src, imm.0) {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_qr(imm, t);
        self.assembler.add::<64, false>(dest, src, t);
    }

    pub fn add64_and_set_flags_qrr(&mut self, imm: TrustedImm64, src: R, dest: R) {
        if self.try_add_sub_imm::<64, S>(dest, src, imm.0) {
            return;
        }
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_qr(imm, t);
        self.assembler.add::<64, S>(dest, src, t);
    }

    pub fn add64_im(&mut self, imm: TrustedImm32, address: Address) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(address, d);
        self.add_imm_to_data_temp::<64>(imm);
        self.store64_rm(Self::dataTempRegister, address);
    }

    pub fn add64_ib(&mut self, imm: TrustedImm32, address: BaseIndex) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_br(address, d);
        self.add_imm_to_data_temp::<64>(imm);
        self.store64_rb(Self::dataTempRegister, address);
    }

    pub fn add64_ia(&mut self, imm: TrustedImm32, address: AbsoluteAddress) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<64>(address.ptr, d);
        self.add_imm_to_data_temp::<64>(imm);
        self.store_abs::<64>(Self::dataTempRegister, address.ptr);
    }

    pub fn add_zero_extend64_rrr(&mut self, src: R, src_extend: R, dest: R) {
        debug_assert!(src_extend != R::Sp);
        self.assembler.add_ext::<64, false>(dest, src, src_extend, ExtendType::UXTW, 0);
    }

    pub fn add_sign_extend64_rrr(&mut self, src: R, src_extend: R, dest: R) {
        debug_assert!(src_extend != R::Sp);
        self.assembler.add_ext::<64, false>(dest, src, src_extend, ExtendType::SXTW, 0);
    }

    pub fn add_ptr_no_flags_ir(&mut self, imm: TrustedImm32, src_dest: R) {
        self.add64_ir(imm, src_dest);
    }

    pub fn add64_mr(&mut self, src: Address, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(src, d);
        self.assembler.add::<64, false>(dest, dest, d);
    }

    pub fn add64_rm(&mut self, src: R, dest: Address) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(dest, d);
        self.assembler.add::<64, false>(d, d, src);
        self.store64_rm(d, dest);
    }

    pub fn add64_ar(&mut self, src: AbsoluteAddress, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load_abs::<64>(src.ptr, d);
        self.assembler.add::<64, false>(dest, dest, d);
    }

    pub fn add8_im(&mut self, imm: TrustedImm32, address: Address) {
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.load8_mr(address, m);
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.add32_irr(imm, m, d);
        self.store8_rm(d, address);
    }

    pub fn and32_rr(&mut self, src: R, dest: R) {
        self.and32_rrr(dest, src, dest);
    }

    pub fn and32_and_set_flags_rr(&mut self, src: R, dest: R) {
        self.and32_and_set_flags_rrr(dest, src, dest);
    }

    pub fn and32_rrr(&mut self, op1: R, op2: R, dest: R) {
        self.assembler.and_::<32, false>(dest, op1, op2);
    }

    pub fn and32_and_set_flags_rrr(&mut self, op1: R, op2: R, dest: R) {
        self.assembler.and_::<32, S>(dest, op1, op2);
    }

    pub fn and32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.and32_irr(imm, dest, dest);
    }

    pub fn and32_and_set_flags_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.and32_and_set_flags_irr(imm, dest, dest);
    }

    pub fn and32_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if imm.0 == 0 {
            return self.move_ir(TrustedImm32(0), dest);
        }
        if imm.0 == -1 {
            return self.zero_extend32_to_word_rr(src, dest);
        }
        let logical_imm = LogicalImmediate::create32(imm.0 as u32);
        if logical_imm.is_valid() {
            self.assembler.and_imm::<32, false>(dest, src, logical_imm);
            return;
        }
        debug_assert!(src != Self::dataTempRegister);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, t);
        self.assembler.and_::<32, false>(dest, src, t);
    }

    pub fn and32_and_set_flags_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        let logical_imm = LogicalImmediate::create32(imm.0 as u32);
        if logical_imm.is_valid() {
            self.assembler.and_imm::<32, S>(dest, src, logical_imm);
            return;
        }
        debug_assert!(src != Self::dataTempRegister);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, t);
        self.assembler.and_::<32, S>(dest, src, t);
    }

    pub fn and32_mr(&mut self, src: Address, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(src, d);
        self.and32_rr(d, dest);
    }

    pub fn and16_mr(&mut self, src: Address, dest: R) {
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.load16_mr(src, d);
        self.and32_rr(d, dest);
    }

    pub fn and64_rrr(&mut self, src1: R, src2: R, dest: R) {
        self.assembler.and_::<64, false>(dest, src1, src2);
    }

    pub fn and64_qrr(&mut self, imm: TrustedImm64, src: R, dest: R) {
        if imm.0 == 0 {
            return self.move_ir(TrustedImm32(0), dest);
        }
        if imm.0 == -1 {
            return self.move_rr(src, dest);
        }
        if imm.0 == 0xffffffff {
            return self.zero_extend32_to_word_rr(src, dest);
        }
        let logical_imm = LogicalImmediate::create64(imm.0 as u64);
        if logical_imm.is_valid() {
            self.assembler.and_imm::<64, false>(dest, src, logical_imm);
            return;
        }
        debug_assert!(src != Self::dataTempRegister);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_qr(imm, t);
        self.assembler.and_::<64, false>(dest, src, t);
    }

    pub fn and64_rr(&mut self, src: R, dest: R) {
        self.assembler.and_::<64, false>(dest, dest, src);
    }

    pub fn and64_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        if imm.0 == 0 {
            return self.move_ir(TrustedImm32(0), dest);
        }
        if imm.0 == -1 {
            return self.move_rr(src, dest);
        }
        let logical_imm = LogicalImmediate::create64(imm.0 as i64 as u64);
        if logical_imm.is_valid() {
            self.assembler.and_imm::<64, false>(dest, src, logical_imm);
            return;
        }
        debug_assert!(src != Self::dataTempRegister);
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.sign_extend32_to_ptr_ir(imm, t);
        self.assembler.and_::<64, false>(dest, src, t);
    }

    pub fn and64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.and64_irr(imm, dest, dest);
    }

    pub fn and64_pr(&mut self, imm: TrustedImmPtr, dest: R) {
        self.and64_qr(imm.as_imm64(), dest);
    }

    pub fn and64_qr(&mut self, imm: TrustedImm64, dest: R) {
        self.and64_qrr(imm, dest, dest);
    }

    pub fn extract_unsigned_bitfield32_riir(&mut self, src: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.ubfx::<32>(dest, src, lsb.0, width.0);
    }

    pub fn extract_unsigned_bitfield64_riir(&mut self, src: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.ubfx::<64>(dest, src, lsb.0, width.0);
    }

    pub fn insert_unsigned_bitfield_in_zero32_riir(&mut self, src: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.ubfiz::<32>(dest, src, lsb.0, width.0);
    }

    pub fn insert_unsigned_bitfield_in_zero64_riir(&mut self, src: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.ubfiz::<64>(dest, src, lsb.0, width.0);
    }

    pub fn insert_bit_field32_riir(&mut self, source: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.bfi::<32>(dest, source, lsb.0, width.0);
    }

    pub fn insert_bit_field64_riir(&mut self, source: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.bfi::<64>(dest, source, lsb.0, width.0);
    }

    pub fn clear_bit_field32_iir(&mut self, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.bfc::<32>(dest, lsb.0, width.0);
    }

    pub fn clear_bit_field64_iir(&mut self, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.bfc::<64>(dest, lsb.0, width.0);
    }

    pub fn clear_bits_with_mask32_rrr(&mut self, src: R, mask: R, dest: R) {
        self.assembler.bic::<32, false>(dest, src, mask);
    }

    pub fn clear_bits_with_mask64_rrr(&mut self, src: R, mask: R, dest: R) {
        self.assembler.bic::<64, false>(dest, src, mask);
    }

    pub fn or_not32_rrr(&mut self, src: R, mask: R, dest: R) {
        self.assembler.orn::<32>(dest, src, mask);
    }

    pub fn or_not64_rrr(&mut self, src: R, mask: R, dest: R) {
        self.assembler.orn::<64>(dest, src, mask);
    }

    pub fn xor_not32_rrr(&mut self, src: R, mask: R, dest: R) {
        self.assembler.eon::<32>(dest, src, mask);
    }

    pub fn xor_not64_rrr(&mut self, src: R, mask: R, dest: R) {
        self.assembler.eon::<64>(dest, src, mask);
    }

    pub fn extract_insert_bitfield_at_low_end32_riir(&mut self, src: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.bfxil::<32>(dest, src, lsb.0, width.0);
    }

    pub fn extract_insert_bitfield_at_low_end64_riir(&mut self, src: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.bfxil::<64>(dest, src, lsb.0, width.0);
    }

    pub fn insert_signed_bitfield_in_zero32_riir(&mut self, src: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.sbfiz::<32>(dest, src, lsb.0, width.0);
    }

    pub fn insert_signed_bitfield_in_zero64_riir(&mut self, src: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.sbfiz::<64>(dest, src, lsb.0, width.0);
    }

    pub fn extract_signed_bitfield32_riir(&mut self, src: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.sbfx::<32>(dest, src, lsb.0, width.0);
    }

    pub fn extract_signed_bitfield64_riir(&mut self, src: R, lsb: TrustedImm32, width: TrustedImm32, dest: R) {
        self.assembler.sbfx::<64>(dest, src, lsb.0, width.0);
    }

    pub fn extract_register32_rrir(&mut self, n: R, m: R, lsb: TrustedImm32, d: R) {
        self.assembler.extr::<32>(d, n, m, lsb.0);
    }

    pub fn extract_register64_rrir(&mut self, n: R, m: R, lsb: TrustedImm32, d: R) {
        self.assembler.extr::<64>(d, n, m, lsb.0);
    }
}

macro_rules! shifted_ops {
    ($($name:ident => $insn:ident<$d:literal $(, $sf:literal)?>, $shift:ident;)*) => {
        impl MacroAssemblerARM64 {
            $(
                pub fn $name(&mut self, n: R, m: R, amount: TrustedImm32, d: R) {
                    self.assembler.$insn::<$d $(, $sf)?>(d, n, m, ShiftType::$shift, amount.0);
                }
            )*
        }
    };
}

shifted_ops! {
    clear_bits_with_mask_left_shift32_rrir => bic_shift<32, false>, LSL;
    clear_bits_with_mask_right_shift32_rrir => bic_shift<32, false>, ASR;
    clear_bits_with_mask_unsigned_right_shift32_rrir => bic_shift<32, false>, LSR;
    clear_bits_with_mask_left_shift64_rrir => bic_shift<64, false>, LSL;
    clear_bits_with_mask_right_shift64_rrir => bic_shift<64, false>, ASR;
    clear_bits_with_mask_unsigned_right_shift64_rrir => bic_shift<64, false>, LSR;
    xor_not_left_shift32_rrir => eon_shift<32>, LSL;
    xor_not_right_shift32_rrir => eon_shift<32>, ASR;
    xor_not_unsigned_right_shift32_rrir => eon_shift<32>, LSR;
    xor_not_left_shift64_rrir => eon_shift<64>, LSL;
    xor_not_right_shift64_rrir => eon_shift<64>, ASR;
    xor_not_unsigned_right_shift64_rrir => eon_shift<64>, LSR;
    add_left_shift32_rrir => add_shift<32, false>, LSL;
    add_right_shift32_rrir => add_shift<32, false>, ASR;
    add_unsigned_right_shift32_rrir => add_shift<32, false>, LSR;
    add_left_shift64_rrir => add_shift<64, false>, LSL;
    add_right_shift64_rrir => add_shift<64, false>, ASR;
    add_unsigned_right_shift64_rrir => add_shift<64, false>, LSR;
    sub_left_shift32_rrir => sub_shift<32, false>, LSL;
    sub_right_shift32_rrir => sub_shift<32, false>, ASR;
    sub_unsigned_right_shift32_rrir => sub_shift<32, false>, LSR;
    sub_left_shift64_rrir => sub_shift<64, false>, LSL;
    sub_right_shift64_rrir => sub_shift<64, false>, ASR;
    sub_unsigned_right_shift64_rrir => sub_shift<64, false>, LSR;
    and_left_shift32_rrir => and_shift<32, false>, LSL;
    and_right_shift32_rrir => and_shift<32, false>, ASR;
    and_unsigned_right_shift32_rrir => and_shift<32, false>, LSR;
    and_left_shift64_rrir => and_shift<64, false>, LSL;
    and_right_shift64_rrir => and_shift<64, false>, ASR;
    and_unsigned_right_shift64_rrir => and_shift<64, false>, LSR;
    xor_left_shift32_rrir => eor_shift<32>, LSL;
    xor_right_shift32_rrir => eor_shift<32>, ASR;
    xor_unsigned_right_shift32_rrir => eor_shift<32>, LSR;
    xor_left_shift64_rrir => eor_shift<64>, LSL;
    xor_right_shift64_rrir => eor_shift<64>, ASR;
    xor_unsigned_right_shift64_rrir => eor_shift<64>, LSR;
    or_left_shift32_rrir => orr_shift<32>, LSL;
    or_right_shift32_rrir => orr_shift<32>, ASR;
    or_unsigned_right_shift32_rrir => orr_shift<32>, LSR;
    or_left_shift64_rrir => orr_shift<64>, LSL;
    or_right_shift64_rrir => orr_shift<64>, ASR;
    or_unsigned_right_shift64_rrir => orr_shift<64>, LSR;
}

macro_rules! rrr_ops {
    ($($name:ident => $insn:ident $(<$($g:literal),*>)?;)*) => {
        impl MacroAssemblerARM64 {
            $(
                pub fn $name(&mut self, left: R, right: R, dest: R) {
                    self.assembler.$insn$(::<$($g),*>)?(dest, left, right);
                }
            )*
        }
    };
}

rrr_ops! {
    mul32_rrr => mul<32>;
    mul64_rrr => mul<64>;
    multiply_neg32_rrr => mneg<32>;
    multiply_neg64_rrr => mneg<64>;
    multiply_neg_sign_extend32_rrr => smnegl;
    multiply_neg_zero_extend32_rrr => umnegl;
    multiply_sign_extend32_rrr => smull;
    multiply_zero_extend32_rrr => umull;
    mul_high64_rrr => smulh;
    u_mul_high64_rrr => umulh;
    div32_rrr => sdiv<32>;
    div64_rrr => sdiv<64>;
    u_div32_rrr => udiv<32>;
    u_div64_rrr => udiv<64>;
    lshift32_rrr => lsl<32>;
    lshift64_rrr => lsl<64>;
    rshift32_rrr => asr<32>;
    rshift64_rrr => asr<64>;
    urshift32_rrr => lsr<32>;
    urshift64_rrr => lsr<64>;
    rotate_right32_rrr => ror<32>;
    rotate_right64_rrr => ror<64>;
}

macro_rules! rrrr_ops {
    ($($name:ident => $insn:ident $(<$($g:literal),*>)?;)*) => {
        impl MacroAssemblerARM64 {
            $(
                pub fn $name(&mut self, mul_left: R, mul_right: R, other: R, dest: R) {
                    self.assembler.$insn$(::<$($g),*>)?(dest, mul_left, mul_right, other);
                }
            )*
        }
    };
}

rrrr_ops! {
    multiply_add32_rrrr => madd<32>;
    multiply_sub32_rrrr => msub<32>;
    multiply_add64_rrrr => madd<64>;
    multiply_add_sign_extend32_rrrr => smaddl;
    multiply_add_zero_extend32_rrrr => umaddl;
    multiply_sub64_rrrr => msub<64>;
    multiply_sub_sign_extend32_rrrr => smsubl;
    multiply_sub_zero_extend32_rrrr => umsubl;
}

impl MacroAssemblerARM64 {
    pub fn clear_bit64_rrr(&mut self, bit_to_clear: R, dest: R, scratch_for_mask: Option<R>) {
        let scratch = match scratch_for_mask {
            Some(s) => s,
            None => self.scratch_register(),
        };
        self.move_ir(TrustedImm32(1), scratch);
        self.lshift64_rr(bit_to_clear, scratch);
        self.clear_bits64_with_mask_rr(scratch, dest, ClearBitsAttributes::OKToClobberMask);
    }

    pub fn clear_bits64_with_mask_rr(&mut self, mask: R, dest: R, attrs: ClearBitsAttributes) {
        self.clear_bits64_with_mask_rrr(dest, mask, dest, attrs);
    }

    pub fn clear_bits64_with_mask_rrr(&mut self, src: R, mask: R, dest: R, _attrs: ClearBitsAttributes) {
        self.assembler.bic::<64, false>(dest, src, mask);
    }

    pub fn count_leading_zeros32_rr(&mut self, src: R, dest: R) {
        self.assembler.clz::<32>(dest, src);
    }

    pub fn count_leading_zeros64_rr(&mut self, src: R, dest: R) {
        self.assembler.clz::<64>(dest, src);
    }

    pub fn count_trailing_zeros32_rr(&mut self, src: R, dest: R) {
        self.assembler.rbit::<32>(dest, src);
        self.assembler.clz::<32>(dest, dest);
    }

    pub fn count_trailing_zeros64_rr(&mut self, src: R, dest: R) {
        self.assembler.rbit::<64>(dest, src);
        self.assembler.clz::<64>(dest, dest);
    }

    pub fn count_trailing_zeros64_without_null_check_rr(&mut self, src: R, dest: R) {
        self.count_trailing_zeros64_rr(src, dest);
    }

    pub fn byte_swap16_r(&mut self, dst: R) {
        self.assembler.rev16::<32>(dst, dst);
        self.zero_extend16_to32_rr(dst, dst);
    }

    pub fn byte_swap32_r(&mut self, dst: R) {
        self.assembler.rev::<32>(dst, dst);
    }

    pub fn byte_swap64_r(&mut self, dst: R) {
        self.assembler.rev::<64>(dst, dst);
    }

    pub fn illegal_instruction(&mut self) {
        self.assembler.illegal_instruction();
    }

    pub fn count_population32_rrf(&mut self, src: R, dst: R, temp: F) {
        self.move32_to_float_rf(src, temp);
        self.assembler.vector_cnt(temp, temp, SIMDLane::I8x16);
        self.assembler.addv(temp, temp, SIMDLane::I8x16);
        self.move_float_to32_fr(temp, dst);
    }

    pub fn count_population64_rrf(&mut self, src: R, dst: R, temp: F) {
        self.move64_to_double_rf(src, temp);
        self.assembler.vector_cnt(temp, temp, SIMDLane::I8x16);
        self.assembler.addv(temp, temp, SIMDLane::I8x16);
        self.move_double_to64_fr(temp, dst);
    }

    pub fn lshift32_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        if imm.0 & 0x1f == 0 {
            return self.zero_extend32_to_word_rr(src, dest);
        }
        self.assembler.lsl_imm::<32>(dest, src, imm.0 & 0x1f);
    }

    pub fn lshift32_irr(&mut self, imm: TrustedImm32, shift_amount: R, dest: R) {
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, t);
        self.assembler.lsl::<32>(dest, t, shift_amount);
    }

    pub fn lshift32_rr(&mut self, shift_amount: R, dest: R) {
        self.lshift32_rrr(dest, shift_amount, dest);
    }

    pub fn lshift32_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.lshift32_rir(dest, imm, dest);
    }

    pub fn lshift32_mrr(&mut self, src: Address, shift_amount: R, dest: R) {
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.load32_mr(src, t);
        self.assembler.lsl::<32>(dest, t, shift_amount);
    }

    pub fn lshift64_rir(&mut self, src: R, imm: TrustedImm32, dest: R) {
        if imm.0 & 0x3f == 0 {
            return self.move_rr(src, dest);
        }
        self.assembler.lsl_imm::<64>(dest, src, imm.0 & 0x3f);
    }

    pub fn lshift64_irr(&mut self, imm: TrustedImm32, shift_amount: R, dest: R) {
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        if imm.0 < 0 {
            self.sign_extend32_to_ptr_ir(imm, t);
        } else {
            self.move_ir(imm, t);
        }
        self.assembler.lsl::<64>(dest, t, shift_amount);
    }

    pub fn lshift64_rr(&mut self, shift_amount: R, dest: R) {
        self.lshift64_rrr(dest, shift_amount, dest);
    }

    pub fn lshift64_ir(&mut self, imm: TrustedImm32, dest: R) {
        self.lshift64_rir(dest, imm, dest);
    }

    pub fn lshift64_mrr(&mut self, src: Address, shift_amount: R, dest: R) {
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.load64_mr(src, t);
        self.assembler.lsl::<64>(dest, t, shift_amount);
    }

    pub fn mul32_rr(&mut self, src: R, dest: R) {
        self.assembler.mul::<32>(dest, dest, src);
    }

    pub fn mul32_irr(&mut self, imm: TrustedImm32, src: R, dest: R) {
        let t = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_ir(imm, t);
        self.assembler.mul::<32>(dest, src, t);
    }

    pub fn mul64_rr(&mut self, src: R, dest: R) {
        self.assembler.mul::<64>(dest, dest, src);
    }

    pub fn mul_high32_rrr(&mut self, left: R, right: R, dest: R) {
        self.assembler.smull(dest, left, right);
        self.assembler.asr_imm::<64>(dest, dest, 32);
    }

    pub fn u_mul_high32_rrr(&mut self, left: R, right: R, dest: R) {
        self.assembler.umull(dest, left, right);
        self.assembler.lsr_imm::<64>(dest, dest, 32);
    }

    pub fn neg32_r(&mut self, dest: R) {
        self.assembler.neg::<32, false>(dest, dest);
    }

    pub fn neg32_rr(&mut self, src: R, dest: R) {
        self.assembler.neg::<32, false>(dest, src);
    }

    pub fn neg64_r(&mut self, dest: R) {
        self.assembler.neg::<64, false>(dest, dest);
    }

    pub fn neg64_rr(&mut self, src: R, dest: R) {
        self.assembler.neg::<64, false>(dest, src);
    }
}
