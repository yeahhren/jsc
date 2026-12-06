use crate::builtins::intl::data::lists::CALENDARS;
use icu_datetime::fieldsets::T;
use icu_datetime::input::Time;
use icu_datetime::{DateTimeFormatterPreferences, NoCalendarFormatter};
use icu_locale::{Locale, LocaleExpander};
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use writeable::Writeable;

thread_local! {
    static HOUR_CYCLES: RefCell<FxHashMap<String, &'static str>> = RefCell::new(FxHashMap::default());
}

pub fn default_calendar(locale: &Locale) -> &'static str {
    let mut id = locale.id.clone();
    if id.region.is_none() {
        LocaleExpander::new_extended().maximize(&mut id);
    }
    match id.region.as_ref().map(|r| r.as_str()) {
        Some("TH") => "buddhist",
        Some("AF") | Some("IR") => "persian",
        _ => "gregory",
    }
}

pub fn allowed_calendars(locale: &Locale) -> Vec<String> {
    let default = default_calendar(locale);
    let mut list = vec![default.to_string()];
    list.extend(CALENDARS.iter().filter(|c| **c != default).map(|c| c.to_string()));
    list
}

fn symbol_cycle(pattern: &str) -> &'static str {
    let mut quoted = false;
    for ch in pattern.chars() {
        match ch {
            '\'' => quoted = !quoted,
            'h' if !quoted => return "h12",
            'K' if !quoted => return "h11",
            'H' if !quoted => return "h23",
            'k' if !quoted => return "h24",
            _ => {}
        }
    }
    "h23"
}

fn probe(locale: &Locale) -> &'static str {
    let mut plain = locale.clone();
    plain.extensions.unicode.clear();
    let prefs = DateTimeFormatterPreferences::from(&plain);
    let Ok(formatter) = NoCalendarFormatter::try_new(prefs, T::short()) else {
        return "h23";
    };
    let Ok(time) = Time::try_new(13, 0, 0, 0) else {
        return "h23";
    };
    symbol_cycle(&formatter.format(&time).pattern().write_to_string())
}

pub fn default_hour_cycle(locale: &Locale) -> &'static str {
    let key = locale.id.to_string();
    if let Some(found) = HOUR_CYCLES.with(|m| m.borrow().get(&key).copied()) {
        return found;
    }
    let value = probe(locale);
    HOUR_CYCLES.with(|m| m.borrow_mut().insert(key, value));
    value
}

fn twelve_hour(locale: &Locale) -> &'static str {
    if locale.id.language.as_str() == "ja" {
        "h11"
    } else {
        "h12"
    }
}

pub fn resolved_hour_cycle(locale: &Locale, hour12: Option<bool>, extension: &str) -> &'static str {
    match hour12 {
        Some(true) => twelve_hour(locale),
        Some(false) => "h23",
        None => match extension {
            "h11" => "h11",
            "h12" => "h12",
            "h23" => "h23",
            "h24" => "h24",
            _ => default_hour_cycle(locale),
        },
    }
}
