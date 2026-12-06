use super::calendar::{month_code, ISO_ID};
use super::host::{getter, Brand};
use super::iso::{day_of_week, day_of_year, days_in_month, days_in_year, is_leap_year, week_of_year, IsoDate};
use crate::object::Obj;
use crate::value::Value;
use crate::vm::Vm;

pub fn install_date_fields<T: Brand>(vm: &mut Vm, proto: &Obj, names: &[&str], f: fn(&T) -> IsoDate) {
    for name in names {
        match *name {
            "calendarId" => getter::<T>(vm, proto, name, |_, _| Ok(Value::str(ISO_ID))),
            "era" | "eraYear" => getter::<T>(vm, proto, name, |_, _| Ok(Value::Undefined)),
            "year" => getter::<T>(vm, proto, name, move |_, d| Ok(Value::Num(f(&d).year as f64))),
            "month" => getter::<T>(vm, proto, name, move |_, d| Ok(Value::Num(f(&d).month as f64))),
            "monthCode" => getter::<T>(vm, proto, name, move |_, d| Ok(Value::str(&month_code(f(&d).month)))),
            "day" => getter::<T>(vm, proto, name, move |_, d| Ok(Value::Num(f(&d).day as f64))),
            "dayOfWeek" => getter::<T>(vm, proto, name, move |_, d| Ok(Value::Num(day_of_week(f(&d)) as f64))),
            "dayOfYear" => getter::<T>(vm, proto, name, move |_, d| Ok(Value::Num(day_of_year(f(&d)) as f64))),
            "weekOfYear" => getter::<T>(vm, proto, name, move |_, d| Ok(Value::Num(week_of_year(f(&d)).0 as f64))),
            "yearOfWeek" => getter::<T>(vm, proto, name, move |_, d| Ok(Value::Num(week_of_year(f(&d)).1 as f64))),
            "daysInWeek" => getter::<T>(vm, proto, name, |_, _| Ok(Value::Num(7.0))),
            "daysInMonth" => getter::<T>(vm, proto, name, move |_, d| {
                let d = f(&d);
                Ok(Value::Num(days_in_month(d.year as i64, d.month) as f64))
            }),
            "daysInYear" => getter::<T>(vm, proto, name, move |_, d| {
                Ok(Value::Num(days_in_year(f(&d).year as i64) as f64))
            }),
            "monthsInYear" => getter::<T>(vm, proto, name, |_, _| Ok(Value::Num(12.0))),
            _ => getter::<T>(vm, proto, name, move |_, d| Ok(Value::Bool(is_leap_year(f(&d).year as i64)))),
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
