use super::engine::Engine;
use super::part::{Part, PartKind};
use super::rounding::round;
use super::settings::{Notation, Settings, Style};
use super::value::Num;
use fixed_decimal::{Decimal, Sign};

pub struct Numeric {
    pub parts: Vec<Part>,
    pub zero: bool,
    pub rounded: Option<Decimal>,
    pub exponent: i16,
}

fn exponent_for(engine: &Engine, s: &Settings, magnitude: i16) -> i16 {
    match s.notation {
        Notation::Scientific => magnitude,
        Notation::Engineering => magnitude.div_euclid(3) * 3,
        Notation::Compact => engine.compact_exponent(magnitude) as i16,
        Notation::Standard => 0,
    }
}

fn scaled(x: &Decimal, exponent: i16) -> Decimal {
    let mut y = x.clone();
    y.absolute.multiply_pow10(-exponent);
    y
}

fn with_exponent(engine: &Engine, s: &Settings, x: &Decimal) -> (i16, Decimal) {
    if x.absolute.is_zero() {
        return (0, round(x, &s.digits));
    }
    let mut magnitude = x.absolute.nonzero_magnitude_start();
    let mut exponent = exponent_for(engine, s, magnitude);
    let mut rounded = round(&scaled(x, exponent), &s.digits);
    if !rounded.absolute.is_zero() && rounded.absolute.nonzero_magnitude_start() != magnitude - exponent {
        magnitude += 1;
        exponent = exponent_for(engine, s, magnitude);
        rounded = round(&scaled(x, exponent), &s.digits);
    }
    (exponent, rounded)
}

fn exponent_parts(engine: &Engine, exponent: i16) -> Vec<Part> {
    let mut parts = vec![Part::new(PartKind::ExponentSeparator, "E")];
    if exponent < 0 {
        parts.push(Part::new(PartKind::ExponentMinusSign, engine.minus.clone()));
    }
    let digits = engine.number(&Decimal::from(exponent.unsigned_abs() as u32));
    parts.extend(digits.into_iter().map(|p| Part::new(PartKind::ExponentInteger, p.text)));
    parts
}

pub fn numeric_parts(engine: &Engine, s: &Settings, n: &Num) -> Numeric {
    match n {
        Num::NaN => Numeric {
            parts: vec![Part::new(PartKind::Nan, engine.nan.clone())],
            zero: false,
            rounded: None,
            exponent: 0,
        },
        Num::Inf(_) => {
            Numeric { parts: vec![Part::new(PartKind::Infinity, "∞")], zero: false, rounded: None, exponent: 0 }
        }
        Num::Fin(d) => {
            let mut x = d.clone();
            if s.style == Style::Percent {
                x.absolute.multiply_pow10(2);
            }
            let (exponent, mut rounded) = match s.notation {
                Notation::Standard => (0, round(&x, &s.digits)),
                _ => with_exponent(engine, s, &x),
            };
            let zero = rounded.absolute.is_zero();
            rounded.sign = Sign::None;
            let mut parts = match s.notation {
                Notation::Compact => engine.compact(&rounded, exponent.max(0) as u8),
                _ => engine.number(&rounded),
            };
            if matches!(s.notation, Notation::Scientific | Notation::Engineering) {
                parts.extend(exponent_parts(engine, exponent));
            }
            Numeric { parts, zero, rounded: Some(rounded), exponent }
        }
    }
}
