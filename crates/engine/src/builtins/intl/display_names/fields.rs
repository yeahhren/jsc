const FIELDS: &[(&str, &str, &str, &str)] = &[
    ("era", "era", "era", "era"),
    ("year", "year", "yr.", "yr"),
    ("quarter", "quarter", "qtr.", "qtr"),
    ("month", "month", "mo.", "mo"),
    ("weekOfYear", "week", "wk.", "wk"),
    ("weekday", "day of the week", "day of the week", "day of the week"),
    ("day", "day", "day", "day"),
    ("dayPeriod", "AM/PM", "AM/PM", "AM/PM"),
    ("hour", "hour", "hr.", "hr"),
    ("minute", "minute", "min.", "min"),
    ("second", "second", "sec.", "sec"),
    ("timeZoneName", "time zone", "zone", "zone"),
];

const CALENDARS: &[(&str, &str)] = &[
    ("buddhist", "Buddhist Calendar"),
    ("chinese", "Chinese Calendar"),
    ("coptic", "Coptic Calendar"),
    ("dangi", "Dangi Calendar"),
    ("ethioaa", "Ethiopic Amete Alem Calendar"),
    ("ethiopic", "Ethiopic Calendar"),
    ("gregory", "Gregorian Calendar"),
    ("hebrew", "Hebrew Calendar"),
    ("indian", "Indian National Calendar"),
    ("islamic", "Islamic Calendar"),
    ("islamic-civil", "Islamic Calendar (tabular, civil epoch)"),
    ("islamic-tbla", "Islamic Calendar (tabular, astronomical epoch)"),
    ("islamic-umalqura", "Islamic Calendar (Umm al-Qura)"),
    ("iso8601", "ISO-8601 Calendar"),
    ("japanese", "Japanese Calendar"),
    ("persian", "Persian Calendar"),
    ("roc", "Minguo Calendar"),
];

const CURRENCIES: &[(&str, &str)] = &[
    ("USD", "US Dollar"),
    ("EUR", "Euro"),
    ("JPY", "Japanese Yen"),
    ("GBP", "British Pound"),
    ("CNY", "Chinese Yuan"),
    ("CAD", "Canadian Dollar"),
    ("AUD", "Australian Dollar"),
    ("CHF", "Swiss Franc"),
    ("INR", "Indian Rupee"),
];

pub fn date_time_field(code: &str, style: &str) -> Option<&'static str> {
    FIELDS.iter().find(|f| f.0 == code).map(|f| match style {
        "narrow" => f.3,
        "short" => f.2,
        _ => f.1,
    })
}

pub fn calendar(code: &str) -> Option<&'static str> {
    CALENDARS.iter().find(|c| c.0 == code).map(|c| c.1)
}

pub fn currency(code: &str) -> Option<&'static str> {
    CURRENCIES.iter().find(|c| c.0 == code).map(|c| c.1)
}
