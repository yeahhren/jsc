use num_bigint::{BigInt, Sign};
use num_integer::Integer;
use num_traits::{One, Signed, ToPrimitive, Zero};
use std::cmp::Ordering;

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct BigRef(u64);

impl BigRef {
    pub fn new(b: BigInt) -> BigRef {
        let p = crate::gc::leaf::alloc(crate::gc::handle::K_BIG, b);
        BigRef(p as u64 | (crate::value::T_BIG << crate::value::TAG_SHIFT))
    }

    #[inline(always)]
    pub fn word(&self) -> u64 {
        self.0
    }

    #[inline(always)]
    pub unsafe fn from_word(w: u64) -> BigRef {
        BigRef(w)
    }
}

impl std::ops::Deref for BigRef {
    type Target = BigInt;

    #[inline(always)]
    fn deref(&self) -> &BigInt {
        unsafe { &*(((self.0 & crate::value::PTR_MASK) + crate::value::BIG_OFF) as *const BigInt) }
    }
}

impl std::fmt::Display for BigRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&**self, f)
    }
}

pub(crate) unsafe fn finalize_cell(p: usize) {
    crate::gc::leaf::finalize::<BigInt>(p);
}

pub fn parse_digits(text: &str, radix: u32) -> Option<BigInt> {
    if text.is_empty() {
        return None;
    }
    BigInt::parse_bytes(text.as_bytes(), radix)
}

pub fn parse_literal(text: &str) -> Option<BigInt> {
    let t = text.replace('_', "");
    let lower = t.to_ascii_lowercase();
    if let Some(r) = lower.strip_prefix("0x") {
        return parse_digits(r, 16);
    }
    if let Some(r) = lower.strip_prefix("0o") {
        return parse_digits(r, 8);
    }
    if let Some(r) = lower.strip_prefix("0b") {
        return parse_digits(r, 2);
    }
    parse_digits(&t, 10)
}

pub fn string_to_bigint(units: &[u16]) -> Option<BigInt> {
    let trimmed = crate::convert::trim_units(units, true, true);
    let text = String::from_utf16(trimmed).ok()?;
    if text.is_empty() {
        return Some(BigInt::zero());
    }
    let lower = text.to_ascii_lowercase();
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return parse_digits(rest, radix).filter(|_| rest.bytes().all(|b| b.is_ascii_alphanumeric()));
        }
    }
    let (neg, digits) = match text.as_bytes()[0] {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text.as_str()),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let v = parse_digits(digits, 10)?;
    Some(if neg { -v } else { v })
}

pub fn to_string_radix(b: &BigInt, radix: u32) -> String {
    b.to_str_radix(radix)
}

pub fn from_f64(n: f64) -> Option<BigInt> {
    if !n.is_finite() || n.fract() != 0.0 {
        return None;
    }
    num_traits::FromPrimitive::from_f64(n)
}

pub fn to_f64(b: &BigInt) -> f64 {
    b.to_f64().unwrap_or(if b.is_negative() { f64::NEG_INFINITY } else { f64::INFINITY })
}

pub const MAX_BITS: u64 = 1 << 30;

pub fn as_uint_n(bits: u64, b: &BigInt) -> BigInt {
    if bits == 0 {
        return BigInt::zero();
    }
    if !b.is_negative() && b.bits() <= bits {
        return b.clone();
    }
    let modulus = BigInt::one() << bits;
    b.mod_floor(&modulus)
}

pub fn as_int_n(bits: u64, b: &BigInt) -> BigInt {
    if bits == 0 {
        return BigInt::zero();
    }
    if b.bits() < bits {
        return b.clone();
    }
    let m = as_uint_n(bits, b);
    let half = BigInt::one() << (bits - 1);
    if m >= half {
        m - (BigInt::one() << bits)
    } else {
        m
    }
}

pub fn compare_f64(b: &BigInt, n: f64) -> Option<Ordering> {
    if n.is_nan() {
        return None;
    }
    if n == f64::INFINITY {
        return Some(Ordering::Less);
    }
    if n == f64::NEG_INFINITY {
        return Some(Ordering::Greater);
    }
    let floor = n.floor();
    let fb: BigInt = num_traits::FromPrimitive::from_f64(floor)?;
    match b.cmp(&fb) {
        Ordering::Equal if n > floor => Some(Ordering::Less),
        other => Some(other),
    }
}

pub fn pow(base: &BigInt, exp: &BigInt) -> Result<BigInt, &'static str> {
    if exp.is_negative() {
        return Err("Exponent must be non-negative");
    }
    if base.is_zero() || base.is_one() {
        return Ok(if exp.is_zero() { BigInt::one() } else { base.clone() });
    }
    if *base == BigInt::from(-1) {
        return Ok(if exp.is_even() { BigInt::one() } else { base.clone() });
    }
    match exp.to_u32() {
        Some(e) if (base.bits() as u128) * (e as u128) < (1 << 30) => Ok(num_traits::pow::Pow::pow(base, e)),
        _ => Err("Maximum BigInt size exceeded"),
    }
}

pub fn shift_left(a: &BigInt, n: &BigInt) -> Result<BigInt, &'static str> {
    match n.to_i64() {
        Some(s) if s >= 0 => {
            if s as u64 + a.bits() > (1 << 30) {
                return Err("Maximum BigInt size exceeded");
            }
            Ok(a << (s as usize))
        }
        Some(s) => Ok(shr_floor(a, s.unsigned_abs())),
        None if n.sign() == Sign::Minus => Ok(if a.is_negative() { BigInt::from(-1) } else { BigInt::zero() }),
        None => {
            if a.is_zero() {
                Ok(BigInt::zero())
            } else {
                Err("Maximum BigInt size exceeded")
            }
        }
    }
}

fn shr_floor(a: &BigInt, s: u64) -> BigInt {
    if s > usize::MAX as u64 {
        return if a.is_negative() { BigInt::from(-1) } else { BigInt::zero() };
    }
    a >> (s as usize)
}

pub fn div_trunc(a: &BigInt, b: &BigInt) -> Option<BigInt> {
    if b.is_zero() {
        None
    } else {
        Some(a / b)
    }
}

pub fn rem_trunc(a: &BigInt, b: &BigInt) -> Option<BigInt> {
    if b.is_zero() {
        None
    } else {
        Some(a % b)
    }
}
