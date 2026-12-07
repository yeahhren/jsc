mod methods;

use crate::value::View;
use super::calendar::regulate_time;
use super::fields::{read_fields, TIME_FIELDS};
use super::host::{
    brand_of, create, create_from_new_target, define_class, def_value_of, num_getter, PlainDateTimeData, PlainTimeData,
    ZonedData,
};
use super::iso::IsoTime;
use super::numeric::to_integer_with_truncation;
use super::options::{get_overflow, options_object, Overflow};
use super::parse::parse_time_string;
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn time_from_string(vm: &mut Vm, s: &str) -> JsResult<IsoTime> {
    let Some(p) = parse_time_string(s) else {
        return vm.range_error("invalid PlainTime string");
    };
    if p.z {
        return vm.range_error("UTC designator is not allowed for PlainTime");
    }
    match p.time {
        Some(t) => Ok(t),
        None => vm.range_error("time is required"),
    }
}

pub fn to_plain_time(vm: &mut Vm, item: &Value, options: &Value) -> JsResult<IsoTime> {
    match item.view() {
        View::Obj(o) => {
            let existing = if let Some(t) = brand_of::<PlainTimeData>(item) {
                Some(t.0)
            } else if let Some(dt) = brand_of::<PlainDateTimeData>(item) {
                Some(dt.0.time)
            } else {
                brand_of::<ZonedData>(item).map(|z| z.tz.iso_date_time_for(z.ns).time)
            };
            if let Some(t) = existing {
                let opts = options_object(vm, options)?;
                get_overflow(vm, &opts)?;
                return Ok(t);
            }
            let f = read_fields(vm, o, TIME_FIELDS, 0, true)?;
            let opts = options_object(vm, options)?;
            let overflow = get_overflow(vm, &opts)?;
            regulate_time(vm, f.time_parts(), overflow)
        }
        View::Str(s) => {
            let t = time_from_string(vm, &s.to_rust())?;
            let opts = options_object(vm, options)?;
            get_overflow(vm, &opts)?;
            Ok(t)
        }
        _ => vm.type_error("PlainTime argument must be an object or string"),
    }
}

pub fn new_plain_time(vm: &mut Vm, t: IsoTime) -> Value {
    create(vm, PlainTimeData(t))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (ctor, proto) = define_class::<PlainTimeData>(vm, ns, 0, |vm, args, nt| {
        let mut parts = [0i128; 6];
        for (i, slot) in parts.iter_mut().enumerate() {
            let v = arg(args, i);
            if !v.is_undefined() {
                *slot = to_integer_with_truncation(vm, &v)?;
            }
        }
        let t = regulate_time(vm, parts, Overflow::Reject)?;
        create_from_new_target(vm, PlainTimeData(t), nt)
    });
    vm.def_fn(&ctor, "from", 1, |vm, _, args, _| {
        let t = to_plain_time(vm, &arg(args, 0), &arg(args, 1))?;
        Ok(new_plain_time(vm, t))
    });
    vm.def_fn(&ctor, "compare", 2, |vm, _, args, _| {
        let a = to_plain_time(vm, &arg(args, 0), &Value::Undefined)?;
        let b = to_plain_time(vm, &arg(args, 1), &Value::Undefined)?;
        Ok(Value::Num(a.cmp(&b) as i32 as f64))
    });
    num_getter::<PlainTimeData>(vm, &proto, "hour", |t| t.0.hour as f64);
    num_getter::<PlainTimeData>(vm, &proto, "minute", |t| t.0.minute as f64);
    num_getter::<PlainTimeData>(vm, &proto, "second", |t| t.0.second as f64);
    num_getter::<PlainTimeData>(vm, &proto, "millisecond", |t| t.0.millisecond as f64);
    num_getter::<PlainTimeData>(vm, &proto, "microsecond", |t| t.0.microsecond as f64);
    num_getter::<PlainTimeData>(vm, &proto, "nanosecond", |t| t.0.nanosecond as f64);
    methods::init(vm, &proto);
    def_value_of::<PlainTimeData>(vm, &proto);
}
