use super::data::lists::LANGUAGES;
use super::locale_list::locale_strings;
use super::options::Opts;
use super::tag::without_unicode_extension;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::Locale;

pub const DEFAULT_LOCALE: &str = "en-US";

pub fn default_locale() -> Locale {
    Locale::try_from_str(DEFAULT_LOCALE).unwrap_or(Locale::UNKNOWN)
}

pub fn is_available(locale: &Locale) -> bool {
    LANGUAGES.split_whitespace().any(|l| l == locale.id.language.as_str())
}

pub fn read_matcher(vm: &mut Vm, opts: &Opts) -> JsResult<bool> {
    let m = opts.string_or(vm, "localeMatcher", &["lookup", "best fit"], "best fit")?;
    Ok(m == "lookup")
}

pub fn supported_locales(vm: &mut Vm, requested: &[Locale], options: &Value) -> JsResult<Value> {
    if !options.is_undefined() {
        let opts = Opts::coerce(vm, options)?;
        read_matcher(vm, &opts)?;
    }
    let supported: Vec<Locale> =
        requested.iter().filter(|l| is_available(&without_unicode_extension(l))).cloned().collect();
    Ok(Value::Obj(vm.new_array(locale_strings(&supported))))
}
