use super::DisplayNamesData;
use crate::builtins::intl::available::read_matcher;
use crate::builtins::intl::locale_list::canonicalize_locale_list;
use crate::builtins::intl::options::Opts;
use crate::builtins::intl::resolve::resolve_locale;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub const TYPES: &[&str] = &["language", "region", "script", "currency", "calendar", "dateTimeField"];

pub fn initialize(vm: &mut Vm, locales: &Value, options: &Value) -> JsResult<DisplayNamesData> {
    let requested = canonicalize_locale_list(vm, locales)?;
    let opts = Opts::object(vm, options)?;
    read_matcher(vm, &opts)?;
    let resolved = resolve_locale(&requested, &[]);
    let style = opts.string_or(vm, "style", &["narrow", "short", "long"], "long")?;
    let Some(kind) = opts.string(vm, "type", TYPES)? else {
        return vm.type_error("type option is required");
    };
    let fallback = opts.string_or(vm, "fallback", &["code", "none"], "code")?;
    let language_display = opts.string_or(vm, "languageDisplay", &["dialect", "standard"], "dialect")?;
    Ok(DisplayNamesData {
        locale: resolved.locale,
        data_locale: resolved.data_locale,
        style,
        kind,
        fallback_code: fallback == "code",
        dialect: language_display == "dialect",
    })
}
