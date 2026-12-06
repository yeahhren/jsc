#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Instant,
    Moment,
    PlainDate,
    PlainTime,
    PlainDateTime,
    PlainYearMonth,
    PlainMonthDay,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Required {
    Any,
    Date,
    Time,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Defaults {
    Date,
    Time,
    All,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Components {
    pub weekday: Option<&'static str>,
    pub era: Option<&'static str>,
    pub year: Option<&'static str>,
    pub month: Option<&'static str>,
    pub day: Option<&'static str>,
    pub day_period: Option<&'static str>,
    pub hour: Option<&'static str>,
    pub minute: Option<&'static str>,
    pub second: Option<&'static str>,
    pub fractional: Option<u8>,
    pub zone_name: Option<&'static str>,
}

pub const NUMERIC: &str = "numeric";

impl Components {
    pub fn has_date(&self) -> bool {
        self.weekday.is_some() || self.year.is_some() || self.month.is_some() || self.day.is_some()
    }

    pub fn has_time(&self) -> bool {
        self.day_period.is_some()
            || self.hour.is_some()
            || self.minute.is_some()
            || self.second.is_some()
            || self.fractional.is_some()
    }

    pub fn apply_defaults(&mut self, defaults: Defaults) {
        if matches!(defaults, Defaults::Date | Defaults::All) {
            self.year = Some(NUMERIC);
            self.month = Some(NUMERIC);
            self.day = Some(NUMERIC);
        }
        if matches!(defaults, Defaults::Time | Defaults::All) {
            self.hour = Some(NUMERIC);
            self.minute = Some(NUMERIC);
            self.second = Some(NUMERIC);
        }
    }

    pub fn restrict(&self, kind: Kind) -> Components {
        let mut c = self.clone();
        let (date, time) = match kind {
            Kind::Instant | Kind::Moment | Kind::PlainDateTime => (true, true),
            Kind::PlainDate | Kind::PlainYearMonth | Kind::PlainMonthDay => (true, false),
            Kind::PlainTime => (false, true),
        };
        if !date {
            c.weekday = None;
            c.era = None;
            c.year = None;
            c.month = None;
            c.day = None;
        }
        if !time {
            c.day_period = None;
            c.hour = None;
            c.minute = None;
            c.second = None;
            c.fractional = None;
        }
        match kind {
            Kind::PlainYearMonth => {
                c.weekday = None;
                c.day = None;
            }
            Kind::PlainMonthDay => {
                c.weekday = None;
                c.era = None;
                c.year = None;
            }
            _ => {}
        }
        if !matches!(kind, Kind::Instant | Kind::Moment) {
            c.zone_name = None;
        }
        c
    }

    pub fn defaults_for(kind: Kind) -> Components {
        let mut c = Components::default();
        match kind {
            Kind::Instant | Kind::PlainDate => c.apply_defaults(Defaults::Date),
            Kind::Moment | Kind::PlainDateTime => c.apply_defaults(Defaults::All),
            Kind::PlainTime => c.apply_defaults(Defaults::Time),
            Kind::PlainYearMonth => {
                c.year = Some(NUMERIC);
                c.month = Some(NUMERIC);
            }
            Kind::PlainMonthDay => {
                c.month = Some(NUMERIC);
                c.day = Some(NUMERIC);
            }
        }
        c
    }
}

pub fn intern(list: &[&'static str], value: &str) -> Option<&'static str> {
    list.iter().copied().find(|s| *s == value)
}
