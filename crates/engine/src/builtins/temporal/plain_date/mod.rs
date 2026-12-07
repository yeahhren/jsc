mod methods;

use crate::value::View;
use super::cal::Cal;
use super::convert::{calendar_argument, calendar_of_item, optional_calendar};
use super::fields::{date_fields, read_fields};
use super::getters::{install_date_fields, DATE_NAMES};
use super::host::{
    brand_of, create, create_from_new_target, def_value_of, define_class, PlainDateData, PlainDateTimeData, ZonedData,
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

pub fn date_from_parsed(vm: &mut Vm, s: &str) -> JsResult<PlainDateData> {
    let Some(p) = parse_date_time(s) else {
        return vm.range_error("invalid PlainDate string");
    };
    if p.z {
        return vm.range_error("UTC designator is not allowed here");
    }
    let cal = optional_calendar(vm, &p.calendar)?;
    let date = IsoDate { year: p.year.unwrap_or(0), month: p.month.unwrap_or(1), day: p.day.unwrap_or(1) };
    if !date_within_limits(date) {
        return vm.range_error("date is outside the supported range");
    }
    Ok(PlainDateData(date, cal))
}

pub fn to_plain_date(vm: &mut Vm, item: &Value, options: &Value) -> JsResult<PlainDateData> {
    match item.view() {
        View::Obj(o) => {
            let existing = if let Some(d) = brand_of::<PlainDateData>(item) {
                Some(d)
            } else if let Some(dt) = brand_of::<PlainDateTimeData>(item) {
                Some(PlainDateData(dt.0.date, dt.1))
            } else {
                brand_of::<ZonedData>(item).map(|z| PlainDateData(z.tz.iso_date_time_for(z.ns).date, z.cal))
            };
            if let Some(d) = existing {
                let opts = options_object(vm, options)?;
                get_overflow(vm, &opts)?;
                return Ok(d);
            }
            let cal = calendar_of_item(vm, o)?;
            let f = read_fields(vm, o, date_fields(cal), 0, false)?;
            let opts = options_object(vm, options)?;
            let overflow = get_overflow(vm, &opts)?;
            Ok(PlainDateData(date_from_fields(vm, cal, &f, overflow)?, cal))
        }
        View::Str(s) => {
            let d = date_from_parsed(vm, &s.to_rust())?;
            let opts = options_object(vm, options)?;
            get_overflow(vm, &opts)?;
            Ok(d)
        }
        _ => vm.type_error("PlainDate argument must be an object or string"),
    }
}

pub fn new_plain_date(vm: &mut Vm, d: IsoDate, cal: Cal) -> Value {
    create(vm, PlainDateData(d, cal))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (ctor, proto) = define_class::<PlainDateData>(vm, ns, 3, |vm, args, nt| {
        let y = to_integer_with_truncation(vm, &arg(args, 0))?;
        let m = to_integer_with_truncation(vm, &arg(args, 1))?;
        let d = to_integer_with_truncation(vm, &arg(args, 2))?;
        let cal = calendar_argument(vm, &arg(args, 3))?;
        let date = super::calendar::regulate_date(vm, y, m, d, super::options::Overflow::Reject)?;
        create_from_new_target(vm, PlainDateData(date, cal), nt)
    });
    vm.def_fn(&ctor, "from", 1, |vm, _, args, _| {
        let d = to_plain_date(vm, &arg(args, 0), &arg(args, 1))?;
        Ok(new_plain_date(vm, d.0, d.1))
    });
    vm.def_fn(&ctor, "compare", 2, |vm, _, args, _| {
        let a = to_plain_date(vm, &arg(args, 0), &Value::Undefined)?;
        let b = to_plain_date(vm, &arg(args, 1), &Value::Undefined)?;
        Ok(Value::Num(a.0.cmp(&b.0) as i32 as f64))
    });
    install_date_fields::<PlainDateData>(vm, &proto, &DATE_NAMES, |d| (d.0, d.1));
    methods::init(vm, &proto);
    def_value_of::<PlainDateData>(vm, &proto);
}
