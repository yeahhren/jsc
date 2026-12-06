pub mod convert;
pub mod interpret;
mod methods;
mod strings;

use super::calendar::canonical_calendar;
use super::convert::time_zone_from_id;
use super::format::format_offset_exact;
use super::getters::{install_date_fields, DATE_NAMES};
use super::host::{create_from_new_target, define_class, def_value_of, getter, num_getter, ZonedData};
use super::instant::{bigint_to_epoch, epoch_to_value};
use super::iso::{add_days, IsoDateTime, NS_PER_HOUR, NS_PER_MS};
use super::parse::is_time_zone_identifier;
use crate::builtins::bigint::to_bigint;
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use convert::to_zoned;
use interpret::start_of_day;

pub fn local(z: &ZonedData) -> IsoDateTime {
    z.tz.iso_date_time_for(z.ns)
}

fn hours_in_day(vm: &mut Vm, z: &ZonedData) -> JsResult<Value> {
    let dt = local(z);
    let start = start_of_day(vm, &z.tz, dt.date)?;
    let end = start_of_day(vm, &z.tz, add_days(dt.date, 1))?;
    Ok(Value::Num((end - start) as f64 / NS_PER_HOUR as f64))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (ctor, proto) = define_class::<ZonedData>(vm, ns, 2, |vm, args, nt| {
        let b = to_bigint(vm, &arg(args, 0))?;
        let Value::Str(tz) = arg(args, 1) else {
            return vm.type_error("time zone must be a string");
        };
        let tz_text = tz.to_rust();
        if !is_time_zone_identifier(&tz_text) {
            return vm.range_error("invalid time zone identifier");
        }
        let tz = time_zone_from_id(vm, &tz_text)?;
        match arg(args, 2) {
            Value::Undefined => {}
            Value::Str(s) => {
                if canonical_calendar(&s.to_rust()).is_none() {
                    return vm.range_error("unsupported calendar");
                }
            }
            _ => return vm.type_error("calendar must be a string"),
        }
        let ns = bigint_to_epoch(vm, &b)?;
        create_from_new_target(vm, ZonedData { ns, tz }, nt)
    });
    vm.def_fn(&ctor, "from", 1, |vm, _, args, _| {
        let z = to_zoned(vm, &arg(args, 0), &arg(args, 1))?;
        Ok(super::host::create(vm, z))
    });
    vm.def_fn(&ctor, "compare", 2, |vm, _, args, _| {
        let a = to_zoned(vm, &arg(args, 0), &Value::Undefined)?;
        let b = to_zoned(vm, &arg(args, 1), &Value::Undefined)?;
        Ok(Value::Num(a.ns.cmp(&b.ns) as i32 as f64))
    });
    install_date_fields::<ZonedData>(vm, &proto, &DATE_NAMES, |z| local(z).date);
    num_getter::<ZonedData>(vm, &proto, "hour", |z| local(&z).time.hour as f64);
    num_getter::<ZonedData>(vm, &proto, "minute", |z| local(&z).time.minute as f64);
    num_getter::<ZonedData>(vm, &proto, "second", |z| local(&z).time.second as f64);
    num_getter::<ZonedData>(vm, &proto, "millisecond", |z| local(&z).time.millisecond as f64);
    num_getter::<ZonedData>(vm, &proto, "microsecond", |z| local(&z).time.microsecond as f64);
    num_getter::<ZonedData>(vm, &proto, "nanosecond", |z| local(&z).time.nanosecond as f64);
    num_getter::<ZonedData>(vm, &proto, "epochMilliseconds", |z| z.ns.div_euclid(NS_PER_MS) as f64);
    getter::<ZonedData>(vm, &proto, "epochNanoseconds", |_, z| Ok(epoch_to_value(z.ns)));
    getter::<ZonedData>(vm, &proto, "timeZoneId", |_, z| Ok(Value::str(&z.tz.id())));
    getter::<ZonedData>(vm, &proto, "hoursInDay", |vm, z| hours_in_day(vm, &z));
    num_getter::<ZonedData>(vm, &proto, "offsetNanoseconds", |z| z.tz.offset_ns_at(z.ns) as f64);
    getter::<ZonedData>(vm, &proto, "offset", |_, z| Ok(Value::str(&format_offset_exact(z.tz.offset_ns_at(z.ns)))));
    methods::init(vm, &proto);
    strings::init(vm, &proto);
    def_value_of::<ZonedData>(vm, &proto);
}
