use super::iso::{NS_PER_DAY, NS_PER_HOUR, NS_PER_MIN, NS_PER_MS, NS_PER_SEC};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Unit {
    Nanosecond,
    Microsecond,
    Millisecond,
    Second,
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnitOpt {
    Unset,
    Auto,
    Unit(Unit),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnitGroup {
    Date,
    Time,
    DateTime,
}

impl Unit {
    pub fn parse(s: &str) -> Option<Unit> {
        Some(match s {
            "year" | "years" => Unit::Year,
            "month" | "months" => Unit::Month,
            "week" | "weeks" => Unit::Week,
            "day" | "days" => Unit::Day,
            "hour" | "hours" => Unit::Hour,
            "minute" | "minutes" => Unit::Minute,
            "second" | "seconds" => Unit::Second,
            "millisecond" | "milliseconds" => Unit::Millisecond,
            "microsecond" | "microseconds" => Unit::Microsecond,
            "nanosecond" | "nanoseconds" => Unit::Nanosecond,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Unit::Year => "year",
            Unit::Month => "month",
            Unit::Week => "week",
            Unit::Day => "day",
            Unit::Hour => "hour",
            Unit::Minute => "minute",
            Unit::Second => "second",
            Unit::Millisecond => "millisecond",
            Unit::Microsecond => "microsecond",
            Unit::Nanosecond => "nanosecond",
        }
    }

    pub fn ns(self) -> i128 {
        match self {
            Unit::Nanosecond => 1,
            Unit::Microsecond => 1_000,
            Unit::Millisecond => NS_PER_MS,
            Unit::Second => NS_PER_SEC,
            Unit::Minute => NS_PER_MIN,
            Unit::Hour => NS_PER_HOUR,
            Unit::Day => NS_PER_DAY,
            _ => 0,
        }
    }

    pub fn is_date(self) -> bool {
        self >= Unit::Day
    }

    pub fn is_time(self) -> bool {
        self < Unit::Day
    }

    pub fn is_calendar(self) -> bool {
        self >= Unit::Week
    }

    pub fn max_increment(self) -> Option<i128> {
        match self {
            Unit::Hour => Some(24),
            Unit::Minute | Unit::Second => Some(60),
            Unit::Millisecond | Unit::Microsecond | Unit::Nanosecond => Some(1000),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RoundingMode {
    Ceil,
    Floor,
    Expand,
    Trunc,
    HalfCeil,
    HalfFloor,
    HalfExpand,
    HalfTrunc,
    HalfEven,
}

impl RoundingMode {
    pub fn parse(s: &str) -> Option<RoundingMode> {
        Some(match s {
            "ceil" => RoundingMode::Ceil,
            "floor" => RoundingMode::Floor,
            "expand" => RoundingMode::Expand,
            "trunc" => RoundingMode::Trunc,
            "halfCeil" => RoundingMode::HalfCeil,
            "halfFloor" => RoundingMode::HalfFloor,
            "halfExpand" => RoundingMode::HalfExpand,
            "halfTrunc" => RoundingMode::HalfTrunc,
            "halfEven" => RoundingMode::HalfEven,
            _ => return None,
        })
    }

    pub fn negate(self) -> RoundingMode {
        match self {
            RoundingMode::Ceil => RoundingMode::Floor,
            RoundingMode::Floor => RoundingMode::Ceil,
            RoundingMode::HalfCeil => RoundingMode::HalfFloor,
            RoundingMode::HalfFloor => RoundingMode::HalfCeil,
            other => other,
        }
    }
}

pub fn round_up_decision(mode: RoundingMode, negative: bool, twice_rem_vs_inc: std::cmp::Ordering, q_odd: bool) -> bool {
    use std::cmp::Ordering::*;
    match mode {
        RoundingMode::Ceil => !negative,
        RoundingMode::Floor => negative,
        RoundingMode::Expand => true,
        RoundingMode::Trunc => false,
        _ => match twice_rem_vs_inc {
            Greater => true,
            Less => false,
            Equal => match mode {
                RoundingMode::HalfCeil => !negative,
                RoundingMode::HalfFloor => negative,
                RoundingMode::HalfExpand => true,
                RoundingMode::HalfTrunc => false,
                _ => q_odd,
            },
        },
    }
}

pub fn round_to_increment(x: i128, increment: i128, mode: RoundingMode) -> i128 {
    let negative = x < 0;
    let ax = x.abs();
    let q = ax / increment;
    let rem = ax % increment;
    if rem == 0 {
        return x;
    }
    let up = round_up_decision(mode, negative, (rem * 2).cmp(&increment), q % 2 == 1);
    let magnitude = (q + up as i128) * increment;
    if negative {
        -magnitude
    } else {
        magnitude
    }
}

pub fn round_to_increment_as_if_positive(x: i128, increment: i128, mode: RoundingMode) -> i128 {
    let q = x.div_euclid(increment);
    let rem = x.rem_euclid(increment);
    if rem == 0 {
        return x;
    }
    let up = round_up_decision(mode, false, (rem * 2).cmp(&increment), q % 2 != 0);
    (q + up as i128) * increment
}
