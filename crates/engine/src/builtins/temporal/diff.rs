use super::arith::{balance_year_month, time_difference};
use super::cal::{self, Cal};
use super::dur::Internal;
use super::iso::{add_days, constrain_date, date_epoch_days, IsoDate, IsoDateTime, NS_PER_DAY};
use super::numeric::sign_of;
use super::timezone::{epoch_ns_for, Disambiguation, TimeZone};
use super::units::Unit;
use crate::value::JsResult;
use crate::vm::Vm;

fn surpasses(sign: i128, y: i64, m: u8, d: u8, two: IsoDate) -> bool {
    let d = d.min(super::iso::days_in_month(y, m));
    let cmp = (y, m, d).cmp(&(two.year as i64, two.month, two.day));
    sign_of(cmp as i128) as i128 * sign > 0
}

pub fn compare_dates(a: IsoDate, b: IsoDate) -> i32 {
    sign_of(a.cmp(&b) as i128)
}

pub fn difference_date(cal: Cal, one: IsoDate, two: IsoDate, largest: Unit) -> Internal {
    if !cal.is_iso() {
        return cal::until(cal, one, two, largest);
    }
    let sign = -(compare_dates(one, two) as i128);
    let mut out = Internal::default();
    if sign == 0 {
        return out;
    }
    let mut years: i64 = 0;
    let mut months: i64 = 0;
    if largest == Unit::Year {
        let mut cand = two.year as i64 - one.year as i64;
        if cand != 0 {
            cand -= sign as i64;
        }
        while !surpasses(sign, one.year as i64 + cand, one.month, one.day, two) {
            years = cand;
            cand += sign as i64;
        }
    }
    if largest == Unit::Year || largest == Unit::Month {
        let total = (two.year as i64 - one.year as i64) * 12 + two.month as i64 - one.month as i64 - years * 12;
        let mut cand = if total != 0 { total - sign as i64 } else { sign as i64 };
        let (mut iy, mut im) = balance_year_month(one.year as i64 + years, one.month as i64 + cand);
        while !surpasses(sign, iy, im, one.day, two) {
            months = cand;
            cand += sign as i64;
            (iy, im) = balance_year_month(iy, im as i64 + sign as i64);
        }
    }
    let (iy, im) = balance_year_month(one.year as i64 + years, one.month as i64 + months);
    let constrained = constrain_date(iy as i32, im as i64, one.day as i64);
    let days = (date_epoch_days(two) - date_epoch_days(constrained)) as i128;
    out.years = years as i128;
    out.months = months as i128;
    if largest == Unit::Week {
        out.weeks = days / 7;
        out.days = days % 7;
    } else {
        out.days = days;
    }
    out
}

pub fn difference_date_time(cal: Cal, a: &IsoDateTime, b: &IsoDateTime, largest: Unit) -> Internal {
    let mut time = time_difference(&a.time, &b.time);
    let time_sign = sign_of(time);
    let date_sign = -compare_dates(a.date, b.date);
    let mut end = b.date;
    if time_sign != 0 && time_sign == -date_sign {
        end = add_days(b.date, time_sign as i64);
        time -= time_sign as i128 * NS_PER_DAY;
    }
    let date_largest = largest.max(Unit::Day);
    let mut out = difference_date(cal, a.date, end, date_largest);
    if largest < Unit::Day {
        time += out.days * NS_PER_DAY;
        out.days = 0;
    }
    out.time = time;
    out
}

pub fn difference_zoned(
    vm: &mut Vm,
    cal: Cal,
    ns1: i128,
    ns2: i128,
    tz: &TimeZone,
    largest: Unit,
) -> JsResult<Internal> {
    if ns1 == ns2 {
        return Ok(Internal::default());
    }
    let start = tz.iso_date_time_for(ns1);
    let end = tz.iso_date_time_for(ns2);
    if start.date == end.date {
        return Ok(Internal { time: ns2 - ns1, ..Internal::default() });
    }
    let sign: i128 = if ns2 < ns1 { -1 } else { 1 };
    let max_correction = if sign == 1 { 2 } else { 1 };
    let mut time = time_difference(&start.time, &end.time);
    let mut correction: i64 = if sign_of(time) as i128 == -sign { 1 } else { 0 };
    let mut intermediate_date = end.date;
    while correction <= max_correction {
        intermediate_date = add_days(end.date, -(correction * sign as i64));
        let intermediate = IsoDateTime { date: intermediate_date, time: start.time };
        let mid = epoch_ns_for(vm, tz, &intermediate, Disambiguation::Compatible)?;
        time = ns2 - mid;
        if sign_of(time) as i128 != -sign {
            break;
        }
        correction += 1;
    }
    let mut out = difference_date(cal, start.date, intermediate_date, largest.max(Unit::Day));
    out.time = time;
    Ok(out)
}
