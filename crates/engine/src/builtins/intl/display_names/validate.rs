use crate::builtins::intl::options::is_type_sequence;
use crate::builtins::intl::tag::parse_canonical;
use icu_locale::Locale;

pub const DATE_TIME_FIELDS: &[&str] = &[
    "era",
    "year",
    "quarter",
    "month",
    "weekOfYear",
    "weekday",
    "day",
    "dayPeriod",
    "hour",
    "minute",
    "second",
    "timeZoneName",
];

pub enum Code {
    Language(Locale),
    Plain(String),
}

fn region(code: &str) -> Option<String> {
    let alpha = code.len() == 2 && code.bytes().all(|b| b.is_ascii_alphabetic());
    let digits = code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit());
    (alpha || digits).then(|| code.to_ascii_uppercase())
}

fn script(code: &str) -> Option<String> {
    if code.len() != 4 || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let lower = code.to_ascii_lowercase();
    Some(format!("{}{}", lower[..1].to_ascii_uppercase(), &lower[1..]))
}

fn currency(code: &str) -> Option<String> {
    (code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic())).then(|| code.to_ascii_uppercase())
}

fn language(code: &str) -> Option<Locale> {
    if code.eq_ignore_ascii_case("root") || code.contains('_') {
        return None;
    }
    let locale = parse_canonical(code)?;
    let plain = locale.extensions.is_empty();
    let lang = locale.id.language.as_str();
    let language_ok = (2..=3).contains(&lang.len()) || (5..=8).contains(&lang.len());
    (plain && language_ok).then_some(locale)
}

fn is_variant(s: &str) -> bool {
    let alnum = s.bytes().all(|b| b.is_ascii_alphanumeric());
    alnum && ((5..=8).contains(&s.len()) || (s.len() == 4 && s.as_bytes()[0].is_ascii_digit()))
}

fn long_language(code: &str) -> Option<String> {
    let mut parts = code.split('-');
    let head = parts.next()?;
    if !(5..=8).contains(&head.len()) || !head.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let mut out = vec![head.to_ascii_lowercase()];
    let mut rest = parts.peekable();
    if let Some(p) = rest.next_if(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_alphabetic())) {
        out.push(script(p)?);
    }
    let is_region = |p: &&str| {
        (p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()))
            || (p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()))
    };
    if let Some(p) = rest.next_if(is_region) {
        out.push(p.to_ascii_uppercase());
    }
    let mut variants: Vec<String> = Vec::new();
    for p in rest {
        let lower = p.to_ascii_lowercase();
        if !is_variant(p) || variants.contains(&lower) {
            return None;
        }
        variants.push(lower);
    }
    variants.sort();
    out.extend(variants);
    Some(out.join("-"))
}

pub fn validate(kind: &str, code: &str) -> Option<Code> {
    match kind {
        "region" => region(code).map(Code::Plain),
        "script" => script(code).map(Code::Plain),
        "currency" => currency(code).map(Code::Plain),
        "calendar" => is_type_sequence(code).then(|| Code::Plain(code.to_ascii_lowercase())),
        "dateTimeField" => DATE_TIME_FIELDS.contains(&code).then(|| Code::Plain(code.to_string())),
        _ => language(code).map(Code::Language).or_else(|| long_language(code).map(Code::Plain)),
    }
}
