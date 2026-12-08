use crate::value::View;
use super::{new_plain_date, to_plain_date};
use crate::builtins::intl::hooks::{temporal_to_locale_string, Temporal};
use crate::builtins::temporal::arith::add_date;
use crate::builtins::temporal::cal::{month_day_reference, year_month_reference, Cal};
use crate::builtins::temporal::convert::{calendar_from_value, reject_calendar_or_zone, time_zone_from_value};
use crate::builtins::temporal::diff::{compare_dates, difference_date};
use crate::builtins::temporal::dur::Dur;
use crate::builtins::temporal::duration::convert::{create_duration, to_duration};
use crate::builtins::temporal::fields::{date_fields, date_to_fields, merge_date_fields, read_fields};
use crate::builtins::temporal::format::{calendar_suffix, format_date};
use crate::builtins::temporal::host::{
    create, method, PlainDateData, PlainDateTimeData, PlainMonthDayData, PlainYearMonthData, ZonedData,
};
use crate::builtins::temporal::iso::{
    date_epoch_days, date_time_within_limits, IsoDate, IsoDateTime, IsoTime, NS_PER_DAY,
};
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

fn add_duration(vm: &mut Vm, d: PlainDateData, like: &Value, options: &Value, negate: bool) -> JsResult<Value> {
    let mut dur = to_duration(vm, like)?;
    if negate {
        dur = dur.negated();
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let dd = dur.without_time();
    let r = add_date(vm, d.1, d.0, dd.years, dd.months, dd.weeks, dd.days, overflow)?;
    Ok(new_plain_date(vm, r, d.1))
}

fn with(vm: &mut Vm, d: PlainDateData, like: &Value, options: &Value) -> JsResult<Value> {
    let View::Obj(o) = like.view() else {
        return vm.type_error("argument must be an object");
    };
    reject_calendar_or_zone(vm, o)?;
    let partial = read_fields(vm, o, date_fields(d.1), 0, true)?;
    let f = merge_date_fields(date_to_fields(d.1, d.0), &partial);
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let r = date_from_fields(vm, d.1, &f, overflow)?;
    Ok(new_plain_date(vm, r, d.1))
}

fn difference(vm: &mut Vm, d: PlainDateData, other: &Value, options: &Value, since: bool) -> JsResult<Value> {
    let other = to_plain_date(vm, other, &Value::Undefined)?;
    if other.1 != d.1 {
        return vm.range_error("calendars must match");
    }
    let opts = options_object(vm, options)?;
    let s = difference_settings(vm, since, &opts, UnitGroup::Date, &[], Unit::Day, Unit::Day)?;
    if compare_dates(d.0, other.0) == 0 {
        return create_duration(vm, Dur::default());
    }
    let mut internal = difference_date(d.1, d.0, other.0, s.largest);
    if s.smallest != Unit::Day || s.inc != 1 {
        let origin = IsoDateTime::midnight(d.0);
        let dest = date_epoch_days(other.0) as i128 * NS_PER_DAY;
        internal = round_relative(vm, internal, dest, &origin, d.1, None, s.largest, s.inc, s.smallest, s.mode)?;
    }
    let mut dur = internal.to_dur(Unit::Day);
    if since {
        dur = dur.negated();
    }
    create_duration(vm, dur)
}

fn to_plain_date_time(vm: &mut Vm, date: IsoDate, cal: Cal, time: &Value) -> JsResult<Value> {
    let t = if time.is_undefined() { IsoTime::MIDNIGHT } else { to_plain_time(vm, time, &Value::Undefined)? };
    let dt = IsoDateTime { date, time: t };
    if !date_time_within_limits(&dt) {
        return vm.range_error("date-time is outside the supported range");
    }
    Ok(create(vm, PlainDateTimeData(dt, cal)))
}

fn to_zoned(vm: &mut Vm, date: IsoDate, cal: Cal, item: &Value) -> JsResult<Value> {
    let (tz, time) = match item.view() {
        View::Obj(o) => {
            let tz_like = vm.get(o, &PropKey::name("timeZone"))?;
            let tz = if tz_like.is_undefined() {
                time_zone_from_value(vm, item)?
            } else {
                time_zone_from_value(vm, &tz_like)?
            };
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
    Ok(create(vm, ZonedData { ns, tz, cal }))
}

fn to_string(vm: &mut Vm, d: PlainDateData, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let show = get_show_calendar(vm, &opts)?;
    Ok(Value::str(&format!("{}{}", format_date(d.0), calendar_suffix(show, d.1))))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    type D = PlainDateData;
    method::<D>(vm, proto, "add", 1, |vm, d, a| add_duration(vm, d, &arg(a, 0), &arg(a, 1), false));
    method::<D>(vm, proto, "subtract", 1, |vm, d, a| add_duration(vm, d, &arg(a, 0), &arg(a, 1), true));
    method::<D>(vm, proto, "with", 1, |vm, d, a| with(vm, d, &arg(a, 0), &arg(a, 1)));
    method::<D>(vm, proto, "withCalendar", 1, |vm, d, a| {
        let cal = calendar_from_value(vm, &arg(a, 0))?;
        Ok(new_plain_date(vm, d.0, cal))
    });
    method::<D>(vm, proto, "until", 1, |vm, d, a| difference(vm, d, &arg(a, 0), &arg(a, 1), false));
    method::<D>(vm, proto, "since", 1, |vm, d, a| difference(vm, d, &arg(a, 0), &arg(a, 1), true));
    method::<D>(vm, proto, "equals", 1, |vm, d, a| {
        let other = to_plain_date(vm, &arg(a, 0), &Value::Undefined)?;
        Ok(Value::Bool(d.0 == other.0 && d.1 == other.1))
    });
    method::<D>(vm, proto, "toPlainDateTime", 0, |vm, d, a| to_plain_date_time(vm, d.0, d.1, &arg(a, 0)));
    method::<D>(vm, proto, "toZonedDateTime", 1, |vm, d, a| to_zoned(vm, d.0, d.1, &arg(a, 0)));
    method::<D>(vm, proto, "toPlainYearMonth", 0, |vm, d, _| {
        Ok(create(vm, PlainYearMonthData(year_month_reference(d.1, d.0), d.1)))
    });
    method::<D>(vm, proto, "toPlainMonthDay", 0, |vm, d, _| {
        let reference = month_day_reference(vm, d.1, d.0)?;
        Ok(create(vm, PlainMonthDayData(reference, d.1)))
    });
    method::<D>(vm, proto, "toString", 0, |vm, d, a| to_string(vm, d, &arg(a, 0)));
    method::<D>(vm, proto, "toJSON", 0, |vm, d, _| to_string(vm, d, &Value::Undefined));
    method::<D>(vm, proto, "toLocaleString", 0, |vm, d, a| {
        temporal_to_locale_string(vm, Temporal::PlainDate(d.0, d.1), &arg(a, 0), &arg(a, 1))
    });
}
