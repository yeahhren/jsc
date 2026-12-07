use crate::value::View;
use super::{new_plain_time, to_plain_time};
use crate::builtins::temporal::arith::{add_time, time_difference};
use crate::builtins::temporal::calendar::regulate_time;
use crate::builtins::temporal::convert::reject_calendar_or_zone;
use crate::builtins::temporal::dur::Internal;
use crate::builtins::temporal::duration::convert::{create_duration, to_duration};
use crate::builtins::temporal::fields::{read_fields, TIME_FIELDS};
use crate::builtins::temporal::format::format_time;
use crate::builtins::temporal::host::{method, PlainTimeData};
use crate::builtins::temporal::iso::IsoTime;
use crate::builtins::temporal::options::{
    get_fractional_digits, get_overflow, options_object, round_to_options, string_options_after_digits,
};
use crate::builtins::temporal::settings::{difference_settings, round_inputs};
use crate::builtins::temporal::units::{round_to_increment, Unit, UnitGroup};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::builtins::intl::hooks::{temporal_to_locale_string, Temporal};
use crate::vm::Vm;

pub fn round_time(t: IsoTime, step_ns: i128, mode: crate::builtins::temporal::units::RoundingMode) -> IsoTime {
    let rounded = round_to_increment(t.to_ns() as i128, step_ns, mode);
    add_time(IsoTime::MIDNIGHT, rounded).1
}

fn add_duration(vm: &mut Vm, t: IsoTime, d: &Value, negate: bool) -> JsResult<Value> {
    let mut dur = to_duration(vm, d)?;
    if negate {
        dur = dur.negated();
    }
    let (_, r) = add_time(t, dur.time_ns());
    Ok(new_plain_time(vm, r))
}

fn with(vm: &mut Vm, t: IsoTime, like: &Value, options: &Value) -> JsResult<Value> {
    let View::Obj(o) = like.view() else {
        return vm.type_error("argument must be an object");
    };
    reject_calendar_or_zone(vm, o)?;
    let f = read_fields(vm, o, TIME_FIELDS, 0, true)?;
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let parts = [
        f.hour.unwrap_or(t.hour as i128),
        f.minute.unwrap_or(t.minute as i128),
        f.second.unwrap_or(t.second as i128),
        f.millisecond.unwrap_or(t.millisecond as i128),
        f.microsecond.unwrap_or(t.microsecond as i128),
        f.nanosecond.unwrap_or(t.nanosecond as i128),
    ];
    let r = regulate_time(vm, parts, overflow)?;
    Ok(new_plain_time(vm, r))
}

fn difference(vm: &mut Vm, t: IsoTime, other: &Value, options: &Value, since: bool) -> JsResult<Value> {
    let other = to_plain_time(vm, other, &Value::Undefined)?;
    let opts = options_object(vm, options)?;
    let s = difference_settings(vm, since, &opts, UnitGroup::Time, &[], Unit::Nanosecond, Unit::Hour)?;
    let diff = round_to_increment(time_difference(&t, &other), s.smallest.ns() * s.inc, s.mode);
    let mut d = Internal { time: diff, ..Internal::default() }.to_dur(s.largest);
    if since {
        d = d.negated();
    }
    create_duration(vm, d)
}

fn to_string(vm: &mut Vm, t: IsoTime, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let digits = get_fractional_digits(vm, &opts)?;
    let (mode, prec) = string_options_after_digits(vm, &opts, digits)?;
    let r = round_time(t, prec.unit.ns() * prec.increment, mode);
    Ok(Value::str(&format_time(&r, prec.precision)))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    method::<PlainTimeData>(vm, proto, "add", 1, |vm, t, a| add_duration(vm, t.0, &arg(a, 0), false));
    method::<PlainTimeData>(vm, proto, "subtract", 1, |vm, t, a| add_duration(vm, t.0, &arg(a, 0), true));
    method::<PlainTimeData>(vm, proto, "with", 1, |vm, t, a| with(vm, t.0, &arg(a, 0), &arg(a, 1)));
    method::<PlainTimeData>(vm, proto, "until", 1, |vm, t, a| difference(vm, t.0, &arg(a, 0), &arg(a, 1), false));
    method::<PlainTimeData>(vm, proto, "since", 1, |vm, t, a| difference(vm, t.0, &arg(a, 0), &arg(a, 1), true));
    method::<PlainTimeData>(vm, proto, "round", 1, |vm, t, a| {
        let opts = round_to_options(vm, &arg(a, 0))?;
        let r = round_inputs(vm, &opts, false, false)?;
        let out = round_time(t.0, r.smallest.ns() * r.inc, r.mode);
        Ok(new_plain_time(vm, out))
    });
    method::<PlainTimeData>(vm, proto, "equals", 1, |vm, t, a| {
        let other = to_plain_time(vm, &arg(a, 0), &Value::Undefined)?;
        Ok(Value::Bool(t.0 == other))
    });
    method::<PlainTimeData>(vm, proto, "toString", 0, |vm, t, a| to_string(vm, t.0, &arg(a, 0)));
    method::<PlainTimeData>(vm, proto, "toJSON", 0, |vm, t, _| to_string(vm, t.0, &Value::Undefined));
    method::<PlainTimeData>(vm, proto, "toLocaleString", 0, |vm, t, a| {
        temporal_to_locale_string(vm, Temporal::PlainTime(t.0), &arg(a, 0), &arg(a, 1))
    });
}
