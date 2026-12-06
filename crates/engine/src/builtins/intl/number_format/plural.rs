use fixed_decimal::Decimal;
use icu_locale::Locale;
use icu_plurals::{PluralCategory, PluralRuleType, PluralRules, PluralRulesOptions};

pub fn rules(locale: &Locale, ordinal: bool) -> PluralRules {
    let options = PluralRulesOptions::default().with_type(if ordinal {
        PluralRuleType::Ordinal
    } else {
        PluralRuleType::Cardinal
    });
    PluralRules::try_new(locale.into(), options)
        .or_else(|_| PluralRules::try_new(Locale::UNKNOWN.into(), options))
        .expect("root plural data")
}

pub fn category_name(c: PluralCategory) -> &'static str {
    match c {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    }
}

pub fn is_one(locale: &Locale, d: &Decimal) -> bool {
    rules(locale, false).category_for(d) == PluralCategory::One
}
