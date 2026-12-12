// Ported from JavaScriptCore b3/B3RangeReductions.cpp, B3RangeReductions.h, BSD-2-Clause, Copyright Oven, Inc.

use crate::int_range::{evaluate_comparison, is_integer_comparison, range_for_value, IntRange};
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::value::{TriState, ValueId};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RangeReductionKind {
    #[default]
    None,
    Constant,
    Value,
    ZeroExtension,
    Comparison,
    ComparisonWithConstant,
}

#[derive(Clone, Copy, Debug)]
pub struct RangeReduction {
    pub kind: RangeReductionKind,
    pub constant: i64,
    pub value: Option<ValueId>,
    pub right: Option<ValueId>,
    pub opcode: Opcode,
}

impl Default for RangeReduction {
    fn default() -> RangeReduction {
        RangeReduction { kind: RangeReductionKind::None, constant: 0, value: None, right: None, opcode: Oops }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExtensionKind {
    Sign,
    Zero,
    Either,
}

fn reduce_to_constant(constant: i64) -> RangeReduction {
    RangeReduction { kind: RangeReductionKind::Constant, constant, ..RangeReduction::default() }
}

fn reduce_to_value(value: ValueId) -> RangeReduction {
    RangeReduction { kind: RangeReductionKind::Value, value: Some(value), ..RangeReduction::default() }
}

fn extension_kind_of_value(proc: &Procedure, value: ValueId) -> Option<ExtensionKind> {
    let opcode = proc.opcode(value);
    if opcode != SExt32 && opcode != ZExt32 {
        return None;
    }
    if range_for_value(proc, proc.child(value, 0)).min() >= 0 {
        return Some(ExtensionKind::Either);
    }
    Some(if opcode == SExt32 { ExtensionKind::Sign } else { ExtensionKind::Zero })
}

fn extension_kind_of_constant(constant: i64) -> Option<ExtensionKind> {
    let is_sign_extended = constant == constant as i32 as i64;
    let is_zero_extended = constant == constant as u32 as i64;
    match (is_sign_extended, is_zero_extended) {
        (true, true) => Some(ExtensionKind::Either),
        (true, false) => Some(ExtensionKind::Sign),
        (false, true) => Some(ExtensionKind::Zero),
        (false, false) => None,
    }
}

fn unsigned_comparison(opcode: Opcode) -> Opcode {
    match opcode {
        LessThan => Below,
        GreaterThan => Above,
        LessEqual => BelowEqual,
        GreaterEqual => AboveEqual,
        other => other,
    }
}

fn compare_before_extension(proc: &Procedure, comparison: ValueId) -> RangeReduction {
    let left = extension_kind_of_value(proc, proc.child(comparison, 0));
    let right_operand = proc.child(comparison, 1);
    let right = if proc.value(right_operand).has_int64() {
        extension_kind_of_constant(proc.value(right_operand).as_int64())
    } else {
        extension_kind_of_value(proc, right_operand)
    };
    let (Some(left), Some(right)) = (left, right) else {
        return RangeReduction::default();
    };
    let kind = if left == ExtensionKind::Either { right } else { left };
    if right != ExtensionKind::Either && right != kind {
        return RangeReduction::default();
    }
    let opcode = if kind == ExtensionKind::Zero { unsigned_comparison(proc.opcode(comparison)) } else { proc.opcode(comparison) };
    let narrow_left = proc.child(proc.child(comparison, 0), 0);
    if proc.value(right_operand).has_int64() {
        return RangeReduction {
            kind: RangeReductionKind::ComparisonWithConstant,
            constant: proc.value(right_operand).as_int64() as i32 as i64,
            value: Some(narrow_left),
            right: None,
            opcode,
        };
    }
    RangeReduction { kind: RangeReductionKind::Comparison, constant: 0, value: Some(narrow_left), right: Some(proc.child(right_operand, 0)), opcode }
}

fn truncated_int64(proc: &Procedure, extension: ValueId) -> Option<ValueId> {
    let truncation = proc.child(extension, 0);
    if proc.opcode(truncation) != Trunc || proc.ty(proc.child(truncation, 0)) != Type::Int64 {
        return None;
    }
    Some(proc.child(truncation, 0))
}

fn is_low_bit_mask(mask: i64) -> bool {
    mask > 0 && (mask as u64 & (mask as u64).wrapping_add(1)) == 0
}

pub fn find_range_reduction(proc: &Procedure, value: ValueId) -> RangeReduction {
    if is_integer_comparison(proc.opcode(value)) {
        return match evaluate_comparison(proc, value) {
            TriState::True => reduce_to_constant(1),
            TriState::False => reduce_to_constant(0),
            TriState::Indeterminate => compare_before_extension(proc, value),
        };
    }
    match proc.opcode(value) {
        SExt32 => {
            if let Some(wide) = truncated_int64(proc, value) {
                if range_for_value(proc, wide).is_subset_of(&IntRange::top(Type::Int32)) {
                    return reduce_to_value(wide);
                }
            }
            if range_for_value(proc, proc.child(value, 0)).min() >= 0 {
                return RangeReduction { kind: RangeReductionKind::ZeroExtension, value: Some(proc.child(value, 0)), ..RangeReduction::default() };
            }
            RangeReduction::default()
        }
        ZExt32 => {
            if let Some(wide) = truncated_int64(proc, value) {
                if range_for_value(proc, wide).is_subset_of(&IntRange::new(0, u32::MAX as i64)) {
                    return reduce_to_value(wide);
                }
            }
            RangeReduction::default()
        }
        BitAnd => {
            let mask = proc.child(value, 1);
            if proc.value(mask).has_int()
                && is_low_bit_mask(proc.value(mask).as_int())
                && range_for_value(proc, proc.child(value, 0)).is_subset_of(&IntRange::new(0, proc.value(mask).as_int()))
            {
                return reduce_to_value(proc.child(value, 0));
            }
            RangeReduction::default()
        }
        _ => RangeReduction::default(),
    }
}
