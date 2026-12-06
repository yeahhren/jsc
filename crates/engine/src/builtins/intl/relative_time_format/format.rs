use super::formatters::{formatter_for, singular};
use super::RelativeTimeData;
use crate::builtins::intl::number_format::engine::transliterate;
use crate::builtins::intl::number_format::part::{Part, PartKind};
use crate::builtins::intl::number_format::spans::collect;
use crate::builtins::intl::number_format::{from_f64, Num};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use fixed_decimal::{Decimal, Sign, SignedRoundingMode, UnsignedRoundingMode};

pub struct Piece {
    pub part: Part,
    pub unit: Option<&'static str>,
}

fn decimal_of(value: f64, auto: bool) -> Decimal {
    let Num::Fin(d) = from_f64(value.abs()) else {
        return Decimal::default();
    };
    let mut d = d.rounded_with_mode(-3, SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfExpand));
    d.absolute.trim_end();
    let negative = value.is_sign_negative() && !(auto && value == 0.0);
    d.sign = if negative { Sign::Negative } else { Sign::None };
    d
}

pub fn pieces(vm: &mut Vm, data: &RelativeTimeData, value: f64, unit: &Value) -> JsResult<Vec<Piece>> {
    let unit_text = vm.to_string(unit)?.to_rust();
    let Some(unit_name) = singular(&unit_text) else {
        return vm.range_error("invalid unit argument for format()");
    };
    if !value.is_finite() {
        return vm.range_error("Value need to be finite number for Intl.RelativeTimeFormat.prototype.format()");
    }
    let formatter = formatter_for(data, unit_name);
    let formatted = formatter.format(decimal_of(value, data.auto));
    let mut parts = collect(&formatted, PartKind::Literal);
    transliterate(&mut parts, &data.numbering);
    Ok(parts
        .into_iter()
        .map(|part| {
            let unit = (part.kind != PartKind::Literal).then_some(unit_name);
            Piece { part, unit }
        })
        .collect())
}
