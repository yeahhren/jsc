use crate::value::View;
use super::convert::{create_duration, read_duration_fields, to_duration, validated};
use super::relative::{get_relative_to, Relative};
use crate::builtins::temporal::arith::{add_date, add_zoned};
use crate::builtins::temporal::dur::Dur;
use crate::builtins::temporal::format::format_duration;
use crate::builtins::temporal::host::{method, DurationData};
use crate::builtins::temporal::iso::{date_epoch_days, NS_PER_DAY};
use crate::builtins::temporal::options::{get_string_options, options_object, Overflow, Precision};
use crate::builtins::temporal::units::{round_to_increment, Unit};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn total_ns_with_days(vm: &mut Vm, d: &Dur, base: &Relative) -> JsResult<i128> {
    let days = match base {
        Relative::Plain(date, cal) => {
            let end = add_date(vm, *cal, *date, d.years, d.months, d.weeks, d.days, Overflow::Constrain)?;
            (date_epoch_days(end) - date_epoch_days(*date)) as i128
        }
        _ => d.days,
    };
    let total = days * NS_PER_DAY + d.time_ns();
    if total.abs() >= (1i128 << 53) * 1_000_000_000 {
        return vm.range_error("duration is out of range");
    }
    Ok(total)
}

pub fn compare(vm: &mut Vm, _this: &Value, args: &[Value], _nt: Option<&Obj>) -> JsResult<Value> {
    let one = to_duration(vm, &arg(args, 0))?;
    let two = to_duration(vm, &arg(args, 1))?;
    let opts = options_object(vm, &arg(args, 2))?;
    let rel = get_relative_to(vm, &opts)?;
    if one == two {
        return Ok(Value::Num(0.0));
    }
    let calendar = one.has_calendar_units() || two.has_calendar_units();
    let (a, b) = match &rel {
        Relative::Zoned(z) if calendar || one.days != 0 || two.days != 0 => {
            let a = add_zoned(vm, z.ns, &z.tz, z.cal, &one.to_internal(), Overflow::Constrain)?;
            let b = add_zoned(vm, z.ns, &z.tz, z.cal, &two.to_internal(), Overflow::Constrain)?;
            (a, b)
        }
        _ if calendar => {
            let base = match &rel {
                Relative::Zoned(z) => Relative::Plain(z.tz.iso_date_time_for(z.ns).date, z.cal),
                Relative::Plain(d, cal) => Relative::Plain(*d, *cal),
                Relative::None => return vm.range_error("relativeTo is required for calendar units"),
            };
            (total_ns_with_days(vm, &one, &base)?, total_ns_with_days(vm, &two, &base)?)
        }
        _ => (one.days * NS_PER_DAY + one.time_ns(), two.days * NS_PER_DAY + two.time_ns()),
    };
    Ok(Value::Num(match a.cmp(&b) {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    }))
}

fn add_or_subtract(vm: &mut Vm, d: Dur, other: &Value, negate: bool) -> JsResult<Value> {
    let mut o = to_duration(vm, other)?;
    if negate {
        o = o.negated();
    }
    let largest = d.default_largest_unit().max(o.default_largest_unit());
    if largest.is_calendar() {
        return vm.range_error("years, months and weeks require relativeTo");
    }
    let a = d.to_internal_24h();
    let b = o.to_internal_24h();
    let sum = crate::builtins::temporal::dur::Internal { time: a.time + b.time, ..Default::default() };
    create_duration(vm, sum.to_dur(largest))
}

fn to_string(vm: &mut Vm, d: Dur, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let (mode, prec) = get_string_options(vm, &opts)?;
    if prec.precision == Precision::Minute {
        return vm.range_error("smallestUnit minute is not allowed here");
    }
    let mut out = d;
    if prec.unit != Unit::Nanosecond || prec.increment != 1 {
        let largest = d.default_largest_unit().max(Unit::Second);
        let mut internal = d.to_internal();
        internal.time = round_to_increment(internal.time, prec.unit.ns() * prec.increment, mode);
        out = validated(vm, internal.to_dur(largest))?;
    }
    Ok(Value::str(&format_duration(&out, prec.precision)))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    method::<DurationData>(vm, proto, "with", 1, |vm, d, args| {
        let binding = arg(args, 0);
        let View::Obj(o) = binding.view() else {
            return vm.type_error("duration-like must be an object");
        };
        let r = read_duration_fields(vm, &o, Some(d.0))?;
        create_duration(vm, r)
    });
    method::<DurationData>(vm, proto, "negated", 0, |vm, d, _| create_duration(vm, d.0.negated()));
    method::<DurationData>(vm, proto, "abs", 0, |vm, d, _| create_duration(vm, d.0.abs()));
    method::<DurationData>(vm, proto, "add", 1, |vm, d, args| add_or_subtract(vm, d.0, &arg(args, 0), false));
    method::<DurationData>(vm, proto, "subtract", 1, |vm, d, args| add_or_subtract(vm, d.0, &arg(args, 0), true));
    method::<DurationData>(vm, proto, "toString", 0, |vm, d, args| to_string(vm, d.0, &arg(args, 0)));
    method::<DurationData>(vm, proto, "toJSON", 0, |_, d, _| Ok(Value::str(&format_duration(&d.0, Precision::Auto))));
    method::<DurationData>(vm, proto, "toLocaleString", 0, |vm, d, a| {
        crate::builtins::intl::hooks::duration_to_locale_string(vm, &d.0, &arg(a, 0), &arg(a, 1))
    });
}
