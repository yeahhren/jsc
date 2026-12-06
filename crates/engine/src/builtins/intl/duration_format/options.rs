use super::{DurationFormatData, UnitOption, UNITS};
use crate::builtins::intl::available::read_matcher;
use crate::builtins::intl::locale_list::canonicalize_locale_list;
use crate::builtins::intl::number_format::numbering::allowed_systems;
use crate::builtins::intl::options::{is_type_sequence, Opts};
use crate::builtins::intl::resolve::{resolve_locale, KeyInput};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::Locale;

const DATE_STYLES: &[&str] = &["long", "short", "narrow"];
const TIME_STYLES: &[&str] = &["long", "short", "narrow", "numeric", "2-digit"];
const SUB_STYLES: &[&str] = &["long", "short", "narrow", "numeric"];

fn styles_for(index: usize) -> &'static [&'static str] {
    match index {
        0..=3 => DATE_STYLES,
        4..=6 => TIME_STYLES,
        _ => SUB_STYLES,
    }
}

fn digital_base(index: usize) -> &'static str {
    if index < 4 {
        "short"
    } else {
        "numeric"
    }
}

fn is_numeric_like(style: &str) -> bool {
    matches!(style, "numeric" | "2-digit" | "fractional")
}

fn intern(style: &str) -> &'static str {
    ["long", "short", "narrow", "numeric", "2-digit", "fractional"]
        .iter()
        .copied()
        .find(|s| *s == style)
        .unwrap_or("short")
}

fn unit_options(vm: &mut Vm, opts: &Opts, index: usize, base: &str, prev: &str) -> JsResult<UnitOption> {
    let name = UNITS[index];
    let given = opts.string(vm, name, styles_for(index))?;
    let mut display_default = true;
    let mut style = match given {
        Some(s) => s,
        None if base == "digital" => {
            if index < 4 {
                display_default = false;
            }
            digital_base(index).to_string()
        }
        None if is_numeric_like(prev) => {
            if !matches!(index, 5 | 6) {
                display_default = false;
            }
            "numeric".to_string()
        }
        None => {
            display_default = false;
            base.to_string()
        }
    };
    if style == "numeric" && index >= 7 {
        style = "fractional".to_string();
        display_default = false;
    }
    let display = opts.string_or(
        vm,
        &format!("{name}Display"),
        &["auto", "always"],
        if display_default { "always" } else { "auto" },
    )?;
    if display == "always" && style == "fractional" {
        return vm.range_error("fractional style cannot be combined with display always");
    }
    if prev == "fractional" && style != "fractional" {
        return vm.range_error("style must be numeric after a fractional unit");
    }
    if matches!(prev, "numeric" | "2-digit") {
        if !is_numeric_like(&style) {
            return vm.range_error("style must be numeric after a numeric unit");
        }
        if matches!(index, 5 | 6) {
            style = "2-digit".to_string();
        }
    }
    Ok(UnitOption { style: intern(&style), always: display == "always" })
}

pub fn initialize(vm: &mut Vm, locales: &Value, options: &Value) -> JsResult<DurationFormatData> {
    let requested = canonicalize_locale_list(vm, locales)?;
    let opts = Opts::object(vm, options)?;
    read_matcher(vm, &opts)?;
    let nu = opts.string(vm, "numberingSystem", &[])?;
    if nu.as_deref().is_some_and(|n| !is_type_sequence(n)) {
        return vm.range_error("invalid numberingSystem");
    }
    let nu_key = |l: &Locale| allowed_systems(l);
    let resolved = resolve_locale(&requested, &[KeyInput { key: "nu", option: nu, allowed: &nu_key }]);
    let style = opts.string_or(vm, "style", &["long", "short", "narrow", "digital"], "short")?;
    let mut units = Vec::with_capacity(UNITS.len());
    let mut prev = String::new();
    for index in 0..UNITS.len() {
        let unit = unit_options(vm, &opts, index, &style, &prev)?;
        if (4..=8).contains(&index) {
            prev = unit.style.to_string();
        }
        units.push(unit);
    }
    let fractional_digits = opts.number(vm, "fractionalDigits", 0.0, 9.0)?.map(|n| n as u32);
    Ok(DurationFormatData {
        locale: resolved.locale,
        data_locale: resolved.data_locale,
        numbering: resolved.values[0].clone(),
        style,
        units,
        fractional_digits,
    })
}
