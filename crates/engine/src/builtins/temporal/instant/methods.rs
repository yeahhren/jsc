use super::{new_instant, to_instant, zone_from_arg};
use crate::builtins::intl::hooks::{temporal_to_locale_string, Temporal};
use crate::builtins::temporal::arith::add_instant;
use crate::builtins::temporal::dur::Internal;
use crate::builtins::temporal::duration::convert::{create_duration, to_duration};
use crate::builtins::temporal::format::{format_date_time, format_offset_rounded};
use crate::builtins::temporal::host::{create, method, InstantData, ZonedData};
use crate::builtins::temporal::iso::date_time_from_local_ns;
use crate::builtins::temporal::options::{
    finish_precision, get_fractional_digits, options_object, read_mode_and_unit, round_to_options,
};
use crate::builtins::temporal::settings::{difference_settings, round_inputs};
use crate::builtins::temporal::timezone::is_valid_epoch_ns;
use crate::builtins::temporal::units::{round_to_increment_as_if_positive, Unit, UnitGroup};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn add_duration(vm: &mut Vm, ns: i128, d: &Value, negate: bool) -> JsResult<Value> {
    let mut dur = to_duration(vm, d)?;
    if negate {
        dur = dur.negated();
    }
    if dur.years != 0 || dur.months != 0 || dur.weeks != 0 || dur.days != 0 {
        return vm.range_error("Instant arithmetic does not support calendar units or days");
    }
    let r = add_instant(vm, ns, dur.time_ns())?;
    new_instant(vm, r)
}

fn difference(vm: &mut Vm, ns: i128, other: &Value, options: &Value, since: bool) -> JsResult<Value> {
    let other = to_instant(vm, other)?;
    let opts = options_object(vm, options)?;
    let s = difference_settings(vm, since, &opts, UnitGroup::Time, &[], Unit::Nanosecond, Unit::Second)?;
    let diff = other - ns;
    let time = crate::builtins::temporal::units::round_to_increment(diff, s.smallest.ns() * s.inc, s.mode);
    let mut d = Internal { time, ..Internal::default() }.to_dur(s.largest);
    if since {
        d = d.negated();
    }
    create_duration(vm, d)
}

fn instant_string(vm: &mut Vm, ns: i128, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let digits = get_fractional_digits(vm, &opts)?;
    let (mode, smallest) = read_mode_and_unit(vm, &opts)?;
    let tz_value = opts.get(vm, "timeZone")?;
    let prec = finish_precision(vm, smallest, digits)?;
    let tz = if tz_value.is_undefined() { None } else { Some(zone_from_arg(vm, &tz_value)?) };
    let rounded = round_to_increment_as_if_positive(ns, prec.unit.ns() * prec.increment, mode);
    if !is_valid_epoch_ns(rounded) {
        return vm.range_error("rounded Instant is outside the representable range");
    }
    let (local, suffix) = match &tz {
        Some(tz) => {
            let off = tz.offset_ns_at(rounded);
            (rounded + off, format_offset_rounded(off))
        }
        None => (rounded, "Z".to_string()),
    };
    let dt = date_time_from_local_ns(local);
    Ok(Value::str(&format!("{}{}", format_date_time(&dt, prec.precision), suffix)))
}

fn round(vm: &mut Vm, ns: i128, round_to: &Value) -> JsResult<Value> {
    let opts = round_to_options(vm, round_to)?;
    let r = round_inputs(vm, &opts, false, true)?;
    let rounded = round_to_increment_as_if_positive(ns, r.smallest.ns() * r.inc, r.mode);
    new_instant(vm, rounded)
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    method::<InstantData>(vm, proto, "add", 1, |vm, i, args| add_duration(vm, i.0, &arg(args, 0), false));
    method::<InstantData>(vm, proto, "subtract", 1, |vm, i, args| add_duration(vm, i.0, &arg(args, 0), true));
    method::<InstantData>(vm, proto, "until", 1, |vm, i, args| {
        difference(vm, i.0, &arg(args, 0), &arg(args, 1), false)
    });
    method::<InstantData>(vm, proto, "since", 1, |vm, i, args| difference(vm, i.0, &arg(args, 0), &arg(args, 1), true));
    method::<InstantData>(vm, proto, "round", 1, |vm, i, args| round(vm, i.0, &arg(args, 0)));
    method::<InstantData>(vm, proto, "equals", 1, |vm, i, args| {
        let other = to_instant(vm, &arg(args, 0))?;
        Ok(Value::Bool(i.0 == other))
    });
    method::<InstantData>(vm, proto, "toString", 0, |vm, i, args| instant_string(vm, i.0, &arg(args, 0)));
    method::<InstantData>(vm, proto, "toJSON", 0, |vm, i, _| instant_string(vm, i.0, &Value::Undefined));
    method::<InstantData>(vm, proto, "toLocaleString", 0, |vm, i, a| {
        temporal_to_locale_string(vm, Temporal::Instant(i.0), &arg(a, 0), &arg(a, 1))
    });
    method::<InstantData>(vm, proto, "toZonedDateTimeISO", 1, |vm, i, args| {
        let tz = zone_from_arg(vm, &arg(args, 0))?;
        Ok(create(vm, ZonedData { ns: i.0, tz, cal: crate::builtins::temporal::cal::Cal::Iso }))
    });
}
