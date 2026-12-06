use super::ListFormatData;
use crate::builtins::intl::available::read_matcher;
use crate::builtins::intl::locale_list::canonicalize_locale_list;
use crate::builtins::intl::options::Opts;
use crate::builtins::intl::resolve::resolve_locale;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_list::options::{ListFormatterOptions, ListLength};
use icu_list::ListFormatter;
use icu_locale::Locale;

pub fn build(locale: &Locale, kind: &str, style: &str) -> ListFormatter {
    let length = match style {
        "short" => ListLength::Short,
        "narrow" => ListLength::Narrow,
        _ => ListLength::Wide,
    };
    let options = ListFormatterOptions::default().with_length(length);
    let make = |l: &Locale| match kind {
        "disjunction" => ListFormatter::try_new_or(l.into(), options),
        "unit" => ListFormatter::try_new_unit(l.into(), options),
        _ => ListFormatter::try_new_and(l.into(), options),
    };
    make(locale).or_else(|_| make(&Locale::UNKNOWN)).expect("root list data")
}

pub fn initialize(vm: &mut Vm, locales: &Value, options: &Value) -> JsResult<ListFormatData> {
    let requested = canonicalize_locale_list(vm, locales)?;
    let opts = Opts::object(vm, options)?;
    read_matcher(vm, &opts)?;
    let resolved = resolve_locale(&requested, &[]);
    let kind = opts.string_or(vm, "type", &["conjunction", "disjunction", "unit"], "conjunction")?;
    let style = opts.string_or(vm, "style", &["long", "short", "narrow"], "long")?;
    let formatter = build(&resolved.data_locale, &kind, &style);
    Ok(ListFormatData { locale: resolved.locale, kind, style, formatter })
}
