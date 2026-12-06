use super::{new_plain_date, to_plain_date};
use crate::builtins::temporal::arith::add_date;
use crate::builtins::temporal::calendar::REFERENCE_YEAR;
use crate::builtins::temporal::convert::{calendar_from_value, reject_calendar_or_zone, time_zone_from_value};
use crate::builtins::temporal::diff::{compare_dates, difference_date};
use crate::builtins::temporal::dur::{Dur, Internal};
use crate::builtins::temporal::duration::convert::{create_duration, to_duration};
use crate::builtins::temporal::fields::{read_fields, Fields, DATE_FIELDS};
use crate::builtins::temporal::format::{calendar_suffix, format_date};
use crate::builtins::temporal::host::{create, method, PlainDateData, PlainDateTimeData, PlainMonthDayData, PlainYearMonthData, ZonedData};
use crate::builtins::temporal::iso::{date_epoch_days, date_time_within_limits, IsoDate, IsoDateTime, IsoTime, NS_PER_DAY};
use crate::builtins::temporal::options::{get_overflow, get_show_calendar, options_object};
use crate::builtins::temporal::plain_time::to_plain_time;
use crate::builtins::temporal::resolve::date_from_fields;
use crate::builtins::temporal::round::round_relative;
use crate::builtins::temporal::settings::difference_settings;
use crate::builtins::temporal::timezone::{epoch_ns_for, Disambiguation};
use crate::builtins::temporal::units::{Unit, UnitGroup};
use crate::builtins::temporal::zoned::interpret::start_of_day;
use crate::native::arg;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn date_duration_without_time(d: &Dur) -> Internal {
    let days = d.days + d.time_ns() / NS_PER_DAY;
    Internal { years: d.years, months: d.months, weeks: d.weeks, days, time: 0 }
}

fn add_duration(vm: &mut Vm, date: IsoDate, like: &Value, options: &Value, negate: bool) -> JsResult<Value> {
    let mut dur = to_duration(vm, like)?;
    if negate {
        dur = dur.negated();
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let dd = date_duration_without_time(&dur);
    let r = add_date(vm, date, dd.years, dd.months, dd.weeks, dd.days, overflow)?;
    Ok(new_plain_date(vm, r))
}

fn with(vm: &mut Vm, date: IsoDate, like: &Value, options: &Value) -> JsResult<Value> {
    let Value::Obj(o) = like else {
        return vm.type_error("argument must be an object");
    };
    reject_calendar_or_zone(vm, o)?;
    let partial = read_fields(vm, o, DATE_FIELDS, 0, true)?;
    let mut f = Fields {
        year: Some(date.year as i128),
        month: Some(date.month as i128),
        month_code: None,
        day: Some(date.day as i128),
        ..Fields::default()
    };
    f.year = partial.year.or(f.year);
    f.day = partial.day.or(f.day);
    if partial.month.is_some() || partial.month_code.is_some() {
        f.month = partial.month;
        f.month_code = partial.month_code;
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let r = date_from_fields(vm, &f, overflow)?;
    Ok(new_plain_date(vm, r))
}

fn difference(vm: &mut Vm, date: IsoDate, other: &Value, options: &Value, since: bool) -> JsResult<Value> {
    let other = to_plain_date(vm, other, &Value::Undefined)?;
    let opts = options_object(vm, options)?;
    let s = difference_settings(vm, since, &opts, UnitGroup::Date, &[], Unit::Day, Unit::Day)?;
    if compare_dates(date, other) == 0 {
        return create_duration(vm, Dur::default());
    }
    let mut internal = difference_date(date, other, s.largest);
    if s.smallest != Unit::Day || s.inc != 1 {
        let origin = IsoDateTime::midnight(date);
        let dest = date_epoch_days(other) as i128 * NS_PER_DAY;
        internal = round_relative(vm, internal, dest, &origin, None, s.largest, s.inc, s.smallest, s.mode)?;
    }
    let mut d = internal.to_dur(Unit::Day);
    if since {
        d = d.negated();
    }
    create_duration(vm, d)
}

fn to_plain_date_time(vm: &mut Vm, date: IsoDate, time: &Value) -> JsResult<Value> {
    let t = if time.is_undefined() { IsoTime::MIDNIGHT } else { to_plain_time(vm, time, &Value::Undefined)? };
    let dt = IsoDateTime { date, time: t };
    if !date_time_within_limits(&dt) {
        return vm.range_error("date-time is outside the supported range");
    }
    Ok(create(vm, PlainDateTimeData(dt)))
}

fn to_zoned(vm: &mut Vm, date: IsoDate, item: &Value) -> JsResult<Value> {
    let (tz, time) = match item {
        Value::Obj(o) => {
            let tz_like = vm.get(o, &PropKey::name("timeZone"))?;
            let tz = if tz_like.is_undefined() { time_zone_from_value(vm, item)? } else { time_zone_from_value(vm, &tz_like)? };
            (tz, vm.get(o, &PropKey::name("plainTime"))?)
        }
        _ => (time_zone_from_value(vm, item)?, Value::Undefined),
    };
    let ns = if time.is_undefined() {
        start_of_day(vm, &tz, date)?
    } else {
        let t = to_plain_time(vm, &time, &Value::Undefined)?;
        epoch_ns_for(vm, &tz, &IsoDateTime { date, time: t }, Disambiguation::Compatible)?
    };
    Ok(create(vm, ZonedData { ns, tz }))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    method::<PlainDateData>(vm, proto, "add", 1, |vm, d, a| add_duration(vm, d.0, &arg(a, 0), &arg(a, 1), false));
    method::<PlainDateData>(vm, proto, "subtract", 1, |vm, d, a| add_duration(vm, d.0, &arg(a, 0), &arg(a, 1), true));
    method::<PlainDateData>(vm, proto, "with", 1, |vm, d, a| with(vm, d.0, &arg(a, 0), &arg(a, 1)));
    method::<PlainDateData>(vm, proto, "withCalendar", 1, |vm, d, a| {
        calendar_from_value(vm, &arg(a, 0))?;
        Ok(new_plain_date(vm, d.0))
    });
    method::<PlainDateData>(vm, proto, "until", 1, |vm, d, a| difference(vm, d.0, &arg(a, 0), &arg(a, 1), false));
    method::<PlainDateData>(vm, proto, "since", 1, |vm, d, a| difference(vm, d.0, &arg(a, 0), &arg(a, 1), true));
    method::<PlainDateData>(vm, proto, "equals", 1, |vm, d, a| {
        let other = to_plain_date(vm, &arg(a, 0), &Value::Undefined)?;
        Ok(Value::Bool(d.0 == other))
    });
    method::<PlainDateData>(vm, proto, "toPlainDateTime", 0, |vm, d, a| to_plain_date_time(vm, d.0, &arg(a, 0)));
    method::<PlainDateData>(vm, proto, "toZonedDateTime", 1, |vm, d, a| to_zoned(vm, d.0, &arg(a, 0)));
    method::<PlainDateData>(vm, proto, "toPlainYearMonth", 0, |vm, d, _| {
        Ok(create(vm, PlainYearMonthData(IsoDate { day: 1, ..d.0 })))
    });
    method::<PlainDateData>(vm, proto, "toPlainMonthDay", 0, |vm, d, _| {
        Ok(create(vm, PlainMonthDayData(IsoDate { year: REFERENCE_YEAR, ..d.0 })))
    });
    method::<PlainDateData>(vm, proto, "toString", 0, |vm, d, a| to_string(vm, d.0, &arg(a, 0)));
    method::<PlainDateData>(vm, proto, "toJSON", 0, |vm, d, _| to_string(vm, d.0, &Value::Undefined));
    method::<PlainDateData>(vm, proto, "toLocaleString", 0, |vm, d, _| to_string(vm, d.0, &Value::Undefined));
}

fn to_string(vm: &mut Vm, date: IsoDate, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let show = get_show_calendar(vm, &opts)?;
    Ok(Value::str(&format!("{}{}", format_date(date), calendar_suffix(show))))
}
