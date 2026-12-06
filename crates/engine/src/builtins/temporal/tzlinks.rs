pub const DATA_ALIASES: &[(&str, &str)] = &[
    ("CST6CDT", "America/Chicago"),
    ("EST5EDT", "America/New_York"),
    ("MST7MDT", "America/Denver"),
    ("PST8PDT", "America/Los_Angeles"),
];

pub fn data_name(name: &str) -> &str {
    DATA_ALIASES.iter().find(|(alias, _)| alias.eq_ignore_ascii_case(name)).map_or(name, |(_, target)| target)
}

const UTC_ALIASES: &[&str] = &[
    "UTC",
    "Etc/UTC",
    "Etc/UCT",
    "UCT",
    "Etc/Universal",
    "Universal",
    "Etc/Zulu",
    "Zulu",
    "Etc/GMT",
    "GMT",
    "Etc/GMT0",
    "GMT0",
    "Etc/GMT+0",
    "GMT+0",
    "Etc/GMT-0",
    "GMT-0",
    "Greenwich",
    "Etc/Greenwich",
];

pub fn is_utc(name: &str) -> bool {
    UTC_ALIASES.iter().any(|u| u.eq_ignore_ascii_case(name))
}
