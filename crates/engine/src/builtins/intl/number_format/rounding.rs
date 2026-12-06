use super::settings::{Digits, RoundKind};
use fixed_decimal::{Decimal, RoundingIncrement};

pub struct Rounded {
    pub value: Decimal,
    pub magnitude: i32,
}

fn increment_parts(increment: u32) -> (RoundingIncrement, i16) {
    let mut base = increment;
    let mut shift = 0;
    while base % 10 == 0 {
        base /= 10;
        shift += 1;
    }
    let kind = match base {
        2 => RoundingIncrement::MultiplesOf2,
        5 => RoundingIncrement::MultiplesOf5,
        25 => RoundingIncrement::MultiplesOf25,
        _ => RoundingIncrement::MultiplesOf1,
    };
    (kind, shift)
}

fn finish(mut value: Decimal, d: &Digits) -> Decimal {
    value.absolute.trim_start();
    value.absolute.pad_start(d.min_int as i16);
    if d.strip_trailing {
        value.absolute.trim_end_if_integer();
    }
    value
}

fn by_fraction(x: &Decimal, d: &Digits) -> Rounded {
    let (increment, shift) = increment_parts(d.increment);
    let position = shift - d.max_frac as i16;
    let mut value = x.clone().rounded_with_mode_and_increment(position, d.mode.signed(), increment);
    value.absolute.pad_end(-(d.min_frac as i16));
    Rounded { value, magnitude: -(d.max_frac as i32) }
}

fn by_significant(x: &Decimal, d: &Digits) -> Rounded {
    let e = if x.absolute.is_zero() { 0 } else { x.absolute.nonzero_magnitude_start() };
    let position = e - d.max_sig as i16 + 1;
    let mut value = x.clone().rounded_with_mode(position, d.mode.signed());
    value.absolute.trim_end();
    let end = if value.absolute.is_zero() { 0 } else { value.absolute.nonzero_magnitude_start() };
    value.absolute.pad_end(end - d.min_sig as i16 + 1);
    Rounded { value, magnitude: position as i32 }
}

pub fn round(x: &Decimal, d: &Digits) -> Decimal {
    let picked = match d.kind {
        RoundKind::Fraction => by_fraction(x, d),
        RoundKind::Significant => by_significant(x, d),
        RoundKind::MorePrecision | RoundKind::LessPrecision => {
            let s = by_significant(x, d);
            let f = by_fraction(x, d);
            let sig_wins =
                if d.kind == RoundKind::MorePrecision { s.magnitude <= f.magnitude } else { s.magnitude > f.magnitude };
            if sig_wins {
                s
            } else {
                f
            }
        }
    };
    finish(picked.value, d)
}
