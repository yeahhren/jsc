mod methods;

use crate::value::View;
use super::cal::{year_month_reference, Cal};
use super::calendar::regulate_date_unbounded;
use super::convert::{calendar_argument, calendar_of_item, optional_calendar};
use super::fields::{era_bits, read_fields, MONTH, MONTH_CODE, YEAR};
use super::getters::{install_date_fields, YEAR_MONTH_NAMES};
use super::host::{brand_of, create, create_from_new_target, def_value_of, define_class, PlainYearMonthData};
use super::iso::IsoDate;
use super::numeric::to_integer_with_truncation;
use super::options::{get_overflow, options_object, Overflow};
use super::parse::parse_year_month;
use super::resolve::{check_year_month, year_month_from_fields};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub const YEAR_MONTH_FIELDS: u16 = YEAR | MONTH | MONTH_CODE;

pub fn year_month_from_parsed(vm: &mut Vm, s: &str) -> JsResult<PlainYearMonthData> {
    let Some(p) = parse_year_month(s) else {
        return vm.range_error("invalid PlainYearMonth string");
    };
    if p.z {
        return vm.range_error("UTC designator is not allowed here");
    }
    let cal = optional_calendar(vm, &p.calendar)?;
    let mut date = IsoDate { year: p.year.unwrap_or(0), month: p.month.unwrap_or(1), day: 1 };
    if !cal.is_iso() {
        let Some(day) = p.day else {
            return vm.range_error("year-month strings for non-ISO calendars require a day");
        };
        date.day = day;
        if !crate::builtins::temporal::iso::date_within_limits(date) {
            return vm.range_error("date is outside the supported range");
        }
        date = year_month_reference(cal, date);
    }
    check_year_month(vm, date)?;
    Ok(PlainYearMonthData(date, cal))
}

pub fn to_plain_year_month(vm: &mut Vm, item: &Value, options: &Value) -> JsResult<PlainYearMonthData> {
    match item.view() {
        View::Obj(o) => {
            if let Some(ym) = brand_of::<PlainYearMonthData>(item) {
                let opts = options_object(vm, options)?;
                get_overflow(vm, &opts)?;
                return Ok(ym);
            }
            let cal = calendar_of_item(vm, o)?;
            let f = read_fields(vm, o, YEAR_MONTH_FIELDS | era_bits(cal), 0, false)?;
            let opts = options_object(vm, options)?;
            let overflow = get_overflow(vm, &opts)?;
            Ok(PlainYearMonthData(year_month_from_fields(vm, cal, &f, overflow)?, cal))
        }
        View::Str(s) => {
            let d = year_month_from_parsed(vm, &s.to_rust())?;
            let opts = options_object(vm, options)?;
            get_overflow(vm, &opts)?;
            Ok(d)
        }
        _ => vm.type_error("PlainYearMonth argument must be an object or string"),
    }
}

pub fn new_plain_year_month(vm: &mut Vm, d: IsoDate, cal: Cal) -> Value {
    create(vm, PlainYearMonthData(d, cal))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (ctor, proto) = define_class::<PlainYearMonthData>(vm, ns, 2, |vm, args, nt| {
        let y = to_integer_with_truncation(vm, &arg(args, 0))?;
        let m = to_integer_with_truncation(vm, &arg(args, 1))?;
        let cal = calendar_argument(vm, &arg(args, 2))?;
        let day = match arg(args, 3).view() {
            View::Undefined => 1,
            v => to_integer_with_truncation(vm, &v.to_value())?,
        };
        let date = regulate_date_unbounded(vm, y, m, day, Overflow::Reject)?;
        check_year_month(vm, date)?;
        create_from_new_target(vm, PlainYearMonthData(date, cal), nt)
    });
    vm.def_fn(&ctor, "from", 1, |vm, _, args, _| {
        let d = to_plain_year_month(vm, &arg(args, 0), &arg(args, 1))?;
        Ok(new_plain_year_month(vm, d.0, d.1))
    });
    vm.def_fn(&ctor, "compare", 2, |vm, _, args, _| {
        let a = to_plain_year_month(vm, &arg(args, 0), &Value::Undefined)?;
        let b = to_plain_year_month(vm, &arg(args, 1), &Value::Undefined)?;
        Ok(Value::Num(a.0.cmp(&b.0) as i32 as f64))
    });
    install_date_fields::<PlainYearMonthData>(vm, &proto, &YEAR_MONTH_NAMES, |d| (d.0, d.1));
    methods::init(vm, &proto);
    def_value_of::<PlainYearMonthData>(vm, &proto);
}
