use super::data::aliases::{SUBDIVISION_ALIASES, TRANSFORM_VALUE_ALIASES, VALUE_ALIASES, YES_IS_TRUE_KEYS};
use icu_locale::extensions::transform;
use icu_locale::extensions::unicode::{Key, Value};
use icu_locale::{Locale, LocaleCanonicalizer};

pub fn parse_canonical(tag: &str) -> Option<Locale> {
    if !tag.is_ascii() {
        return None;
    }
    let mut locale = Locale::try_from_str(tag).ok()?;
    LocaleCanonicalizer::new_extended().canonicalize(&mut locale);
    canonicalize_unicode_values(&mut locale);
    canonicalize_transform_values(&mut locale);
    Some(locale)
}

fn replacement(key: &str, value: &str) -> Option<String> {
    if YES_IS_TRUE_KEYS.contains(&key) && value == "yes" {
        return Some(String::new());
    }
    if key == "sd" || key == "rg" {
        if let Some((_, to)) = SUBDIVISION_ALIASES.iter().find(|(from, _)| *from == value) {
            return Some((*to).to_string());
        }
    }
    VALUE_ALIASES.iter().find(|(k, from, _)| *k == key && *from == value).map(|(_, _, to)| (*to).to_string())
}

fn canonicalize_unicode_values(locale: &mut Locale) {
    let updates: Vec<(Key, String)> = locale
        .extensions
        .unicode
        .keywords
        .iter()
        .filter_map(|(k, v)| replacement(k.as_str(), &v.to_string()).map(|r| (*k, r)))
        .collect();
    for (key, text) in updates {
        let value = if text.is_empty() { Value::default() } else { Value::try_from_str(&text).unwrap_or_default() };
        locale.extensions.unicode.keywords.set(key, value);
    }
}

fn canonicalize_transform_values(locale: &mut Locale) {
    for (key, from, to) in TRANSFORM_VALUE_ALIASES {
        let Ok(key) = transform::Key::try_from_str(key) else {
            continue;
        };
        let matches = locale.extensions.transform.fields.get(&key).is_some_and(|v| v.to_string() == *from);
        if let (true, Ok(value)) = (matches, transform::Value::try_from_str(to)) {
            locale.extensions.transform.fields.set(key, value);
        }
    }
}

pub fn without_unicode_extension(locale: &Locale) -> Locale {
    let mut copy = locale.clone();
    copy.extensions.unicode.clear();
    copy
}

pub fn keyword(locale: &Locale, key: &str) -> Option<String> {
    let key = Key::try_from_str(key).ok()?;
    locale.extensions.unicode.keywords.get(&key).map(|v| v.to_string())
}

pub fn set_keyword(locale: &mut Locale, key: &str, value: &str) {
    let Ok(key) = Key::try_from_str(key) else {
        return;
    };
    let value = if value == "true" { Value::default() } else { Value::try_from_str(value).unwrap_or_default() };
    locale.extensions.unicode.keywords.set(key, value);
}

pub fn remove_keyword(locale: &mut Locale, key: &str) {
    if let Ok(key) = Key::try_from_str(key) {
        locale.extensions.unicode.keywords.remove(key);
    }
}
