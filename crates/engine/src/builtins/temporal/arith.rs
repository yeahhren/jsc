use super::dur::Internal;
use super::iso::{
    add_days, date_epoch_days, date_from_epoch_days, date_within_limits, days_in_month, IsoDate, IsoTime, NS_PER_DAY,
};
use super::options::Overflow;
use super::timezone::{epoch_ns_for, is_valid_epoch_ns, Disambiguation, TimeZone};
use crate::value::JsResult;
use crate::vm::Vm;

pub fn balance_year_month(year: i64, month: i64) -> (i64, u8) {
    let m0 = month - 1;
    (year + m0.div_euclid(12), (m0.rem_euclid(12) + 1) as u8)
}

pub fn add_date(
    vm: &mut Vm,
    d: IsoDate,
    years: i128,
    months: i128,
    weeks: i128,
    days: i128,
    overflow: Overflow,
) -> JsResult<IsoDate> {
    let result = add_date_unbounded(vm, d, years, months, weeks, days, overflow)?;
    if !date_within_limits(result) {
        return vm.range_error("date is outside the supported range");
    }
    Ok(result)
}

pub fn add_date_unbounded(
    vm: &mut Vm,
    d: IsoDate,
    years: i128,
    months: i128,
    weeks: i128,
    days: i128,
    overflow: Overflow,
) -> JsResult<IsoDate> {
    let total_months = years * 12 + months;
    if total_months.abs() > 12_000_000_000 || days.abs() > 1_000_000_000_000_000 || weeks.abs() > 1_000_000_000_000 {
        return vm.range_error("duration is out of range");
    }
    let (y, m) = balance_year_month(d.year as i64, d.month as i64 + total_months as i64);
    if y.abs() > 1_000_000 {
        return vm.range_error("date is out of range");
    }
    let max_day = days_in_month(y, m);
    if overflow == Overflow::Reject && d.day > max_day {
        return vm.range_error("day does not exist in the resulting month");
    }
    let day = d.day.min(max_day);
    let total_days = super::iso::epoch_days(y, m, day) as i128 + days + weeks * 7;
    if total_days.abs() > 200_000_000 {
        return vm.range_error("date is out of range");
    }
    Ok(date_from_epoch_days(total_days as i64))
}

pub fn add_internal_date(vm: &mut Vm, d: IsoDate, dur: &Internal, overflow: Overflow) -> JsResult<IsoDate> {
    add_date(vm, d, dur.years, dur.months, dur.weeks, dur.days, overflow)
}

pub fn add_time(t: IsoTime, delta_ns: i128) -> (i64, IsoTime) {
    IsoTime::balance_ns(t.to_ns() as i128 + delta_ns)
}

pub fn time_difference(a: &IsoTime, b: &IsoTime) -> i128 {
    b.to_ns() as i128 - a.to_ns() as i128
}

pub fn add_instant(vm: &mut Vm, ns: i128, delta: i128) -> JsResult<i128> {
    let r = ns + delta;
    if !is_valid_epoch_ns(r) {
        return vm.range_error("result is outside the representable range");
    }
    Ok(r)
}

pub fn add_zoned(vm: &mut Vm, ns: i128, tz: &TimeZone, dur: &Internal, overflow: Overflow) -> JsResult<i128> {
    if dur.years == 0 && dur.months == 0 && dur.weeks == 0 && dur.days == 0 {
        return add_instant(vm, ns, dur.time);
    }
    let dt = tz.iso_date_time_for(ns);
    let date = add_internal_date(vm, dt.date, dur, overflow)?;
    let intermediate = super::iso::IsoDateTime { date, time: dt.time };
    let mid = epoch_ns_for(vm, tz, &intermediate, Disambiguation::Compatible)?;
    add_instant(vm, mid, dur.time)
}

pub fn shift_days(d: IsoDate, n: i64) -> IsoDate {
    add_days(d, n)
}

pub fn days_between(a: IsoDate, b: IsoDate) -> i64 {
    date_epoch_days(b) - date_epoch_days(a)
}

pub const DAY_NS: i128 = NS_PER_DAY;
