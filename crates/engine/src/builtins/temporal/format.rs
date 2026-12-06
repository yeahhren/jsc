use super::cal::Cal;
use super::dur::Dur;
use super::iso::{IsoDate, IsoDateTime, IsoTime, NS_PER_HOUR, NS_PER_MIN, NS_PER_SEC};
use super::options::{Precision, Show};

pub fn format_year(y: i32) -> String {
    if (0..=9999).contains(&y) {
        format!("{y:04}")
    } else {
        format!("{}{:06}", if y < 0 { '-' } else { '+' }, y.abs())
    }
}

pub fn format_date(d: IsoDate) -> String {
    format!("{}-{:02}-{:02}", format_year(d.year), d.month, d.day)
}

pub fn format_year_month(d: IsoDate) -> String {
    format!("{}-{:02}", format_year(d.year), d.month)
}

pub fn format_month_day(d: IsoDate) -> String {
    format!("{:02}-{:02}", d.month, d.day)
}

fn fraction_digits(t: &IsoTime) -> String {
    format!("{:03}{:03}{:03}", t.millisecond, t.microsecond, t.nanosecond)
}

pub fn format_time(t: &IsoTime, precision: Precision) -> String {
    let hm = format!("{:02}:{:02}", t.hour, t.minute);
    match precision {
        Precision::Minute => hm,
        Precision::Auto => {
            let frac = fraction_digits(t);
            let trimmed = frac.trim_end_matches('0');
            if trimmed.is_empty() {
                format!("{hm}:{:02}", t.second)
            } else {
                format!("{hm}:{:02}.{trimmed}", t.second)
            }
        }
        Precision::Digits(0) => format!("{hm}:{:02}", t.second),
        Precision::Digits(n) => format!("{hm}:{:02}.{}", t.second, &fraction_digits(t)[..n as usize]),
    }
}

pub fn format_date_time(dt: &IsoDateTime, precision: Precision) -> String {
    format!("{}T{}", format_date(dt.date), format_time(&dt.time, precision))
}

pub fn calendar_suffix(show: Show, cal: Cal) -> String {
    match show {
        Show::Always => format!("[u-ca={}]", cal.id()),
        Show::Critical => format!("[!u-ca={}]", cal.id()),
        Show::Auto if !cal.is_iso() => format!("[u-ca={}]", cal.id()),
        _ => String::new(),
    }
}

pub fn format_offset_rounded(offset_ns: i128) -> String {
    let rounded = super::units::round_to_increment(offset_ns, NS_PER_MIN, super::units::RoundingMode::HalfExpand);
    let sign = if rounded < 0 { '-' } else { '+' };
    let a = rounded.abs();
    format!("{sign}{:02}:{:02}", a / NS_PER_HOUR, a % NS_PER_HOUR / NS_PER_MIN)
}

pub fn format_offset_exact(offset_ns: i128) -> String {
    let sign = if offset_ns < 0 { '-' } else { '+' };
    let a = offset_ns.abs();
    let mut out = format!("{sign}{:02}:{:02}", a / NS_PER_HOUR, a % NS_PER_HOUR / NS_PER_MIN);
    let sec = a % NS_PER_MIN / NS_PER_SEC;
    let frac = a % NS_PER_SEC;
    if sec != 0 || frac != 0 {
        out.push_str(&format!(":{sec:02}"));
        if frac != 0 {
            let f = format!("{frac:09}");
            out.push('.');
            out.push_str(f.trim_end_matches('0'));
        }
    }
    out
}

pub fn format_duration(d: &Dur, precision: Precision) -> String {
    let sign = d.sign();
    let a = d.abs();
    let mut out = String::new();
    if sign < 0 {
        out.push('-');
    }
    out.push('P');
    for (v, c) in [(a.years, 'Y'), (a.months, 'M'), (a.weeks, 'W'), (a.days, 'D')] {
        if v != 0 {
            out.push_str(&format!("{v}{c}"));
        }
    }
    let sub = a.milliseconds * 1_000_000 + a.microseconds * 1000 + a.nanoseconds;
    let total_ns = a.seconds * NS_PER_SEC + sub;
    let secs = total_ns / NS_PER_SEC;
    let frac = total_ns % NS_PER_SEC;
    let only_zero = a.fields().iter().all(|f| *f == 0);
    let show_seconds = secs != 0 || frac != 0 || only_zero || precision != Precision::Auto;
    let has_time = a.hours != 0 || a.minutes != 0 || show_seconds;
    if has_time {
        out.push('T');
        if a.hours != 0 {
            out.push_str(&format!("{}H", a.hours));
        }
        if a.minutes != 0 {
            out.push_str(&format!("{}M", a.minutes));
        }
        if show_seconds {
            out.push_str(&secs.to_string());
            let f = format!("{frac:09}");
            match precision {
                Precision::Auto if frac != 0 => {
                    out.push('.');
                    out.push_str(f.trim_end_matches('0'));
                }
                Precision::Digits(n) if n > 0 => {
                    out.push('.');
                    out.push_str(&f[..n as usize]);
                }
                _ => {}
            }
            out.push('S');
        }
    }
    out
}
