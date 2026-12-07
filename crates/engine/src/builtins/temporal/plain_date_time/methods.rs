use crate::value::View;
use super::{checked, new_plain_date_time, to_plain_date_time};
use crate::builtins::intl::hooks::{temporal_to_locale_string, Temporal};
use crate::builtins::temporal::arith::{add_internal_date, add_time};
use crate::builtins::temporal::convert::{calendar_from_value, reject_calendar_or_zone, time_zone_from_value};
use crate::builtins::temporal::difference::difference_plain_rounded;
use crate::builtins::temporal::dur::Internal;
use crate::builtins::temporal::duration::convert::{create_duration, to_duration};
use crate::builtins::temporal::fields::{
    date_fields, date_to_fields, merge_date_fields, read_fields, Fields, TIME_FIELDS,
};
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
use crate::vm::Vm;

fn add_duration(vm: &mut Vm, d: PlainDateTimeData, like: &Value, options: &Value, negate: bool) -> JsResult<Value> {
    let mut dur = to_duration(vm, like)?;
    if negate {
        dur = dur.negated();
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let dt = d.0;
    let (carry, time) = add_time(dt.time, dur.time_ns());
    let internal = Internal { days: dur.days + carry as i128, time: 0, ..dur.date_only() };
    let date = add_internal_date(vm, d.1, dt.date, &internal, overflow)?;
    let r = checked(vm, IsoDateTime { date, time })?;
    Ok(new_plain_date_time(vm, r, d.1))
}

fn time_fields(base: &mut Fields, p: &Fields, t: &IsoTime) {
    base.hour = p.hour.or(Some(t.hour as i128));
    base.minute = p.minute.or(Some(t.minute as i128));
    base.second = p.second.or(Some(t.second as i128));
    base.millisecond = p.millisecond.or(Some(t.millisecond as i128));
    base.microsecond = p.microsecond.or(Some(t.microsecond as i128));
    base.nanosecond = p.nanosecond.or(Some(t.nanosecond as i128));
}

fn with(vm: &mut Vm, d: PlainDateTimeData, like: &Value, options: &Value) -> JsResult<Value> {
    let View::Obj(o) = like.view() else {
        return vm.type_error("argument must be an object");
    };
    reject_calendar_or_zone(vm, o)?;
    let p = read_fields(vm, o, date_fields(d.1) | TIME_FIELDS, 0, true)?;
    let mut f = merge_date_fields(date_to_fields(d.1, d.0.date), &p);
    time_fields(&mut f, &p, &d.0.time);
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let r = date_time_from_fields(vm, d.1, &f, overflow)?;
    Ok(new_plain_date_time(vm, r, d.1))
}

fn difference(vm: &mut Vm, d: PlainDateTimeData, other: &Value, options: &Value, since: bool) -> JsResult<Value> {
    let other = to_plain_date_time(vm, other, &Value::Undefined)?;
    if other.1 != d.1 {
        return vm.range_error("calendars must match");
    }
    let opts = options_object(vm, options)?;
    let s = difference_settings(vm, since, &opts, UnitGroup::DateTime, &[], Unit::Nanosecond, Unit::Day)?;
    let internal = difference_plain_rounded(vm, d.1, &d.0, &other.0, s.largest, s.inc, s.smallest, s.mode)?;
    let mut dur = internal.to_dur(s.largest);
    if since {
        dur = dur.negated();
    }
    create_duration(vm, dur)
}

pub fn round_date_time(vm: &mut Vm, dt: IsoDateTime, step_ns: i128, mode: RoundingMode) -> JsResult<IsoDateTime> {
    let rounded = round_to_increment(dt.time.to_ns() as i128, step_ns, mode);
    let (days, time) = IsoTime::balance_ns(rounded);
    checked(vm, IsoDateTime { date: add_days(dt.date, days), time })
}

fn to_string(vm: &mut Vm, d: PlainDateTimeData, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let show = get_show_calendar(vm, &opts)?;
    let digits = get_fractional_digits(vm, &opts)?;
    let (mode, prec) = string_options_after_digits(vm, &opts, digits)?;
    let r = round_date_time(vm, d.0, prec.unit.ns() * prec.increment, mode)?;
    Ok(Value::str(&format!("{}{}", format_date_time(&r, prec.precision), calendar_suffix(show, d.1))))
}

fn to_zoned(vm: &mut Vm, d: PlainDateTimeData, tz: &Value, options: &Value) -> JsResult<Value> {
    let tz = time_zone_from_value(vm, tz)?;
    let opts = options_object(vm, options)?;
    let disambiguation = get_disambiguation(vm, &opts)?;
    let ns = epoch_ns_for(vm, &tz, &d.0, disambiguation)?;
    Ok(create(vm, ZonedData { ns, tz, cal: d.1 }))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    type D = PlainDateTimeData;
    method::<D>(vm, proto, "add", 1, |vm, d, a| add_duration(vm, d, &arg(a, 0), &arg(a, 1), false));
    method::<D>(vm, proto, "subtract", 1, |vm, d, a| add_duration(vm, d, &arg(a, 0), &arg(a, 1), true));
    method::<D>(vm, proto, "with", 1, |vm, d, a| with(vm, d, &arg(a, 0), &arg(a, 1)));
    method::<D>(vm, proto, "withPlainTime", 0, |vm, d, a| {
        let t = if arg(a, 0).is_undefined() {
            IsoTime::MIDNIGHT
        } else {
            to_plain_time(vm, &arg(a, 0), &Value::Undefined)?
        };
        let r = checked(vm, IsoDateTime { date: d.0.date, time: t })?;
        Ok(new_plain_date_time(vm, r, d.1))
    });
    method::<D>(vm, proto, "withCalendar", 1, |vm, d, a| {
        let cal = calendar_from_value(vm, &arg(a, 0))?;
        Ok(new_plain_date_time(vm, d.0, cal))
    });
    method::<D>(vm, proto, "until", 1, |vm, d, a| difference(vm, d, &arg(a, 0), &arg(a, 1), false));
    method::<D>(vm, proto, "since", 1, |vm, d, a| difference(vm, d, &arg(a, 0), &arg(a, 1), true));
    method::<D>(vm, proto, "round", 1, |vm, d, a| {
        let opts = round_to_options(vm, &arg(a, 0))?;
        let r = round_inputs(vm, &opts, true, false)?;
        let out = round_date_time(vm, d.0, r.smallest.ns() * r.inc, r.mode)?;
        Ok(new_plain_date_time(vm, out, d.1))
    });
    method::<D>(vm, proto, "equals", 1, |vm, d, a| {
        let other = to_plain_date_time(vm, &arg(a, 0), &Value::Undefined)?;
        Ok(Value::Bool(d.0 == other.0 && d.1 == other.1))
    });
    method::<D>(vm, proto, "toString", 0, |vm, d, a| to_string(vm, d, &arg(a, 0)));
    method::<D>(vm, proto, "toJSON", 0, |vm, d, _| to_string(vm, d, &Value::Undefined));
    method::<D>(vm, proto, "toLocaleString", 0, |vm, d, a| {
        temporal_to_locale_string(vm, Temporal::PlainDateTime(d.0, d.1), &arg(a, 0), &arg(a, 1))
    });
    method::<D>(vm, proto, "toZonedDateTime", 1, |vm, d, a| to_zoned(vm, d, &arg(a, 0), &arg(a, 1)));
    method::<D>(vm, proto, "toPlainDate", 0, |vm, d, _| Ok(create(vm, PlainDateData(d.0.date, d.1))));
    method::<D>(vm, proto, "toPlainTime", 0, |vm, d, _| Ok(create(vm, PlainTimeData(d.0.time))));
}
