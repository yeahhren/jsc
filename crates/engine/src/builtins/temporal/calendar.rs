use super::iso::{constrain_date, date_within_limits, days_in_month, is_valid_date, IsoDate, IsoTime};
use super::options::Overflow;
use crate::value::JsResult;
use crate::vm::Vm;

pub const ISO_ID: &str = "iso8601";
pub const REFERENCE_YEAR: i32 = 1972;

pub fn canonical_calendar(id: &str) -> Option<&'static str> {
    id.eq_ignore_ascii_case(ISO_ID).then_some(ISO_ID)
}

pub fn parse_month_code(s: &str) -> Option<(u8, bool)> {
    let b = s.as_bytes();
    if !(b.len() == 3 || b.len() == 4) || b[0] != b'M' || !b[1].is_ascii_digit() || !b[2].is_ascii_digit() {
        return None;
    }
    let n = (b[1] - b'0') * 10 + (b[2] - b'0');
    let leap = b.len() == 4;
    if leap && b[3] != b'L' || n == 0 {
        return None;
    }
    Some((n, leap))
}

pub fn month_code(month: u8) -> String {
    format!("M{month:02}")
}

pub fn resolve_month(vm: &mut Vm, month: Option<i128>, code: Option<(u8, bool)>) -> JsResult<i128> {
    match code {
        None => match month {
            Some(m) => Ok(m),
            None => vm.type_error("month or monthCode is required"),
        },
        Some((n, leap)) => {
            if leap || n > 12 {
                return vm.range_error("monthCode is not valid for this calendar");
            }
            if month.is_some_and(|m| m != n as i128) {
                return vm.range_error("month and monthCode do not agree");
            }
            Ok(n as i128)
        }
    }
}

pub fn regulate_date(vm: &mut Vm, year: i128, month: i128, day: i128, overflow: Overflow) -> JsResult<IsoDate> {
    let date = regulate_date_unbounded(vm, year, month, day, overflow)?;
    if !date_within_limits(date) {
        return vm.range_error("date is outside the supported range");
    }
    Ok(date)
}

pub fn regulate_date_unbounded(vm: &mut Vm, year: i128, month: i128, day: i128, overflow: Overflow) -> JsResult<IsoDate> {
    if year.abs() > 1_000_000 {
        return vm.range_error("year is out of range");
    }
    let date = match overflow {
        Overflow::Reject => {
            if !is_valid_date(year as i64, month as i64, day as i64) || month > 12 || day > 31 {
                return vm.range_error("date is not valid");
            }
            IsoDate { year: year as i32, month: month as u8, day: day as u8 }
        }
        Overflow::Constrain => {
            if month < 1 || day < 1 {
                return vm.range_error("month and day must be positive");
            }
            constrain_date(year as i32, month.min(100) as i64, day.min(100) as i64)
        }
    };
    Ok(date)
}

pub fn regulate_time(
    vm: &mut Vm,
    parts: [i128; 6],
    overflow: Overflow,
) -> JsResult<IsoTime> {
    let [h, mi, s, ms, us, ns] = parts;
    match overflow {
        Overflow::Constrain => {
            let c = |v: i128| v.clamp(-1, 100_000) as i64;
            Ok(IsoTime::constrain(c(h), c(mi), c(s), c(ms), c(us), c(ns)))
        }
        Overflow::Reject => {
            let c = |v: i128| v.clamp(-1, 100_000) as i64;
            if !IsoTime::is_valid(c(h), c(mi), c(s), c(ms), c(us), c(ns)) {
                return vm.range_error("time is not valid");
            }
            Ok(IsoTime::constrain(c(h), c(mi), c(s), c(ms), c(us), c(ns)))
        }
    }
}

pub fn month_length(year: i32, month: u8) -> u8 {
    days_in_month(year as i64, month)
}
