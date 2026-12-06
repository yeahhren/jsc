use super::diff::{difference_date_time, difference_zoned};
use super::dur::Internal;
use super::iso::{local_epoch_ns, IsoDateTime};
use super::round::round_relative;
use super::timezone::TimeZone;
use super::units::{round_to_increment, RoundingMode, Unit};
use crate::value::JsResult;
use crate::vm::Vm;

pub fn difference_zoned_rounded(
    vm: &mut Vm,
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
    let diff = difference_zoned(vm, ns1, ns2, tz, largest)?;
    if smallest == Unit::Nanosecond && inc == 1 {
        return Ok(diff);
    }
    let dt = tz.iso_date_time_for(ns1);
    round_relative(vm, diff, ns2, &dt, Some(tz), largest, inc, smallest, mode)
}

pub fn difference_plain_rounded(
    vm: &mut Vm,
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
    let diff = difference_date_time(a, b, largest);
    if smallest == Unit::Nanosecond && inc == 1 {
        return Ok(diff);
    }
    round_relative(vm, diff, local_epoch_ns(b), a, None, largest, inc, smallest, mode)
}

pub fn ratio(ns: i128, unit: Unit) -> f64 {
    let len = unit.ns();
    (ns / len) as f64 + (ns % len) as f64 / len as f64
}
