mod annot;
mod datetime;
mod duration;
mod scan;

pub use datetime::ParsedOffset;
pub use duration::parse_duration;

use super::iso::IsoTime;
use annot::{parse_annotations, valid_calendar_value};
use datetime::{parse_date, parse_month, parse_day, parse_offset, parse_time, parse_year};
use scan::Cur;

#[derive(Default, Clone, Debug)]
pub struct Parsed {
    pub year: Option<i32>,
    pub month: Option<u8>,
    pub day: Option<u8>,
    pub time: Option<IsoTime>,
    pub z: bool,
    pub offset: Option<ParsedOffset>,
    pub tz: Option<String>,
    pub calendar: Option<String>,
}

fn designator(c: &mut Cur, p: &mut Parsed) -> Option<()> {
    if c.eat_any(&['Z', 'z']).is_some() {
        p.z = true;
    } else if matches!(c.peek(), Some('+' | '-')) {
        p.offset = Some(parse_offset(c, true)?);
    }
    Some(())
}

fn finish(c: &mut Cur, p: &mut Parsed) -> Option<()> {
    parse_annotations(c, p)?;
    c.done().then_some(())
}

fn date_time(s: &str, time_required: bool) -> Option<Parsed> {
    let mut c = Cur::new(s);
    let (y, m, d) = parse_date(&mut c)?;
    let mut p = Parsed { year: Some(y), month: Some(m), day: Some(d), ..Parsed::default() };
    if c.eat_any(&['T', 't', ' ']).is_some() {
        p.time = Some(parse_time(&mut c)?);
        designator(&mut c, &mut p)?;
    } else if time_required {
        return None;
    }
    finish(&mut c, &mut p)?;
    Some(p)
}

pub fn parse_date_time(s: &str) -> Option<Parsed> {
    date_time(s, false)
}

pub fn parse_instant(s: &str) -> Option<Parsed> {
    let p = date_time(s, true)?;
    (p.z || p.offset.is_some()).then_some(p)
}

pub fn parse_zoned(s: &str) -> Option<Parsed> {
    let p = date_time(s, false)?;
    p.tz.is_some().then_some(p)
}

pub fn parse_year_month(s: &str) -> Option<Parsed> {
    if let Some(p) = date_time(s, false) {
        return Some(p);
    }
    let mut c = Cur::new(s);
    let y = parse_year(&mut c)?;
    c.eat('-');
    let m = parse_month(&mut c)?;
    let mut p = Parsed { year: Some(y), month: Some(m), ..Parsed::default() };
    finish(&mut c, &mut p)?;
    Some(p)
}

pub fn parse_month_day(s: &str) -> Option<Parsed> {
    if let Some(p) = date_time(s, false) {
        return Some(p);
    }
    let mut c = Cur::new(s);
    let dashed = c.eat('-');
    if dashed && !c.eat('-') {
        return None;
    }
    let m = parse_month(&mut c)?;
    c.eat('-');
    let d = parse_day(&mut c)?;
    let leap_ok = d <= super::iso::days_in_month(1972, m);
    if !leap_ok {
        return None;
    }
    let mut p = Parsed { month: Some(m), day: Some(d), ..Parsed::default() };
    finish(&mut c, &mut p)?;
    Some(p)
}

pub fn parse_time_string(s: &str) -> Option<Parsed> {
    if let Some(p) = date_time(s, true) {
        return Some(p);
    }
    let mut c = Cur::new(s);
    let had_t = c.eat_any(&['T', 't']).is_some();
    let mut p = Parsed { time: Some(parse_time(&mut c)?), ..Parsed::default() };
    designator(&mut c, &mut p)?;
    finish(&mut c, &mut p)?;
    if !had_t && (parse_year_month(s).is_some() || parse_month_day(s).is_some()) {
        return None;
    }
    Some(p)
}

pub fn parse_calendar_id(s: &str) -> Option<String> {
    valid_calendar_value(s).then(|| s.to_string())
}

pub fn parse_calendar_string(s: &str) -> Option<Option<String>> {
    let parsed = parse_date_time(s).or_else(|| parse_time_string(s)).or_else(|| parse_year_month(s)).or_else(|| parse_month_day(s));
    match parsed {
        Some(p) => Some(p.calendar),
        None => parse_calendar_id(s).map(Some),
    }
}

pub fn parse_offset_only(s: &str) -> Option<ParsedOffset> {
    let mut c = Cur::new(s);
    let o = parse_offset(&mut c, true)?;
    c.done().then_some(o)
}

pub fn is_time_zone_identifier(s: &str) -> bool {
    annot::valid_tz_annotation(s)
}

pub fn parse_zone_identifier(s: &str) -> Option<String> {
    if annot::valid_tz_annotation(s) {
        return Some(s.to_string());
    }
    let p = date_time(s, false)?;
    if let Some(tz) = p.tz {
        return Some(tz);
    }
    if p.z {
        return Some("UTC".to_string());
    }
    let o = p.offset?;
    (!o.sub_minute).then(|| super::timezone::format_offset_minutes((o.ns / super::iso::NS_PER_MIN) as i64))
}
