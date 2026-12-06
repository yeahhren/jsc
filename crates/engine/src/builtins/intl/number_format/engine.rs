use super::part::{Part, PartKind};
use super::settings::{Grouping, Notation, Settings};
use super::spans::collect;
use crate::builtins::intl::data::digits_of;
use crate::builtins::intl::tag::set_keyword;
use fixed_decimal::{Decimal, Sign};
use icu_decimal::options::{CompactDecimalFormatterOptions, DecimalFormatterOptions, GroupingStrategy};
use icu_decimal::preferences::{CompactDecimalFormatterPreferences, DecimalFormatterPreferences};
use icu_decimal::{CompactDecimalFormatter, DecimalFormatter};
use icu_locale::Locale;

pub fn transliterate(parts: &mut [Part], system: &str) {
    let Some(digits) = digits_of(system) else {
        return;
    };
    let table: Vec<char> = digits.chars().collect();
    for p in parts.iter_mut() {
        match p.kind {
            PartKind::Integer | PartKind::Fraction => {
                p.text = p.text.chars().map(|c| c.to_digit(10).map_or(c, |d| table[d as usize])).collect();
            }
            PartKind::Decimal | PartKind::Group => {
                if let Some(symbol) = super::numbering::native_symbol(system, &p.text) {
                    p.text = symbol.to_string();
                }
            }
            _ => {}
        }
    }
}

pub struct Engine {
    decimal: DecimalFormatter,
    compact: Option<CompactDecimalFormatter>,
    numbering: String,
    pub minus: String,
    pub plus: String,
    pub nan: String,
}

fn strategy(g: Grouping) -> GroupingStrategy {
    match g {
        Grouping::Off => GroupingStrategy::Never,
        Grouping::Auto => GroupingStrategy::Auto,
        Grouping::Always => GroupingStrategy::Always,
        Grouping::Min2 => GroupingStrategy::Min2,
    }
}

fn icu_locale(s: &Settings) -> Locale {
    let mut l = s.data_locale.clone();
    set_keyword(&mut l, "nu", &s.numbering_system);
    l
}

fn nan_symbol(locale: &Locale) -> String {
    let id = &locale.id;
    let language = id.language.as_str();
    let region = id.region.map(|r| r.to_string());
    let traditional =
        id.script.is_some_and(|s| s.as_str() == "Hant") || matches!(region.as_deref(), Some("TW" | "HK" | "MO"));
    match language {
        "zh" if traditional => "非數值",
        "ar" => "ليس رقم",
        _ => "NaN",
    }
    .to_string()
}

impl Engine {
    pub fn new(s: &Settings) -> Engine {
        let locale = icu_locale(s);
        let options = DecimalFormatterOptions::from(strategy(s.grouping));
        let decimal = DecimalFormatter::try_new(DecimalFormatterPreferences::from(&locale), options)
            .or_else(|_| DecimalFormatter::try_new(DecimalFormatterPreferences::from(&Locale::UNKNOWN), options))
            .expect("root decimal data");
        let compact = (s.notation == Notation::Compact).then(|| {
            let prefs = CompactDecimalFormatterPreferences::from(&locale);
            let opts = CompactDecimalFormatterOptions::from(DecimalFormatterOptions::from(strategy(s.grouping)));
            let formatter = if s.compact_display == "long" {
                CompactDecimalFormatter::try_new_long(prefs, opts.clone())
            } else {
                CompactDecimalFormatter::try_new_short(prefs, opts.clone())
            };
            formatter.expect("compact data")
        });
        let signed = |sign| collect(&decimal.format(&Decimal::new(sign, 1u32.into())), PartKind::Literal);
        let sign_text =
            |sign, kind| signed(sign).iter().find(|p| p.kind == kind).map_or_else(String::new, |p| p.text.clone());
        let minus = sign_text(Sign::Negative, PartKind::MinusSign);
        let plus = sign_text(Sign::Positive, PartKind::PlusSign);
        Engine { decimal, compact, numbering: s.numbering_system.clone(), minus, plus, nan: nan_symbol(&s.data_locale) }
    }

    pub fn number(&self, d: &Decimal) -> Vec<Part> {
        let mut parts = collect(&self.decimal.format(d), PartKind::Literal);
        transliterate(&mut parts, &self.numbering);
        parts
    }

    pub fn compact_exponent(&self, magnitude: i16) -> u8 {
        self.compact.as_ref().map_or(0, |c| c.compact_exponent_for_magnitude(magnitude))
    }

    pub fn compact(&self, d: &Decimal, exponent: u8) -> Vec<Part> {
        let Some(c) = &self.compact else {
            return self.number(d);
        };
        let mut parts = match c.format_with_exponent(d, exponent) {
            Ok(w) => collect(&w, PartKind::Compact),
            Err(_) => collect(&self.decimal.format(d), PartKind::Literal),
        };
        transliterate(&mut parts, &self.numbering);
        split_compact_space(parts)
    }
}

fn split_compact_space(parts: Vec<Part>) -> Vec<Part> {
    let mut out = Vec::with_capacity(parts.len() + 1);
    for p in parts {
        let trimmed = p.text.trim_start_matches(char::is_whitespace);
        if p.kind == PartKind::Compact && trimmed.len() != p.text.len() && !trimmed.is_empty() {
            let space = p.text[..p.text.len() - trimmed.len()].to_string();
            out.push(Part::new(PartKind::Literal, space));
            out.push(Part::new(PartKind::Compact, trimmed));
        } else {
            out.push(p);
        }
    }
    out
}
