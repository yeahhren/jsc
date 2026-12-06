use super::RelativeTimeData;
use crate::builtins::intl::tag::set_keyword;
use icu_experimental::relativetime::options::{Numeric, RelativeTimeFormatterOptions};
use icu_experimental::relativetime::{RelativeTimeFormatter, RelativeTimeFormatterPreferences};
use icu_locale::Locale;
use std::rc::Rc;

pub const UNITS: [&str; 8] = ["second", "minute", "hour", "day", "week", "month", "quarter", "year"];

pub fn singular(unit: &str) -> Option<&'static str> {
    let base = unit.strip_suffix('s').unwrap_or(unit);
    UNITS.iter().copied().find(|u| *u == base || *u == unit)
}

fn build(
    style: &str,
    unit: &str,
    locale: &Locale,
    options: RelativeTimeFormatterOptions,
) -> Option<RelativeTimeFormatter> {
    use RelativeTimeFormatter as F;
    let prefs: RelativeTimeFormatterPreferences = locale.into();
    match (style, unit) {
        ("short", "second") => F::try_new_short_second(prefs, options).ok(),
        ("short", "minute") => F::try_new_short_minute(prefs, options).ok(),
        ("short", "hour") => F::try_new_short_hour(prefs, options).ok(),
        ("short", "day") => F::try_new_short_day(prefs, options).ok(),
        ("short", "week") => F::try_new_short_week(prefs, options).ok(),
        ("short", "month") => F::try_new_short_month(prefs, options).ok(),
        ("short", "quarter") => F::try_new_short_quarter(prefs, options).ok(),
        ("short", _) => F::try_new_short_year(prefs, options).ok(),
        ("narrow", "second") => F::try_new_narrow_second(prefs, options).ok(),
        ("narrow", "minute") => F::try_new_narrow_minute(prefs, options).ok(),
        ("narrow", "hour") => F::try_new_narrow_hour(prefs, options).ok(),
        ("narrow", "day") => F::try_new_narrow_day(prefs, options).ok(),
        ("narrow", "week") => F::try_new_narrow_week(prefs, options).ok(),
        ("narrow", "month") => F::try_new_narrow_month(prefs, options).ok(),
        ("narrow", "quarter") => F::try_new_narrow_quarter(prefs, options).ok(),
        ("narrow", _) => F::try_new_narrow_year(prefs, options).ok(),
        (_, "second") => F::try_new_long_second(prefs, options).ok(),
        (_, "minute") => F::try_new_long_minute(prefs, options).ok(),
        (_, "hour") => F::try_new_long_hour(prefs, options).ok(),
        (_, "day") => F::try_new_long_day(prefs, options).ok(),
        (_, "week") => F::try_new_long_week(prefs, options).ok(),
        (_, "month") => F::try_new_long_month(prefs, options).ok(),
        (_, "quarter") => F::try_new_long_quarter(prefs, options).ok(),
        _ => F::try_new_long_year(prefs, options).ok(),
    }
}

fn locale_for(data: &RelativeTimeData) -> Locale {
    let mut l = data.data_locale.clone();
    set_keyword(&mut l, "nu", &data.numbering);
    l
}

pub fn formatter_for(data: &RelativeTimeData, unit: &'static str) -> Rc<RelativeTimeFormatter> {
    if let Some(f) = data.cache.borrow().get(unit) {
        return f.clone();
    }
    let numeric = if data.auto { Numeric::Auto } else { Numeric::Always };
    let options = RelativeTimeFormatterOptions::default().with_numeric(numeric);
    let locale = locale_for(data);
    let formatter = build(&data.style, unit, &locale, options)
        .or_else(|| build(&data.style, unit, &Locale::UNKNOWN, options))
        .expect("root relative time data");
    let shared = Rc::new(formatter);
    data.cache.borrow_mut().insert(unit, shared.clone());
    shared
}
