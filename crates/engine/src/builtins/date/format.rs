use super::time::{fields, local_time, offset_at_utc, week_day, MS_PER_MINUTE};

pub const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn year_text(y: f64) -> String {
    if y >= 0.0 {
        format!("{:04}", y as i64)
    } else {
        format!("-{:06}", (-y) as i64)
    }
}

pub fn iso(t: f64) -> String {
    let f = fields(t);
    let year = if (0.0..=9999.0).contains(&f.year) {
        format!("{:04}", f.year as i64)
    } else if f.year < 0.0 {
        format!("-{:06}", (-f.year) as i64)
    } else {
        format!("+{:06}", f.year as i64)
    };
    format!(
        "{year}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        f.month as i64 + 1,
        f.date as i64,
        f.hours as i64,
        f.minutes as i64,
        f.seconds as i64,
        f.ms as i64
    )
}

pub fn date_part(t: f64) -> String {
    let f = fields(t);
    format!("{} {} {:02} {}", DAYS[week_day(t)], MONTHS[f.month as usize], f.date as i64, year_text(f.year))
}

fn offset_text(offset_ms: f64, colon: bool) -> String {
    let sign = if offset_ms < 0.0 { '-' } else { '+' };
    let minutes = (offset_ms.abs() / MS_PER_MINUTE) as i64;
    let sep = if colon { ":" } else { "" };
    format!("{sign}{:02}{sep}{:02}", minutes / 60, minutes % 60)
}

pub fn time_part(t_utc: f64) -> String {
    let offset = offset_at_utc(t_utc);
    let f = fields(local_time(t_utc));
    let zone = if offset == 0.0 {
        "Coordinated Universal Time".to_string()
    } else {
        format!("GMT{}", offset_text(offset, true))
    };
    format!(
        "{:02}:{:02}:{:02} GMT{} ({zone})",
        f.hours as i64,
        f.minutes as i64,
        f.seconds as i64,
        offset_text(offset, false)
    )
}

pub fn to_date_string(t_utc: f64) -> String {
    date_part(local_time(t_utc))
}

pub fn to_string(t_utc: f64) -> String {
    format!("{} {}", date_part(local_time(t_utc)), time_part(t_utc))
}

pub fn to_utc_string(t: f64) -> String {
    let f = fields(t);
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        DAYS[week_day(t)],
        f.date as i64,
        MONTHS[f.month as usize],
        year_text(f.year),
        f.hours as i64,
        f.minutes as i64,
        f.seconds as i64
    )
}

pub fn locale_date(t_utc: f64) -> String {
    let f = fields(local_time(t_utc));
    format!("{}/{}/{}", f.month as i64 + 1, f.date as i64, f.year as i64)
}

pub fn locale_time(t_utc: f64) -> String {
    let f = fields(local_time(t_utc));
    let h = f.hours as i64;
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let suffix = if h < 12 { "AM" } else { "PM" };
    format!("{h12}:{:02}:{:02} {suffix}", f.minutes as i64, f.seconds as i64)
}
