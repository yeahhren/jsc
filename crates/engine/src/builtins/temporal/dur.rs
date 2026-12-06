use super::iso::{NS_PER_DAY, NS_PER_HOUR, NS_PER_MIN, NS_PER_MS, NS_PER_SEC};
use super::units::Unit;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Dur {
    pub years: i128,
    pub months: i128,
    pub weeks: i128,
    pub days: i128,
    pub hours: i128,
    pub minutes: i128,
    pub seconds: i128,
    pub milliseconds: i128,
    pub microseconds: i128,
    pub nanoseconds: i128,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Internal {
    pub years: i128,
    pub months: i128,
    pub weeks: i128,
    pub days: i128,
    pub time: i128,
}

const MAX_CALENDAR: i128 = 1 << 32;
const MAX_SECONDS: i128 = 1 << 53;

impl Dur {
    pub fn fields(&self) -> [i128; 10] {
        [
            self.years,
            self.months,
            self.weeks,
            self.days,
            self.hours,
            self.minutes,
            self.seconds,
            self.milliseconds,
            self.microseconds,
            self.nanoseconds,
        ]
    }

    pub fn from_fields(f: [i128; 10]) -> Dur {
        Dur {
            years: f[0],
            months: f[1],
            weeks: f[2],
            days: f[3],
            hours: f[4],
            minutes: f[5],
            seconds: f[6],
            milliseconds: f[7],
            microseconds: f[8],
            nanoseconds: f[9],
        }
    }

    pub fn sign(&self) -> i32 {
        for f in self.fields() {
            if f != 0 {
                return if f < 0 { -1 } else { 1 };
            }
        }
        0
    }

    pub fn time_ns(&self) -> i128 {
        self.hours * NS_PER_HOUR
            + self.minutes * NS_PER_MIN
            + self.seconds * NS_PER_SEC
            + self.milliseconds * NS_PER_MS
            + self.microseconds * 1000
            + self.nanoseconds
    }

    pub fn is_valid(&self) -> bool {
        let mut sign = 0;
        for f in self.fields() {
            if f == 0 {
                continue;
            }
            let s = if f < 0 { -1 } else { 1 };
            if sign != 0 && sign != s {
                return false;
            }
            sign = s;
        }
        if self.years.abs() >= MAX_CALENDAR || self.months.abs() >= MAX_CALENDAR || self.weeks.abs() >= MAX_CALENDAR {
            return false;
        }
        (self.days * NS_PER_DAY + self.time_ns()).abs() < MAX_SECONDS * NS_PER_SEC
    }

    pub fn negated(&self) -> Dur {
        Dur::from_fields(self.fields().map(|f| -f))
    }

    pub fn abs(&self) -> Dur {
        Dur::from_fields(self.fields().map(|f| f.abs()))
    }

    pub fn has_calendar_units(&self) -> bool {
        self.years != 0 || self.months != 0 || self.weeks != 0
    }

    pub fn date_only(&self) -> Internal {
        Internal { years: self.years, months: self.months, weeks: self.weeks, days: self.days, time: 0 }
    }

    pub fn without_time(&self) -> Internal {
        let days = self.days + self.time_ns() / NS_PER_DAY;
        Internal { years: self.years, months: self.months, weeks: self.weeks, days, time: 0 }
    }

    pub fn to_internal(&self) -> Internal {
        Internal { time: self.time_ns(), ..self.date_only() }
    }

    pub fn to_internal_24h(&self) -> Internal {
        Internal {
            years: self.years,
            months: self.months,
            weeks: self.weeks,
            days: 0,
            time: self.time_ns() + self.days * NS_PER_DAY,
        }
    }

    pub fn default_largest_unit(&self) -> Unit {
        let order = [
            (self.years, Unit::Year),
            (self.months, Unit::Month),
            (self.weeks, Unit::Week),
            (self.days, Unit::Day),
            (self.hours, Unit::Hour),
            (self.minutes, Unit::Minute),
            (self.seconds, Unit::Second),
            (self.milliseconds, Unit::Millisecond),
            (self.microseconds, Unit::Microsecond),
        ];
        order.iter().find(|(v, _)| *v != 0).map(|(_, u)| *u).unwrap_or(Unit::Nanosecond)
    }
}

pub fn time_fields_from_ns(ns: i128, largest: Unit) -> [i128; 6] {
    let sign = if ns < 0 { -1 } else { 1 };
    let mut rest = ns.abs();
    let mut out = [0i128; 6];
    let units = [Unit::Hour, Unit::Minute, Unit::Second, Unit::Millisecond, Unit::Microsecond, Unit::Nanosecond];
    for (i, u) in units.iter().enumerate() {
        if *u > largest {
            continue;
        }
        let len = u.ns();
        out[i] = rest / len;
        rest %= len;
    }
    out.map(|v| v * sign)
}

impl Internal {
    pub fn to_dur(&self, largest: Unit) -> Dur {
        self.to_dur_balanced(largest, true)
    }

    pub fn to_dur_exact(&self, largest: Unit) -> Dur {
        self.to_dur_balanced(largest, false)
    }

    fn to_dur_balanced(&self, largest: Unit, balance_days: bool) -> Dur {
        let mut days = self.days;
        let mut time = self.time;
        if balance_days && largest >= Unit::Day {
            let whole = time / NS_PER_DAY;
            days += whole;
            time -= whole * NS_PER_DAY;
        }
        let t = time_fields_from_ns(time, largest.min(Unit::Hour));
        Dur {
            years: self.years,
            months: self.months,
            weeks: self.weeks,
            days,
            hours: t[0],
            minutes: t[1],
            seconds: t[2],
            milliseconds: t[3],
            microseconds: t[4],
            nanoseconds: t[5],
        }
    }

    pub fn sign(&self) -> i32 {
        for f in [self.years, self.months, self.weeks, self.days, self.time] {
            if f != 0 {
                return if f < 0 { -1 } else { 1 };
            }
        }
        0
    }
}
