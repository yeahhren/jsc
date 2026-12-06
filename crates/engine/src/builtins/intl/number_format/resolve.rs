use super::digits::read_digits;
use super::numbering::allowed_systems;
use super::settings::{Grouping, Notation, Settings, SignDisplay, Style};
use super::{currency, units};
use crate::builtins::intl::available::read_matcher;
use crate::builtins::intl::locale_list::canonicalize_locale_list;
use crate::builtins::intl::options::{is_type_sequence, Opts};
use crate::builtins::intl::resolve::{resolve_locale, KeyInput};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn read_unit_options(vm: &mut Vm, opts: &Opts, s: &mut Settings) -> JsResult<()> {
    let style = opts.string_or(vm, "style", &["decimal", "percent", "currency", "unit"], "decimal")?;
    s.style = match style.as_str() {
        "percent" => Style::Percent,
        "currency" => Style::Currency,
        "unit" => Style::Unit,
        _ => Style::Decimal,
    };
    let code = opts.string(vm, "currency", &[])?;
    if let Some(c) = &code {
        if !currency::is_well_formed(c) {
            return vm.range_error("invalid currency code");
        }
    }
    if s.style == Style::Currency && code.is_none() {
        return vm.type_error("currency style requires the currency option");
    }
    s.currency_display =
        opts.string_or(vm, "currencyDisplay", &["code", "symbol", "narrowSymbol", "name"], "symbol")?;
    s.currency_sign = opts.string_or(vm, "currencySign", &["standard", "accounting"], "standard")?;
    let unit = opts.string(vm, "unit", &[])?;
    if let Some(u) = &unit {
        if !units::is_valid(u) {
            return vm.range_error("invalid unit identifier");
        }
    }
    if s.style == Style::Unit && unit.is_none() {
        return vm.type_error("unit style requires the unit option");
    }
    s.unit_display = opts.string_or(vm, "unitDisplay", &["short", "narrow", "long"], "short")?;
    s.currency = if s.style == Style::Currency { code.map(|c| c.to_ascii_uppercase()) } else { None };
    s.unit = if s.style == Style::Unit { unit } else { None };
    Ok(())
}

fn read_grouping(vm: &mut Vm, opts: &Opts, default: Grouping) -> JsResult<Grouping> {
    let v = opts.raw(vm, "useGrouping")?;
    if v.is_undefined() {
        return Ok(default);
    }
    if matches!(v, Value::Bool(true)) {
        return Ok(Grouping::Always);
    }
    if !v.to_boolean() {
        return Ok(Grouping::Off);
    }
    let text = vm.to_string(&v)?.to_rust();
    match text.as_str() {
        "true" | "false" => Ok(default),
        "min2" => Ok(Grouping::Min2),
        "auto" => Ok(Grouping::Auto),
        "always" => Ok(Grouping::Always),
        _ => vm.range_error("invalid value for option useGrouping"),
    }
}

pub fn initialize(vm: &mut Vm, locales: &Value, options: &Value) -> JsResult<Settings> {
    let requested = canonicalize_locale_list(vm, locales)?;
    let opts = Opts::coerce(vm, options)?;
    read_matcher(vm, &opts)?;
    let nu = opts.string(vm, "numberingSystem", &[])?;
    if nu.as_deref().is_some_and(|n| !is_type_sequence(n)) {
        return vm.range_error("invalid numberingSystem");
    }
    let nu_key = |l: &icu_locale::Locale| allowed_systems(l);
    let resolved = resolve_locale(&requested, &[KeyInput { key: "nu", option: nu, allowed: &nu_key }]);
    let mut s = Settings {
        locale: resolved.locale,
        data_locale: resolved.data_locale,
        numbering_system: resolved.values[0].clone(),
        style: Style::Decimal,
        currency: None,
        currency_display: "symbol".into(),
        currency_sign: "standard".into(),
        unit: None,
        unit_display: "short".into(),
        notation: Notation::Standard,
        compact_display: "short".into(),
        sign_display: SignDisplay::Auto,
        grouping: Grouping::Auto,
        digits: super::digits_default(),
    };
    read_unit_options(vm, &opts, &mut s)?;
    let notation = opts.string_or(vm, "notation", &["standard", "scientific", "engineering", "compact"], "standard")?;
    s.notation = match notation.as_str() {
        "scientific" => Notation::Scientific,
        "engineering" => Notation::Engineering,
        "compact" => Notation::Compact,
        _ => Notation::Standard,
    };
    let (mnfd, mxfd) = match (s.style, s.notation) {
        (_, Notation::Compact) => (0, 0),
        (Style::Currency, Notation::Standard) => {
            let d = currency::digits(s.currency.as_deref().unwrap_or(""));
            (d, d)
        }
        (Style::Percent, _) => (0, 0),
        _ => (0, 3),
    };
    s.digits = read_digits(vm, &opts, mnfd, mxfd, s.notation)?;
    s.compact_display = opts.string_or(vm, "compactDisplay", &["short", "long"], "short")?;
    let default_grouping = if s.notation == Notation::Compact { Grouping::Min2 } else { Grouping::Auto };
    s.grouping = read_grouping(vm, &opts, default_grouping)?;
    let sign = opts.string_or(vm, "signDisplay", &["auto", "never", "always", "exceptZero", "negative"], "auto")?;
    s.sign_display = match sign.as_str() {
        "never" => SignDisplay::Never,
        "always" => SignDisplay::Always,
        "exceptZero" => SignDisplay::ExceptZero,
        "negative" => SignDisplay::Negative,
        _ => SignDisplay::Auto,
    };
    Ok(s)
}
