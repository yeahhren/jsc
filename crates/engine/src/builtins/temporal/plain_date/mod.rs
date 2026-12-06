mod methods;

use super::calendar::canonical_calendar;
use super::convert::{calendar_of_item, check_calendar_id};
use super::fields::{read_fields, DATE_FIELDS};
use super::getters::{install_date_fields, DATE_NAMES};
use super::host::{
    brand_of, create, create_from_new_target, define_class, def_value_of, PlainDateData, PlainDateTimeData, ZonedData,
};
use super::iso::{date_within_limits, IsoDate};
use super::numeric::to_integer_with_truncation;
use super::options::{get_overflow, options_object};
use super::parse::parse_date_time;
use super::resolve::date_from_fields;
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn date_from_parsed(vm: &mut Vm, s: &str) -> JsResult<IsoDate> {
    let Some(p) = parse_date_time(s) else {
        return vm.range_error("invalid PlainDate string");
    };
    if p.z {
        return vm.range_error("UTC designator is not allowed here");
    }
    if let Some(cal) = &p.calendar {
        check_calendar_id(vm, cal)?;
    }
    let date = IsoDate { year: p.year.unwrap_or(0), month: p.month.unwrap_or(1), day: p.day.unwrap_or(1) };
    if !date_within_limits(date) {
        return vm.range_error("date is outside the supported range");
    }
    Ok(date)
}

pub fn to_plain_date(vm: &mut Vm, item: &Value, options: &Value) -> JsResult<IsoDate> {
    match item {
        Value::Obj(o) => {
            let existing = if let Some(d) = brand_of::<PlainDateData>(item) {
                Some(d.0)
            } else if let Some(dt) = brand_of::<PlainDateTimeData>(item) {
                Some(dt.0.date)
            } else {
                brand_of::<ZonedData>(item).map(|z| z.tz.iso_date_time_for(z.ns).date)
            };
            if let Some(d) = existing {
                let opts = options_object(vm, options)?;
                get_overflow(vm, &opts)?;
                return Ok(d);
            }
            calendar_of_item(vm, o)?;
            let f = read_fields(vm, o, DATE_FIELDS, 0, false)?;
            let opts = options_object(vm, options)?;
            let overflow = get_overflow(vm, &opts)?;
            date_from_fields(vm, &f, overflow)
        }
        Value::Str(s) => {
            let d = date_from_parsed(vm, &s.to_rust())?;
            let opts = options_object(vm, options)?;
            get_overflow(vm, &opts)?;
            Ok(d)
        }
        _ => vm.type_error("PlainDate argument must be an object or string"),
    }
}

pub fn new_plain_date(vm: &mut Vm, d: IsoDate) -> Value {
    create(vm, PlainDateData(d))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (ctor, proto) = define_class::<PlainDateData>(vm, ns, 3, |vm, args, nt| {
        let y = to_integer_with_truncation(vm, &arg(args, 0))?;
        let m = to_integer_with_truncation(vm, &arg(args, 1))?;
        let d = to_integer_with_truncation(vm, &arg(args, 2))?;
        match arg(args, 3) {
            Value::Undefined => {}
            Value::Str(s) => {
                if canonical_calendar(&s.to_rust()).is_none() {
                    return vm.range_error("unsupported calendar");
                }
            }
            _ => return vm.type_error("calendar must be a string"),
        }
        let date = super::calendar::regulate_date(vm, y, m, d, super::options::Overflow::Reject)?;
        create_from_new_target(vm, PlainDateData(date), nt)
    });
    vm.def_fn(&ctor, "from", 1, |vm, _, args, _| {
        let d = to_plain_date(vm, &arg(args, 0), &arg(args, 1))?;
        Ok(new_plain_date(vm, d))
    });
    vm.def_fn(&ctor, "compare", 2, |vm, _, args, _| {
        let a = to_plain_date(vm, &arg(args, 0), &Value::Undefined)?;
        let b = to_plain_date(vm, &arg(args, 1), &Value::Undefined)?;
        Ok(Value::Num(a.cmp(&b) as i32 as f64))
    });
    install_date_fields::<PlainDateData>(vm, &proto, &DATE_NAMES, |d| d.0);
    methods::init(vm, &proto);
    def_value_of::<PlainDateData>(vm, &proto);
}
