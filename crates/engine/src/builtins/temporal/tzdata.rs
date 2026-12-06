pub fn canonical_name(name: &str) -> Option<String> {
    match name.to_ascii_lowercase().as_str() {
        "utc" | "etc/utc" | "etc/gmt" | "gmt" | "etc/uct" | "uct" | "etc/zulu" | "zulu" | "etc/universal" | "universal" => {
            Some("UTC".into())
        }
        _ => None,
    }
}

pub fn offset_ns_at(_name: &str, _epoch_ns: i128) -> i128 {
    0
}

pub fn possible_epoch_ns(_name: &str, local_ns: i128) -> Vec<i128> {
    vec![local_ns]
}

pub fn next_transition(_name: &str, _epoch_ns: i128) -> Option<i128> {
    None
}

pub fn previous_transition(_name: &str, _epoch_ns: i128) -> Option<i128> {
    None
}
