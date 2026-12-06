use super::record::Record;
use super::{DurationFormatData, UNITS};
use crate::builtins::intl::list_format::format::segments;
use crate::builtins::intl::list_format::resolve::build;
use crate::builtins::intl::list_format::ListFormatData;
use crate::builtins::intl::number_format::digits_default;
use crate::builtins::intl::number_format::part::PartKind;
use crate::builtins::intl::number_format::settings::{Grouping, RoundMode, Settings, SignDisplay, Style};
use crate::builtins::intl::number_format::{Formatter, Num};
use fixed_decimal::{Decimal, Sign};

#[derive(Clone)]
pub struct Piece {
    pub kind: PartKind,
    pub text: String,
    pub unit: Option<&'static str>,
}

fn singular(unit: &'static str) -> &'static str {
    &unit[..unit.len() - 1]
}

fn fractional(record: &Record, from: usize) -> Decimal {
    let scales: [i128; 3] = [1_000_000_000, 1_000_000, 1_000];
    let mut total: i128 = 0;
    let mut scale = scales[from - 6];
    for value in &record.values[from..] {
        total += value * scale;
        scale /= 1000;
        if scale == 0 {
            scale = 1;
        }
    }
    let mut d = Decimal::from(total);
    d.absolute.multiply_pow10(-(9 - 3 * (from as i16 - 6)));
    d
}

fn settings_for(data: &DurationFormatData, index: usize, style: &str, last: bool) -> Settings {
    let mut digits = digits_default();
    let mut s = Settings::plain(data.locale.clone(), data.data_locale.clone(), data.numbering.clone(), digits);
    s.grouping = Grouping::Off;
    if last {
        let fd = data.fractional_digits;
        digits.max_frac = fd.unwrap_or(9);
        digits.min_frac = fd.unwrap_or(0);
        digits.mode = RoundMode::Trunc;
    }
    if style == "2-digit" {
        digits.min_int = 2;
    }
    if !matches!(style, "numeric" | "2-digit" | "fractional") {
        s.style = Style::Unit;
        s.unit = Some(singular(UNITS[index]).to_string());
        s.unit_display = style.to_string();
        s.grouping = Grouping::Auto;
    }
    s.digits = digits;
    s
}

fn collapses(index: usize, next: Option<&str>) -> bool {
    matches!(index, 6..=8) && matches!(next, Some("numeric" | "fractional"))
}

pub fn partition(data: &DurationFormatData, record: &Record) -> Vec<Piece> {
    let mut result: Vec<Vec<Piece>> = Vec::new();
    let mut need_separator = false;
    let mut show_sign = true;
    for (index, unit_name) in UNITS.iter().enumerate() {
        let option = &data.units[index];
        let next = data.units.get(index + 1).map(|u| u.style);
        let combined = collapses(index, next);
        let mut value = if combined { fractional(record, index) } else { Decimal::from(record.values[index]) };
        let is_zero = value.absolute.is_zero();
        let tail_nonzero = record.values[6..].iter().any(|v| *v != 0);
        let required = index == 5 && need_separator && (data.units[6].always || tail_nonzero);
        if !is_zero || option.always || required {
            let mut s = settings_for(data, index, option.style, combined);
            if show_sign {
                show_sign = false;
                if record.negative {
                    value.sign = Sign::Negative;
                }
            } else {
                s.sign_display = SignDisplay::Never;
            }
            let formatter = Formatter::new(s);
            let unit = singular(unit_name);
            let mut list = if need_separator { result.pop().unwrap_or_default() } else { Vec::new() };
            if need_separator {
                list.push(Piece { kind: PartKind::Literal, text: ":".into(), unit: None });
            }
            for part in formatter.format_parts(&Num::Fin(value)) {
                list.push(Piece { kind: part.kind, text: part.text, unit: Some(unit) });
            }
            if !need_separator && matches!(option.style, "numeric" | "2-digit") {
                need_separator = true;
            }
            result.push(list);
        }
        if combined {
            break;
        }
    }
    join_list(data, result)
}

fn join_list(data: &DurationFormatData, result: Vec<Vec<Piece>>) -> Vec<Piece> {
    let style = if data.style == "digital" { "short" } else { data.style.as_str() };
    let formatter = build(&data.data_locale, "unit", style);
    let list = ListFormatData { locale: data.locale.clone(), kind: "unit".into(), style: style.into(), formatter };
    let strings: Vec<String> = result.iter().map(|l| l.iter().map(|p| p.text.as_str()).collect()).collect();
    let mut queue = result.into_iter();
    let mut out = Vec::new();
    for (element, text) in segments(&list, &strings) {
        if element {
            out.extend(queue.next().unwrap_or_default());
        } else {
            out.push(Piece { kind: PartKind::Literal, text, unit: None });
        }
    }
    out
}
