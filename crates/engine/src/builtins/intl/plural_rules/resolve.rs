use super::PluralRulesData;
use crate::builtins::intl::available::read_matcher;
use crate::builtins::intl::locale_list::canonicalize_locale_list;
use crate::builtins::intl::number_format::digits::read_digits;
use crate::builtins::intl::number_format::plural::rules;
use crate::builtins::intl::number_format::settings::{Notation, Settings, NOTATION_NAMES};
use crate::builtins::intl::number_format::Formatter;
use crate::builtins::intl::options::Opts;
use crate::builtins::intl::resolve::resolve_locale;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::Locale;
use icu_plurals::{PluralRuleType, PluralRules, PluralRulesOptions, PluralRulesWithRanges};

fn ranges(locale: &Locale, ordinal: bool) -> Option<PluralRulesWithRanges<PluralRules>> {
    let options = PluralRulesOptions::default().with_type(if ordinal {
        PluralRuleType::Ordinal
    } else {
        PluralRuleType::Cardinal
    });
    PluralRulesWithRanges::try_new(locale.into(), options).ok()
}

pub fn initialize(vm: &mut Vm, locales: &Value, options: &Value) -> JsResult<PluralRulesData> {
    let requested = canonicalize_locale_list(vm, locales)?;
    let opts = Opts::coerce(vm, options)?;
    read_matcher(vm, &opts)?;
    let kind = opts.string_or(vm, "type", &["cardinal", "ordinal"], "cardinal")?;
    let notation = Notation::parse(&opts.string_or(vm, "notation", NOTATION_NAMES, "standard")?);
    let compact_display = opts.string_or(vm, "compactDisplay", &["short", "long"], "short")?;
    let (mnfd, mxfd) = if notation == Notation::Compact { (0, 0) } else { (0, 3) };
    let digits = read_digits(vm, &opts, mnfd, mxfd, notation)?;
    let resolved = resolve_locale(&requested, &[]);
    let ordinal = kind == "ordinal";
    let settings =
        Settings::for_plural(resolved.locale, resolved.data_locale.clone(), notation, compact_display, digits);
    Ok(PluralRulesData {
        ordinal,
        rules: rules(&resolved.data_locale, ordinal),
        ranges: ranges(&resolved.data_locale, ordinal),
        formatter: Formatter::new(settings),
    })
}
