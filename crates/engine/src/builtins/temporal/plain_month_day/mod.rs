use crate::value::View;
use super::cal::month_day_reference;
use super::calendar::{regulate_date, REFERENCE_YEAR};
use super::convert::{calendar_argument, calendar_of_item, optional_calendar, reject_calendar_or_zone};
use super::fields::{date_fields, era_bits, merge_date_fields, month_day_to_fields, read_fields, YEAR};
use super::format::{calendar_suffix, format_date, format_month_day};
use super::getters::install_date_fields;
use super::host::{
    brand_of, create, create_from_new_target, def_value_of, define_class, method, PlainDateData, PlainMonthDayData,
};
use super::iso::IsoDate;
use super::numeric::to_integer_with_truncation;
use super::options::{get_overflow, get_show_calendar, options_object, Overflow, Show};
use super::parse::parse_month_day;
use super::resolve::{date_from_fields, month_day_from_fields};
use crate::builtins::intl::hooks::{temporal_to_locale_string, Temporal};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn month_day_from_parsed(vm: &mut Vm, s: &str) -> JsResult<PlainMonthDayData> {
    let Some(p) = parse_month_day(s) else {
        return vm.range_error("invalid PlainMonthDay string");
    };
    if p.z {
        return vm.range_error("UTC designator is not allowed here");
    }
    let cal = optional_calendar(vm, &p.calendar)?;
    let mut date = IsoDate { year: REFERENCE_YEAR, month: p.month.unwrap_or(1), day: p.day.unwrap_or(1) };
    if !cal.is_iso() {
        let Some(year) = p.year else {
            return vm.range_error("month-day strings for non-ISO calendars require a year");
        };
        date.year = year;
        if !crate::builtins::temporal::iso::date_within_limits(date) {
            return vm.range_error("date is outside the supported range");
        }
        date = month_day_reference(vm, cal, date)?;
    }
    Ok(PlainMonthDayData(date, cal))
}

pub fn to_plain_month_day(vm: &mut Vm, item: &Value, options: &Value) -> JsResult<PlainMonthDayData> {
    match item.view() {
        View::Obj(o) => {
            if let Some(md) = brand_of::<PlainMonthDayData>(item) {
                let opts = options_object(vm, options)?;
                get_overflow(vm, &opts)?;
                return Ok(md);
            }
            let cal = calendar_of_item(vm, o)?;
            let f = read_fields(vm, o, date_fields(cal), 0, false)?;
            let opts = options_object(vm, options)?;
            let overflow = get_overflow(vm, &opts)?;
            Ok(PlainMonthDayData(month_day_from_fields(vm, cal, &f, overflow)?, cal))
        }
        View::Str(s) => {
            let d = month_day_from_parsed(vm, &s.to_rust())?;
            let opts = options_object(vm, options)?;
            get_overflow(vm, &opts)?;
            Ok(d)
        }
        _ => vm.type_error("PlainMonthDay argument must be an object or string"),
    }
}

fn with(vm: &mut Vm, md: PlainMonthDayData, like: &Value, options: &Value) -> JsResult<Value> {
    let View::Obj(o) = like.view() else {
        return vm.type_error("argument must be an object");
    };
    reject_calendar_or_zone(vm, o)?;
    let p = read_fields(vm, o, date_fields(md.1), 0, true)?;
    let f = merge_date_fields(month_day_to_fields(md.1, md.0), &p);
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let r = month_day_from_fields(vm, md.1, &f, overflow)?;
    Ok(create(vm, PlainMonthDayData(r, md.1)))
}

fn to_string(vm: &mut Vm, md: PlainMonthDayData, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let show = get_show_calendar(vm, &opts)?;
    let full = matches!(show, Show::Always | Show::Critical) || !md.1.is_iso();
    let body = if full { format_date(md.0) } else { format_month_day(md.0) };
    Ok(Value::str(&format!("{body}{}", calendar_suffix(show, md.1))))
}

fn to_plain_date(vm: &mut Vm, md: PlainMonthDayData, item: &Value) -> JsResult<Value> {
    let View::Obj(o) = item.view() else {
        return vm.type_error("argument must be an object");
    };
    let input = read_fields(vm, o, YEAR | era_bits(md.1), 0, false)?;
    let f = merge_date_fields(month_day_to_fields(md.1, md.0), &input);
    let d = date_from_fields(vm, md.1, &f, Overflow::Constrain)?;
    Ok(create(vm, PlainDateData(d, md.1)))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (ctor, proto) = define_class::<PlainMonthDayData>(vm, ns, 2, |vm, args, nt| {
        let m = to_integer_with_truncation(vm, &arg(args, 0))?;
        let d = to_integer_with_truncation(vm, &arg(args, 1))?;
        let cal = calendar_argument(vm, &arg(args, 2))?;
        let year = match arg(args, 3).view() {
            View::Undefined => REFERENCE_YEAR as i128,
            v => to_integer_with_truncation(vm, &v.to_value())?,
        };
        let date = regulate_date(vm, year, m, d, Overflow::Reject)?;
        create_from_new_target(vm, PlainMonthDayData(date, cal), nt)
    });
    install_date_fields::<PlainMonthDayData>(vm, &proto, &["calendarId", "monthCode", "day"], |d| (d.0, d.1));
    type M = PlainMonthDayData;
    vm.def_fn(&ctor, "from", 1, |vm, _, args, _| {
        let d = to_plain_month_day(vm, &arg(args, 0), &arg(args, 1))?;
        Ok(create(vm, d))
    });
    method::<M>(vm, &proto, "with", 1, |vm, d, a| with(vm, d, &arg(a, 0), &arg(a, 1)));
    method::<M>(vm, &proto, "equals", 1, |vm, d, a| {
        let other = to_plain_month_day(vm, &arg(a, 0), &Value::Undefined)?;
        Ok(Value::Bool(d.0 == other.0 && d.1 == other.1))
    });
    method::<M>(vm, &proto, "toString", 0, |vm, d, a| to_string(vm, d, &arg(a, 0)));
    method::<M>(vm, &proto, "toJSON", 0, |vm, d, _| to_string(vm, d, &Value::Undefined));
    method::<M>(vm, &proto, "toLocaleString", 0, |vm, d, a| {
        temporal_to_locale_string(vm, Temporal::PlainMonthDay(d.0, d.1), &arg(a, 0), &arg(a, 1))
    });
    method::<M>(vm, &proto, "toPlainDate", 1, |vm, d, a| to_plain_date(vm, d, &arg(a, 0)));
    def_value_of::<M>(vm, &proto);
}
