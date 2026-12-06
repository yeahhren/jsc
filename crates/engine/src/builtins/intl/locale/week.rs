const FIRST_FRIDAY: &[&str] = &["MV"];

const FIRST_SATURDAY: &[&str] =
    &["AE", "AF", "BH", "DJ", "DZ", "EG", "IQ", "IR", "JO", "KW", "LY", "OM", "QA", "SD", "SY"];

const FIRST_SUNDAY: &[&str] = &[
    "AG", "AS", "AU", "BD", "BR", "BS", "BT", "BW", "BZ", "CA", "CO", "DM", "DO", "ET", "GT", "GU", "HK", "HN", "ID",
    "IL", "IN", "JM", "JP", "KE", "KH", "KR", "LA", "MH", "MM", "MO", "MT", "MX", "MZ", "NI", "NP", "PA", "PE", "PH",
    "PK", "PR", "PT", "PY", "SA", "SG", "SV", "TH", "TT", "TW", "UM", "US", "VE", "VI", "WS", "YE", "ZA", "ZW",
];

pub struct WeekInfo {
    pub first_day: u8,
    pub weekend: Vec<u8>,
}

fn first_day(region: &str) -> u8 {
    if FIRST_FRIDAY.contains(&region) {
        5
    } else if FIRST_SATURDAY.contains(&region) {
        6
    } else if FIRST_SUNDAY.contains(&region) {
        7
    } else {
        1
    }
}

fn weekend(region: &str) -> Vec<u8> {
    match region {
        "AF" => vec![4, 5],
        "IR" => vec![5],
        "IN" => vec![7],
        "BH" | "DZ" | "EG" | "IL" | "IQ" | "JO" | "KW" | "LY" | "OM" | "QA" | "SA" | "SD" | "SY" | "YE" => vec![5, 6],
        _ => vec![6, 7],
    }
}

pub fn for_region(region: &str) -> WeekInfo {
    WeekInfo { first_day: first_day(region), weekend: weekend(region) }
}

pub fn day_number(id: &str) -> Option<u8> {
    match id {
        "mon" => Some(1),
        "tue" => Some(2),
        "wed" => Some(3),
        "thu" => Some(4),
        "fri" => Some(5),
        "sat" => Some(6),
        "sun" => Some(7),
        _ => None,
    }
}
