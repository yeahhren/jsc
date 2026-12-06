use super::calendar::{canonical_calendar, regulate_date, REFERENCE_YEAR};
use super::convert::{calendar_of_item, check_calendar_id, reject_calendar_or_zone};
use super::fields::{read_fields, Fields, DATE_FIELDS, YEAR};
use super::format::{calendar_suffix, format_date, format_month_day};
use super::getters::install_date_fields;
use super::host::{brand_of, create, create_from_new_target, define_class, def_value_of, method, PlainDateData, PlainMonthDayData};
use super::iso::IsoDate;
use super::numeric::to_integer_with_truncation;
use super::options::{get_overflow, get_show_calendar, options_object, Overflow, Show};
use super::parse::parse_month_day;
use super::resolve::{date_from_fields, month_day_from_fields};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn month_day_from_parsed(vm: &mut Vm, s: &str) -> JsResult<IsoDate> {
    let Some(p) = parse_month_day(s) else {
        return vm.range_error("invalid PlainMonthDay string");
    };
    if p.z {
        return vm.range_error("UTC designator is not allowed here");
    }
    if let Some(cal) = &p.calendar {
        check_calendar_id(vm, cal)?;
    }
    let date = IsoDate { year: REFERENCE_YEAR, month: p.month.unwrap_or(1), day: p.day.unwrap_or(1) };
    if p.year.is_some() {
        let probe = IsoDate { year: p.year.unwrap_or(0), ..date };
        if !super::iso::date_within_limits(probe) {
            return vm.range_error("date is outside the supported range");
        }
    }
    Ok(date)
}

pub fn to_plain_month_day(vm: &mut Vm, item: &Value, options: &Value) -> JsResult<IsoDate> {
    match item {
        Value::Obj(o) => {
            if let Some(md) = brand_of::<PlainMonthDayData>(item) {
                let opts = options_object(vm, options)?;
                get_overflow(vm, &opts)?;
                return Ok(md.0);
            }
            calendar_of_item(vm, o)?;
            let f = read_fields(vm, o, DATE_FIELDS, 0, false)?;
            let opts = options_object(vm, options)?;
            let overflow = get_overflow(vm, &opts)?;
            month_day_from_fields(vm, &f, overflow)
        }
        Value::Str(s) => {
            let d = month_day_from_parsed(vm, &s.to_rust())?;
            let opts = options_object(vm, options)?;
            get_overflow(vm, &opts)?;
            Ok(d)
        }
        _ => vm.type_error("PlainMonthDay argument must be an object or string"),
    }
}

fn with(vm: &mut Vm, md: IsoDate, like: &Value, options: &Value) -> JsResult<Value> {
    let Value::Obj(o) = like else {
        return vm.type_error("argument must be an object");
    };
    reject_calendar_or_zone(vm, o)?;
    let p = read_fields(vm, o, DATE_FIELDS, 0, true)?;
    let mut f = Fields { day: p.day.or(Some(md.day as i128)), year: p.year, ..Fields::default() };
    if p.month.is_some() || p.month_code.is_some() {
        f.month = p.month;
        f.month_code = p.month_code;
    } else {
        f.month_code = Some((md.month, false));
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let r = month_day_from_fields(vm, &f, overflow)?;
    Ok(create(vm, PlainMonthDayData(r)))
}

fn to_string(vm: &mut Vm, md: IsoDate, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let show = get_show_calendar(vm, &opts)?;
    let body = if matches!(show, Show::Always | Show::Critical) { format_date(md) } else { format_month_day(md) };
    Ok(Value::str(&format!("{body}{}", calendar_suffix(show))))
}

fn to_plain_date(vm: &mut Vm, md: IsoDate, item: &Value) -> JsResult<Value> {
    let Value::Obj(o) = item else {
        return vm.type_error("argument must be an object");
    };
    let input = read_fields(vm, o, YEAR, 0, false)?;
    let f = Fields { month_code: Some((md.month, false)), day: Some(md.day as i128), year: input.year, ..Fields::default() };
    let d = date_from_fields(vm, &f, Overflow::Constrain)?;
    Ok(create(vm, PlainDateData(d)))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (ctor, proto) = define_class::<PlainMonthDayData>(vm, ns, 2, |vm, args, nt| {
        let m = to_integer_with_truncation(vm, &arg(args, 0))?;
        let d = to_integer_with_truncation(vm, &arg(args, 1))?;
        match arg(args, 2) {
            Value::Undefined => {}
            Value::Str(s) => {
                if canonical_calendar(&s.to_rust()).is_none() {
                    return vm.range_error("unsupported calendar");
                }
            }
            _ => return vm.type_error("calendar must be a string"),
        }
        let year = match arg(args, 3) {
            Value::Undefined => REFERENCE_YEAR as i128,
            v => to_integer_with_truncation(vm, &v)?,
        };
        let date = regulate_date(vm, year, m, d, Overflow::Reject)?;
        create_from_new_target(vm, PlainMonthDayData(date), nt)
    });
    install_date_fields::<PlainMonthDayData>(vm, &proto, &["calendarId", "monthCode", "day"], |d| d.0);
    type M = PlainMonthDayData;
    vm.def_fn(&ctor, "from", 1, |vm, _, args, _| {
        let d = to_plain_month_day(vm, &arg(args, 0), &arg(args, 1))?;
        Ok(create(vm, PlainMonthDayData(d)))
    });
    method::<M>(vm, &proto, "with", 1, |vm, d, a| with(vm, d.0, &arg(a, 0), &arg(a, 1)));
    method::<M>(vm, &proto, "equals", 1, |vm, d, a| {
        let other = to_plain_month_day(vm, &arg(a, 0), &Value::Undefined)?;
        Ok(Value::Bool(d.0 == other))
    });
    method::<M>(vm, &proto, "toString", 0, |vm, d, a| to_string(vm, d.0, &arg(a, 0)));
    method::<M>(vm, &proto, "toJSON", 0, |vm, d, _| to_string(vm, d.0, &Value::Undefined));
    method::<M>(vm, &proto, "toLocaleString", 0, |vm, d, _| to_string(vm, d.0, &Value::Undefined));
    method::<M>(vm, &proto, "toPlainDate", 1, |vm, d, a| to_plain_date(vm, d.0, &arg(a, 0)));
    def_value_of::<M>(vm, &proto);
}
