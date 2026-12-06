use super::fields;
use super::validate::Code;
use super::DisplayNamesData;
use icu_experimental::displaynames::multi::{LocaleDisplayNamesFormatter, RegionDisplayNames, ScriptDisplayNames};
use icu_experimental::displaynames::{DisplayNamesOptions, Fallback, LanguageDisplay, Style};
use icu_locale::subtags::{Region, Script};
use icu_locale::LanguageIdentifier;
use icu_locale::Locale;

fn options(data: &DisplayNamesData) -> DisplayNamesOptions {
    let mut o = DisplayNamesOptions::default();
    o.style = Some(match data.style.as_str() {
        "narrow" => Style::Narrow,
        "short" => Style::Short,
        _ => Style::Long,
    });
    o.fallback = if data.fallback_code { Fallback::Code } else { Fallback::None };
    o.language_display = if data.dialect { LanguageDisplay::Dialect } else { LanguageDisplay::Standard };
    o
}

fn region(data: &DisplayNamesData, code: &str) -> Option<String> {
    let region: Region = code.parse().ok()?;
    let names = RegionDisplayNames::try_new((&data.data_locale).into(), options(data)).ok()?;
    names.of(region).map(str::to_string)
}

fn script(data: &DisplayNamesData, code: &str) -> Option<String> {
    let script: Script = code.parse().ok()?;
    let names = ScriptDisplayNames::try_new((&data.data_locale).into(), options(data)).ok()?;
    names.of(script).map(str::to_string)
}

fn language(data: &DisplayNamesData, locale: &Locale) -> Option<String> {
    let formatter = LocaleDisplayNamesFormatter::try_new((&data.data_locale).into(), options(data)).ok()?;
    let text = formatter.of(locale).into_owned();
    let bare = LanguageIdentifier::from(locale.id.language);
    let known = formatter.of(&Locale::from(bare)).into_owned();
    if !data.fallback_code && known == locale.id.language.as_str() {
        return None;
    }
    Some(text)
}

pub fn lookup(data: &DisplayNamesData, code: &Code, canonical: &str) -> Option<String> {
    match (&data.kind[..], code) {
        ("language", Code::Language(locale)) => language(data, locale),
        ("region", _) => region(data, canonical),
        ("script", _) => script(data, canonical),
        ("currency", _) => fields::currency(canonical).map(str::to_string),
        ("calendar", _) => fields::calendar(canonical).map(str::to_string),
        ("dateTimeField", _) => fields::date_time_field(canonical, &data.style).map(str::to_string),
        _ => None,
    }
}
