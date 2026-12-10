use super::available::{default_locale, is_available};
use super::locale_list::canonicalize_locale_list;
use super::tag::without_unicode_extension;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_casemap::CaseMapper;
use icu_locale::LanguageIdentifier;

fn language_for(vm: &mut Vm, locales: &Value) -> JsResult<LanguageIdentifier> {
    let requested = canonicalize_locale_list(vm, locales)?;
    let first = requested.into_iter().next().map(|l| without_unicode_extension(&l));
    let chosen = first.filter(is_available).unwrap_or_else(default_locale);
    Ok(chosen.id)
}

fn map_runs(units: &[u16], f: impl Fn(&str) -> String) -> JsStr {
    let mut out: Vec<u16> = Vec::with_capacity(units.len());
    let mut run = String::new();
    for decoded in char::decode_utf16(units.iter().copied()) {
        match decoded {
            Ok(c) => run.push(c),
            Err(e) => {
                out.extend(f(&run).encode_utf16());
                run.clear();
                out.push(e.unpaired_surrogate());
            }
        }
    }
    out.extend(f(&run).encode_utf16());
    JsStr::new(out)
}

pub fn to_locale_case(vm: &mut Vm, s: &JsStr, locales: &Value, upper: bool) -> JsResult<JsStr> {
    let id = language_for(vm, locales)?;
    let mapper = CaseMapper::new();
    Ok(map_runs(&s.units(), |t| {
        if upper {
            mapper.uppercase_to_string(t, &id).into_owned()
        } else {
            mapper.lowercase_to_string(t, &id).into_owned()
        }
    }))
}
