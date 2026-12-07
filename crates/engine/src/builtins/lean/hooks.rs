use crate::builtins::date::{fields, local_time};
use crate::builtins::number::fixed_trimmed;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use unicode_normalization::UnicodeNormalization;

fn group(int: &str) -> String {
    let digits = int.as_bytes();
    let mut out = String::with_capacity(int.len() + int.len() / 3);
    for (i, d) in digits.iter().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*d as char);
    }
    out
}

fn grouped(text: &str) -> String {
    let (sign, rest) = match text.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", text),
    };
    match rest.split_once('.') {
        Some((i, f)) => format!("{sign}{}.{f}", group(i)),
        None => format!("{sign}{}", group(rest)),
    }
}

pub fn number_to_locale_string(_vm: &mut Vm, x: f64, _args: &[Value]) -> JsResult<Value> {
    if x.is_nan() {
        return Ok(Value::str("NaN"));
    }
    if x.is_infinite() {
        return Ok(Value::str(if x < 0.0 { "-∞" } else { "∞" }));
    }
    Ok(Value::str(&grouped(&fixed_trimmed(x, 3))))
}

pub fn bigint_to_locale_string(_vm: &mut Vm, text: &str, _args: &[Value]) -> JsResult<Value> {
    Ok(Value::str(&grouped(text)))
}

pub fn locale_compare(_vm: &mut Vm, a: &JsStr, b: &JsStr, _args: &[Value]) -> JsResult<f64> {
    let (a, b) = (a.to_rust(), b.to_rust());
    let key = |s: &str| -> Vec<char> { s.nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).flat_map(char::to_lowercase).collect() };
    let ord = key(&a).cmp(&key(&b)).then_with(|| a.nfc().cmp(b.nfc()));
    Ok(match ord {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    })
}

pub fn to_locale_case(_vm: &mut Vm, s: &JsStr, _locales: &Value, upper: bool) -> JsResult<JsStr> {
    let text = s.to_rust();
    Ok(JsStr::from(if upper { text.to_uppercase() } else { text.to_lowercase() }.as_str()))
}

#[derive(Clone, Copy)]
pub enum DateStyle {
    DateTime,
    Date,
    Time,
}

pub fn date_to_locale_string(_vm: &mut Vm, ms: f64, _args: &[Value], style: DateStyle) -> JsResult<Value> {
    let f = fields(local_time(ms));
    let date = format!("{}/{}/{}", f.month as i64 + 1, f.date as i64, f.year as i64);
    let h = f.hours as i64;
    let time = format!("{}:{:02}:{:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, f.minutes as i64, f.seconds as i64, if h < 12 { "AM" } else { "PM" });
    Ok(Value::str(&match style {
        DateStyle::DateTime => format!("{date}, {time}"),
        DateStyle::Date => date,
        DateStyle::Time => time,
    }))
}
