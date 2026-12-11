// Ported from JavaScriptCore b3/B3IntRange.h, B3IntRange.cpp, B3ComputeDivisionMagic.h, BSD-2-Clause and NCSA, Copyright Apple Inc., the V8 project authors and University of Illinois at Urbana-Champaign

use crate::types::Type;
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IntRange {
    min: i64,
    max: i64,
}

#[derive(Clone, Copy)]
enum Bits {
    B32,
    B64,
}

fn bits_of(ty: Type) -> Option<Bits> {
    match ty {
        Type::Int32 => Some(Bits::B32),
        Type::Int64 => Some(Bits::B64),
        _ => None,
    }
}

fn sum_overflows(bits: Bits, a: i64, b: i64) -> bool {
    match bits {
        Bits::B32 => (a as i32).checked_add(b as i32).is_none(),
        Bits::B64 => a.checked_add(b).is_none(),
    }
}
fn difference_overflows(bits: Bits, a: i64, b: i64) -> bool {
    match bits {
        Bits::B32 => (a as i32).checked_sub(b as i32).is_none(),
        Bits::B64 => a.checked_sub(b).is_none(),
    }
}
fn product_overflows(bits: Bits, a: i64, b: i64) -> bool {
    match bits {
        Bits::B32 => (a as i32).checked_mul(b as i32).is_none(),
        Bits::B64 => a.checked_mul(b).is_none(),
    }
}

impl IntRange {
    pub fn new(min: i64, max: i64) -> IntRange {
        debug_assert!(min <= max);
        IntRange { min, max }
    }
    pub fn top(ty: Type) -> IntRange {
        match ty {
            Type::Int32 => IntRange::new(i32::MIN as i64, i32::MAX as i64),
            _ => IntRange::new(i64::MIN, i64::MAX),
        }
    }
    pub fn min(&self) -> i64 {
        self.min
    }
    pub fn max(&self) -> i64 {
        self.max
    }
    pub fn range_for_mask(mask: i64, ty: Type) -> IntRange {
        match ty {
            Type::Int32 => {
                let mask = mask as i32;
                if mask == -1 {
                    return IntRange::top(Type::Int32);
                }
                if mask < 0 {
                    return IntRange::new((i32::MIN & mask) as i64, (mask & i32::MAX) as i64);
                }
                IntRange::new(0, mask as i64)
            }
            _ => {
                if mask == -1 {
                    return IntRange::top(Type::Int64);
                }
                if mask < 0 {
                    return IntRange::new(i64::MIN & mask, mask & i64::MAX);
                }
                IntRange::new(0, mask)
            }
        }
    }
    pub fn range_for_zshr(shift_amount: i32, ty: Type) -> IntRange {
        match ty {
            Type::Int32 => IntRange::range_for_mask((u32::MAX >> (shift_amount as u32 & 31)) as i32 as i64, ty),
            _ => IntRange::range_for_mask((u64::MAX >> (shift_amount as u32 & 63)) as i64, ty),
        }
    }
    pub fn could_overflow_add(&self, other: &IntRange, ty: Type) -> bool {
        let bits = match bits_of(ty) {
            Some(b) => b,
            None => return true,
        };
        sum_overflows(bits, self.min, other.min)
            || sum_overflows(bits, self.min, other.max)
            || sum_overflows(bits, self.max, other.min)
            || sum_overflows(bits, self.max, other.max)
    }
    pub fn could_overflow_sub(&self, other: &IntRange, ty: Type) -> bool {
        let bits = match bits_of(ty) {
            Some(b) => b,
            None => return true,
        };
        difference_overflows(bits, self.min, other.min)
            || difference_overflows(bits, self.min, other.max)
            || difference_overflows(bits, self.max, other.min)
            || difference_overflows(bits, self.max, other.max)
    }
    pub fn could_overflow_mul(&self, other: &IntRange, ty: Type) -> bool {
        let bits = match bits_of(ty) {
            Some(b) => b,
            None => return true,
        };
        product_overflows(bits, self.min, other.min)
            || product_overflows(bits, self.min, other.max)
            || product_overflows(bits, self.max, other.min)
            || product_overflows(bits, self.max, other.max)
    }
    pub fn shl(&self, shift_amount: i32, ty: Type) -> IntRange {
        match ty {
            Type::Int32 => {
                let s = (shift_amount & 31) as u32;
                let new_min = (self.min as i32).wrapping_shl(s);
                let new_max = (self.max as i32).wrapping_shl(s);
                if (new_min >> s) != self.min as i32 || (new_max >> s) != self.max as i32 {
                    return IntRange::top(ty);
                }
                IntRange::new(new_min as i64, new_max as i64)
            }
            _ => {
                let s = (shift_amount & 63) as u32;
                let new_min = self.min.wrapping_shl(s);
                let new_max = self.max.wrapping_shl(s);
                if (new_min >> s) != self.min || (new_max >> s) != self.max {
                    return IntRange::top(ty);
                }
                IntRange::new(new_min, new_max)
            }
        }
    }
    pub fn sshr(&self, shift_amount: i32, ty: Type) -> IntRange {
        match ty {
            Type::Int32 => {
                let s = (shift_amount & 31) as u32;
                IntRange::new(((self.min as i32) >> s) as i64, ((self.max as i32) >> s) as i64)
            }
            _ => {
                let s = (shift_amount & 63) as u32;
                IntRange::new(self.min >> s, self.max >> s)
            }
        }
    }
    pub fn zshr(&self, shift_amount: i32, ty: Type) -> IntRange {
        let mask = if ty == Type::Int32 { 31 } else { 63 };
        let s = (shift_amount & mask) as u32;
        if s == 0 {
            return *self;
        }
        if self.min < 0 {
            return IntRange::range_for_zshr(s as i32, ty);
        }
        match ty {
            Type::Int32 => IntRange::new(((self.min as u32) >> s) as i64, ((self.max as u32) >> s) as i64),
            _ => IntRange::new(((self.min as u64) >> s) as i64, ((self.max as u64) >> s) as i64),
        }
    }
    pub fn add(&self, other: &IntRange, ty: Type) -> IntRange {
        if self.could_overflow_add(other, ty) {
            return IntRange::top(ty);
        }
        IntRange::new(self.min + other.min, self.max + other.max)
    }
    pub fn sub(&self, other: &IntRange, ty: Type) -> IntRange {
        if self.could_overflow_sub(other, ty) {
            return IntRange::top(ty);
        }
        IntRange::new(self.min - other.max, self.max - other.min)
    }
    pub fn mul(&self, other: &IntRange, ty: Type) -> IntRange {
        if self.could_overflow_mul(other, ty) {
            return IntRange::top(ty);
        }
        let products = [self.min * other.min, self.min * other.max, self.max * other.min, self.max * other.max];
        IntRange::new(*products.iter().min().unwrap(), *products.iter().max().unwrap())
    }
    pub fn sext(&self, bits: u32) -> IntRange {
        let (lo, hi) = match bits {
            8 => (i8::MIN as i64, i8::MAX as i64),
            16 => (i16::MIN as i64, i16::MAX as i64),
            _ => (i32::MIN as i64, i32::MAX as i64),
        };
        if self.min >= lo && self.max <= hi {
            return *self;
        }
        IntRange::new(lo, hi)
    }
    pub fn zext32(&self) -> IntRange {
        if self.min >= 0 && self.max <= u32::MAX as i64 {
            return *self;
        }
        IntRange::new(0, u32::MAX as i64)
    }
    pub fn overlaps(&self, other: &IntRange) -> bool {
        self.min <= other.max && other.min <= self.max
    }
    pub fn intersect_with(&self, other: &IntRange) -> IntRange {
        IntRange::new(self.min.max(other.min), self.max.min(other.max))
    }
    pub fn is_constant(&self) -> bool {
        self.min == self.max
    }
}

impl fmt::Display for IntRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{},{}]", self.min, self.max)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DivisionMagic {
    pub magic_multiplier: i64,
    pub shift: u32,
}

pub fn compute_division_magic_i32(divisor: i32) -> DivisionMagic {
    let (m, s) = compute_magic(divisor as i64 as i128, 32);
    DivisionMagic { magic_multiplier: m as i32 as i64, shift: s }
}

pub fn compute_division_magic_i64(divisor: i64) -> DivisionMagic {
    let (m, s) = compute_magic(divisor as i128, 64);
    DivisionMagic { magic_multiplier: m as i64, shift: s }
}

fn compute_magic(divisor: i128, bits: u32) -> (i128, u32) {
    let modulus: u128 = 1u128 << bits;
    let mask = modulus - 1;
    let d = (divisor as u128) & mask;
    let signed_min: u128 = 1u128 << (bits - 1);
    let ad: u128 = (divisor.unsigned_abs()) & mask;
    let t = signed_min + (d >> (bits - 1));
    let anc = t - 1 - t % ad;
    let mut p = bits - 1;
    let mut q1 = signed_min / anc;
    let mut r1 = signed_min - q1 * anc;
    let mut q2 = signed_min / ad;
    let mut r2 = signed_min - q2 * ad;
    loop {
        p += 1;
        q1 = (2 * q1) & mask;
        r1 = (2 * r1) & mask;
        if r1 >= anc {
            q1 = (q1 + 1) & mask;
            r1 = (r1.wrapping_sub(anc)) & mask;
        }
        q2 = (2 * q2) & mask;
        r2 = (2 * r2) & mask;
        if r2 >= ad {
            q2 = (q2 + 1) & mask;
            r2 = (r2.wrapping_sub(ad)) & mask;
        }
        let delta = ad - r2;
        if !(q1 < delta || (q1 == delta && r1 == 0)) {
            break;
        }
    }
    let mut magic = (q2 + 1) & mask;
    if divisor < 0 {
        magic = (modulus - magic) & mask;
    }
    let signed = if magic >= signed_min { magic as i128 - modulus as i128 } else { magic as i128 };
    (signed, p - bits)
}
