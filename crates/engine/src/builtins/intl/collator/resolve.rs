use super::collations::{allowed, ignores_punctuation};
use super::{CollatorData, CollatorSettings};
use crate::builtins::intl::available::read_matcher;
use crate::builtins::intl::locale_list::canonicalize_locale_list;
use crate::builtins::intl::options::{is_type_sequence, Opts};
use crate::builtins::intl::resolve::{resolve_locale, KeyInput};
use crate::builtins::intl::tag::set_keyword;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_collator::options::{AlternateHandling, CaseLevel, CollatorOptions, Strength};
use icu_collator::preferences::{CollationCaseFirst, CollationNumericOrdering};
use icu_collator::{Collator, CollatorPreferences};
use icu_locale::Locale;
use std::cell::RefCell;

fn case_first_values(_: &Locale) -> Vec<String> {
    ["false", "lower", "upper"].iter().map(|s| s.to_string()).collect()
}

fn numeric_values(_: &Locale) -> Vec<String> {
    ["false", "true"].iter().map(|s| s.to_string()).collect()
}

fn engine_options(sensitivity: &str, ignore_punctuation: bool) -> CollatorOptions {
    let mut options = CollatorOptions::default();
    let (strength, case_level) = match sensitivity {
        "base" => (Strength::Primary, CaseLevel::Off),
        "accent" => (Strength::Secondary, CaseLevel::Off),
        "case" => (Strength::Primary, CaseLevel::On),
        _ => (Strength::Tertiary, CaseLevel::Off),
    };
    options.strength = Some(strength);
    options.case_level = Some(case_level);
    options.alternate_handling =
        Some(if ignore_punctuation { AlternateHandling::Shifted } else { AlternateHandling::NonIgnorable });
    options
}

fn build(data_locale: &Locale, s: &CollatorSettings) -> Collator {
    let mut locale = data_locale.clone();
    if s.collation != "default" {
        set_keyword(&mut locale, "co", &s.collation);
    } else if s.usage == "search" {
        set_keyword(&mut locale, "co", "search");
    }
    let mut prefs = CollatorPreferences::from(&locale);
    prefs.numeric_ordering =
        Some(if s.numeric { CollationNumericOrdering::True } else { CollationNumericOrdering::False });
    prefs.case_first = Some(match s.case_first.as_str() {
        "upper" => CollationCaseFirst::Upper,
        "lower" => CollationCaseFirst::Lower,
        _ => CollationCaseFirst::False,
    });
    let options = engine_options(&s.sensitivity, s.ignore_punctuation);
    Collator::try_new(prefs, options)
        .or_else(|_| Collator::try_new(CollatorPreferences::default(), options))
        .expect("root collation data")
        .static_to_owned()
}

pub fn initialize(vm: &mut Vm, locales: &Value, options: &Value) -> JsResult<CollatorData> {
    let requested = canonicalize_locale_list(vm, locales)?;
    let opts = Opts::coerce(vm, options)?;
    let usage = opts.string_or(vm, "usage", &["sort", "search"], "sort")?;
    read_matcher(vm, &opts)?;
    let collation = opts.string(vm, "collation", &[])?;
    if collation.as_deref().is_some_and(|c| !is_type_sequence(c)) {
        return vm.range_error("invalid collation");
    }
    let numeric = opts.boolean(vm, "numeric")?.map(|b| b.to_string());
    let case_first = opts.string(vm, "caseFirst", &["upper", "lower", "false"])?;
    let co = |l: &Locale| allowed(l);
    let keys = [
        KeyInput { key: "co", option: collation, allowed: &co },
        KeyInput { key: "kf", option: case_first, allowed: &case_first_values },
        KeyInput { key: "kn", option: numeric, allowed: &numeric_values },
    ];
    let resolved = resolve_locale(&requested, &keys);
    let sensitivity = opts.string_or(vm, "sensitivity", &["base", "accent", "case", "variant"], "variant")?;
    let default_ignore = ignores_punctuation(&resolved.data_locale);
    let ignore_punctuation = opts.boolean(vm, "ignorePunctuation")?.unwrap_or(default_ignore);
    let collation_value = match resolved.values[0].as_str() {
        "" => "default".to_string(),
        other => other.to_string(),
    };
    let settings = CollatorSettings {
        locale: resolved.locale,
        usage,
        sensitivity,
        ignore_punctuation,
        collation: collation_value,
        numeric: resolved.values[2] == "true",
        case_first: resolved.values[1].clone(),
    };
    let collator = build(&resolved.data_locale, &settings);
    Ok(CollatorData { settings, collator, bound: RefCell::new(None) })
}
