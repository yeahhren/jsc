use super::available::{default_locale, is_available};
use super::tag::{keyword, set_keyword, without_unicode_extension};
use icu_locale::Locale;

pub struct KeyInput<'a> {
    pub key: &'a str,
    pub option: Option<String>,
    pub allowed: &'a dyn Fn(&Locale) -> Vec<String>,
}

pub struct Resolved {
    pub locale: Locale,
    pub data_locale: Locale,
    pub values: Vec<String>,
}

fn find_match(requested: &[Locale]) -> (Locale, Option<Locale>) {
    for locale in requested {
        let bare = without_unicode_extension(locale);
        if is_available(&bare) {
            let has_ext = !locale.extensions.unicode.is_empty();
            return (bare, has_ext.then(|| locale.clone()));
        }
    }
    (default_locale(), None)
}

pub fn resolve_locale(requested: &[Locale], keys: &[KeyInput]) -> Resolved {
    let (found, ext_source) = find_match(requested);
    let mut result = found.clone();
    let mut values = Vec::new();
    for input in keys {
        let allowed = (input.allowed)(&found);
        let mut value = allowed.first().cloned().unwrap_or_default();
        let mut addition: Option<String> = None;
        if let Some(requested_value) = ext_source.as_ref().and_then(|l| keyword(l, input.key)) {
            if requested_value.is_empty() {
                if allowed.iter().any(|a| a == "true") {
                    value = "true".to_string();
                    addition = Some("true".to_string());
                }
            } else if allowed.contains(&requested_value) {
                value = requested_value.clone();
                addition = Some(requested_value);
            }
        }
        if let Some(opt) = &input.option {
            if *opt != value && allowed.contains(opt) {
                value = opt.clone();
                addition = None;
            }
        }
        if let Some(a) = addition {
            set_keyword(&mut result, input.key, &a);
        }
        values.push(value);
    }
    Resolved { locale: result, data_locale: found, values }
}
