use super::settings::{Settings, Style};
use super::spans::{affixes, Affixes};
use fixed_decimal::Decimal;
use icu_decimal::DecimalFormatter;
use icu_experimental::dimension::currency::formatter::CurrencyFormatter;
use icu_experimental::dimension::currency::options::{CurrencyFormatterOptions, CurrencyUsage};
use icu_experimental::dimension::currency::CurrencyType;
use icu_experimental::dimension::percent::formatter::PercentFormatter;
use icu_locale::Locale;
use writeable::Writeable;

pub struct Localized {
    currency: Option<CurrencyFormatter<DecimalFormatter>>,
    accounting: Option<CurrencyFormatter<DecimalFormatter>>,
    percent: Option<PercentFormatter<DecimalFormatter>>,
}

fn currency_formatter(
    locale: &Locale,
    code: &str,
    display: &str,
    usage: CurrencyUsage,
) -> Option<CurrencyFormatter<DecimalFormatter>> {
    let currency = CurrencyType::try_from_str(&code.to_ascii_lowercase()).ok()?;
    let prefs = locale.into();
    let options = CurrencyFormatterOptions::from(usage);
    match display {
        "code" => CurrencyFormatter::try_new_code(prefs, currency, options),
        "narrowSymbol" => CurrencyFormatter::try_new_symbol_narrow(prefs, currency, options),
        "name" => CurrencyFormatter::try_new_name(prefs, currency),
        _ => CurrencyFormatter::try_new_symbol(prefs, currency, options),
    }
    .ok()
}

impl Localized {
    pub fn new(s: &Settings) -> Localized {
        let mut l = s.data_locale.clone();
        crate::builtins::intl::tag::set_keyword(&mut l, "nu", &s.numbering_system);
        let code = s.currency.as_deref();
        let currency = code
            .filter(|_| s.style == Style::Currency)
            .and_then(|c| currency_formatter(&l, c, &s.currency_display, CurrencyUsage::Standard));
        let accounting = code
            .filter(|_| s.style == Style::Currency && s.currency_sign == "accounting" && s.currency_display != "name")
            .and_then(|c| currency_formatter(&l, c, &s.currency_display, CurrencyUsage::Accounting));
        let percent = (s.style == Style::Percent)
            .then(|| PercentFormatter::try_new((&l).into(), Default::default()).ok())
            .flatten();
        Localized { currency, accounting, percent }
    }

    pub fn currency_affixes(&self, value: &Decimal, accounting_negative: bool) -> Option<Affixes> {
        if accounting_negative {
            let mut negative = value.clone();
            negative.sign = fixed_decimal::Sign::Negative;
            return affixes(&self.accounting.as_ref()?.format_fixed_decimal(&negative));
        }
        affixes(&self.currency.as_ref()?.format_fixed_decimal(value))
    }

    pub fn percent_affixes(&self) -> Option<Affixes> {
        let text = self.percent.as_ref()?.format(&Decimal::from(1)).write_to_string().into_owned();
        let at = text.find(char::is_numeric)?;
        let digit = text[at..].chars().next()?;
        let strip = |s: &str| s.chars().filter(|c| !matches!(c, '+' | '-' | '\u{2212}')).collect::<String>();
        Some(Affixes { prefix: strip(&text[..at]), suffix: strip(&text[at + digit.len_utf8()..]) })
    }
}
