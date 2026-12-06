use super::convert::{from_icu, IcuDate};
use super::Cal;
use crate::builtins::temporal::fields::Fields;
use crate::builtins::temporal::iso::{date_within_limits, IsoDate};
use crate::builtins::temporal::options::Overflow;
use crate::value::JsResult;
use crate::vm::Vm;
use icu_calendar::error::DateFromFieldsError;
use icu_calendar::options::{DateFromFieldsOptions, MissingFieldsStrategy, Overflow as IcuOverflow};
use icu_calendar::types::DateFields;
use icu_calendar::Date;

fn canonical_era(era: &str) -> String {
    match era {
        "ad" => "ce".to_string(),
        "bc" => "bce".to_string(),
        other => other.to_string(),
    }
}

fn month_code_text(code: (u8, bool)) -> String {
    format!("M{:02}{}", code.0, if code.1 { "L" } else { "" })
}

fn narrow<T: TryFrom<i128>>(vm: &mut Vm, v: i128, what: &str) -> JsResult<T> {
    match T::try_from(v) {
        Ok(n) => Ok(n),
        Err(_) => vm.range_error(&format!("{what} is out of range")),
    }
}

fn has_year(cal: Cal, f: &Fields) -> bool {
    f.year.is_some() || (cal.has_eras() && f.era.is_some() && f.era_year.is_some())
}

fn check_era_pair(vm: &mut Vm, cal: Cal, f: &Fields) -> JsResult<()> {
    if cal.has_eras() && f.era.is_some() != f.era_year.is_some() {
        return vm.type_error("era and eraYear must be provided together");
    }
    Ok(())
}

fn check_required(vm: &mut Vm, cal: Cal, f: &Fields, year: bool, day: bool) -> JsResult<()> {
    check_era_pair(vm, cal, f)?;
    if day && f.day.is_none() {
        return vm.type_error("day is required");
    }
    if f.month.is_none() && f.month_code.is_none() {
        return vm.type_error("month or monthCode is required");
    }
    if year && !has_year(cal, f) {
        return vm.type_error("year is required");
    }
    Ok(())
}

fn map_error(vm: &mut Vm, e: DateFromFieldsError) -> JsResult<IcuDate> {
    vm.range_error(&format!("invalid date fields: {e}"))
}

fn build(
    vm: &mut Vm,
    cal: Cal,
    f: &Fields,
    day: Option<u8>,
    overflow: Overflow,
    missing: MissingFieldsStrategy,
) -> JsResult<IcuDate> {
    let era = f.era.as_deref().filter(|_| cal.has_eras()).map(canonical_era);
    let code = f.month_code.map(month_code_text);
    let mut fields = DateFields::default();
    fields.era = era.as_deref().map(str::as_bytes);
    if era.is_some() {
        fields.era_year = f.era_year.map(|y| narrow::<i32>(vm, y, "eraYear")).transpose()?;
    }
    fields.extended_year = f.year.map(|y| narrow::<i32>(vm, y, "year")).transpose()?;
    fields.month_code = code.as_deref().map(str::as_bytes);
    fields.ordinal_month = f.month.map(|m| m.clamp(0, 255) as u8);
    fields.day = day;
    let mut options = DateFromFieldsOptions::default();
    options.overflow = Some(match overflow {
        Overflow::Constrain => IcuOverflow::Constrain,
        Overflow::Reject => IcuOverflow::Reject,
    });
    options.missing_fields_strategy = Some(missing);
    match Date::try_from_fields(fields, options, super::convert::calendar(cal)) {
        Ok(date) => Ok(date),
        Err(e) => map_error(vm, e),
    }
}

fn day_value(f: &Fields) -> Option<u8> {
    f.day.map(|d| d.clamp(0, 255) as u8)
}

pub fn date_from_fields(vm: &mut Vm, cal: Cal, f: &Fields, overflow: Overflow) -> JsResult<IsoDate> {
    check_required(vm, cal, f, true, true)?;
    let date = build(vm, cal, f, day_value(f), overflow, MissingFieldsStrategy::Reject)?;
    let iso = from_icu(&date);
    if !date_within_limits(iso) {
        return vm.range_error("date is outside the supported range");
    }
    Ok(iso)
}

pub fn year_month_from_fields(vm: &mut Vm, cal: Cal, f: &Fields, overflow: Overflow) -> JsResult<IsoDate> {
    check_required(vm, cal, f, true, false)?;
    let date = build(vm, cal, f, Some(1), overflow, MissingFieldsStrategy::Reject)?;
    Ok(from_icu(&date))
}

pub fn month_day_from_fields(vm: &mut Vm, cal: Cal, f: &Fields, overflow: Overflow) -> JsResult<IsoDate> {
    check_era_pair(vm, cal, f)?;
    if f.day.is_none() {
        return vm.type_error("day is required");
    }
    if f.month.is_none() && f.month_code.is_none() {
        return vm.type_error("month or monthCode is required");
    }
    let known_year = has_year(cal, f);
    if f.month.is_some() && !known_year {
        return vm.type_error("year is required when month is present");
    }
    let mut resolved = f.clone();
    if known_year {
        let full = build(vm, cal, f, day_value(f), overflow, MissingFieldsStrategy::Reject)?;
        if !date_within_limits(from_icu(&full)) {
            return vm.range_error("date is outside the supported range");
        }
        resolved = Fields {
            month_code: parse_code(&full.month().to_input().code().0),
            day: Some(full.day_of_month().0 as i128),
            ..Fields::default()
        };
    }
    let date = build(vm, cal, &resolved, day_value(&resolved), overflow, MissingFieldsStrategy::Ecma)?;
    Ok(from_icu(&date))
}

fn parse_code(code: &str) -> Option<(u8, bool)> {
    crate::builtins::temporal::calendar::parse_month_code(code)
}
