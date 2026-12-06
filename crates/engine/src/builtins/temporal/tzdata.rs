use super::iso::NS_PER_DAY;
use icu_time::zone::iana::IanaParserExtended;
use icu_time::TimeZone as IcuZone;
use jiff::tz::{TimeZone, TimeZoneDatabase};
use jiff::Timestamp;
use rustc_hash::FxHashMap;
use std::cell::RefCell;

const NS_PER_SEC: i128 = 1_000_000_000;

struct Registry {
    db: TimeZoneDatabase,
    names: FxHashMap<String, String>,
    zones: FxHashMap<String, TimeZone>,
}

thread_local! {
    static REGISTRY: RefCell<Option<Registry>> = const { RefCell::new(None) };
}

fn with_registry<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
    REGISTRY.with(|cell| {
        let mut slot = cell.borrow_mut();
        let registry = slot.get_or_insert_with(|| {
            let db = TimeZoneDatabase::bundled();
            let names = db.available().map(|n| n.as_str().to_string()).map(|n| (n.to_ascii_lowercase(), n)).collect();
            Registry { db, names, zones: FxHashMap::default() }
        });
        f(registry)
    })
}

fn zone(name: &str) -> Option<TimeZone> {
    let name = super::tzlinks::data_name(name);
    with_registry(|r| {
        if let Some(z) = r.zones.get(name) {
            return Some(z.clone());
        }
        let z = r.db.get(name).ok()?;
        r.zones.insert(name.to_string(), z.clone());
        Some(z)
    })
}

fn timestamp(epoch_ns: i128) -> Timestamp {
    let seconds =
        epoch_ns.div_euclid(NS_PER_SEC).clamp(Timestamp::MIN.as_second() as i128, Timestamp::MAX.as_second() as i128);
    Timestamp::from_second(seconds as i64).unwrap_or(Timestamp::UNIX_EPOCH)
}

fn timestamp_ceil(epoch_ns: i128) -> Timestamp {
    timestamp(epoch_ns + NS_PER_SEC - 1)
}

pub fn canonical_name(name: &str) -> Option<String> {
    with_registry(|r| r.names.get(&name.to_ascii_lowercase()).cloned())
}

pub fn cldr_canonical(name: &str) -> Option<String> {
    if super::tzlinks::is_utc(name) {
        return Some("UTC".to_string());
    }
    let parsed = IanaParserExtended::new().parse(super::tzlinks::data_name(name));
    (parsed.time_zone != IcuZone::UNKNOWN).then(|| parsed.canonical.to_string())
}

pub fn same_identity(a: &str, b: &str) -> bool {
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    match (cldr_canonical(a), cldr_canonical(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

pub fn available_names() -> Vec<String> {
    let mut names: Vec<String> = with_registry(|r| r.names.values().cloned().collect());
    names.retain(|n| cldr_canonical(n).as_deref() == Some(n.as_str()));
    names.sort();
    names
}

pub fn offset_ns_at(name: &str, epoch_ns: i128) -> i128 {
    match zone(name) {
        Some(z) => z.to_offset(timestamp(epoch_ns)).seconds() as i128 * NS_PER_SEC,
        None => 0,
    }
}

pub fn possible_epoch_ns(name: &str, local_ns: i128) -> Vec<i128> {
    let before = offset_ns_at(name, local_ns - NS_PER_DAY);
    let after = offset_ns_at(name, local_ns + NS_PER_DAY);
    let mut out = Vec::new();
    for offset in [before, after] {
        let candidate = local_ns - offset;
        if offset_ns_at(name, candidate) == offset && !out.contains(&candidate) {
            out.push(candidate);
        }
    }
    out.sort();
    out
}

fn offset_changes(z: &TimeZone, at: Timestamp, offset_seconds: i32) -> bool {
    let before = Timestamp::from_second(at.as_second().saturating_sub(1)).unwrap_or(at);
    z.to_offset(before).seconds() != offset_seconds
}

pub fn next_transition(name: &str, epoch_ns: i128) -> Option<i128> {
    let z = zone(name)?;
    z.following(timestamp(epoch_ns))
        .take(64)
        .find(|t| offset_changes(&z, t.timestamp(), t.offset().seconds()))
        .map(|t| t.timestamp().as_second() as i128 * NS_PER_SEC)
}

pub fn previous_transition(name: &str, epoch_ns: i128) -> Option<i128> {
    let z = zone(name)?;
    z.preceding(timestamp_ceil(epoch_ns))
        .take(64)
        .find(|t| offset_changes(&z, t.timestamp(), t.offset().seconds()))
        .map(|t| t.timestamp().as_second() as i128 * NS_PER_SEC)
}
