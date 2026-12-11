// Ported from JavaScriptCore assembler/MacroAssembler.h, BSD-2-Clause, Copyright Apple Inc.

use crate::masm::{
    Address, BaseIndex, DoubleCondition, Extend, FPRegisterID, Jump, MacroAssemblerOps, RegisterID, RelationalCondition, ResultCondition, Scale, SimdInfo, SimdLane, SimdSignMode, StatusCondition, TrustedImm32,
    TrustedImm64, TrustedImmPtr, V128,
};
use overture_assembler as asm;

pub trait To<T> {
    fn to(self) -> T;
}

impl To<asm::TrustedImm32> for TrustedImm32 {
    fn to(self) -> asm::TrustedImm32 {
        asm::TrustedImm32(self.0)
    }
}

impl To<asm::TrustedImm64> for TrustedImm64 {
    fn to(self) -> asm::TrustedImm64 {
        asm::TrustedImm64(self.0)
    }
}

impl To<asm::TrustedImmPtr> for TrustedImmPtr {
    fn to(self) -> asm::TrustedImmPtr {
        asm::TrustedImmPtr(self.0)
    }
}

impl To<asm::simd::V128> for V128 {
    fn to(self) -> asm::simd::V128 {
        asm::simd::V128 { u64x2: self.u64x2 }
    }
}

impl To<asm::Scale> for Scale {
    fn to(self) -> asm::Scale {
        match self {
            Scale::TimesOne => asm::Scale::TimesOne,
            Scale::TimesTwo => asm::Scale::TimesTwo,
            Scale::TimesFour => asm::Scale::TimesFour,
            Scale::TimesEight => asm::Scale::TimesEight,
        }
    }
}

impl To<asm::abstract_masm::Extend> for Extend {
    fn to(self) -> asm::abstract_masm::Extend {
        match self {
            Extend::ZExt32 => asm::abstract_masm::Extend::ZExt32,
            Extend::SExt32 => asm::abstract_masm::Extend::SExt32,
            Extend::None => asm::abstract_masm::Extend::None,
        }
    }
}

impl To<asm::simd::SIMDInfo> for SimdInfo {
    fn to(self) -> asm::simd::SIMDInfo {
        let lane = match self.lane {
            SimdLane::V128 => asm::simd::SIMDLane::V128,
            SimdLane::I8x16 => asm::simd::SIMDLane::I8x16,
            SimdLane::I16x8 => asm::simd::SIMDLane::I16x8,
            SimdLane::I32x4 => asm::simd::SIMDLane::I32x4,
            SimdLane::I64x2 => asm::simd::SIMDLane::I64x2,
            SimdLane::F32x4 => asm::simd::SIMDLane::F32x4,
            SimdLane::F64x2 => asm::simd::SIMDLane::F64x2,
        };
        let sign_mode = match self.sign_mode {
            SimdSignMode::None => asm::simd::SIMDSignMode::None,
            SimdSignMode::Signed => asm::simd::SIMDSignMode::Signed,
            SimdSignMode::Unsigned => asm::simd::SIMDSignMode::Unsigned,
        };
        asm::simd::SIMDInfo { lane, sign_mode }
    }
}

pub fn jump_to_air(jump: asm::Jump) -> Jump {
    Jump { id: jump.label.offset() }
}

pub fn jump_from_air(jump: Jump) -> asm::Jump {
    asm::Jump::new(asm::buffer::AssemblerLabel::new(jump.id))
}

pub fn label_to_air(label: asm::Label) -> crate::masm::Label {
    crate::masm::Label { offset: label.label.offset() }
}

pub fn label_from_air(label: crate::masm::Label) -> asm::Label {
    asm::Label { label: asm::buffer::AssemblerLabel::new(label.offset) }
}

mod x86_64 {
    use super::*;
    use asm::x86::macro_assembler::{self as m, MacroAssemblerX86_64};
    use asm::x86::registers::{RegisterID as G, XMMRegisterID as F};

    impl To<G> for RegisterID {
        fn to(self) -> G {
            G::from_index(self.0)
        }
    }

    impl To<F> for FPRegisterID {
        fn to(self) -> F {
            F::from_index(self.0)
        }
    }

    impl To<m::Address> for Address {
        fn to(self) -> m::Address {
            m::Address { base: self.base.to(), offset: self.offset }
        }
    }

    impl To<m::BaseIndex> for BaseIndex {
        fn to(self) -> m::BaseIndex {
            m::BaseIndex { base: self.base.to(), index: self.index.to(), scale: self.scale.to(), offset: self.offset, extend: self.extend.to() }
        }
    }

    impl To<m::RelationalCondition> for RelationalCondition {
        fn to(self) -> m::RelationalCondition {
            match self {
                RelationalCondition::Equal => m::RelationalCondition::Equal,
                RelationalCondition::NotEqual => m::RelationalCondition::NotEqual,
                RelationalCondition::Above => m::RelationalCondition::Above,
                RelationalCondition::AboveOrEqual => m::RelationalCondition::AboveOrEqual,
                RelationalCondition::Below => m::RelationalCondition::Below,
                RelationalCondition::BelowOrEqual => m::RelationalCondition::BelowOrEqual,
                RelationalCondition::GreaterThan => m::RelationalCondition::GreaterThan,
                RelationalCondition::GreaterThanOrEqual => m::RelationalCondition::GreaterThanOrEqual,
                RelationalCondition::LessThan => m::RelationalCondition::LessThan,
                RelationalCondition::LessThanOrEqual => m::RelationalCondition::LessThanOrEqual,
            }
        }
    }

    impl To<m::ResultCondition> for ResultCondition {
        fn to(self) -> m::ResultCondition {
            match self {
                ResultCondition::Overflow => m::ResultCondition::Overflow,
                ResultCondition::Signed => m::ResultCondition::Signed,
                ResultCondition::PositiveOrZero => m::ResultCondition::PositiveOrZero,
                ResultCondition::Zero => m::ResultCondition::Zero,
                ResultCondition::NonZero => m::ResultCondition::NonZero,
            }
        }
    }

    impl To<m::DoubleCondition> for DoubleCondition {
        fn to(self) -> m::DoubleCondition {
            match self {
                DoubleCondition::DoubleEqualAndOrdered => m::DoubleCondition::DoubleEqualAndOrdered,
                DoubleCondition::DoubleNotEqualAndOrdered => m::DoubleCondition::DoubleNotEqualAndOrdered,
                DoubleCondition::DoubleGreaterThanAndOrdered => m::DoubleCondition::DoubleGreaterThanAndOrdered,
                DoubleCondition::DoubleGreaterThanOrEqualAndOrdered => m::DoubleCondition::DoubleGreaterThanOrEqualAndOrdered,
                DoubleCondition::DoubleLessThanAndOrdered => m::DoubleCondition::DoubleLessThanAndOrdered,
                DoubleCondition::DoubleLessThanOrEqualAndOrdered => m::DoubleCondition::DoubleLessThanOrEqualAndOrdered,
                DoubleCondition::DoubleEqualOrUnordered => m::DoubleCondition::DoubleEqualOrUnordered,
                DoubleCondition::DoubleNotEqualOrUnordered => m::DoubleCondition::DoubleNotEqualOrUnordered,
                DoubleCondition::DoubleGreaterThanOrUnordered => m::DoubleCondition::DoubleGreaterThanOrUnordered,
                DoubleCondition::DoubleGreaterThanOrEqualOrUnordered => m::DoubleCondition::DoubleGreaterThanOrEqualOrUnordered,
                DoubleCondition::DoubleLessThanOrUnordered => m::DoubleCondition::DoubleLessThanOrUnordered,
                DoubleCondition::DoubleLessThanOrEqualOrUnordered => m::DoubleCondition::DoubleLessThanOrEqualOrUnordered,
            }
        }
    }

    impl To<m::StatusCondition> for StatusCondition {
        fn to(self) -> m::StatusCondition {
            match self {
                StatusCondition::Success => m::StatusCondition::Success,
                StatusCondition::Failure => m::StatusCondition::Failure,
            }
        }
    }

    fn jump(_: &mut MacroAssemblerX86_64, jump: asm::Jump) -> Jump {
        jump_to_air(jump)
    }

    impl MacroAssemblerOps for MacroAssemblerX86_64 {
    fn add16_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.add16_im(a0.to(), a1.to());
    }

    fn add16_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.add16_ib(a0.to(), a1.to());
    }

    fn add16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.add16_rm(a0.to(), a1.to());
    }

    fn add16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.add16_rb(a0.to(), a1.to());
    }

    fn add32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.add32_mr(a0.to(), a1.to());
    }

    fn add32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.add32_br(a0.to(), a1.to());
    }

    fn add32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.add32_im(a0.to(), a1.to());
    }

    fn add32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.add32_ib(a0.to(), a1.to());
    }

    fn add32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.add32_ir(a0.to(), a1.to());
    }

    fn add32_i32_r_r(&mut self, a0: TrustedImm32, a1: RegisterID, a2: RegisterID) {
        self.add32_irr(a0.to(), a1.to(), a2.to());
    }

    fn add32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.add32_rm(a0.to(), a1.to());
    }

    fn add32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.add32_rb(a0.to(), a1.to());
    }

    fn add32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.add32_rr(a0.to(), a1.to());
    }

    fn add32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.add32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn add64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.add64_mr(a0.to(), a1.to());
    }

    fn add64_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.add64_br(a0.to(), a1.to());
    }

    fn add64_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.add64_im(a0.to(), a1.to());
    }

    fn add64_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.add64_ib(a0.to(), a1.to());
    }

    fn add64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.add64_ir(a0.to(), a1.to());
    }

    fn add64_i32_r_r(&mut self, a0: TrustedImm32, a1: RegisterID, a2: RegisterID) {
        self.add64_irr(a0.to(), a1.to(), a2.to());
    }

    fn add64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.add64_rm(a0.to(), a1.to());
    }

    fn add64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.add64_rb(a0.to(), a1.to());
    }

    fn add64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.add64_rr(a0.to(), a1.to());
    }

    fn add64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.add64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn add8_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.add8_im(a0.to(), a1.to());
    }

    fn add8_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.add8_ib(a0.to(), a1.to());
    }

    fn add8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.add8_rm(a0.to(), a1.to());
    }

    fn add8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.add8_rb(a0.to(), a1.to());
    }

    fn add_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.add_double_mf(a0.to(), a1.to());
    }

    fn add_double_a_f_f(&mut self, a0: Address, a1: FPRegisterID, a2: FPRegisterID) {
        self.add_double_mff(a0.to(), a1.to(), a2.to());
    }

    fn add_double_bi_f_f(&mut self, a0: BaseIndex, a1: FPRegisterID, a2: FPRegisterID) {
        self.add_double_bff(a0.to(), a1.to(), a2.to());
    }

    fn add_double_f_a_f(&mut self, a0: FPRegisterID, a1: Address, a2: FPRegisterID) {
        self.add_double_fmf(a0.to(), a1.to(), a2.to());
    }

    fn add_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.add_double_ff(a0.to(), a1.to());
    }

    fn add_double_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.add_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn add_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.add_float_mf(a0.to(), a1.to());
    }

    fn add_float_a_f_f(&mut self, a0: Address, a1: FPRegisterID, a2: FPRegisterID) {
        self.add_float_mff(a0.to(), a1.to(), a2.to());
    }

    fn add_float_bi_f_f(&mut self, a0: BaseIndex, a1: FPRegisterID, a2: FPRegisterID) {
        self.add_float_bff(a0.to(), a1.to(), a2.to());
    }

    fn add_float_f_a_f(&mut self, a0: FPRegisterID, a1: Address, a2: FPRegisterID) {
        self.add_float_fmf(a0.to(), a1.to(), a2.to());
    }

    fn add_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.add_float_ff(a0.to(), a1.to());
    }

    fn add_float_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.add_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn and32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.and32_mr(a0.to(), a1.to());
    }

    fn and32_a_r_r(&mut self, a0: Address, a1: RegisterID, a2: RegisterID) {
        self.and32_mrr(a0.to(), a1.to(), a2.to());
    }

    fn and32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.and32_br(a0.to(), a1.to());
    }

    fn and32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.and32_im(a0.to(), a1.to());
    }

    fn and32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.and32_ib(a0.to(), a1.to());
    }

    fn and32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.and32_ir(a0.to(), a1.to());
    }

    fn and32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.and32_rm(a0.to(), a1.to());
    }

    fn and32_r_a_r(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.and32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn and32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.and32_rb(a0.to(), a1.to());
    }

    fn and32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.and32_rr(a0.to(), a1.to());
    }

    fn and32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.and32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn and64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.and64_mr(a0.to(), a1.to());
    }

    fn and64_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.and64_br(a0.to(), a1.to());
    }

    fn and64_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.and64_im(a0.to(), a1.to());
    }

    fn and64_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.and64_ib(a0.to(), a1.to());
    }

    fn and64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.and64_ir(a0.to(), a1.to());
    }

    fn and64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.and64_rm(a0.to(), a1.to());
    }

    fn and64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.and64_rb(a0.to(), a1.to());
    }

    fn and64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.and64_rr(a0.to(), a1.to());
    }

    fn and64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.and64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn and_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.and_double_ff(a0.to(), a1.to());
    }

    fn and_double_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.and_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn and_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.and_float_ff(a0.to(), a1.to());
    }

    fn and_float_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.and_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn atomic_add16_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_add16_im(a0.to(), a1.to());
    }

    fn atomic_add16_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_add16_ib(a0.to(), a1.to());
    }

    fn atomic_add16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_add16_rm(a0.to(), a1.to());
    }

    fn atomic_add16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_add16_rb(a0.to(), a1.to());
    }

    fn atomic_add32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_add32_im(a0.to(), a1.to());
    }

    fn atomic_add32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_add32_ib(a0.to(), a1.to());
    }

    fn atomic_add32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_add32_rm(a0.to(), a1.to());
    }

    fn atomic_add32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_add32_rb(a0.to(), a1.to());
    }

    fn atomic_add64_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_add64_im(a0.to(), a1.to());
    }

    fn atomic_add64_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_add64_ib(a0.to(), a1.to());
    }

    fn atomic_add64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_add64_rm(a0.to(), a1.to());
    }

    fn atomic_add64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_add64_rb(a0.to(), a1.to());
    }

    fn atomic_add8_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_add8_im(a0.to(), a1.to());
    }

    fn atomic_add8_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_add8_ib(a0.to(), a1.to());
    }

    fn atomic_add8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_add8_rm(a0.to(), a1.to());
    }

    fn atomic_add8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_add8_rb(a0.to(), a1.to());
    }

    fn atomic_and16_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_and16_im(a0.to(), a1.to());
    }

    fn atomic_and16_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_and16_ib(a0.to(), a1.to());
    }

    fn atomic_and16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_and16_rm(a0.to(), a1.to());
    }

    fn atomic_and16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_and16_rb(a0.to(), a1.to());
    }

    fn atomic_and32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_and32_im(a0.to(), a1.to());
    }

    fn atomic_and32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_and32_ib(a0.to(), a1.to());
    }

    fn atomic_and32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_and32_rm(a0.to(), a1.to());
    }

    fn atomic_and32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_and32_rb(a0.to(), a1.to());
    }

    fn atomic_and64_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_and64_im(a0.to(), a1.to());
    }

    fn atomic_and64_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_and64_ib(a0.to(), a1.to());
    }

    fn atomic_and64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_and64_rm(a0.to(), a1.to());
    }

    fn atomic_and64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_and64_rb(a0.to(), a1.to());
    }

    fn atomic_and8_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_and8_im(a0.to(), a1.to());
    }

    fn atomic_and8_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_and8_ib(a0.to(), a1.to());
    }

    fn atomic_and8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_and8_rm(a0.to(), a1.to());
    }

    fn atomic_and8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_and8_rb(a0.to(), a1.to());
    }

    fn atomic_neg16_a(&mut self, a0: Address) {
        self.atomic_neg16_m(a0.to());
    }

    fn atomic_neg16_bi(&mut self, a0: BaseIndex) {
        self.atomic_neg16_b(a0.to());
    }

    fn atomic_neg32_a(&mut self, a0: Address) {
        self.atomic_neg32_m(a0.to());
    }

    fn atomic_neg32_bi(&mut self, a0: BaseIndex) {
        self.atomic_neg32_b(a0.to());
    }

    fn atomic_neg64_a(&mut self, a0: Address) {
        self.atomic_neg64_m(a0.to());
    }

    fn atomic_neg64_bi(&mut self, a0: BaseIndex) {
        self.atomic_neg64_b(a0.to());
    }

    fn atomic_neg8_a(&mut self, a0: Address) {
        self.atomic_neg8_m(a0.to());
    }

    fn atomic_neg8_bi(&mut self, a0: BaseIndex) {
        self.atomic_neg8_b(a0.to());
    }

    fn atomic_not16_a(&mut self, a0: Address) {
        self.atomic_not16_m(a0.to());
    }

    fn atomic_not16_bi(&mut self, a0: BaseIndex) {
        self.atomic_not16_b(a0.to());
    }

    fn atomic_not32_a(&mut self, a0: Address) {
        self.atomic_not32_m(a0.to());
    }

    fn atomic_not32_bi(&mut self, a0: BaseIndex) {
        self.atomic_not32_b(a0.to());
    }

    fn atomic_not64_a(&mut self, a0: Address) {
        self.atomic_not64_m(a0.to());
    }

    fn atomic_not64_bi(&mut self, a0: BaseIndex) {
        self.atomic_not64_b(a0.to());
    }

    fn atomic_not8_a(&mut self, a0: Address) {
        self.atomic_not8_m(a0.to());
    }

    fn atomic_not8_bi(&mut self, a0: BaseIndex) {
        self.atomic_not8_b(a0.to());
    }

    fn atomic_or16_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_or16_im(a0.to(), a1.to());
    }

    fn atomic_or16_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_or16_ib(a0.to(), a1.to());
    }

    fn atomic_or16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_or16_rm(a0.to(), a1.to());
    }

    fn atomic_or16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_or16_rb(a0.to(), a1.to());
    }

    fn atomic_or32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_or32_im(a0.to(), a1.to());
    }

    fn atomic_or32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_or32_ib(a0.to(), a1.to());
    }

    fn atomic_or32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_or32_rm(a0.to(), a1.to());
    }

    fn atomic_or32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_or32_rb(a0.to(), a1.to());
    }

    fn atomic_or64_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_or64_im(a0.to(), a1.to());
    }

    fn atomic_or64_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_or64_ib(a0.to(), a1.to());
    }

    fn atomic_or64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_or64_rm(a0.to(), a1.to());
    }

    fn atomic_or64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_or64_rb(a0.to(), a1.to());
    }

    fn atomic_or8_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_or8_im(a0.to(), a1.to());
    }

    fn atomic_or8_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_or8_ib(a0.to(), a1.to());
    }

    fn atomic_or8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_or8_rm(a0.to(), a1.to());
    }

    fn atomic_or8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_or8_rb(a0.to(), a1.to());
    }

    fn atomic_strong_cas16_r_r_a(&mut self, a0: RegisterID, a1: RegisterID, a2: Address) {
        self.atomic_strong_cas16_rrm(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas16_r_r_bi(&mut self, a0: RegisterID, a1: RegisterID, a2: BaseIndex) {
        self.atomic_strong_cas16_rrb(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas16_sc_r_r_a_r(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: Address, a4: RegisterID) {
        self.atomic_strong_cas16_status_rrmr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn atomic_strong_cas16_sc_r_r_bi_r(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: BaseIndex, a4: RegisterID) {
        self.atomic_strong_cas16_status_rrbr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn atomic_strong_cas32_r_r_a(&mut self, a0: RegisterID, a1: RegisterID, a2: Address) {
        self.atomic_strong_cas32_rrm(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas32_r_r_bi(&mut self, a0: RegisterID, a1: RegisterID, a2: BaseIndex) {
        self.atomic_strong_cas32_rrb(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas32_sc_r_r_a_r(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: Address, a4: RegisterID) {
        self.atomic_strong_cas32_status_rrmr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn atomic_strong_cas32_sc_r_r_bi_r(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: BaseIndex, a4: RegisterID) {
        self.atomic_strong_cas32_status_rrbr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn atomic_strong_cas64_r_r_a(&mut self, a0: RegisterID, a1: RegisterID, a2: Address) {
        self.atomic_strong_cas64_rrm(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas64_r_r_bi(&mut self, a0: RegisterID, a1: RegisterID, a2: BaseIndex) {
        self.atomic_strong_cas64_rrb(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas64_sc_r_r_a_r(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: Address, a4: RegisterID) {
        self.atomic_strong_cas64_status_rrmr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn atomic_strong_cas64_sc_r_r_bi_r(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: BaseIndex, a4: RegisterID) {
        self.atomic_strong_cas64_status_rrbr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn atomic_strong_cas8_r_r_a(&mut self, a0: RegisterID, a1: RegisterID, a2: Address) {
        self.atomic_strong_cas8_rrm(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas8_r_r_bi(&mut self, a0: RegisterID, a1: RegisterID, a2: BaseIndex) {
        self.atomic_strong_cas8_rrb(a0.to(), a1.to(), a2.to());
    }

    fn atomic_strong_cas8_sc_r_r_a_r(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: Address, a4: RegisterID) {
        self.atomic_strong_cas8_status_rrmr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn atomic_strong_cas8_sc_r_r_bi_r(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: BaseIndex, a4: RegisterID) {
        self.atomic_strong_cas8_status_rrbr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn atomic_sub16_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_sub16_im(a0.to(), a1.to());
    }

    fn atomic_sub16_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_sub16_ib(a0.to(), a1.to());
    }

    fn atomic_sub16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_sub16_rm(a0.to(), a1.to());
    }

    fn atomic_sub16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_sub16_rb(a0.to(), a1.to());
    }

    fn atomic_sub32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_sub32_im(a0.to(), a1.to());
    }

    fn atomic_sub32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_sub32_ib(a0.to(), a1.to());
    }

    fn atomic_sub32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_sub32_rm(a0.to(), a1.to());
    }

    fn atomic_sub32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_sub32_rb(a0.to(), a1.to());
    }

    fn atomic_sub64_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_sub64_im(a0.to(), a1.to());
    }

    fn atomic_sub64_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_sub64_ib(a0.to(), a1.to());
    }

    fn atomic_sub64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_sub64_rm(a0.to(), a1.to());
    }

    fn atomic_sub64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_sub64_rb(a0.to(), a1.to());
    }

    fn atomic_sub8_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_sub8_im(a0.to(), a1.to());
    }

    fn atomic_sub8_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_sub8_ib(a0.to(), a1.to());
    }

    fn atomic_sub8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_sub8_rm(a0.to(), a1.to());
    }

    fn atomic_sub8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_sub8_rb(a0.to(), a1.to());
    }

    fn atomic_xchg16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xchg16_rm(a0.to(), a1.to());
    }

    fn atomic_xchg16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xchg16_rb(a0.to(), a1.to());
    }

    fn atomic_xchg32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xchg32_rm(a0.to(), a1.to());
    }

    fn atomic_xchg32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xchg32_rb(a0.to(), a1.to());
    }

    fn atomic_xchg64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xchg64_rm(a0.to(), a1.to());
    }

    fn atomic_xchg64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xchg64_rb(a0.to(), a1.to());
    }

    fn atomic_xchg8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xchg8_rm(a0.to(), a1.to());
    }

    fn atomic_xchg8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xchg8_rb(a0.to(), a1.to());
    }

    fn atomic_xchg_add16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xchg_add16_rm(a0.to(), a1.to());
    }

    fn atomic_xchg_add16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xchg_add16_rb(a0.to(), a1.to());
    }

    fn atomic_xchg_add32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xchg_add32_rm(a0.to(), a1.to());
    }

    fn atomic_xchg_add32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xchg_add32_rb(a0.to(), a1.to());
    }

    fn atomic_xchg_add64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xchg_add64_rm(a0.to(), a1.to());
    }

    fn atomic_xchg_add64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xchg_add64_rb(a0.to(), a1.to());
    }

    fn atomic_xchg_add8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xchg_add8_rm(a0.to(), a1.to());
    }

    fn atomic_xchg_add8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xchg_add8_rb(a0.to(), a1.to());
    }

    fn atomic_xor16_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_xor16_im(a0.to(), a1.to());
    }

    fn atomic_xor16_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_xor16_ib(a0.to(), a1.to());
    }

    fn atomic_xor16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xor16_rm(a0.to(), a1.to());
    }

    fn atomic_xor16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xor16_rb(a0.to(), a1.to());
    }

    fn atomic_xor32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_xor32_im(a0.to(), a1.to());
    }

    fn atomic_xor32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_xor32_ib(a0.to(), a1.to());
    }

    fn atomic_xor32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xor32_rm(a0.to(), a1.to());
    }

    fn atomic_xor32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xor32_rb(a0.to(), a1.to());
    }

    fn atomic_xor64_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_xor64_im(a0.to(), a1.to());
    }

    fn atomic_xor64_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_xor64_ib(a0.to(), a1.to());
    }

    fn atomic_xor64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xor64_rm(a0.to(), a1.to());
    }

    fn atomic_xor64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xor64_rb(a0.to(), a1.to());
    }

    fn atomic_xor8_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.atomic_xor8_im(a0.to(), a1.to());
    }

    fn atomic_xor8_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.atomic_xor8_ib(a0.to(), a1.to());
    }

    fn atomic_xor8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.atomic_xor8_rm(a0.to(), a1.to());
    }

    fn atomic_xor8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.atomic_xor8_rb(a0.to(), a1.to());
    }

    fn branch16_rc_a_i32(&mut self, a0: RelationalCondition, a1: Address, a2: TrustedImm32) -> Jump {
        let j = self.branch16_mi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch16_rc_bi_i32(&mut self, a0: RelationalCondition, a1: BaseIndex, a2: TrustedImm32) -> Jump {
        let j = self.branch16_bi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch32_rc_a_i32(&mut self, a0: RelationalCondition, a1: Address, a2: TrustedImm32) -> Jump {
        let j = self.branch32_mi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch32_rc_a_r(&mut self, a0: RelationalCondition, a1: Address, a2: RegisterID) -> Jump {
        let j = self.branch32_mr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch32_rc_bi_i32(&mut self, a0: RelationalCondition, a1: BaseIndex, a2: TrustedImm32) -> Jump {
        let j = self.branch32_bi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch32_rc_bi_r(&mut self, a0: RelationalCondition, a1: BaseIndex, a2: RegisterID) -> Jump {
        let j = self.branch32_br(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch32_rc_r_a(&mut self, a0: RelationalCondition, a1: RegisterID, a2: Address) -> Jump {
        let j = self.branch32_rm(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch32_rc_r_bi(&mut self, a0: RelationalCondition, a1: RegisterID, a2: BaseIndex) -> Jump {
        let j = self.branch32_rb(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch32_rc_r_i32(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32) -> Jump {
        let j = self.branch32_ri(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch32_rc_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch32_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch64_rc_a_i32(&mut self, a0: RelationalCondition, a1: Address, a2: TrustedImm32) -> Jump {
        let j = self.branch64_mi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch64_rc_a_r(&mut self, a0: RelationalCondition, a1: Address, a2: RegisterID) -> Jump {
        let j = self.branch64_mr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch64_rc_bi_i32(&mut self, a0: RelationalCondition, a1: BaseIndex, a2: TrustedImm32) -> Jump {
        let j = self.branch64_bi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch64_rc_bi_r(&mut self, a0: RelationalCondition, a1: BaseIndex, a2: RegisterID) -> Jump {
        let j = self.branch64_br(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch64_rc_r_a(&mut self, a0: RelationalCondition, a1: RegisterID, a2: Address) -> Jump {
        let j = self.branch64_rm(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch64_rc_r_bi(&mut self, a0: RelationalCondition, a1: RegisterID, a2: BaseIndex) -> Jump {
        let j = self.branch64_rb(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch64_rc_r_i32(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32) -> Jump {
        let j = self.branch64_ri(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch64_rc_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch64_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch8_rc_a_i32(&mut self, a0: RelationalCondition, a1: Address, a2: TrustedImm32) -> Jump {
        let j = self.branch8_mi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch8_rc_bi_i32(&mut self, a0: RelationalCondition, a1: BaseIndex, a2: TrustedImm32) -> Jump {
        let j = self.branch8_bi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add32_res_a_r(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID) -> Jump {
        let j = self.branch_add32_mr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add32_res_a_r_r(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID, a3: RegisterID) -> Jump {
        let j = self.branch_add32_mrr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_add32_res_i32_a(&mut self, a0: ResultCondition, a1: TrustedImm32, a2: Address) -> Jump {
        let j = self.branch_add32_im(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add32_res_i32_r(&mut self, a0: ResultCondition, a1: TrustedImm32, a2: RegisterID) -> Jump {
        let j = self.branch_add32_ir(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add32_res_r_a(&mut self, a0: ResultCondition, a1: RegisterID, a2: Address) -> Jump {
        let j = self.branch_add32_rm(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add32_res_r_a_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: Address, a3: RegisterID) -> Jump {
        let j = self.branch_add32_rmr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_add32_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_add32_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add32_res_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) -> Jump {
        let j = self.branch_add32_rrr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_add64_res_a_r(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID) -> Jump {
        let j = self.branch_add64_mr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add64_res_a_r_r(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID, a3: RegisterID) -> Jump {
        let j = self.branch_add64_mrr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_add64_res_i32_r(&mut self, a0: ResultCondition, a1: TrustedImm32, a2: RegisterID) -> Jump {
        let j = self.branch_add64_ir(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add64_res_r_a_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: Address, a3: RegisterID) -> Jump {
        let j = self.branch_add64_rmr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_add64_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_add64_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_add64_res_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) -> Jump {
        let j = self.branch_add64_rrr(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_atomic_strong_cas16_sc_r_r_a(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: Address) -> Jump {
        let j = self.branch_atomic_strong_cas16_rrm(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_atomic_strong_cas16_sc_r_r_bi(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: BaseIndex) -> Jump {
        let j = self.branch_atomic_strong_cas16_rrb(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_atomic_strong_cas32_sc_r_r_a(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: Address) -> Jump {
        let j = self.branch_atomic_strong_cas32_rrm(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_atomic_strong_cas32_sc_r_r_bi(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: BaseIndex) -> Jump {
        let j = self.branch_atomic_strong_cas32_rrb(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_atomic_strong_cas64_sc_r_r_a(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: Address) -> Jump {
        let j = self.branch_atomic_strong_cas64_rrm(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_atomic_strong_cas64_sc_r_r_bi(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: BaseIndex) -> Jump {
        let j = self.branch_atomic_strong_cas64_rrb(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_atomic_strong_cas8_sc_r_r_a(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: Address) -> Jump {
        let j = self.branch_atomic_strong_cas8_rrm(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_atomic_strong_cas8_sc_r_r_bi(&mut self, a0: StatusCondition, a1: RegisterID, a2: RegisterID, a3: BaseIndex) -> Jump {
        let j = self.branch_atomic_strong_cas8_rrb(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_double(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID) -> Jump {
        let j = self.branch_double_ff(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_float(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID) -> Jump {
        let j = self.branch_float_ff(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_mul32_res_a_r(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID) -> Jump {
        let j = self.branch_mul32_mr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_mul32_res_r_i32_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) -> Jump {
        let j = self.branch_mul32_rir(a0.to(), a1.to(), a2.to(), a3.to());
        jump(self, j)
    }

    fn branch_mul32_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_mul32_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_mul64(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_mul64_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_neg32(&mut self, a0: ResultCondition, a1: RegisterID) -> Jump {
        let j = self.branch_neg32_r(a0.to(), a1.to());
        jump(self, j)
    }

    fn branch_neg64(&mut self, a0: ResultCondition, a1: RegisterID) -> Jump {
        let j = self.branch_neg64_r(a0.to(), a1.to());
        jump(self, j)
    }

    fn branch_on_flags_rc(&mut self, a0: RelationalCondition) -> Jump {
        let j = self.branch_on_flags_relational(a0.to());
        jump(self, j)
    }

    fn branch_on_flags_res(&mut self, a0: ResultCondition) -> Jump {
        let j = self.branch_on_flags_result(a0.to());
        jump(self, j)
    }

    fn branch_sub32_res_a_r(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID) -> Jump {
        let j = self.branch_sub32_mr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_sub32_res_i32_a(&mut self, a0: ResultCondition, a1: TrustedImm32, a2: Address) -> Jump {
        let j = self.branch_sub32_im(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_sub32_res_i32_r(&mut self, a0: ResultCondition, a1: TrustedImm32, a2: RegisterID) -> Jump {
        let j = self.branch_sub32_ir(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_sub32_res_r_a(&mut self, a0: ResultCondition, a1: RegisterID, a2: Address) -> Jump {
        let j = self.branch_sub32_rm(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_sub32_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_sub32_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_sub64_res_i32_r(&mut self, a0: ResultCondition, a1: TrustedImm32, a2: RegisterID) -> Jump {
        let j = self.branch_sub64_ir(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_sub64_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_sub64_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test32_res_a_i32(&mut self, a0: ResultCondition, a1: Address, a2: TrustedImm32) -> Jump {
        let j = self.branch_test32_mi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test32_res_bi_i32(&mut self, a0: ResultCondition, a1: BaseIndex, a2: TrustedImm32) -> Jump {
        let j = self.branch_test32_bi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test32_res_r_i32(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32) -> Jump {
        let j = self.branch_test32_ri(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test32_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_test32_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test64_res_a_i32(&mut self, a0: ResultCondition, a1: Address, a2: TrustedImm32) -> Jump {
        let j = self.branch_test64_mi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test64_res_a_r(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID) -> Jump {
        let j = self.branch_test64_mr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test64_res_bi_i32(&mut self, a0: ResultCondition, a1: BaseIndex, a2: TrustedImm32) -> Jump {
        let j = self.branch_test64_bi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test64_res_r_i32(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32) -> Jump {
        let j = self.branch_test64_ri(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test64_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_test64_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test8_res_a_i32(&mut self, a0: ResultCondition, a1: Address, a2: TrustedImm32) -> Jump {
        let j = self.branch_test8_mi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test8_res_bi_i32(&mut self, a0: ResultCondition, a1: BaseIndex, a2: TrustedImm32) -> Jump {
        let j = self.branch_test8_bi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test_bit32_res_a_i32(&mut self, a0: ResultCondition, a1: Address, a2: TrustedImm32) -> Jump {
        let j = self.branch_test_bit32_mi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test_bit32_res_r_i32(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32) -> Jump {
        let j = self.branch_test_bit32_ri(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test_bit32_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_test_bit32_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test_bit64_res_a_i32(&mut self, a0: ResultCondition, a1: Address, a2: TrustedImm32) -> Jump {
        let j = self.branch_test_bit64_mi(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test_bit64_res_r_i32(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32) -> Jump {
        let j = self.branch_test_bit64_ri(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn branch_test_bit64_res_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID) -> Jump {
        let j = self.branch_test_bit64_rr(a0.to(), a1.to(), a2.to());
        jump(self, j)
    }

    fn ceil_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.ceil_double_mf(a0.to(), a1.to());
    }

    fn ceil_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.ceil_double_ff(a0.to(), a1.to());
    }

    fn ceil_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.ceil_float_mf(a0.to(), a1.to());
    }

    fn ceil_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.ceil_float_ff(a0.to(), a1.to());
    }

    fn compare32_rc_r_i32_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.compare32_rir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare32_rc_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.compare32_rrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare64_rc_r_i32_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.compare64_rir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare64_rc_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.compare64_rrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_double(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID) {
        self.compare_double_ffr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_float(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID) {
        self.compare_float_ffr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_floating_point_vector(&mut self, a0: DoubleCondition, a1: SimdInfo, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.compare_floating_point_vector_fff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn compare_floating_point_vector_unordered(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.compare_floating_point_vector_unordered_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn compare_integer_vector(&mut self, a0: RelationalCondition, a1: SimdInfo, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.compare_integer_vector_ffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn compare_integer_vector_with_zero(&mut self, a0: RelationalCondition, a1: SimdInfo, a2: FPRegisterID, a3: FPRegisterID, a4: RegisterID) {
        self.compare_integer_vector_with_zero_ffr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn compare_on_flags32_a_i32(&mut self, a0: Address, a1: TrustedImm32) {
        self.compare_on_flags32_mi(a0.to(), a1.to());
    }

    fn compare_on_flags32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.compare_on_flags32_mr(a0.to(), a1.to());
    }

    fn compare_on_flags32_bi_i32(&mut self, a0: BaseIndex, a1: TrustedImm32) {
        self.compare_on_flags32_bi(a0.to(), a1.to());
    }

    fn compare_on_flags32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.compare_on_flags32_rm(a0.to(), a1.to());
    }

    fn compare_on_flags32_r_i32(&mut self, a0: RegisterID, a1: TrustedImm32) {
        self.compare_on_flags32_ri(a0.to(), a1.to());
    }

    fn compare_on_flags32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.compare_on_flags32_rr(a0.to(), a1.to());
    }

    fn compare_on_flags64_a_i32(&mut self, a0: Address, a1: TrustedImm32) {
        self.compare_on_flags64_mi(a0.to(), a1.to());
    }

    fn compare_on_flags64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.compare_on_flags64_mr(a0.to(), a1.to());
    }

    fn compare_on_flags64_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.compare_on_flags64_br(a0.to(), a1.to());
    }

    fn compare_on_flags64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.compare_on_flags64_rm(a0.to(), a1.to());
    }

    fn compare_on_flags64_r_i32(&mut self, a0: RegisterID, a1: TrustedImm32) {
        self.compare_on_flags64_ri(a0.to(), a1.to());
    }

    fn compare_on_flags64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.compare_on_flags64_rr(a0.to(), a1.to());
    }

    fn convert_double_to_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.convert_double_to_float_mf(a0.to(), a1.to());
    }

    fn convert_double_to_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.convert_double_to_float_ff(a0.to(), a1.to());
    }

    fn convert_float_to_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.convert_float_to_double_mf(a0.to(), a1.to());
    }

    fn convert_float_to_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.convert_float_to_double_ff(a0.to(), a1.to());
    }

    fn convert_int32_to_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.convert_int32_to_double_mf(a0.to(), a1.to());
    }

    fn convert_int32_to_double_r_f(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.convert_int32_to_double_rf(a0.to(), a1.to());
    }

    fn convert_int32_to_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.convert_int32_to_float_mf(a0.to(), a1.to());
    }

    fn convert_int32_to_float_r_f(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.convert_int32_to_float_rf(a0.to(), a1.to());
    }

    fn convert_int64_to_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.convert_int64_to_double_mf(a0.to(), a1.to());
    }

    fn convert_int64_to_double_r_f(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.convert_int64_to_double_rf(a0.to(), a1.to());
    }

    fn convert_int64_to_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.convert_int64_to_float_mf(a0.to(), a1.to());
    }

    fn convert_int64_to_float_r_f(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.convert_int64_to_float_rf(a0.to(), a1.to());
    }

    fn count_leading_zeros32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.count_leading_zeros32_mr(a0.to(), a1.to());
    }

    fn count_leading_zeros32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.count_leading_zeros32_rr(a0.to(), a1.to());
    }

    fn count_leading_zeros64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.count_leading_zeros64_mr(a0.to(), a1.to());
    }

    fn count_leading_zeros64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.count_leading_zeros64_rr(a0.to(), a1.to());
    }

    fn count_population32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.count_population32_mr(a0.to(), a1.to());
    }

    fn count_population32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.count_population32_rr(a0.to(), a1.to());
    }

    fn count_population64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.count_population64_mr(a0.to(), a1.to());
    }

    fn count_population64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.count_population64_rr(a0.to(), a1.to());
    }

    fn div_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.div_double_mf(a0.to(), a1.to());
    }

    fn div_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.div_double_ff(a0.to(), a1.to());
    }

    fn div_double_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.div_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn div_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.div_float_mf(a0.to(), a1.to());
    }

    fn div_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.div_float_ff(a0.to(), a1.to());
    }

    fn div_float_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.div_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn floor_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.floor_double_mf(a0.to(), a1.to());
    }

    fn floor_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.floor_double_ff(a0.to(), a1.to());
    }

    fn floor_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.floor_float_mf(a0.to(), a1.to());
    }

    fn floor_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.floor_float_ff(a0.to(), a1.to());
    }

    fn jump(&mut self) -> Jump {
        let j = self.jump();
        jump(self, j)
    }

    fn lea32(&mut self, a0: Address, a1: RegisterID) {
        self.lea32_mr(a0.to(), a1.to());
    }

    fn lea64(&mut self, a0: Address, a1: RegisterID) {
        self.lea64_mr(a0.to(), a1.to());
    }

    fn load16_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load16_mr(a0.to(), a1.to());
    }

    fn load16_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load16_br(a0.to(), a1.to());
    }

    fn load16_signed_extend_to32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load16_signed_extend_to32_mr(a0.to(), a1.to());
    }

    fn load16_signed_extend_to32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load16_signed_extend_to32_br(a0.to(), a1.to());
    }

    fn load32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load32_mr(a0.to(), a1.to());
    }

    fn load32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load32_br(a0.to(), a1.to());
    }

    fn load32_signed_extend_to64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load32_signed_extend_to64_mr(a0.to(), a1.to());
    }

    fn load32_signed_extend_to64_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load32_signed_extend_to64_br(a0.to(), a1.to());
    }

    fn load64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load64_mr(a0.to(), a1.to());
    }

    fn load64_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load64_br(a0.to(), a1.to());
    }

    fn load8_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load8_mr(a0.to(), a1.to());
    }

    fn load8_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load8_br(a0.to(), a1.to());
    }

    fn load8_signed_extend_to32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load8_signed_extend_to32_mr(a0.to(), a1.to());
    }

    fn load8_signed_extend_to32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load8_signed_extend_to32_br(a0.to(), a1.to());
    }

    fn load_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.load_double_mf(a0.to(), a1.to());
    }

    fn load_double_bi_f(&mut self, a0: BaseIndex, a1: FPRegisterID) {
        self.load_double_bf(a0.to(), a1.to());
    }

    fn load_fence(&mut self) {
        self.load_fence();
    }

    fn load_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.load_float_mf(a0.to(), a1.to());
    }

    fn load_float_bi_f(&mut self, a0: BaseIndex, a1: FPRegisterID) {
        self.load_float_bf(a0.to(), a1.to());
    }

    fn load_ptr_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.load_ptr_mr(a0.to(), a1.to());
    }

    fn load_ptr_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.load_ptr_br(a0.to(), a1.to());
    }

    fn load_vector_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.load_vector_mf(a0.to(), a1.to());
    }

    fn load_vector_bi_f(&mut self, a0: BaseIndex, a1: FPRegisterID) {
        self.load_vector_bf(a0.to(), a1.to());
    }

    fn lshift32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.lshift32_ir(a0.to(), a1.to());
    }

    fn lshift32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.lshift32_rr(a0.to(), a1.to());
    }

    fn lshift64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.lshift64_ir(a0.to(), a1.to());
    }

    fn lshift64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.lshift64_rr(a0.to(), a1.to());
    }

    fn max_or_second_double(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.max_or_second_double_ff(a0.to(), a1.to());
    }

    fn max_or_second_float(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.max_or_second_float_ff(a0.to(), a1.to());
    }

    fn memory_fence(&mut self) {
        self.memory_fence();
    }

    fn min_or_second_double(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.min_or_second_double_ff(a0.to(), a1.to());
    }

    fn min_or_second_float(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.min_or_second_float_ff(a0.to(), a1.to());
    }

    fn move128_to_vector(&mut self, a0: V128, a1: FPRegisterID) {
        self.move128_to_vector_f(a0.to(), a1.to());
    }

    fn move32(&mut self, a0: Address, a1: Address, a2: RegisterID) {
        self.move32_mmr(a0.to(), a1.to(), a2.to());
    }

    fn move32_to_float_i32_f(&mut self, a0: TrustedImm32, a1: FPRegisterID) {
        self.move32_to_float_if(a0.to(), a1.to());
    }

    fn move32_to_float_r_f(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.move32_to_float_rf(a0.to(), a1.to());
    }

    fn move64_to_double_i64_f(&mut self, a0: TrustedImm64, a1: FPRegisterID) {
        self.move64_to_double_qf(a0.to(), a1.to());
    }

    fn move64_to_double_r_f(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.move64_to_double_rf(a0.to(), a1.to());
    }

    fn move_a_a_r(&mut self, a0: Address, a1: Address, a2: RegisterID) {
        self.move_mmr(a0.to(), a1.to(), a2.to());
    }

    fn move_conditionally32_rc_r_i32_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally32_rirrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally32_rc_r_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally32_rrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally32_rc_r_r_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally32_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally64_rc_r_i32_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally64_rirrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally64_rc_r_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally64_rrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally64_rc_r_r_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally64_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_double_dc_f_f_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_double_ffrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_double_dc_f_f_r_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_double_ffrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_float_dc_f_f_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_float_ffrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_float_dc_f_f_r_r_r(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_float_ffrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_on_flags64_rc_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID) {
        self.move_conditionally_on_flags64_rr(a0.to(), a1.to(), a2.to());
    }

    fn move_conditionally_on_flags64_rc_r_r_r(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.move_conditionally_on_flags64_rrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn move_conditionally_test32_res_r_i32_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_test32_rirr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_test32_res_r_i32_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_test32_rirrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_test32_res_r_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_test32_rrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_test32_res_r_r_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_test32_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_test64_res_a_r_r_r(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_test64_mrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_test64_res_a_r_r_r_r(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_test64_mrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_test64_res_r_i32_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_test64_rirr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_test64_res_r_i32_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_test64_rirrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_conditionally_test64_res_r_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID) {
        self.move_conditionally_test64_rrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn move_conditionally_test64_res_r_r_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID, a4: RegisterID, a5: RegisterID) {
        self.move_conditionally_test64_rrrrr(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_a_a_f(&mut self, a0: Address, a1: Address, a2: FPRegisterID) {
        self.move_double_mmf(a0.to(), a1.to(), a2.to());
    }

    fn move_double_conditionally32_rc_a_i32_f_f_f(&mut self, a0: RelationalCondition, a1: Address, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally32_mifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally32_rc_a_r_f_f_f(&mut self, a0: RelationalCondition, a1: Address, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally32_mrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally32_rc_bi_i32_f_f_f(&mut self, a0: RelationalCondition, a1: BaseIndex, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally32_bifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally32_rc_r_a_f_f_f(&mut self, a0: RelationalCondition, a1: RegisterID, a2: Address, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally32_rmfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally32_rc_r_i32_f_f_f(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally32_rifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally32_rc_r_r_f_f_f(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally32_rrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally64_rc_a_i32_f_f_f(&mut self, a0: RelationalCondition, a1: Address, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally64_mifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally64_rc_a_r_f_f_f(&mut self, a0: RelationalCondition, a1: Address, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally64_mrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally64_rc_bi_r_f_f_f(&mut self, a0: RelationalCondition, a1: BaseIndex, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally64_brfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally64_rc_r_a_f_f_f(&mut self, a0: RelationalCondition, a1: RegisterID, a2: Address, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally64_rmfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally64_rc_r_i32_f_f_f(&mut self, a0: RelationalCondition, a1: RegisterID, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally64_rifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally64_rc_r_r_f_f_f(&mut self, a0: RelationalCondition, a1: RegisterID, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally64_rrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_double(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_double_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_float(&mut self, a0: DoubleCondition, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_float_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test32_res_a_i32_f_f_f(&mut self, a0: ResultCondition, a1: Address, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test32_mifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test32_res_bi_i32_f_f_f(&mut self, a0: ResultCondition, a1: BaseIndex, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test32_bifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test32_res_r_i32_f_f_f(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test32_rifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test32_res_r_r_f_f_f(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test32_rrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test64_res_a_i32_f_f_f(&mut self, a0: ResultCondition, a1: Address, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test64_mifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test64_res_a_r_f_f_f(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test64_mrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test64_res_bi_i32_f_f_f(&mut self, a0: ResultCondition, a1: BaseIndex, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test64_bifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test64_res_r_i32_f_f_f(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test64_rifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_conditionally_test64_res_r_r_f_f_f(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.move_double_conditionally_test64_rrfff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn move_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.move_double_ff(a0.to(), a1.to());
    }

    fn move_double_to64(&mut self, a0: FPRegisterID, a1: RegisterID) {
        self.move_double_to64_fr(a0.to(), a1.to());
    }

    fn move_float(&mut self, a0: Address, a1: Address, a2: FPRegisterID) {
        self.move_float_mmf(a0.to(), a1.to(), a2.to());
    }

    fn move_float_to32(&mut self, a0: FPRegisterID, a1: RegisterID) {
        self.move_float_to32_fr(a0.to(), a1.to());
    }

    fn move_i64_r(&mut self, a0: TrustedImm64, a1: RegisterID) {
        self.move_qr(a0.to(), a1.to());
    }

    fn move_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.move_rr(a0.to(), a1.to());
    }

    fn move_vector_a_a_f(&mut self, a0: Address, a1: Address, a2: FPRegisterID) {
        self.move_vector_mmf(a0.to(), a1.to(), a2.to());
    }

    fn move_vector_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.move_vector_ff(a0.to(), a1.to());
    }

    fn mul32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.mul32_mr(a0.to(), a1.to());
    }

    fn mul32_a_r_r(&mut self, a0: Address, a1: RegisterID, a2: RegisterID) {
        self.mul32_mrr(a0.to(), a1.to(), a2.to());
    }

    fn mul32_i32_r_r(&mut self, a0: TrustedImm32, a1: RegisterID, a2: RegisterID) {
        self.mul32_irr(a0.to(), a1.to(), a2.to());
    }

    fn mul32_r_a_r(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.mul32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn mul32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.mul32_rr(a0.to(), a1.to());
    }

    fn mul32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.mul32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn mul64_i32_r_r(&mut self, a0: TrustedImm32, a1: RegisterID, a2: RegisterID) {
        self.mul64_irr(a0.to(), a1.to(), a2.to());
    }

    fn mul64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.mul64_rr(a0.to(), a1.to());
    }

    fn mul64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.mul64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn mul_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.mul_double_mf(a0.to(), a1.to());
    }

    fn mul_double_a_f_f(&mut self, a0: Address, a1: FPRegisterID, a2: FPRegisterID) {
        self.mul_double_mff(a0.to(), a1.to(), a2.to());
    }

    fn mul_double_bi_f_f(&mut self, a0: BaseIndex, a1: FPRegisterID, a2: FPRegisterID) {
        self.mul_double_bff(a0.to(), a1.to(), a2.to());
    }

    fn mul_double_f_a_f(&mut self, a0: FPRegisterID, a1: Address, a2: FPRegisterID) {
        self.mul_double_fmf(a0.to(), a1.to(), a2.to());
    }

    fn mul_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.mul_double_ff(a0.to(), a1.to());
    }

    fn mul_double_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.mul_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn mul_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.mul_float_mf(a0.to(), a1.to());
    }

    fn mul_float_a_f_f(&mut self, a0: Address, a1: FPRegisterID, a2: FPRegisterID) {
        self.mul_float_mff(a0.to(), a1.to(), a2.to());
    }

    fn mul_float_bi_f_f(&mut self, a0: BaseIndex, a1: FPRegisterID, a2: FPRegisterID) {
        self.mul_float_bff(a0.to(), a1.to(), a2.to());
    }

    fn mul_float_f_a_f(&mut self, a0: FPRegisterID, a1: Address, a2: FPRegisterID) {
        self.mul_float_fmf(a0.to(), a1.to(), a2.to());
    }

    fn mul_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.mul_float_ff(a0.to(), a1.to());
    }

    fn mul_float_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.mul_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn neg32_a(&mut self, a0: Address) {
        self.neg32_m(a0.to());
    }

    fn neg32_bi(&mut self, a0: BaseIndex) {
        self.neg32_b(a0.to());
    }

    fn neg32_r(&mut self, a0: RegisterID) {
        self.neg32_r(a0.to());
    }

    fn neg64_a(&mut self, a0: Address) {
        self.neg64_m(a0.to());
    }

    fn neg64_bi(&mut self, a0: BaseIndex) {
        self.neg64_b(a0.to());
    }

    fn neg64_r(&mut self, a0: RegisterID) {
        self.neg64_r(a0.to());
    }

    fn nop(&mut self) {
        self.nop();
    }

    fn not32_a(&mut self, a0: Address) {
        self.not32_m(a0.to());
    }

    fn not32_bi(&mut self, a0: BaseIndex) {
        self.not32_b(a0.to());
    }

    fn not32_r(&mut self, a0: RegisterID) {
        self.not32_r(a0.to());
    }

    fn not64_a(&mut self, a0: Address) {
        self.not64_m(a0.to());
    }

    fn not64_bi(&mut self, a0: BaseIndex) {
        self.not64_b(a0.to());
    }

    fn not64_r(&mut self, a0: RegisterID) {
        self.not64_r(a0.to());
    }

    fn oops(&mut self) {
        self.oops();
    }

    fn or32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.or32_mr(a0.to(), a1.to());
    }

    fn or32_a_r_r(&mut self, a0: Address, a1: RegisterID, a2: RegisterID) {
        self.or32_mrr(a0.to(), a1.to(), a2.to());
    }

    fn or32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.or32_br(a0.to(), a1.to());
    }

    fn or32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.or32_im(a0.to(), a1.to());
    }

    fn or32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.or32_ib(a0.to(), a1.to());
    }

    fn or32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.or32_ir(a0.to(), a1.to());
    }

    fn or32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.or32_rm(a0.to(), a1.to());
    }

    fn or32_r_a_r(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.or32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn or32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.or32_rb(a0.to(), a1.to());
    }

    fn or32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.or32_rr(a0.to(), a1.to());
    }

    fn or32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.or32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn or64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.or64_mr(a0.to(), a1.to());
    }

    fn or64_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.or64_br(a0.to(), a1.to());
    }

    fn or64_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.or64_im(a0.to(), a1.to());
    }

    fn or64_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.or64_ib(a0.to(), a1.to());
    }

    fn or64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.or64_ir(a0.to(), a1.to());
    }

    fn or64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.or64_rm(a0.to(), a1.to());
    }

    fn or64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.or64_rb(a0.to(), a1.to());
    }

    fn or64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.or64_rr(a0.to(), a1.to());
    }

    fn or64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.or64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn or_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.or_double_ff(a0.to(), a1.to());
    }

    fn or_double_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.or_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn or_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.or_float_ff(a0.to(), a1.to());
    }

    fn or_float_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.or_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn ret32(&mut self, a0: RegisterID) {
        self.ret32_r(a0.to());
    }

    fn ret64(&mut self, a0: RegisterID) {
        self.ret64_r(a0.to());
    }

    fn ret_double(&mut self, a0: FPRegisterID) {
        self.ret_double_f(a0.to());
    }

    fn ret_float(&mut self, a0: FPRegisterID) {
        self.ret_float_f(a0.to());
    }

    fn ret_void(&mut self) {
        self.ret_void();
    }

    fn rotate_left32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.rotate_left32_ir(a0.to(), a1.to());
    }

    fn rotate_left32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.rotate_left32_rr(a0.to(), a1.to());
    }

    fn rotate_left64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.rotate_left64_ir(a0.to(), a1.to());
    }

    fn rotate_left64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.rotate_left64_rr(a0.to(), a1.to());
    }

    fn rotate_right32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.rotate_right32_ir(a0.to(), a1.to());
    }

    fn rotate_right32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.rotate_right32_rr(a0.to(), a1.to());
    }

    fn rotate_right64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.rotate_right64_ir(a0.to(), a1.to());
    }

    fn rotate_right64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.rotate_right64_rr(a0.to(), a1.to());
    }

    fn rshift32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.rshift32_ir(a0.to(), a1.to());
    }

    fn rshift32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.rshift32_rr(a0.to(), a1.to());
    }

    fn rshift64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.rshift64_ir(a0.to(), a1.to());
    }

    fn rshift64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.rshift64_rr(a0.to(), a1.to());
    }

    fn sign_extend16_to32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sign_extend16_to32_rr(a0.to(), a1.to());
    }

    fn sign_extend16_to64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sign_extend16_to64_rr(a0.to(), a1.to());
    }

    fn sign_extend32_to64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sign_extend32_to64_rr(a0.to(), a1.to());
    }

    fn sign_extend32_to_ptr(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.sign_extend32_to_ptr_ir(a0.to(), a1.to());
    }

    fn sign_extend8_to32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sign_extend8_to32_rr(a0.to(), a1.to());
    }

    fn sign_extend8_to64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sign_extend8_to64_rr(a0.to(), a1.to());
    }

    fn sqrt_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.sqrt_double_mf(a0.to(), a1.to());
    }

    fn sqrt_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.sqrt_double_ff(a0.to(), a1.to());
    }

    fn sqrt_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.sqrt_float_mf(a0.to(), a1.to());
    }

    fn sqrt_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.sqrt_float_ff(a0.to(), a1.to());
    }

    fn store16_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.store16_im(a0.to(), a1.to());
    }

    fn store16_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.store16_ib(a0.to(), a1.to());
    }

    fn store16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.store16_rm(a0.to(), a1.to());
    }

    fn store16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.store16_rb(a0.to(), a1.to());
    }

    fn store32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.store32_im(a0.to(), a1.to());
    }

    fn store32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.store32_ib(a0.to(), a1.to());
    }

    fn store32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.store32_rm(a0.to(), a1.to());
    }

    fn store32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.store32_rb(a0.to(), a1.to());
    }

    fn store8_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.store8_im(a0.to(), a1.to());
    }

    fn store8_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.store8_ib(a0.to(), a1.to());
    }

    fn store8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.store8_rm(a0.to(), a1.to());
    }

    fn store8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.store8_rb(a0.to(), a1.to());
    }

    fn store_double_f_a(&mut self, a0: FPRegisterID, a1: Address) {
        self.store_double_fm(a0.to(), a1.to());
    }

    fn store_double_f_bi(&mut self, a0: FPRegisterID, a1: BaseIndex) {
        self.store_double_fb(a0.to(), a1.to());
    }

    fn store_fence(&mut self) {
        self.store_fence();
    }

    fn store_float_f_a(&mut self, a0: FPRegisterID, a1: Address) {
        self.store_float_fm(a0.to(), a1.to());
    }

    fn store_float_f_bi(&mut self, a0: FPRegisterID, a1: BaseIndex) {
        self.store_float_fb(a0.to(), a1.to());
    }

    fn store_ptr_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.store_ptr_im(a0.to(), a1.to());
    }

    fn store_ptr_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.store_ptr_ib(a0.to(), a1.to());
    }

    fn store_ptr_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.store_ptr_rm(a0.to(), a1.to());
    }

    fn store_ptr_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.store_ptr_rb(a0.to(), a1.to());
    }

    fn store_vector_f_a(&mut self, a0: FPRegisterID, a1: Address) {
        self.store_vector_fm(a0.to(), a1.to());
    }

    fn store_vector_f_bi(&mut self, a0: FPRegisterID, a1: BaseIndex) {
        self.store_vector_fb(a0.to(), a1.to());
    }

    fn sub32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.sub32_mr(a0.to(), a1.to());
    }

    fn sub32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.sub32_br(a0.to(), a1.to());
    }

    fn sub32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.sub32_im(a0.to(), a1.to());
    }

    fn sub32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.sub32_ib(a0.to(), a1.to());
    }

    fn sub32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.sub32_ir(a0.to(), a1.to());
    }

    fn sub32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.sub32_rm(a0.to(), a1.to());
    }

    fn sub32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.sub32_rb(a0.to(), a1.to());
    }

    fn sub32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sub32_rr(a0.to(), a1.to());
    }

    fn sub64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.sub64_mr(a0.to(), a1.to());
    }

    fn sub64_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.sub64_br(a0.to(), a1.to());
    }

    fn sub64_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.sub64_im(a0.to(), a1.to());
    }

    fn sub64_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.sub64_ib(a0.to(), a1.to());
    }

    fn sub64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.sub64_ir(a0.to(), a1.to());
    }

    fn sub64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.sub64_rm(a0.to(), a1.to());
    }

    fn sub64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.sub64_rb(a0.to(), a1.to());
    }

    fn sub64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.sub64_rr(a0.to(), a1.to());
    }

    fn sub_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.sub_double_mf(a0.to(), a1.to());
    }

    fn sub_double_f_a_f(&mut self, a0: FPRegisterID, a1: Address, a2: FPRegisterID) {
        self.sub_double_fmf(a0.to(), a1.to(), a2.to());
    }

    fn sub_double_f_bi_f(&mut self, a0: FPRegisterID, a1: BaseIndex, a2: FPRegisterID) {
        self.sub_double_fbf(a0.to(), a1.to(), a2.to());
    }

    fn sub_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.sub_double_ff(a0.to(), a1.to());
    }

    fn sub_double_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.sub_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn sub_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.sub_float_mf(a0.to(), a1.to());
    }

    fn sub_float_f_a_f(&mut self, a0: FPRegisterID, a1: Address, a2: FPRegisterID) {
        self.sub_float_fmf(a0.to(), a1.to(), a2.to());
    }

    fn sub_float_f_bi_f(&mut self, a0: FPRegisterID, a1: BaseIndex, a2: FPRegisterID) {
        self.sub_float_fbf(a0.to(), a1.to(), a2.to());
    }

    fn sub_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.sub_float_ff(a0.to(), a1.to());
    }

    fn sub_float_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.sub_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn swap32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.swap32_rm(a0.to(), a1.to());
    }

    fn swap32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.swap32_rr(a0.to(), a1.to());
    }

    fn swap64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.swap64_rm(a0.to(), a1.to());
    }

    fn swap64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.swap64_rr(a0.to(), a1.to());
    }

    fn test32_res_a_i32_r(&mut self, a0: ResultCondition, a1: Address, a2: TrustedImm32, a3: RegisterID) {
        self.test32_mir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn test32_res_r_i32_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.test32_rir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn test32_res_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.test32_rrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn test64_res_a_r_r(&mut self, a0: ResultCondition, a1: Address, a2: RegisterID, a3: RegisterID) {
        self.test64_mrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn test64_res_r_i32_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: TrustedImm32, a3: RegisterID) {
        self.test64_rir(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn test64_res_r_r_r(&mut self, a0: ResultCondition, a1: RegisterID, a2: RegisterID, a3: RegisterID) {
        self.test64_rrr(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn test_on_flags32_r_i32(&mut self, a0: RegisterID, a1: TrustedImm32) {
        self.test_on_flags32_ri(a0.to(), a1.to());
    }

    fn test_on_flags32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.test_on_flags32_rr(a0.to(), a1.to());
    }

    fn test_on_flags64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.test_on_flags64_mr(a0.to(), a1.to());
    }

    fn test_on_flags64_r_i32(&mut self, a0: RegisterID, a1: TrustedImm32) {
        self.test_on_flags64_ri(a0.to(), a1.to());
    }

    fn test_on_flags64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.test_on_flags64_rr(a0.to(), a1.to());
    }

    fn trunc_double_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.trunc_double_mf(a0.to(), a1.to());
    }

    fn trunc_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.trunc_double_ff(a0.to(), a1.to());
    }

    fn trunc_float_a_f(&mut self, a0: Address, a1: FPRegisterID) {
        self.trunc_float_mf(a0.to(), a1.to());
    }

    fn trunc_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.trunc_float_ff(a0.to(), a1.to());
    }

    fn urshift32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.urshift32_ir(a0.to(), a1.to());
    }

    fn urshift32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.urshift32_rr(a0.to(), a1.to());
    }

    fn urshift64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.urshift64_ir(a0.to(), a1.to());
    }

    fn urshift64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.urshift64_rr(a0.to(), a1.to());
    }

    fn vector_abs(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_abs_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_abs_int64(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_abs_int64_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_add(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_add_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_add_sat(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_add_sat_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_all_true(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: RegisterID, a3: FPRegisterID) {
        self.vector_all_true_frf(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_and(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_and_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_andnot(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_andnot_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_any_true(&mut self, a0: FPRegisterID, a1: RegisterID) {
        self.vector_any_true_fr(a0.to(), a1.to());
    }

    fn vector_avg_round(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_avg_round_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_bitmask(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: RegisterID, a3: FPRegisterID) {
        self.vector_bitmask_frf(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_bitwise_select(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_bitwise_select_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_ceil(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_ceil_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_convert(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_convert_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_convert_low_signed_int32(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.vector_convert_low_signed_int32_ff(a0.to(), a1.to());
    }

    fn vector_convert_low_unsigned_int32(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: RegisterID, a3: FPRegisterID) {
        self.vector_convert_low_unsigned_int32_ffrf(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_convert_unsigned(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_convert_unsigned_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_demote(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_demote_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_div(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_div_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_dot_product(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dot_product_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_float32(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::F32x4, a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_float64(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::F64x2, a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_int16(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::I16x8, a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_int32(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::I32x4, a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_int64(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::I64x2, a0.to(), a1.to(), a2.to());
    }

    fn vector_dup_element_int8(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_dup_element_iff(asm::simd::SIMDLane::I8x16, a0.to(), a1.to(), a2.to());
    }

    fn vector_extadd_pairwise(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: FPRegisterID) {
        self.vector_extadd_pairwise_ffrf(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_extadd_pairwise_unsigned_int16(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_extadd_pairwise_unsigned_int16_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_extend_high(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_extend_high_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_extend_low(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_extend_low_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_float32(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_extract_lane_iff(asm::simd::SIMDLane::F32x4, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_float64(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_extract_lane_iff(asm::simd::SIMDLane::F64x2, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_int32(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_ifr(asm::simd::SIMDLane::I32x4, asm::simd::SIMDSignMode::None, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_int64(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_ifr(asm::simd::SIMDLane::I64x2, asm::simd::SIMDSignMode::None, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_signed_int16(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_ifr(asm::simd::SIMDLane::I16x8, asm::simd::SIMDSignMode::Signed, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_signed_int8(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_ifr(asm::simd::SIMDLane::I8x16, asm::simd::SIMDSignMode::Signed, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_unsigned_int16(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_ifr(asm::simd::SIMDLane::I16x8, asm::simd::SIMDSignMode::Unsigned, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_lane_unsigned_int8(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: RegisterID) {
        self.vector_extract_lane_ifr(asm::simd::SIMDLane::I8x16, asm::simd::SIMDSignMode::Unsigned, a0.to(), a1.to(), a2.to());
    }

    fn vector_extract_pair(&mut self, a0: SimdInfo, a1: TrustedImm32, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_extract_pair_ifff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_floor(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_floor_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_fused_mul_add(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.vector_fused_mul_add_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn vector_fused_neg_mul_add(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.vector_fused_neg_mul_add_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn vector_load16_lane(&mut self, a0: Address, a1: TrustedImm32, a2: FPRegisterID) {
        self.vector_load16_lane_mif(a0.to(), a1.to(), a2.to());
    }

    fn vector_load16_splat(&mut self, a0: Address, a1: FPRegisterID) {
        self.vector_load16_splat_mf(a0.to(), a1.to());
    }

    fn vector_load32_lane(&mut self, a0: Address, a1: TrustedImm32, a2: FPRegisterID) {
        self.vector_load32_lane_mif(a0.to(), a1.to(), a2.to());
    }

    fn vector_load32_splat(&mut self, a0: Address, a1: FPRegisterID) {
        self.vector_load32_splat_mf(a0.to(), a1.to());
    }

    fn vector_load64_lane(&mut self, a0: Address, a1: TrustedImm32, a2: FPRegisterID) {
        self.vector_load64_lane_mif(a0.to(), a1.to(), a2.to());
    }

    fn vector_load64_splat(&mut self, a0: Address, a1: FPRegisterID) {
        self.vector_load64_splat_mf(a0.to(), a1.to());
    }

    fn vector_load8_lane(&mut self, a0: Address, a1: TrustedImm32, a2: FPRegisterID) {
        self.vector_load8_lane_mif(a0.to(), a1.to(), a2.to());
    }

    fn vector_load8_splat(&mut self, a0: Address, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_load8_splat_mff(a0.to(), a1.to(), a2.to());
    }

    fn vector_max(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_max_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_min(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_min_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_mul(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_mul_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_mul_high(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_mul_high_ffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_mul_low(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_mul_low_ffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_mul_sat(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: FPRegisterID) {
        self.vector_mul_sat_fffrf(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_narrow(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_narrow_ffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_nearest(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_nearest_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_or(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_or_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_pmax(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_pmax_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_pmin(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_pmin_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_promote(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_promote_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_relaxed_dot_i8x16_i7x16(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_relaxed_dot_i8x16_i7x16_ffff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_relaxed_dot_i8x16_i7x16_add(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.vector_relaxed_dot_i8x16_i7x16_add_ffffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn vector_relaxed_max(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_relaxed_max_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_relaxed_min(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_relaxed_min_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_relaxed_q15_mulr(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_relaxed_q15_mulr_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_relaxed_trunc_unsigned_float32(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_relaxed_trunc_unsigned_float32_ffrff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_replace_lane_float32(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_iff(asm::simd::SIMDLane::F32x4, a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_float64(&mut self, a0: TrustedImm32, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_iff(asm::simd::SIMDLane::F64x2, a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_int16(&mut self, a0: TrustedImm32, a1: RegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_irf(asm::simd::SIMDLane::I16x8, a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_int32(&mut self, a0: TrustedImm32, a1: RegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_irf(asm::simd::SIMDLane::I32x4, a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_int64(&mut self, a0: TrustedImm32, a1: RegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_irf(asm::simd::SIMDLane::I64x2, a0.to(), a1.to(), a2.to());
    }

    fn vector_replace_lane_int8(&mut self, a0: TrustedImm32, a1: RegisterID, a2: FPRegisterID) {
        self.vector_replace_lane_irf(asm::simd::SIMDLane::I8x16, a0.to(), a1.to(), a2.to());
    }

    fn vector_reverse(&mut self, a0: SimdInfo, a1: TrustedImm32, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_reverse_iff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_splat_float32(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.vector_splat_float32_ff(a0.to(), a1.to());
    }

    fn vector_splat_float64(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.vector_splat_float64_ff(a0.to(), a1.to());
    }

    fn vector_splat_int16(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.vector_splat_int16_rf(a0.to(), a1.to());
    }

    fn vector_splat_int32(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.vector_splat_int32_rf(a0.to(), a1.to());
    }

    fn vector_splat_int64(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.vector_splat_int64_rf(a0.to(), a1.to());
    }

    fn vector_splat_int8(&mut self, a0: RegisterID, a1: FPRegisterID) {
        self.vector_splat_int8_rf(a0.to(), a1.to());
    }

    fn vector_sqrt(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_sqrt_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_sshr(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_sshr_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_sshr8_f_f_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_sshr8_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_sshr8_simd_f_i32_f(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: TrustedImm32, a3: FPRegisterID) {
        self.vector_sshr8_fif(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_store16_lane(&mut self, a0: FPRegisterID, a1: Address, a2: TrustedImm32) {
        self.vector_store16_lane_fmi(a0.to(), a1.to(), a2.to());
    }

    fn vector_store32_lane(&mut self, a0: FPRegisterID, a1: Address, a2: TrustedImm32) {
        self.vector_store32_lane_fmi(a0.to(), a1.to(), a2.to());
    }

    fn vector_store64_lane(&mut self, a0: FPRegisterID, a1: Address, a2: TrustedImm32) {
        self.vector_store64_lane_fmi(a0.to(), a1.to(), a2.to());
    }

    fn vector_store8_lane(&mut self, a0: FPRegisterID, a1: Address, a2: TrustedImm32) {
        self.vector_store8_lane_fmi(a0.to(), a1.to(), a2.to());
    }

    fn vector_sub(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_sub_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_sub_sat(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_sub_sat_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_swizzle(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_swizzle_fff(a0.to(), a1.to(), a2.to());
    }

    fn vector_trunc(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID) {
        self.vector_trunc_ff(a0.to(), a1.to(), a2.to());
    }

    fn vector_trunc_sat(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: RegisterID, a4: FPRegisterID, a5: FPRegisterID) {
        self.vector_trunc_sat_ffrff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to(), a5.to());
    }

    fn vector_trunc_sat_signed_float64(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: RegisterID, a3: FPRegisterID) {
        self.vector_trunc_sat_signed_float64_ffrf(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_trunc_sat_unsigned_float32(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: RegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_trunc_sat_unsigned_float32_ffrff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_trunc_sat_unsigned_float64(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: RegisterID, a3: FPRegisterID) {
        self.vector_trunc_sat_unsigned_float64_ffrf(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_unzip_even(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_unzip_even_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_unzip_odd(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_unzip_odd_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_ushl(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_ushl_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_ushl8(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_ushl8_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_ushr(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_ushr_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_ushr8_f_f_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID, a4: FPRegisterID) {
        self.vector_ushr8_fffff(a0.to(), a1.to(), a2.to(), a3.to(), a4.to());
    }

    fn vector_ushr8_simd_f_i32_f(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: TrustedImm32, a3: FPRegisterID) {
        self.vector_ushr8_fif(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_xor(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_xor_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_zip_higher(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_zip_higher_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn vector_zip_lower(&mut self, a0: SimdInfo, a1: FPRegisterID, a2: FPRegisterID, a3: FPRegisterID) {
        self.vector_zip_lower_fff(a0.to(), a1.to(), a2.to(), a3.to());
    }

    fn x86_convert_to_double_word32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.x86_convert_to_double_word32_rr(a0.to(), a1.to());
    }

    fn x86_convert_to_quad_word64(&mut self, a0: RegisterID, a1: RegisterID) {
        self.x86_convert_to_quad_word64_rr(a0.to(), a1.to());
    }

    fn x86_div32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.x86_div32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn x86_div64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.x86_div64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn x86_lea32(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.x86_lea32_br(a0.to(), a1.to());
    }

    fn x86_lea64(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.x86_lea64_br(a0.to(), a1.to());
    }

    fn x86_mul_high32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.x86_mul_high32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn x86_mul_high64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.x86_mul_high64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn x86_u_div32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.x86_u_div32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn x86_u_div64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.x86_u_div64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn x86_u_mul_high32(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.x86_u_mul_high32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn x86_u_mul_high64(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.x86_u_mul_high64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn xchg16_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.xchg16_rm(a0.to(), a1.to());
    }

    fn xchg16_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.xchg16_rb(a0.to(), a1.to());
    }

    fn xchg32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.xchg32_rm(a0.to(), a1.to());
    }

    fn xchg32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.xchg32_rb(a0.to(), a1.to());
    }

    fn xchg64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.xchg64_rm(a0.to(), a1.to());
    }

    fn xchg64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.xchg64_rb(a0.to(), a1.to());
    }

    fn xchg8_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.xchg8_rm(a0.to(), a1.to());
    }

    fn xchg8_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.xchg8_rb(a0.to(), a1.to());
    }

    fn xor32_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.xor32_mr(a0.to(), a1.to());
    }

    fn xor32_a_r_r(&mut self, a0: Address, a1: RegisterID, a2: RegisterID) {
        self.xor32_mrr(a0.to(), a1.to(), a2.to());
    }

    fn xor32_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.xor32_br(a0.to(), a1.to());
    }

    fn xor32_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.xor32_im(a0.to(), a1.to());
    }

    fn xor32_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.xor32_ib(a0.to(), a1.to());
    }

    fn xor32_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.xor32_ir(a0.to(), a1.to());
    }

    fn xor32_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.xor32_rm(a0.to(), a1.to());
    }

    fn xor32_r_a_r(&mut self, a0: RegisterID, a1: Address, a2: RegisterID) {
        self.xor32_rmr(a0.to(), a1.to(), a2.to());
    }

    fn xor32_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.xor32_rb(a0.to(), a1.to());
    }

    fn xor32_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.xor32_rr(a0.to(), a1.to());
    }

    fn xor32_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.xor32_rrr(a0.to(), a1.to(), a2.to());
    }

    fn xor64_a_r(&mut self, a0: Address, a1: RegisterID) {
        self.xor64_mr(a0.to(), a1.to());
    }

    fn xor64_bi_r(&mut self, a0: BaseIndex, a1: RegisterID) {
        self.xor64_br(a0.to(), a1.to());
    }

    fn xor64_i32_a(&mut self, a0: TrustedImm32, a1: Address) {
        self.xor64_im(a0.to(), a1.to());
    }

    fn xor64_i32_bi(&mut self, a0: TrustedImm32, a1: BaseIndex) {
        self.xor64_ib(a0.to(), a1.to());
    }

    fn xor64_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.xor64_ir(a0.to(), a1.to());
    }

    fn xor64_r_a(&mut self, a0: RegisterID, a1: Address) {
        self.xor64_rm(a0.to(), a1.to());
    }

    fn xor64_r_bi(&mut self, a0: RegisterID, a1: BaseIndex) {
        self.xor64_rb(a0.to(), a1.to());
    }

    fn xor64_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.xor64_rr(a0.to(), a1.to());
    }

    fn xor64_r_r_r(&mut self, a0: RegisterID, a1: RegisterID, a2: RegisterID) {
        self.xor64_rrr(a0.to(), a1.to(), a2.to());
    }

    fn xor_double_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.xor_double_ff(a0.to(), a1.to());
    }

    fn xor_double_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.xor_double_fff(a0.to(), a1.to(), a2.to());
    }

    fn xor_float_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID) {
        self.xor_float_ff(a0.to(), a1.to());
    }

    fn xor_float_f_f_f(&mut self, a0: FPRegisterID, a1: FPRegisterID, a2: FPRegisterID) {
        self.xor_float_fff(a0.to(), a1.to(), a2.to());
    }

    fn zero_extend16_to32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.zero_extend16_to32_rr(a0.to(), a1.to());
    }

    fn zero_extend32_to_word_i32_r(&mut self, a0: TrustedImm32, a1: RegisterID) {
        self.zero_extend32_to_word_ir(a0.to(), a1.to());
    }

    fn zero_extend32_to_word_r_r(&mut self, a0: RegisterID, a1: RegisterID) {
        self.zero_extend32_to_word_rr(a0.to(), a1.to());
    }

    fn zero_extend8_to32(&mut self, a0: RegisterID, a1: RegisterID) {
        self.zero_extend8_to32_rr(a0.to(), a1.to());
    }
    }
}
