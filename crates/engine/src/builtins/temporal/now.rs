use super::cal::Cal;
use super::convert::time_zone_from_value;
use super::host::{create, InstantData, PlainDateData, PlainDateTimeData, PlainTimeData, ZonedData};
use super::timezone::TimeZone;
use crate::builtins::arraybuffer::def_tag;
use crate::native::arg;
use crate::object::Obj;
use crate::property::HIDDEN;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::time::{SystemTime, UNIX_EPOCH};

fn now_ns() -> i128 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    }
}

fn zone_arg(vm: &mut Vm, v: &Value) -> JsResult<TimeZone> {
    if v.is_undefined() {
        return Ok(TimeZone::utc());
    }
    time_zone_from_value(vm, v)
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let now = vm.new_object();
    def_tag(vm, &now, "Temporal.Now");
    vm.def_fn(&now, "timeZoneId", 0, |_, _, _, _| Ok(Value::str(&TimeZone::utc().id())));
    vm.def_fn(&now, "instant", 0, |vm, _, _, _| Ok(create(vm, InstantData(now_ns()))));
    vm.def_fn(&now, "plainDateTimeISO", 0, |vm, _, args, _| {
        let tz = zone_arg(vm, &arg(args, 0))?;
        Ok(create(vm, PlainDateTimeData(tz.iso_date_time_for(now_ns()), Cal::Iso)))
    });
    vm.def_fn(&now, "plainDateISO", 0, |vm, _, args, _| {
        let tz = zone_arg(vm, &arg(args, 0))?;
        Ok(create(vm, PlainDateData(tz.iso_date_time_for(now_ns()).date, Cal::Iso)))
    });
    vm.def_fn(&now, "plainTimeISO", 0, |vm, _, args, _| {
        let tz = zone_arg(vm, &arg(args, 0))?;
        Ok(create(vm, PlainTimeData(tz.iso_date_time_for(now_ns()).time)))
    });
    vm.def_fn(&now, "zonedDateTimeISO", 0, |vm, _, args, _| {
        let tz = zone_arg(vm, &arg(args, 0))?;
        Ok(create(vm, ZonedData { ns: now_ns(), tz, cal: Cal::Iso }))
    });
    ns.set_raw("Now", Value::Obj(now), HIDDEN);
}
