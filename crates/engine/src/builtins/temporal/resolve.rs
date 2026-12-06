use super::calendar::{regulate_date, regulate_time, REFERENCE_YEAR};
use super::fields::{resolved_month, Fields};
use super::iso::{date_time_within_limits, days_in_month, IsoDate, IsoDateTime, IsoTime};
use super::options::Overflow;
use crate::value::JsResult;
use crate::vm::Vm;

pub fn date_from_fields(vm: &mut Vm, f: &Fields, overflow: Overflow) -> JsResult<IsoDate> {
    let Some(year) = f.year else {
        return vm.type_error("year is required");
    };
    let Some(day) = f.day else {
        return vm.type_error("day is required");
    };
    let month = resolved_month(vm, f)?;
    regulate_date(vm, year, month, day, overflow)
}

pub fn year_month_from_fields(vm: &mut Vm, f: &Fields, overflow: Overflow) -> JsResult<IsoDate> {
    let Some(year) = f.year else {
        return vm.type_error("year is required");
    };
    let month = resolved_month(vm, f)?;
    let date = regulate_date(vm, year, month, 1, overflow)?;
    check_year_month(vm, date)?;
    Ok(date)
}

pub fn check_year_month(vm: &mut Vm, date: IsoDate) -> JsResult<()> {
    if !year_month_within_limits(date) {
        return vm.range_error("year-month is outside the supported range");
    }
    Ok(())
}

pub fn year_month_within_limits(d: IsoDate) -> bool {
    (d.year, d.month) >= (-271821, 4) && (d.year, d.month) <= (275760, 9)
}

pub fn month_day_from_fields(vm: &mut Vm, f: &Fields, overflow: Overflow) -> JsResult<IsoDate> {
    let Some(day) = f.day else {
        return vm.type_error("day is required");
    };
    if f.month_code.is_none() && f.month.is_some() && f.year.is_none() {
        return vm.type_error("year is required when month is given without monthCode");
    }
    let month = resolved_month(vm, f)?;
    let year = f.year.unwrap_or(REFERENCE_YEAR as i128);
    if year.abs() > 1_000_000 {
        return vm.range_error("year is out of range");
    }
    let (month, day) = match overflow {
        Overflow::Reject => {
            if !(1..=12).contains(&month) || day > days_in_month(year as i64, month as u8) as i128 {
                return vm.range_error("date is not valid");
            }
            (month as u8, day as u8)
        }
        Overflow::Constrain => {
            let m = month.clamp(1, 12) as u8;
            (m, day.min(days_in_month(year as i64, m) as i128) as u8)
        }
    };
    Ok(IsoDate { year: REFERENCE_YEAR, month, day })
}

pub fn time_from_fields(vm: &mut Vm, f: &Fields, overflow: Overflow) -> JsResult<IsoTime> {
    regulate_time(vm, f.time_parts(), overflow)
}

pub fn date_time_from_fields(vm: &mut Vm, f: &Fields, overflow: Overflow) -> JsResult<IsoDateTime> {
    let date = date_from_fields(vm, f, overflow)?;
    let time = time_from_fields(vm, f, overflow)?;
    let dt = IsoDateTime { date, time };
    if !date_time_within_limits(&dt) {
        return vm.range_error("date-time is outside the supported range");
    }
    Ok(dt)
}
