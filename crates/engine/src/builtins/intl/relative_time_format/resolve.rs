use super::RelativeTimeData;
use crate::builtins::intl::available::read_matcher;
use crate::builtins::intl::locale_list::canonicalize_locale_list;
use crate::builtins::intl::number_format::numbering::allowed_systems;
use crate::builtins::intl::options::{is_type_sequence, Opts};
use crate::builtins::intl::resolve::{resolve_locale, KeyInput};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::Locale;
use std::cell::RefCell;
use std::collections::HashMap;

pub fn initialize(vm: &mut Vm, locales: &Value, options: &Value) -> JsResult<RelativeTimeData> {
    let requested = canonicalize_locale_list(vm, locales)?;
    let opts = Opts::coerce(vm, options)?;
    read_matcher(vm, &opts)?;
    let nu = opts.string(vm, "numberingSystem", &[])?;
    if nu.as_deref().is_some_and(|n| !is_type_sequence(n)) {
        return vm.range_error("invalid numberingSystem");
    }
    let nu_key = |l: &Locale| allowed_systems(l);
    let resolved = resolve_locale(&requested, &[KeyInput { key: "nu", option: nu, allowed: &nu_key }]);
    let style = opts.string_or(vm, "style", &["long", "short", "narrow"], "long")?;
    let numeric = opts.string_or(vm, "numeric", &["always", "auto"], "always")?;
    Ok(RelativeTimeData {
        locale: resolved.locale,
        data_locale: resolved.data_locale,
        style,
        auto: numeric == "auto",
        numbering: resolved.values[0].clone(),
        cache: RefCell::new(HashMap::new()),
    })
}
