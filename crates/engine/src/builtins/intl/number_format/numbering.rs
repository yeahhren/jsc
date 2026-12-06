use crate::builtins::intl::data::digits::SIMPLE_DIGITS;
use fixed_decimal::Decimal;
use icu_decimal::DecimalFormatter;
use icu_locale::Locale;

pub fn default_system(locale: &Locale) -> String {
    let mut plain = locale.clone();
    plain.extensions.unicode.clear();
    let Ok(formatter) = DecimalFormatter::try_new((&plain).into(), Default::default()) else {
        return "latn".to_string();
    };
    let one = formatter.format(&Decimal::from(1)).to_string();
    let ch = one.chars().next().unwrap_or('1');
    SIMPLE_DIGITS
        .iter()
        .find(|(_, digits)| digits.chars().nth(1) == Some(ch))
        .map_or_else(|| "latn".to_string(), |(name, _)| (*name).to_string())
}

pub fn allowed_systems(locale: &Locale) -> Vec<String> {
    let default = default_system(locale);
    let mut list = vec![default.clone()];
    list.extend(SIMPLE_DIGITS.iter().map(|(n, _)| (*n).to_string()).filter(|n| *n != default));
    list
}

pub fn native_symbol(system: &str, text: &str) -> Option<&'static str> {
    match (system, text) {
        ("arab" | "arabext", ".") => Some("\u{066B}"),
        ("arab" | "arabext", ",") => Some("\u{066C}"),
        _ => None,
    }
}

pub fn decimal_separator(system: &str) -> String {
    native_symbol(system, ".").unwrap_or(".").to_string()
}
