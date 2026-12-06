use super::cal::{info, Cal};
use super::calendar::month_code;
use super::host::{getter, Brand};
use super::iso::{day_of_week, day_of_year, days_in_month, days_in_year, is_leap_year, week_of_year, IsoDate};
use crate::object::Obj;
use crate::value::Value;
use crate::vm::Vm;

fn optional_num<N: Into<f64>>(v: Option<N>) -> Value {
    v.map_or(Value::Undefined, |n| Value::Num(n.into()))
}

fn optional_str(v: Option<String>) -> Value {
    v.map_or(Value::Undefined, |s| Value::str(&s))
}

fn iso_value(name: &str, d: IsoDate) -> Value {
    match name {
        "era" | "eraYear" => Value::Undefined,
        "year" => Value::Num(d.year as f64),
        "month" => Value::Num(d.month as f64),
        "monthCode" => Value::str(&month_code(d.month)),
        "day" => Value::Num(d.day as f64),
        "dayOfYear" => Value::Num(day_of_year(d) as f64),
        "weekOfYear" => Value::Num(week_of_year(d).0 as f64),
        "yearOfWeek" => Value::Num(week_of_year(d).1 as f64),
        "daysInMonth" => Value::Num(days_in_month(d.year as i64, d.month) as f64),
        "daysInYear" => Value::Num(days_in_year(d.year as i64) as f64),
        "monthsInYear" => Value::Num(12.0),
        _ => Value::Bool(is_leap_year(d.year as i64)),
    }
}

fn calendar_value(name: &str, d: IsoDate, cal: Cal) -> Value {
    let i = info(cal, d);
    match name {
        "era" => optional_str(i.era),
        "eraYear" => optional_num(i.era_year),
        "year" => Value::Num(i.year as f64),
        "month" => Value::Num(i.month as f64),
        "monthCode" => Value::str(&i.month_code),
        "day" => Value::Num(i.day as f64),
        "dayOfYear" => Value::Num(i.day_of_year as f64),
        "weekOfYear" | "yearOfWeek" => Value::Undefined,
        "daysInMonth" => Value::Num(i.days_in_month as f64),
        "daysInYear" => Value::Num(i.days_in_year as f64),
        "monthsInYear" => Value::Num(i.months_in_year as f64),
        _ => Value::Bool(i.in_leap_year),
    }
}

pub fn install_date_fields<T: Brand>(vm: &mut Vm, proto: &Obj, names: &[&'static str], f: fn(&T) -> (IsoDate, Cal)) {
    for name in names {
        let name: &'static str = name;
        match name {
            "calendarId" => getter::<T>(vm, proto, name, move |_, d| Ok(Value::str(f(&d).1.id()))),
            "dayOfWeek" => getter::<T>(vm, proto, name, move |_, d| Ok(Value::Num(day_of_week(f(&d).0) as f64))),
            "daysInWeek" => getter::<T>(vm, proto, name, |_, _| Ok(Value::Num(7.0))),
            _ => getter::<T>(vm, proto, name, move |_, d| {
                let (date, cal) = f(&d);
                Ok(if cal.is_iso() { iso_value(name, date) } else { calendar_value(name, date, cal) })
            }),
        }
    }
}

pub const DATE_NAMES: [&str; 16] = [
    "calendarId",
    "era",
    "eraYear",
    "year",
    "month",
    "monthCode",
    "day",
    "dayOfWeek",
    "dayOfYear",
    "weekOfYear",
    "yearOfWeek",
    "daysInWeek",
    "daysInMonth",
    "daysInYear",
    "monthsInYear",
    "inLeapYear",
];

pub const YEAR_MONTH_NAMES: [&str; 10] = [
    "calendarId",
    "era",
    "eraYear",
    "year",
    "month",
    "monthCode",
    "daysInMonth",
    "daysInYear",
    "monthsInYear",
    "inLeapYear",
];
