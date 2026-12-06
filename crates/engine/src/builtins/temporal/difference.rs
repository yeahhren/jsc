use super::cal::Cal;
use super::diff::{difference_date_time, difference_zoned};
use super::dur::Internal;
use super::iso::{date_time_within_limits, local_epoch_ns, IsoDateTime};
use super::numeric::ratio_f64;
use super::round::{round_relative, Origin};
use super::timezone::TimeZone;
use super::units::{round_to_increment, RoundingMode, Unit};
use crate::value::JsResult;
use crate::vm::Vm;

pub fn difference_zoned_rounded(
    vm: &mut Vm,
    cal: Cal,
    ns1: i128,
    ns2: i128,
    tz: &TimeZone,
    largest: Unit,
    inc: i128,
    smallest: Unit,
    mode: RoundingMode,
) -> JsResult<Internal> {
    if largest.is_time() {
        let diff = ns2 - ns1;
        return Ok(Internal { time: round_to_increment(diff, smallest.ns() * inc, mode), ..Internal::default() });
    }
    let diff = difference_zoned(vm, cal, ns1, ns2, tz, largest)?;
    if smallest == Unit::Nanosecond && inc == 1 {
        return Ok(diff);
    }
    let dt = tz.iso_date_time_for(ns1);
    round_relative(vm, diff, ns2, &dt, cal, Some(Origin { tz, ns: ns1 }), largest, inc, smallest, mode)
}

pub fn difference_plain_rounded(
    vm: &mut Vm,
    cal: Cal,
    a: &IsoDateTime,
    b: &IsoDateTime,
    largest: Unit,
    inc: i128,
    smallest: Unit,
    mode: RoundingMode,
) -> JsResult<Internal> {
    if a == b {
        return Ok(Internal::default());
    }
    check_plain_limits(vm, a, b)?;
    let diff = difference_date_time(cal, a, b, largest);
    if smallest == Unit::Nanosecond && inc == 1 {
        return Ok(diff);
    }
    round_relative(vm, diff, local_epoch_ns(b), a, cal, None, largest, inc, smallest, mode)
}

pub fn check_plain_limits(vm: &mut Vm, a: &IsoDateTime, b: &IsoDateTime) -> JsResult<()> {
    if !date_time_within_limits(a) || !date_time_within_limits(b) {
        return vm.range_error("date-time is outside the supported range");
    }
    Ok(())
}

pub fn ratio(ns: i128, unit: Unit) -> f64 {
    ratio_f64(ns, unit.ns())
}
