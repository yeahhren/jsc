use crate::value::View;
use super::convert::to_zoned;
use super::interpret::{interpret_offset, start_of_day, Behaviour, Interpret, MatchMode};
use super::local;
use crate::builtins::temporal::arith::add_zoned;
use crate::builtins::temporal::convert::{calendar_from_value, reject_calendar_or_zone, time_zone_from_value};
use crate::builtins::temporal::difference::difference_zoned_rounded;
use crate::builtins::temporal::duration::convert::{create_duration, to_duration};
use crate::builtins::temporal::fields::{
    date_fields, date_to_fields, merge_date_fields, read_fields, OFFSET, TIME_FIELDS,
};
use crate::builtins::temporal::host::{
    create, method, InstantData, PlainDateData, PlainDateTimeData, PlainTimeData, ZonedData,
};
use crate::builtins::temporal::iso::{add_days, IsoDateTime, IsoTime};
use crate::builtins::temporal::options::{
    get_disambiguation, get_offset_option, get_overflow, options_object, round_to_options, OffsetOpt,
};
use crate::builtins::temporal::plain_date_time::checked;
use crate::builtins::temporal::plain_time::to_plain_time;
use crate::builtins::temporal::resolve::date_time_from_fields;
use crate::builtins::temporal::settings::{difference_settings, round_inputs};
use crate::builtins::temporal::timezone::Disambiguation;
use crate::builtins::temporal::units::{round_to_increment, round_to_increment_as_if_positive, Unit, UnitGroup};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn add_duration(vm: &mut Vm, z: ZonedData, like: &Value, options: &Value, negate: bool) -> JsResult<Value> {
    let mut dur = to_duration(vm, like)?;
    if negate {
        dur = dur.negated();
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let ns = add_zoned(vm, z.ns, &z.tz, z.cal, &dur.to_internal(), overflow)?;
    Ok(create(vm, ZonedData { ns, tz: z.tz, cal: z.cal }))
}

fn with(vm: &mut Vm, z: ZonedData, like: &Value, options: &Value) -> JsResult<Value> {
    let View::Obj(o) = like.view() else {
        return vm.type_error("argument must be an object");
    };
    reject_calendar_or_zone(vm, o)?;
    let p = read_fields(vm, o, date_fields(z.cal) | TIME_FIELDS | OFFSET, 0, true)?;
    let dt = local(&z);
    let mut f = merge_date_fields(date_to_fields(z.cal, dt.date), &p);
    let t = dt.time;
    f.hour = p.hour.or(Some(t.hour as i128));
    f.minute = p.minute.or(Some(t.minute as i128));
    f.second = p.second.or(Some(t.second as i128));
    f.millisecond = p.millisecond.or(Some(t.millisecond as i128));
    f.microsecond = p.microsecond.or(Some(t.microsecond as i128));
    f.nanosecond = p.nanosecond.or(Some(t.nanosecond as i128));
    f.offset = p.offset.or(Some(z.tz.offset_ns_at(z.ns)));
    let opts = options_object(vm, options)?;
    let disambiguation = get_disambiguation(vm, &opts)?;
    let offset_opt = get_offset_option(vm, &opts, OffsetOpt::Prefer)?;
    let overflow = get_overflow(vm, &opts)?;
    let new_dt = date_time_from_fields(vm, z.cal, &f, overflow)?;
    let i = Interpret {
        behaviour: Behaviour::Option,
        offset_ns: f.offset.unwrap_or(0),
        disambiguation,
        offset_opt,
        mode: MatchMode::Exactly,
    };
    let ns = interpret_offset(vm, &new_dt, &z.tz, &i)?;
    Ok(create(vm, ZonedData { ns, tz: z.tz, cal: z.cal }))
}

fn with_plain_time(vm: &mut Vm, z: ZonedData, time: &Value) -> JsResult<Value> {
    let date = local(&z).date;
    let ns = if time.is_undefined() {
        start_of_day(vm, &z.tz, date)?
    } else {
        let t = to_plain_time(vm, time, &Value::Undefined)?;
        let dt = checked(vm, IsoDateTime { date, time: t })?;
        crate::builtins::temporal::timezone::epoch_ns_for(vm, &z.tz, &dt, Disambiguation::Compatible)?
    };
    Ok(create(vm, ZonedData { ns, tz: z.tz, cal: z.cal }))
}

fn difference(vm: &mut Vm, z: ZonedData, other: &Value, options: &Value, since: bool) -> JsResult<Value> {
    let other = to_zoned(vm, other, &Value::Undefined)?;
    if other.cal != z.cal {
        return vm.range_error("calendars must match");
    }
    let opts = options_object(vm, options)?;
    let s = difference_settings(vm, since, &opts, UnitGroup::DateTime, &[], Unit::Nanosecond, Unit::Hour)?;
    if s.largest.is_date() && !z.tz.same_zone(&other.tz) {
        return vm.range_error("time zones must match for calendar-unit differences");
    }
    let internal = if z.ns == other.ns {
        Default::default()
    } else {
        difference_zoned_rounded(vm, z.cal, z.ns, other.ns, &z.tz, s.largest, s.inc, s.smallest, s.mode)?
    };
    let mut d = internal.to_dur_exact(s.largest);
    if since {
        d = d.negated();
    }
    create_duration(vm, d)
}

fn round(vm: &mut Vm, z: ZonedData, round_to: &Value) -> JsResult<Value> {
    let opts = round_to_options(vm, round_to)?;
    let r = round_inputs(vm, &opts, true, false)?;
    let dt = local(&z);
    if r.smallest == Unit::Nanosecond && r.inc == 1 {
        return Ok(create(vm, z));
    }
    let ns = if r.smallest == Unit::Day {
        let start = start_of_day(vm, &z.tz, dt.date)?;
        let end = start_of_day(vm, &z.tz, add_days(dt.date, 1))?;
        let span = end - start;
        if span <= 0 {
            return vm.range_error("day length must be positive");
        }
        let elapsed = z.ns - start;
        let progress = if (0..span).contains(&elapsed) { elapsed } else { dt.time.to_ns() as i128 };
        start + round_to_increment_as_if_positive(progress, span, r.mode)
    } else {
        let rounded = round_to_increment(dt.time.to_ns() as i128, r.smallest.ns() * r.inc, r.mode);
        let (days, time) = IsoTime::balance_ns(rounded);
        let new_dt = checked(vm, IsoDateTime { date: add_days(dt.date, days), time })?;
        let i = Interpret {
            behaviour: Behaviour::Option,
            offset_ns: z.tz.offset_ns_at(z.ns),
            disambiguation: Disambiguation::Compatible,
            offset_opt: OffsetOpt::Prefer,
            mode: MatchMode::Exactly,
        };
        interpret_offset(vm, &new_dt, &z.tz, &i)?
    };
    Ok(create(vm, ZonedData { ns, tz: z.tz, cal: z.cal }))
}

fn transition(vm: &mut Vm, z: ZonedData, direction: &Value) -> JsResult<Value> {
    let opts = match direction.view() {
        View::Undefined => return vm.type_error("direction is required"),
        View::Str(_) => crate::builtins::temporal::options::Opts::with_key("direction", direction.clone()),
        other => options_object(vm, &other.to_value())?,
    };
    let dir = crate::builtins::temporal::options::choice(vm, &opts, "direction", &["next", "previous"], "")?;
    let found = match dir {
        "next" => z.tz.next_transition(z.ns),
        "previous" => z.tz.previous_transition(z.ns),
        _ => return vm.range_error("direction is required"),
    };
    match found {
        Some(ns) => Ok(create(vm, ZonedData { ns, tz: z.tz, cal: z.cal })),
        None => Ok(Value::Null),
    }
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    type Z = ZonedData;
    method::<Z>(vm, proto, "add", 1, |vm, z, a| add_duration(vm, z, &arg(a, 0), &arg(a, 1), false));
    method::<Z>(vm, proto, "subtract", 1, |vm, z, a| add_duration(vm, z, &arg(a, 0), &arg(a, 1), true));
    method::<Z>(vm, proto, "with", 1, |vm, z, a| with(vm, z, &arg(a, 0), &arg(a, 1)));
    method::<Z>(vm, proto, "withPlainTime", 0, |vm, z, a| with_plain_time(vm, z, &arg(a, 0)));
    method::<Z>(vm, proto, "withTimeZone", 1, |vm, z, a| {
        let tz = time_zone_from_value(vm, &arg(a, 0))?;
        Ok(create(vm, ZonedData { ns: z.ns, tz, cal: z.cal }))
    });
    method::<Z>(vm, proto, "withCalendar", 1, |vm, z, a| {
        let cal = calendar_from_value(vm, &arg(a, 0))?;
        Ok(create(vm, ZonedData { cal, ..z }))
    });
    method::<Z>(vm, proto, "until", 1, |vm, z, a| difference(vm, z, &arg(a, 0), &arg(a, 1), false));
    method::<Z>(vm, proto, "since", 1, |vm, z, a| difference(vm, z, &arg(a, 0), &arg(a, 1), true));
    method::<Z>(vm, proto, "round", 1, |vm, z, a| round(vm, z, &arg(a, 0)));
    method::<Z>(vm, proto, "equals", 1, |vm, z, a| {
        let other = to_zoned(vm, &arg(a, 0), &Value::Undefined)?;
        Ok(Value::Bool(z.ns == other.ns && z.tz.same_zone(&other.tz) && z.cal == other.cal))
    });
    method::<Z>(vm, proto, "startOfDay", 0, |vm, z, _| {
        let ns = start_of_day(vm, &z.tz, local(&z).date)?;
        Ok(create(vm, ZonedData { ns, tz: z.tz, cal: z.cal }))
    });
    method::<Z>(vm, proto, "getTimeZoneTransition", 1, |vm, z, a| transition(vm, z, &arg(a, 0)));
    method::<Z>(vm, proto, "toInstant", 0, |vm, z, _| Ok(create(vm, InstantData(z.ns))));
    method::<Z>(vm, proto, "toPlainDateTime", 0, |vm, z, _| Ok(create(vm, PlainDateTimeData(local(&z), z.cal))));
    method::<Z>(vm, proto, "toPlainDate", 0, |vm, z, _| Ok(create(vm, PlainDateData(local(&z).date, z.cal))));
    method::<Z>(vm, proto, "toPlainTime", 0, |vm, z, _| Ok(create(vm, PlainTimeData(local(&z).time))));
}
