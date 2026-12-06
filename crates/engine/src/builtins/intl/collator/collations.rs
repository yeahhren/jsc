use icu_locale::Locale;

const COMMON: &[&str] = &["emoji", "eor"];

fn specific(language: &str) -> &'static [&'static str] {
    match language {
        "de" => &["phonebk"],
        "es" => &["trad"],
        "zh" => &["big5han", "gb2312", "pinyin", "stroke", "unihan", "zhuyin"],
        "ja" => &["unihan"],
        "ko" => &["searchjl", "unihan"],
        "si" => &["dict"],
        "sv" => &["reformed"],
        "hi" => &["direct"],
        "ar" => &["compat"],
        _ => &[],
    }
}

pub fn allowed(locale: &Locale) -> Vec<String> {
    let mut list = vec![String::new()];
    let mut names: Vec<&str> = specific(locale.id.language.as_str()).iter().chain(COMMON).copied().collect();
    names.sort();
    list.extend(names.into_iter().map(str::to_string));
    list
}

pub fn ignores_punctuation(locale: &Locale) -> bool {
    locale.id.language.as_str() == "th"
}
