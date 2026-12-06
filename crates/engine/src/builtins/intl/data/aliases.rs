pub const VALUE_ALIASES: &[(&str, &str, &str)] = &[
    ("ca", "ethiopic-amete-alem", "ethioaa"),
    ("ca", "islamicc", "islamic-civil"),
    ("ks", "primary", "level1"),
    ("ks", "tertiary", "level3"),
    ("ms", "imperial", "uksystem"),
    ("tz", "cnckg", "cnsha"),
    ("tz", "cnhrb", "cnsha"),
    ("tz", "cnkhg", "cnurc"),
    ("tz", "eire", "iedub"),
    ("tz", "est", "papty"),
    ("tz", "gmt0", "gmt"),
    ("tz", "uct", "utc"),
    ("tz", "zulu", "utc"),
    ("tz", "aqams", "nzakl"),
    ("tz", "usnavajo", "usden"),
];

pub const SUBDIVISION_ALIASES: &[(&str, &str)] =
    &[("no23", "no50"), ("cn11", "cnbj"), ("cz10a", "cz110"), ("fra", "frges"), ("frg", "frges"), ("lud", "lucl")];

pub const YES_IS_TRUE_KEYS: &[&str] = &["kb", "kc", "kh", "kk", "kn"];

pub const TRANSFORM_VALUE_ALIASES: &[(&str, &str, &str)] = &[("m0", "names", "prprname")];
