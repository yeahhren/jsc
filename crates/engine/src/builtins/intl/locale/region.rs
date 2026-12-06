use crate::builtins::intl::tag::keyword;
use icu_locale::{Locale, LocaleExpander};

fn leading_region(value: &str) -> Option<String> {
    let head = value.get(..2)?;
    head.chars().all(|c| c.is_ascii_alphabetic()).then(|| head.to_ascii_uppercase())
}

fn likely_region(locale: &Locale) -> Option<String> {
    let mut id = locale.id.clone();
    LocaleExpander::new_extended().maximize(&mut id);
    if id.language.is_unknown() && id.region.is_none() {
        return Some("US".to_string());
    }
    id.region.map(|r| r.to_string())
}

pub fn preferred(locale: &Locale) -> String {
    if let Some(region) = keyword(locale, "rg").as_deref().and_then(leading_region) {
        return region;
    }
    if let Some(region) = locale.id.region {
        return region.to_string();
    }
    if let Some(region) = keyword(locale, "sd").as_deref().and_then(leading_region) {
        return region;
    }
    likely_region(locale).unwrap_or_else(|| "001".to_string())
}
