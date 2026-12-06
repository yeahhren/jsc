use super::convert::{from_icu, to_icu};
use super::Cal;
use crate::builtins::temporal::dur::Internal;
use crate::builtins::temporal::iso::IsoDate;
use crate::builtins::temporal::options::Overflow;
use crate::builtins::temporal::units::Unit;
use crate::value::JsResult;
use crate::vm::Vm;
use icu_calendar::options::{DateAddOptions, DateDifferenceOptions, DateDurationUnit, Overflow as IcuOverflow};
use icu_calendar::types::DateDuration;

fn magnitude(vm: &mut Vm, v: i128) -> JsResult<u32> {
    match u32::try_from(v.unsigned_abs()) {
        Ok(n) => Ok(n),
        Err(_) => vm.range_error("duration is out of range"),
    }
}

pub fn add(
    vm: &mut Vm,
    cal: Cal,
    date: IsoDate,
    years: i128,
    months: i128,
    weeks: i128,
    days: i128,
    overflow: Overflow,
) -> JsResult<IsoDate> {
    let negative = [years, months, weeks, days].iter().find(|v| **v != 0).is_some_and(|v| *v < 0);
    let duration = DateDuration {
        is_negative: negative,
        years: magnitude(vm, years)?,
        months: magnitude(vm, months)?,
        weeks: magnitude(vm, weeks)?,
        days: magnitude(vm, days)?,
    };
    let mut options = DateAddOptions::default();
    options.overflow = Some(match overflow {
        Overflow::Constrain => IcuOverflow::Constrain,
        Overflow::Reject => IcuOverflow::Reject,
    });
    match to_icu(cal, date).try_added_with_options(duration, options) {
        Ok(result) => Ok(from_icu(&result)),
        Err(e) => vm.range_error(&format!("date arithmetic failed: {e}")),
    }
}

fn unit(largest: Unit) -> DateDurationUnit {
    match largest {
        Unit::Year => DateDurationUnit::Years,
        Unit::Month => DateDurationUnit::Months,
        Unit::Week => DateDurationUnit::Weeks,
        _ => DateDurationUnit::Days,
    }
}

pub fn until(cal: Cal, one: IsoDate, two: IsoDate, largest: Unit) -> Internal {
    let mut options = DateDifferenceOptions::default();
    options.largest_unit = Some(unit(largest));
    let Ok(d) = to_icu(cal, one).try_until_with_options(&to_icu(cal, two), options) else {
        return Internal::default();
    };
    let sign = if d.is_negative { -1 } else { 1 };
    Internal {
        years: sign * d.years as i128,
        months: sign * d.months as i128,
        weeks: sign * d.weeks as i128,
        days: sign * d.days as i128,
        time: 0,
    }
}
