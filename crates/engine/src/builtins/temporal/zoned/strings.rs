use crate::builtins::intl::hooks::{temporal_to_locale_string, Temporal};
use crate::builtins::temporal::format::{calendar_suffix, format_date_time, format_offset_rounded};
use crate::builtins::temporal::host::{method, ZonedData};
use crate::builtins::temporal::options::{
    finish_precision, get_fractional_digits, get_show, get_show_calendar, options_object, read_mode_and_unit, Show,
};
use crate::builtins::temporal::timezone::is_valid_epoch_ns;
use crate::builtins::temporal::units::round_to_increment_as_if_positive;
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn to_string(vm: &mut Vm, z: ZonedData, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let show_calendar = get_show_calendar(vm, &opts)?;
    let digits = get_fractional_digits(vm, &opts)?;
    let show_offset = get_show(vm, &opts, "offset", &["auto", "never"])?;
    let (mode, smallest) = read_mode_and_unit(vm, &opts)?;
    let show_zone = get_show(vm, &opts, "timeZoneName", &["auto", "never", "critical"])?;
    let prec = finish_precision(vm, smallest, digits)?;
    let ns = round_to_increment_as_if_positive(z.ns, prec.unit.ns() * prec.increment, mode);
    if !is_valid_epoch_ns(ns) {
        return vm.range_error("rounded value is outside the representable range");
    }
    let offset = z.tz.offset_ns_at(ns);
    let dt = z.tz.iso_date_time_for(ns);
    let mut out = format_date_time(&dt, prec.precision);
    if show_offset != Show::Never {
        out.push_str(&format_offset_rounded(offset));
    }
    match show_zone {
        Show::Never => {}
        Show::Critical => out.push_str(&format!("[!{}]", z.tz.id())),
        _ => out.push_str(&format!("[{}]", z.tz.id())),
    }
    out.push_str(&calendar_suffix(show_calendar, z.cal));
    Ok(Value::str(&out))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    method::<ZonedData>(vm, proto, "toString", 0, |vm, z, a| to_string(vm, z, &arg(a, 0)));
    method::<ZonedData>(vm, proto, "toJSON", 0, |vm, z, _| to_string(vm, z, &Value::Undefined));
    method::<ZonedData>(vm, proto, "toLocaleString", 0, |vm, z, a| {
        temporal_to_locale_string(vm, Temporal::Zoned(z.ns, z.tz, z.cal), &arg(a, 0), &arg(a, 1))
    });
}
