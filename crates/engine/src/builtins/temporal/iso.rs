pub const NS_PER_MS: i128 = 1_000_000;
pub const NS_PER_SEC: i128 = 1_000_000_000;
pub const NS_PER_MIN: i128 = 60 * NS_PER_SEC;
pub const NS_PER_HOUR: i128 = 60 * NS_PER_MIN;
pub const NS_PER_DAY: i128 = 24 * NS_PER_HOUR;
pub const NS_MAX_INSTANT: i128 = 8_640_000_000_000_000_000_000;
pub const NS_MIN_INSTANT: i128 = -NS_MAX_INSTANT;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct IsoDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct IsoTime {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millisecond: u16,
    pub microsecond: u16,
    pub nanosecond: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct IsoDateTime {
    pub date: IsoDate,
    pub time: IsoTime,
}

pub fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

pub fn days_in_month(year: i64, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
    }
}

pub fn days_in_year(year: i64) -> u16 {
    if is_leap_year(year) {
        366
    } else {
        365
    }
}

pub fn epoch_days(year: i64, month: u8, day: u8) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = month as i64;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn date_from_epoch_days(days: i64) -> IsoDate {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let y = if m <= 2 { y + 1 } else { y };
    IsoDate { year: y as i32, month: m, day: d }
}

pub fn day_of_week(date: IsoDate) -> u8 {
    let days = epoch_days(date.year as i64, date.month, date.day);
    (days + 3).rem_euclid(7) as u8 + 1
}

pub fn day_of_year(date: IsoDate) -> u16 {
    (epoch_days(date.year as i64, date.month, date.day) - epoch_days(date.year as i64, 1, 1) + 1) as u16
}

fn weeks_in_year(year: i64) -> i64 {
    let jan1 = day_of_week(IsoDate { year: year as i32, month: 1, day: 1 });
    if jan1 == 4 || (jan1 == 3 && is_leap_year(year)) {
        53
    } else {
        52
    }
}

pub fn week_of_year(date: IsoDate) -> (u8, i32) {
    let doy = day_of_year(date) as i64;
    let dow = day_of_week(date) as i64;
    let mut week = (doy - dow + 10) / 7;
    let mut year = date.year;
    if week < 1 {
        year -= 1;
        week = weeks_in_year(year as i64);
    } else if week > weeks_in_year(date.year as i64) {
        week = 1;
        year += 1;
    }
    (week as u8, year)
}

pub fn is_valid_date(year: i64, month: i64, day: i64) -> bool {
    (1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month as u8) as i64
}

pub fn constrain_date(year: i32, month: i64, day: i64) -> IsoDate {
    let month = month.clamp(1, 12) as u8;
    let day = day.clamp(1, days_in_month(year as i64, month) as i64) as u8;
    IsoDate { year, month, day }
}

pub fn date_epoch_days(date: IsoDate) -> i64 {
    epoch_days(date.year as i64, date.month, date.day)
}

const MIN_DATE_DAYS: i64 = -100_000_001;
const MAX_DATE_DAYS: i64 = 100_000_000;

pub fn date_within_limits(date: IsoDate) -> bool {
    (MIN_DATE_DAYS..=MAX_DATE_DAYS).contains(&date_epoch_days(date))
}

pub fn date_time_within_limits(dt: &IsoDateTime) -> bool {
    let days = date_epoch_days(dt.date);
    if days.abs() > 100_000_001 {
        return false;
    }
    let ns = local_epoch_ns(dt);
    ns > NS_MIN_INSTANT - NS_PER_DAY && ns < NS_MAX_INSTANT + NS_PER_DAY
}

pub fn local_epoch_ns(dt: &IsoDateTime) -> i128 {
    date_epoch_days(dt.date) as i128 * NS_PER_DAY + dt.time.to_ns() as i128
}

pub fn date_time_from_local_ns(ns: i128) -> IsoDateTime {
    let days = ns.div_euclid(NS_PER_DAY);
    let rem = ns.rem_euclid(NS_PER_DAY);
    IsoDateTime { date: date_from_epoch_days(days as i64), time: IsoTime::from_ns(rem as i64) }
}

pub fn add_days(date: IsoDate, days: i64) -> IsoDate {
    date_from_epoch_days(date_epoch_days(date) + days)
}

impl IsoTime {
    pub const MIDNIGHT: IsoTime = IsoTime { hour: 0, minute: 0, second: 0, millisecond: 0, microsecond: 0, nanosecond: 0 };

    pub fn to_ns(&self) -> i64 {
        ((self.hour as i64 * 60 + self.minute as i64) * 60 + self.second as i64) * 1_000_000_000
            + self.millisecond as i64 * 1_000_000
            + self.microsecond as i64 * 1_000
            + self.nanosecond as i64
    }

    pub fn from_ns(ns: i64) -> IsoTime {
        let total_s = ns / 1_000_000_000;
        let sub = ns % 1_000_000_000;
        IsoTime {
            hour: (total_s / 3600) as u8,
            minute: (total_s / 60 % 60) as u8,
            second: (total_s % 60) as u8,
            millisecond: (sub / 1_000_000) as u16,
            microsecond: (sub / 1_000 % 1_000) as u16,
            nanosecond: (sub % 1_000) as u16,
        }
    }

    pub fn is_valid(h: i64, mi: i64, s: i64, ms: i64, us: i64, ns: i64) -> bool {
        (0..24).contains(&h)
            && (0..60).contains(&mi)
            && (0..60).contains(&s)
            && (0..1000).contains(&ms)
            && (0..1000).contains(&us)
            && (0..1000).contains(&ns)
    }

    pub fn constrain(h: i64, mi: i64, s: i64, ms: i64, us: i64, ns: i64) -> IsoTime {
        IsoTime {
            hour: h.clamp(0, 23) as u8,
            minute: mi.clamp(0, 59) as u8,
            second: s.clamp(0, 59) as u8,
            millisecond: ms.clamp(0, 999) as u16,
            microsecond: us.clamp(0, 999) as u16,
            nanosecond: ns.clamp(0, 999) as u16,
        }
    }

    pub fn balance_ns(ns: i128) -> (i64, IsoTime) {
        let days = ns.div_euclid(NS_PER_DAY) as i64;
        let rem = ns.rem_euclid(NS_PER_DAY) as i64;
        (days, IsoTime::from_ns(rem))
    }
}

impl IsoDateTime {
    pub fn new(date: IsoDate, time: IsoTime) -> IsoDateTime {
        IsoDateTime { date, time }
    }

    pub fn midnight(date: IsoDate) -> IsoDateTime {
        IsoDateTime { date, time: IsoTime::MIDNIGHT }
    }
}
