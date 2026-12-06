use super::info::info;
use super::{fields, Cal};
use crate::builtins::temporal::calendar::{parse_month_code, REFERENCE_YEAR};
use crate::builtins::temporal::fields::Fields;
use crate::builtins::temporal::iso::{add_days, IsoDate};
use crate::builtins::temporal::options::Overflow;
use crate::value::JsResult;
use crate::vm::Vm;

pub fn year_month_reference(cal: Cal, date: IsoDate) -> IsoDate {
    if cal.is_iso() {
        return IsoDate { day: 1, ..date };
    }
    add_days(date, -(info(cal, date).day as i64 - 1))
}

pub fn month_day_reference(vm: &mut Vm, cal: Cal, date: IsoDate) -> JsResult<IsoDate> {
    if cal.is_iso() {
        return Ok(IsoDate { year: REFERENCE_YEAR, ..date });
    }
    let i = info(cal, date);
    let f = Fields { month_code: parse_month_code(&i.month_code), day: Some(i.day as i128), ..Fields::default() };
    fields::month_day_from_fields(vm, cal, &f, Overflow::Constrain)
}
