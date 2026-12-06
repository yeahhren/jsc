const ISLAMIC_GULF: &[&str] = &["gregory", "islamic-umalqura", "islamic", "islamic-civil", "islamic-tbla"];
const ISLAMIC_COMMON: &[&str] = &["gregory", "islamic", "islamic-civil", "islamic-tbla"];
const PERSIAN: &[&str] = &["persian", "gregory", "islamic", "islamic-civil", "islamic-tbla"];

pub fn for_region(region: &str) -> Vec<&'static str> {
    let list: &[&str] = match region {
        "AE" | "BH" | "KW" | "QA" | "OM" => ISLAMIC_GULF,
        "AF" | "IR" => PERSIAN,
        "SA" => &["islamic-umalqura", "gregory", "islamic", "islamic-rgsa"],
        "CN" => &["gregory", "chinese"],
        "TW" => &["gregory", "roc", "chinese"],
        "ET" => &["gregory", "ethiopic"],
        "IL" => &["gregory", "hebrew", "islamic", "islamic-civil", "islamic-tbla"],
        "IN" => &["gregory", "indian"],
        "JP" => &["gregory", "japanese"],
        "KR" => &["gregory", "dangi"],
        "TH" => &["buddhist", "gregory"],
        "DZ" | "EG" | "IQ" | "JO" | "LB" | "LY" | "MA" | "MR" | "PK" | "PS" | "SD" | "SY" | "TN" | "YE" => {
            ISLAMIC_COMMON
        }
        _ => &["gregory"],
    };
    list.to_vec()
}
