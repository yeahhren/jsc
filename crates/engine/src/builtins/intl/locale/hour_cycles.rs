use crate::builtins::intl::date_time_format::locale_data::default_hour_cycle;
use icu_locale::subtags::Region;
use icu_locale::Locale;

const TWELVE_HOUR: &[&str] = &[
    "AS", "AU", "BD", "BZ", "CA", "CD", "CO", "CY", "DO", "EG", "ER", "ET", "FM", "GU", "GY", "HK", "HN", "IE", "IL",
    "IN", "IQ", "JO", "KE", "KI", "KW", "LB", "LR", "MH", "MO", "MP", "MW", "MX", "MY", "NA", "NF", "NG", "NI", "NU",
    "NZ", "OM", "PA", "PE", "PH", "PK", "PR", "PS", "QA", "SA", "SD", "SG", "SV", "SY", "TT", "TW", "UG", "UM", "US",
    "VE", "VI", "YE", "ZM",
];

pub fn for_region(locale: &Locale, region: &str) -> &'static str {
    if !TWELVE_HOUR.contains(&region) {
        return "h23";
    }
    if locale.id.language.is_unknown() {
        return "h12";
    }
    let mut probe = Locale::from(locale.id.clone());
    probe.id.region = Region::try_from_str(region).ok();
    match default_hour_cycle(&probe) {
        "h23" => "h23",
        _ => "h12",
    }
}
