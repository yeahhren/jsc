use super::{checked, new_plain_date_time, to_plain_date_time};
use crate::builtins::temporal::arith::{add_internal_date, add_time};
use crate::builtins::temporal::convert::{calendar_from_value, reject_calendar_or_zone, time_zone_from_value};
use crate::builtins::temporal::difference::difference_plain_rounded;
use crate::builtins::temporal::dur::Internal;
use crate::builtins::temporal::duration::convert::{create_duration, to_duration};
use crate::builtins::temporal::fields::{read_fields, Fields, DATE_FIELDS, TIME_FIELDS};
use crate::builtins::temporal::format::{calendar_suffix, format_date_time};
use crate::builtins::temporal::host::{create, method, PlainDateData, PlainDateTimeData, PlainTimeData, ZonedData};
use crate::builtins::temporal::iso::{add_days, IsoDateTime, IsoTime};
use crate::builtins::temporal::options::{
    get_disambiguation, get_fractional_digits, get_overflow, get_show_calendar, options_object, round_to_options,
    string_options_after_digits,
};
use crate::builtins::temporal::plain_time::to_plain_time;
use crate::builtins::temporal::resolve::date_time_from_fields;
use crate::builtins::temporal::settings::{difference_settings, round_inputs};
use crate::builtins::temporal::timezone::epoch_ns_for;
use crate::builtins::temporal::units::{round_to_increment, RoundingMode, Unit, UnitGroup};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::builtins::intl::hooks::{temporal_to_locale_string, Temporal};
use crate::vm::Vm;

fn add_duration(vm: &mut Vm, dt: IsoDateTime, like: &Value, options: &Value, negate: bool) -> JsResult<Value> {
    let mut dur = to_duration(vm, like)?;
    if negate {
        dur = dur.negated();
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let (carry, time) = add_time(dt.time, dur.time_ns());
    let internal = Internal { days: dur.days + carry as i128, time: 0, ..dur.date_only() };
    let date = add_internal_date(vm, dt.date, &internal, overflow)?;
    let r = checked(vm, IsoDateTime { date, time })?;
    Ok(new_plain_date_time(vm, r))
}

fn with(vm: &mut Vm, dt: IsoDateTime, like: &Value, options: &Value) -> JsResult<Value> {
    let Value::Obj(o) = like else {
        return vm.type_error("argument must be an object");
    };
    reject_calendar_or_zone(vm, o)?;
    let p = read_fields(vm, o, DATE_FIELDS | TIME_FIELDS, 0, true)?;
    let t = dt.time;
    let mut f = Fields {
        year: p.year.or(Some(dt.date.year as i128)),
        day: p.day.or(Some(dt.date.day as i128)),
        hour: p.hour.or(Some(t.hour as i128)),
        minute: p.minute.or(Some(t.minute as i128)),
        second: p.second.or(Some(t.second as i128)),
        millisecond: p.millisecond.or(Some(t.millisecond as i128)),
        microsecond: p.microsecond.or(Some(t.microsecond as i128)),
        nanosecond: p.nanosecond.or(Some(t.nanosecond as i128)),
        ..Fields::default()
    };
    if p.month.is_some() || p.month_code.is_some() {
        f.month = p.month;
        f.month_code = p.month_code;
    } else {
        f.month = Some(dt.date.month as i128);
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let r = date_time_from_fields(vm, &f, overflow)?;
    Ok(new_plain_date_time(vm, r))
}

fn difference(vm: &mut Vm, dt: IsoDateTime, other: &Value, options: &Value, since: bool) -> JsResult<Value> {
    let other = to_plain_date_time(vm, other, &Value::Undefined)?;
    let opts = options_object(vm, options)?;
    let s = difference_settings(vm, since, &opts, UnitGroup::DateTime, &[], Unit::Nanosecond, Unit::Day)?;
    let internal = difference_plain_rounded(vm, &dt, &other, s.largest, s.inc, s.smallest, s.mode)?;
    let mut d = internal.to_dur(s.largest);
    if since {
        d = d.negated();
    }
    create_duration(vm, d)
}

pub fn round_date_time(
    vm: &mut Vm,
    dt: IsoDateTime,
    step_ns: i128,
    mode: RoundingMode,
) -> JsResult<IsoDateTime> {
    let rounded = round_to_increment(dt.time.to_ns() as i128, step_ns, mode);
    let (days, time) = IsoTime::balance_ns(rounded);
    checked(vm, IsoDateTime { date: add_days(dt.date, days), time })
}

fn to_string(vm: &mut Vm, dt: IsoDateTime, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let show = get_show_calendar(vm, &opts)?;
    let digits = get_fractional_digits(vm, &opts)?;
    let (mode, prec) = string_options_after_digits(vm, &opts, digits)?;
    let r = round_date_time(vm, dt, prec.unit.ns() * prec.increment, mode)?;
    Ok(Value::str(&format!("{}{}", format_date_time(&r, prec.precision), calendar_suffix(show))))
}

fn to_zoned(vm: &mut Vm, dt: IsoDateTime, tz: &Value, options: &Value) -> JsResult<Value> {
    let tz = time_zone_from_value(vm, tz)?;
    let opts = options_object(vm, options)?;
    let d = get_disambiguation(vm, &opts)?;
    let ns = epoch_ns_for(vm, &tz, &dt, d)?;
    Ok(create(vm, ZonedData { ns, tz }))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    type D = PlainDateTimeData;
    method::<D>(vm, proto, "add", 1, |vm, d, a| add_duration(vm, d.0, &arg(a, 0), &arg(a, 1), false));
    method::<D>(vm, proto, "subtract", 1, |vm, d, a| add_duration(vm, d.0, &arg(a, 0), &arg(a, 1), true));
    method::<D>(vm, proto, "with", 1, |vm, d, a| with(vm, d.0, &arg(a, 0), &arg(a, 1)));
    method::<D>(vm, proto, "withPlainTime", 0, |vm, d, a| {
        let t = if arg(a, 0).is_undefined() { IsoTime::MIDNIGHT } else { to_plain_time(vm, &arg(a, 0), &Value::Undefined)? };
        let r = checked(vm, IsoDateTime { date: d.0.date, time: t })?;
        Ok(new_plain_date_time(vm, r))
    });
    method::<D>(vm, proto, "withCalendar", 1, |vm, d, a| {
        calendar_from_value(vm, &arg(a, 0))?;
        Ok(new_plain_date_time(vm, d.0))
    });
    method::<D>(vm, proto, "until", 1, |vm, d, a| difference(vm, d.0, &arg(a, 0), &arg(a, 1), false));
    method::<D>(vm, proto, "since", 1, |vm, d, a| difference(vm, d.0, &arg(a, 0), &arg(a, 1), true));
    method::<D>(vm, proto, "round", 1, |vm, d, a| {
        let opts = round_to_options(vm, &arg(a, 0))?;
        let r = round_inputs(vm, &opts, true, false)?;
        let out = round_date_time(vm, d.0, r.smallest.ns() * r.inc, r.mode)?;
        Ok(new_plain_date_time(vm, out))
    });
    method::<D>(vm, proto, "equals", 1, |vm, d, a| {
        let other = to_plain_date_time(vm, &arg(a, 0), &Value::Undefined)?;
        Ok(Value::Bool(d.0 == other))
    });
    method::<D>(vm, proto, "toString", 0, |vm, d, a| to_string(vm, d.0, &arg(a, 0)));
    method::<D>(vm, proto, "toJSON", 0, |vm, d, _| to_string(vm, d.0, &Value::Undefined));
    method::<D>(vm, proto, "toLocaleString", 0, |vm, d, a| {
        temporal_to_locale_string(vm, Temporal::PlainDateTime(d.0), &arg(a, 0), &arg(a, 1))
    });
    method::<D>(vm, proto, "toZonedDateTime", 1, |vm, d, a| to_zoned(vm, d.0, &arg(a, 0), &arg(a, 1)));
    method::<D>(vm, proto, "toPlainDate", 0, |vm, d, _| Ok(create(vm, PlainDateData(d.0.date))));
    method::<D>(vm, proto, "toPlainTime", 0, |vm, d, _| Ok(create(vm, PlainTimeData(d.0.time))));
}
