use crate::builtins::intl::options::Opts;
use crate::value::JsResult;
use crate::vm::Vm;
use icu_locale::subtags::{Language, Region, Script, Variant, Variants};
use icu_locale::Locale;

fn invalid<T>(vm: &mut Vm, what: &str) -> JsResult<T> {
    vm.range_error(&format!("Incorrect locale information provided: invalid {what}"))
}

fn parse_variants(vm: &mut Vm, text: &str) -> JsResult<Variants> {
    let mut list = Vec::new();
    for part in text.split('-') {
        match Variant::try_from_str(part) {
            Ok(v) => list.push(v),
            Err(_) => return invalid(vm, "variants"),
        }
    }
    list.sort();
    if list.windows(2).any(|w| w[0] == w[1]) {
        return invalid(vm, "variants");
    }
    Ok(Variants::from_vec_unchecked(list))
}

pub fn apply_language_options(vm: &mut Vm, locale: &mut Locale, opts: &Opts) -> JsResult<()> {
    if let Some(s) = opts.string(vm, "language", &[])? {
        match Language::try_from_str(&s) {
            Ok(l) if s.len() != 4 => locale.id.language = l,
            _ => return invalid(vm, "language"),
        }
    }
    if let Some(s) = opts.string(vm, "script", &[])? {
        match Script::try_from_str(&s) {
            Ok(v) => locale.id.script = Some(v),
            Err(_) => return invalid(vm, "script"),
        }
    }
    if let Some(s) = opts.string(vm, "region", &[])? {
        match Region::try_from_str(&s) {
            Ok(v) => locale.id.region = Some(v),
            Err(_) => return invalid(vm, "region"),
        }
    }
    if let Some(s) = opts.string(vm, "variants", &[])? {
        locale.id.variants = parse_variants(vm, &s)?;
    }
    Ok(())
}
