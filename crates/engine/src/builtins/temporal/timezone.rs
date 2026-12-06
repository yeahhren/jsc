use super::iso::{
    date_time_from_local_ns, local_epoch_ns, IsoDateTime, NS_MAX_INSTANT, NS_MIN_INSTANT, NS_PER_DAY, NS_PER_MIN,
};
use super::tzdata;
use crate::value::JsResult;
use crate::vm::Vm;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TimeZone {
    Offset(i64),
    Named(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Disambiguation {
    Compatible,
    Earlier,
    Later,
    Reject,
}

impl Disambiguation {
    pub fn parse(s: &str) -> Option<Disambiguation> {
        Some(match s {
            "compatible" => Disambiguation::Compatible,
            "earlier" => Disambiguation::Earlier,
            "later" => Disambiguation::Later,
            "reject" => Disambiguation::Reject,
            _ => return None,
        })
    }
}

pub fn is_valid_epoch_ns(ns: i128) -> bool {
    (NS_MIN_INSTANT..=NS_MAX_INSTANT).contains(&ns)
}

pub fn format_offset_minutes(minutes: i64) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    let a = minutes.abs();
    format!("{sign}{:02}:{:02}", a / 60, a % 60)
}

impl TimeZone {
    pub fn utc() -> TimeZone {
        TimeZone::Named("UTC".into())
    }

    pub fn id(&self) -> String {
        match self {
            TimeZone::Offset(m) => format_offset_minutes(*m),
            TimeZone::Named(n) => n.clone(),
        }
    }

    pub fn offset_ns_at(&self, epoch_ns: i128) -> i128 {
        match self {
            TimeZone::Offset(m) => *m as i128 * NS_PER_MIN,
            TimeZone::Named(n) => tzdata::offset_ns_at(n, epoch_ns),
        }
    }

    pub fn iso_date_time_for(&self, epoch_ns: i128) -> IsoDateTime {
        date_time_from_local_ns(epoch_ns + self.offset_ns_at(epoch_ns))
    }

    pub fn possible_epoch_ns(&self, dt: &IsoDateTime) -> Vec<i128> {
        let local = local_epoch_ns(dt);
        match self {
            TimeZone::Offset(m) => vec![local - *m as i128 * NS_PER_MIN],
            TimeZone::Named(n) => tzdata::possible_epoch_ns(n, local),
        }
    }

    pub fn next_transition(&self, epoch_ns: i128) -> Option<i128> {
        match self {
            TimeZone::Offset(_) => None,
            TimeZone::Named(n) => tzdata::next_transition(n, epoch_ns),
        }
    }

    pub fn previous_transition(&self, epoch_ns: i128) -> Option<i128> {
        match self {
            TimeZone::Offset(_) => None,
            TimeZone::Named(n) => tzdata::previous_transition(n, epoch_ns),
        }
    }

    pub fn same_zone(&self, other: &TimeZone) -> bool {
        match (self, other) {
            (TimeZone::Offset(a), TimeZone::Offset(b)) => a == b,
            (TimeZone::Named(a), TimeZone::Named(b)) => tzdata::same_identity(a, b),
            _ => false,
        }
    }
}

pub fn epoch_ns_for(vm: &mut Vm, tz: &TimeZone, dt: &IsoDateTime, d: Disambiguation) -> JsResult<i128> {
    let possible = tz.possible_epoch_ns(dt);
    for ns in &possible {
        if !is_valid_epoch_ns(*ns) {
            return vm.range_error("date-time is outside the representable range");
        }
    }
    disambiguate(vm, tz, dt, possible, d)
}

pub fn disambiguate(
    vm: &mut Vm,
    tz: &TimeZone,
    dt: &IsoDateTime,
    possible: Vec<i128>,
    d: Disambiguation,
) -> JsResult<i128> {
    match possible.len() {
        1 => return Ok(possible[0]),
        0 => {}
        n => {
            return match d {
                Disambiguation::Reject => vm.range_error("ambiguous local time"),
                Disambiguation::Later => Ok(possible[n - 1]),
                _ => Ok(possible[0]),
            }
        }
    }
    if d == Disambiguation::Reject {
        return vm.range_error("local time does not exist in the time zone");
    }
    let local = local_epoch_ns(dt);
    let before = tz.offset_ns_at(local - NS_PER_DAY);
    let after = tz.offset_ns_at(local + NS_PER_DAY);
    let gap = after - before;
    let shifted = if d == Disambiguation::Earlier { local - gap } else { local + gap };
    let candidates = tz.possible_epoch_ns(&date_time_from_local_ns(shifted));
    let pick = if d == Disambiguation::Earlier { candidates.first() } else { candidates.last() };
    match pick {
        Some(ns) if is_valid_epoch_ns(*ns) => Ok(*ns),
        _ => vm.range_error("date-time is outside the representable range"),
    }
}
