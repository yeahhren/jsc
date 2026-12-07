use crate::value::View;
use crate::convert::{is_js_whitespace, string_to_number};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use fixed_decimal::{Decimal, FloatPrecision, Sign};

#[derive(Clone, Debug)]
pub enum Num {
    NaN,
    Inf(bool),
    Fin(Decimal),
}

impl Num {
    pub fn is_negative(&self) -> bool {
        match self {
            Num::NaN => false,
            Num::Inf(neg) => *neg,
            Num::Fin(d) => d.sign == Sign::Negative,
        }
    }
}

pub fn from_f64(n: f64) -> Num {
    if n.is_nan() {
        return Num::NaN;
    }
    if n.is_infinite() {
        return Num::Inf(n < 0.0);
    }
    let mut d = Decimal::try_from_f64(n.abs(), FloatPrecision::RoundTrip).unwrap_or_default();
    if n.is_sign_negative() {
        d.sign = Sign::Negative;
    }
    Num::Fin(d)
}

fn normalize_literal(s: &str) -> Option<String> {
    let (neg, body) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let lower = body.to_ascii_lowercase();
    let (mantissa, exponent) = match lower.split_once('e') {
        Some((m, e)) => (m.to_string(), Some(e.to_string())),
        None => (lower, None),
    };
    let (int, frac) = match mantissa.split_once('.') {
        Some((i, f)) => (i.to_string(), f.to_string()),
        None => (mantissa, String::new()),
    };
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if !int.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    out.push_str(if int.is_empty() { "0" } else { &int });
    if !frac.is_empty() {
        out.push('.');
        out.push_str(&frac);
    }
    if let Some(e) = exponent {
        let digits = e.trim_start_matches(['+', '-']);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        out.push('e');
        out.push_str(e.trim_start_matches('+'));
    }
    Some(out)
}

pub fn parse_string(s: &str) -> Num {
    let trimmed: String = {
        let units: Vec<u16> = s.encode_utf16().collect();
        let start = units.iter().position(|u| !is_js_whitespace(*u)).unwrap_or(units.len());
        let end = units.iter().rposition(|u| !is_js_whitespace(*u)).map_or(start, |i| i + 1);
        String::from_utf16_lossy(&units[start..end])
    };
    if trimmed.is_empty() {
        return Num::Fin(Decimal::from(0));
    }
    match trimmed.as_str() {
        "Infinity" | "+Infinity" => return Num::Inf(false),
        "-Infinity" => return Num::Inf(true),
        _ => {}
    }
    if let Some(lit) = normalize_literal(&trimmed) {
        if let Ok(d) = Decimal::try_from_str(&lit) {
            return Num::Fin(d);
        }
    }
    from_f64(string_to_number(&crate::string::JsStr::from(trimmed.as_str())))
}

pub fn to_num(vm: &mut Vm, v: &Value) -> JsResult<Num> {
    let prim = vm.to_primitive(v, crate::convert::Hint::Number)?;
    match (&prim).view() {
        View::BigInt(b) => Ok(Num::Fin(Decimal::try_from_str(&b.to_string()).unwrap_or_default())),
        View::Str(s) => Ok(parse_string(&s.to_rust())),
        other => {
            let n = vm.to_number(&other.to_value())?;
            Ok(from_f64(n))
        }
    }
}
