mod methods;

use crate::value::View;
use super::cal::Cal;
use super::calendar::{regulate_date, regulate_time};
use super::convert::{calendar_argument, calendar_of_item, optional_calendar};
use super::fields::{date_fields, read_fields, TIME_FIELDS};
use super::getters::{install_date_fields, DATE_NAMES};
use super::host::{
    brand_of, create, create_from_new_target, def_value_of, define_class, num_getter, PlainDateData, PlainDateTimeData,
    ZonedData,
};
use super::iso::{date_time_within_limits, IsoDate, IsoDateTime, IsoTime};
use super::numeric::to_integer_with_truncation;
use super::options::{get_overflow, options_object, Overflow};
use super::parse::parse_date_time;
use super::resolve::date_time_from_fields;
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn checked(vm: &mut Vm, dt: IsoDateTime) -> JsResult<IsoDateTime> {
    if !date_time_within_limits(&dt) {
        return vm.range_error("date-time is outside the supported range");
    }
    Ok(dt)
}

pub fn date_time_from_parsed(vm: &mut Vm, s: &str) -> JsResult<PlainDateTimeData> {
    let Some(p) = parse_date_time(s) else {
        return vm.range_error("invalid PlainDateTime string");
    };
    if p.z {
        return vm.range_error("UTC designator is not allowed here");
    }
    let cal = optional_calendar(vm, &p.calendar)?;
    let date = IsoDate { year: p.year.unwrap_or(0), month: p.month.unwrap_or(1), day: p.day.unwrap_or(1) };
    let dt = checked(vm, IsoDateTime { date, time: p.time.unwrap_or(IsoTime::MIDNIGHT) })?;
    Ok(PlainDateTimeData(dt, cal))
}

pub fn to_plain_date_time(vm: &mut Vm, item: &Value, options: &Value) -> JsResult<PlainDateTimeData> {
    match item.view() {
        View::Obj(o) => {
            let existing = if let Some(dt) = brand_of::<PlainDateTimeData>(item) {
                Some(dt)
            } else if let Some(z) = brand_of::<ZonedData>(item) {
                Some(PlainDateTimeData(z.tz.iso_date_time_for(z.ns), z.cal))
            } else {
                brand_of::<PlainDateData>(item).map(|d| PlainDateTimeData(IsoDateTime::midnight(d.0), d.1))
            };
            if let Some(dt) = existing {
                let opts = options_object(vm, options)?;
                get_overflow(vm, &opts)?;
                checked(vm, dt.0)?;
                return Ok(dt);
            }
            let cal = calendar_of_item(vm, o)?;
            let f = read_fields(vm, o, date_fields(cal) | TIME_FIELDS, 0, false)?;
            let opts = options_object(vm, options)?;
            let overflow = get_overflow(vm, &opts)?;
            Ok(PlainDateTimeData(date_time_from_fields(vm, cal, &f, overflow)?, cal))
        }
        View::Str(s) => {
            let dt = date_time_from_parsed(vm, &s.to_rust())?;
            let opts = options_object(vm, options)?;
            get_overflow(vm, &opts)?;
            Ok(dt)
        }
        _ => vm.type_error("PlainDateTime argument must be an object or string"),
    }
}

pub fn new_plain_date_time(vm: &mut Vm, dt: IsoDateTime, cal: Cal) -> Value {
    create(vm, PlainDateTimeData(dt, cal))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (ctor, proto) = define_class::<PlainDateTimeData>(vm, ns, 3, |vm, args, nt| {
        let mut parts = [0i128; 9];
        for (i, slot) in parts.iter_mut().enumerate() {
            let v = arg(args, i);
            if i < 3 || !v.is_undefined() {
                *slot = to_integer_with_truncation(vm, &v)?;
            }
        }
        let cal = calendar_argument(vm, &arg(args, 9))?;
        let date = regulate_date(vm, parts[0], parts[1], parts[2], Overflow::Reject)?;
        let time = regulate_time(vm, [parts[3], parts[4], parts[5], parts[6], parts[7], parts[8]], Overflow::Reject)?;
        let dt = checked(vm, IsoDateTime { date, time })?;
        create_from_new_target(vm, PlainDateTimeData(dt, cal), nt)
    });
    vm.def_fn(&ctor, "from", 1, |vm, _, args, _| {
        let dt = to_plain_date_time(vm, &arg(args, 0), &arg(args, 1))?;
        Ok(new_plain_date_time(vm, dt.0, dt.1))
    });
    vm.def_fn(&ctor, "compare", 2, |vm, _, args, _| {
        let a = to_plain_date_time(vm, &arg(args, 0), &Value::Undefined)?;
        let b = to_plain_date_time(vm, &arg(args, 1), &Value::Undefined)?;
        Ok(Value::Num(a.0.cmp(&b.0) as i32 as f64))
    });
    install_date_fields::<PlainDateTimeData>(vm, &proto, &DATE_NAMES, |d| (d.0.date, d.1));
    num_getter::<PlainDateTimeData>(vm, &proto, "hour", |t| t.0.time.hour as f64);
    num_getter::<PlainDateTimeData>(vm, &proto, "minute", |t| t.0.time.minute as f64);
    num_getter::<PlainDateTimeData>(vm, &proto, "second", |t| t.0.time.second as f64);
    num_getter::<PlainDateTimeData>(vm, &proto, "millisecond", |t| t.0.time.millisecond as f64);
    num_getter::<PlainDateTimeData>(vm, &proto, "microsecond", |t| t.0.time.microsecond as f64);
    num_getter::<PlainDateTimeData>(vm, &proto, "nanosecond", |t| t.0.time.nanosecond as f64);
    methods::init(vm, &proto);
    def_value_of::<PlainDateTimeData>(vm, &proto);
}
