use crate::builtins::temporal::timezone::{format_offset_minutes, TimeZone};
use crate::builtins::temporal::tzdata;
use crate::value::JsResult;
use crate::vm::Vm;

fn digits(s: &str) -> Option<u32> {
    if s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}

pub fn parse_offset(s: &str) -> Option<i64> {
    let sign = match s.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let rest = &s[1..];
    let (h, m) = match rest.len() {
        2 => (digits(rest)?, 0),
        4 => (digits(&rest[..2])?, digits(&rest[2..])?),
        5 if rest.as_bytes()[2] == b':' => (digits(&rest[..2])?, digits(&rest[3..])?),
        _ => return None,
    };
    if h > 23 || m > 59 {
        return None;
    }
    Some(sign * (h as i64 * 60 + m as i64))
}

pub fn resolve(vm: &mut Vm, id: &str) -> JsResult<TimeZone> {
    if id.starts_with(['+', '-']) {
        return match parse_offset(id) {
            Some(m) => Ok(TimeZone::Offset(m)),
            None => vm.range_error(&format!("invalid time zone: {id}")),
        };
    }
    match tzdata::canonical_name(id) {
        Some(name) if is_iana_zone(&name) => Ok(TimeZone::Named(name)),
        _ => vm.range_error(&format!("invalid time zone: {id}")),
    }
}

const LEGACY: &[&str] = &[
    "ACT", "AET", "AGT", "ART", "AST", "BET", "BST", "CAT", "CNT", "CST", "CTT", "EAT", "ECT", "IET", "IST", "JST",
    "MIT", "NET", "NST", "PLT", "PNT", "PRT", "PST", "SST", "VST",
];

fn is_iana_zone(name: &str) -> bool {
    !LEGACY.contains(&name)
}

pub fn display_id(zone: &TimeZone) -> String {
    match zone {
        TimeZone::Offset(m) => format_offset_minutes(*m),
        TimeZone::Named(n) => n.clone(),
    }
}

pub fn system_zone() -> TimeZone {
    jiff::tz::TimeZone::system()
        .iana_name()
        .and_then(tzdata::canonical_name)
        .map_or_else(TimeZone::utc, TimeZone::Named)
}
