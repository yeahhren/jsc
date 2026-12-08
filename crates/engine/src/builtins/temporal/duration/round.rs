use crate::value::View;
use super::convert::create_duration;
use super::relative::{get_relative_to, Relative};
use crate::builtins::temporal::arith::{add_internal_date, add_time, add_zoned};
use crate::builtins::temporal::cal::Cal;
use crate::builtins::temporal::diff::{difference_date_time, difference_zoned};
use crate::builtins::temporal::difference::{
    check_plain_limits, difference_plain_rounded, difference_zoned_rounded, ratio,
};
use crate::builtins::temporal::dur::{Dur, Internal};
use crate::builtins::temporal::host::{method, DurationData};
use crate::builtins::temporal::iso::{local_epoch_ns, IsoDateTime, IsoTime, NS_PER_DAY};
use crate::builtins::temporal::options::{
    get_rounding_increment, get_rounding_mode, get_unit_option, options_object, round_to_options, validate_increment,
    validate_unit, Opts, Overflow,
};
use crate::builtins::temporal::round::{total_relative, Origin};
use crate::builtins::temporal::units::{round_to_increment, RoundingMode, Unit, UnitGroup, UnitOpt};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn plain_target(
    vm: &mut Vm,
    cal: Cal,
    date: crate::builtins::temporal::iso::IsoDate,
    d: &Dur,
) -> JsResult<(IsoDateTime, IsoDateTime)> {
    let internal = d.to_internal_24h();
    let (days, time) = add_time(IsoTime::MIDNIGHT, internal.time);
    let dated = Internal { days: internal.days + days as i128, time: 0, ..internal };
    let target = add_internal_date(vm, cal, date, &dated, Overflow::Constrain)?;
    Ok((IsoDateTime::midnight(date), IsoDateTime { date: target, time }))
}

fn round(vm: &mut Vm, d: Dur, round_to: &Value) -> JsResult<Value> {
    let opts = round_to_options(vm, round_to)?;
    let largest = get_unit_option(vm, &opts, "largestUnit")?;
    let rel = get_relative_to(vm, &opts)?;
    let inc = get_rounding_increment(vm, &opts)?;
    let mode = get_rounding_mode(vm, &opts, RoundingMode::HalfExpand)?;
    let smallest = get_unit_option(vm, &opts, "smallestUnit")?;
    let largest = validate_unit(vm, largest, UnitGroup::DateTime, true)?;
    let smallest = validate_unit(vm, smallest, UnitGroup::DateTime, false)?;
    if largest == UnitOpt::Unset && smallest == UnitOpt::Unset {
        return vm.range_error("at least one of smallestUnit or largestUnit is required");
    }
    let smallest = match smallest {
        UnitOpt::Unit(u) => u,
        _ => Unit::Nanosecond,
    };
    let default_largest = d.default_largest_unit().max(smallest);
    let largest = match largest {
        UnitOpt::Unit(u) => u,
        _ => default_largest,
    };
    if largest.max(smallest) != largest {
        return vm.range_error("largestUnit must be larger than smallestUnit");
    }
    if let Some(max) = smallest.max_increment() {
        validate_increment(vm, inc, max, false)?;
    }
    if inc > 1 && largest != smallest && (smallest.is_calendar() || smallest == Unit::Day) {
        return vm.range_error("cannot balance to a larger unit while rounding to an increment of a date unit");
    }
    let zoned = matches!(rel, Relative::Zoned(_));
    let internal = match rel {
        Relative::Zoned(z) => {
            let target = add_zoned(vm, z.ns, &z.tz, z.cal, &d.to_internal(), Overflow::Constrain)?;
            difference_zoned_rounded(vm, z.cal, z.ns, target, &z.tz, largest, inc, smallest, mode)?
        }
        Relative::Plain(date, cal) => {
            let (a, b) = plain_target(vm, cal, date, &d)?;
            difference_plain_rounded(vm, cal, &a, &b, largest, inc, smallest, mode)?
        }
        Relative::None => {
            if d.has_calendar_units() || largest.is_calendar() || smallest.is_calendar() {
                return vm.range_error("relativeTo is required for calendar units");
            }
            let i = d.to_internal_24h();
            let step = smallest.ns() * inc;
            Internal { time: round_to_increment(i.time, step, mode), ..Internal::default() }
        }
    };
    create_duration(vm, if zoned { internal.to_dur_exact(largest) } else { internal.to_dur(largest) })
}

fn total(vm: &mut Vm, d: Dur, total_of: &Value) -> JsResult<Value> {
    let opts = match total_of.view() {
        View::Undefined => return vm.type_error("total requires an options argument"),
        View::Str(_) => Opts::with_key("unit", total_of.clone()),
        other => options_object(vm, &other.to_value())?,
    };
    let rel = get_relative_to(vm, &opts)?;
    let unit = get_unit_option(vm, &opts, "unit")?;
    let unit = match validate_unit(vm, unit, UnitGroup::DateTime, false)? {
        UnitOpt::Unit(u) => u,
        _ => return vm.range_error("unit is required"),
    };
    let value = match rel {
        Relative::Zoned(z) => {
            let target = add_zoned(vm, z.ns, &z.tz, z.cal, &d.to_internal(), Overflow::Constrain)?;
            if unit.is_time() {
                ratio(target - z.ns, unit)
            } else {
                let diff = difference_zoned(vm, z.cal, z.ns, target, &z.tz, unit)?;
                let dt = z.tz.iso_date_time_for(z.ns);
                total_relative(vm, diff, target, &dt, z.cal, Some(Origin { tz: &z.tz, ns: z.ns }), unit)?
            }
        }
        Relative::Plain(date, cal) => {
            let (a, b) = plain_target(vm, cal, date, &d)?;
            if a != b {
                check_plain_limits(vm, &a, &b)?;
            }
            let diff = difference_date_time(cal, &a, &b, unit);
            total_relative(vm, diff, local_epoch_ns(&b), &a, cal, None, unit)?
        }
        Relative::None => {
            if d.has_calendar_units() || unit.is_calendar() {
                return vm.range_error("relativeTo is required for calendar units");
            }
            ratio(d.days * NS_PER_DAY + d.time_ns(), unit)
        }
    };
    Ok(Value::Num(value))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    method::<DurationData>(vm, proto, "round", 1, |vm, d, args| round(vm, d.0, &arg(args, 0)));
    method::<DurationData>(vm, proto, "total", 1, |vm, d, args| total(vm, d.0, &arg(args, 0)));
}
