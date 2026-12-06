use super::components::{intern, Components, Defaults, Required};
use super::locale_data::{allowed_calendars, resolved_hour_cycle};
use super::zone;
use super::DateTimeFormatData;
use crate::builtins::intl::available::read_matcher;
use crate::builtins::intl::locale_list::canonicalize_locale_list;
use crate::builtins::intl::number_format::numbering::allowed_systems;
use crate::builtins::intl::options::{is_type_sequence, Opts};
use crate::builtins::intl::resolve::{resolve_locale, KeyInput};
use crate::builtins::intl::tag::canonical_value;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::cell::RefCell;

const TEXT: &[&str] = &["narrow", "short", "long"];
const NUM: &[&str] = &["2-digit", "numeric"];
const MONTH: &[&str] = &["2-digit", "numeric", "narrow", "short", "long"];
const ZONE_NAMES: &[&str] = &["short", "long", "shortOffset", "longOffset", "shortGeneric", "longGeneric"];
const STYLES: &[&str] = &["full", "long", "medium", "short"];
const HOUR_CYCLES: &[&str] = &["h11", "h12", "h23", "h24"];

fn field(vm: &mut Vm, opts: &Opts, name: &str, allowed: &'static [&'static str]) -> JsResult<Option<&'static str>> {
    let value = opts.string(vm, name, allowed)?;
    Ok(value.and_then(|v| intern(allowed, &v)))
}

fn read_components(vm: &mut Vm, opts: &Opts) -> JsResult<Components> {
    let mut c = Components::default();
    c.weekday = field(vm, opts, "weekday", TEXT)?;
    c.era = field(vm, opts, "era", TEXT)?;
    c.year = field(vm, opts, "year", NUM)?;
    c.month = field(vm, opts, "month", MONTH)?;
    c.day = field(vm, opts, "day", NUM)?;
    c.day_period = field(vm, opts, "dayPeriod", TEXT)?;
    c.hour = field(vm, opts, "hour", NUM)?;
    c.minute = field(vm, opts, "minute", NUM)?;
    c.second = field(vm, opts, "second", NUM)?;
    c.fractional = opts.number(vm, "fractionalSecondDigits", 1.0, 3.0)?.map(|n| n as u8);
    c.zone_name = field(vm, opts, "timeZoneName", ZONE_NAMES)?;
    Ok(c)
}

fn has_explicit(c: &Components) -> bool {
    c.has_date() || c.has_time() || c.era.is_some() || c.zone_name.is_some()
}

fn type_sequence(vm: &mut Vm, value: Option<String>, key: &str, what: &str) -> JsResult<Option<String>> {
    match value {
        Some(v) if !is_type_sequence(&v) => vm.range_error(&format!("invalid {what}: {v}")),
        Some(v) => Ok(Some(canonical_value(key, &v))),
        None => Ok(None),
    }
}

pub fn initialize(
    vm: &mut Vm,
    locales: &Value,
    options: &Value,
    required: Required,
    defaults: Defaults,
) -> JsResult<DateTimeFormatData> {
    let requested = canonicalize_locale_list(vm, locales)?;
    let opts = Opts::coerce(vm, options)?;
    read_matcher(vm, &opts)?;
    let calendar = opts.string(vm, "calendar", &[])?;
    let calendar = type_sequence(vm, calendar, "ca", "calendar")?;
    let numbering = opts.string(vm, "numberingSystem", &[])?;
    let numbering = type_sequence(vm, numbering, "nu", "numberingSystem")?;
    let hour12 = opts.boolean(vm, "hour12")?;
    let hour_cycle = opts.string(vm, "hourCycle", HOUR_CYCLES)?;
    let hour_cycle = if hour12.is_some() { Some(String::new()) } else { hour_cycle };
    let zone_value = opts.raw(vm, "timeZone")?;
    let ca_allowed = |l: &icu_locale::Locale| allowed_calendars(l);
    let hc_allowed = |_: &icu_locale::Locale| {
        let mut v = vec![String::new()];
        v.extend(HOUR_CYCLES.iter().map(|s| s.to_string()));
        v
    };
    let nu_allowed = |l: &icu_locale::Locale| allowed_systems(l);
    let resolved = resolve_locale(
        &requested,
        &[
            KeyInput { key: "ca", option: calendar, allowed: &ca_allowed },
            KeyInput { key: "hc", option: hour_cycle, allowed: &hc_allowed },
            KeyInput { key: "nu", option: numbering, allowed: &nu_allowed },
        ],
    );
    let zone = if zone_value.is_undefined() {
        zone::system_zone()
    } else {
        let text = vm.to_string(&zone_value)?.to_rust();
        zone::resolve(vm, &text)?
    };
    let explicit = read_components(vm, &opts)?;
    opts.string(vm, "formatMatcher", &["basic", "best fit"])?;
    let date_style = field(vm, &opts, "dateStyle", STYLES)?;
    let time_style = field(vm, &opts, "timeStyle", STYLES)?;
    if date_style.is_some() || time_style.is_some() {
        if has_explicit(&explicit) {
            return vm.type_error("dateStyle and timeStyle cannot be combined with explicit components");
        }
        if required == Required::Date && time_style.is_some() {
            return vm.type_error("timeStyle is not allowed here");
        }
        if required == Required::Time && date_style.is_some() {
            return vm.type_error("dateStyle is not allowed here");
        }
    }
    let hour_cycle = resolved_hour_cycle(&resolved.data_locale, hour12, &resolved.values[1]);
    Ok(DateTimeFormatData {
        locale: resolved.locale,
        data_locale: resolved.data_locale,
        calendar: resolved.values[0].clone(),
        numbering: resolved.values[2].clone(),
        hour_cycle,
        zone,
        explicit,
        date_style,
        time_style,
        required,
        defaults,
        bound: RefCell::new(None),
        built: RefCell::new(Default::default()),
    })
}
