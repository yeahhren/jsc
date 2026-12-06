use super::scan::Cur;
use crate::builtins::temporal::iso::{days_in_month, IsoTime, NS_PER_SEC};

pub const MINUS: char = '\u{2212}';

pub fn parse_year(c: &mut Cur) -> Option<i32> {
    match c.peek()? {
        '+' | '-' | MINUS => {
            let neg = c.bump()? != '+';
            let v = c.digits(6)? as i32;
            if neg && v == 0 {
                return None;
            }
            Some(if neg { -v } else { v })
        }
        _ => c.digits(4).map(|v| v as i32),
    }
}

pub fn parse_month(c: &mut Cur) -> Option<u8> {
    let m = c.digits(2)?;
    (1..=12).contains(&m).then_some(m as u8)
}

pub fn parse_day(c: &mut Cur) -> Option<u8> {
    let d = c.digits(2)?;
    (1..=31).contains(&d).then_some(d as u8)
}

pub fn parse_date(c: &mut Cur) -> Option<(i32, u8, u8)> {
    let y = parse_year(c)?;
    let extended = c.eat('-');
    let m = parse_month(c)?;
    if extended && !c.eat('-') {
        return None;
    }
    let d = parse_day(c)?;
    (d <= days_in_month(y as i64, m)).then_some((y, m, d))
}

pub fn parse_fraction(c: &mut Cur) -> Option<(u32, u32)> {
    if c.eat_any(&['.', ',']).is_none() {
        return Some((0, 0));
    }
    let mut v = 0u32;
    let mut n = 0u32;
    while c.next_is_digit() {
        if n == 9 {
            return None;
        }
        v = v * 10 + c.bump()?.to_digit(10)?;
        n += 1;
    }
    if n == 0 {
        return None;
    }
    Some((v * 10u32.pow(9 - n), n))
}

pub struct RawTime {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub fraction: u32,
    pub has_seconds: bool,
}

pub fn parse_clock(c: &mut Cur, allow_leap: bool) -> Option<RawTime> {
    let hour = c.digits(2)?;
    if hour > 23 {
        return None;
    }
    let mut t = RawTime { hour, minute: 0, second: 0, fraction: 0, has_seconds: false };
    let extended = c.peek() == Some(':');
    if extended {
        c.bump();
    } else if !c.next_is_digit() {
        return Some(t);
    }
    t.minute = c.digits(2)?;
    if t.minute > 59 {
        return None;
    }
    if extended {
        if !c.eat(':') {
            return Some(t);
        }
    } else if !c.next_is_digit() {
        return Some(t);
    }
    t.second = c.digits(2)?;
    t.has_seconds = true;
    let max = if allow_leap { 60 } else { 59 };
    if t.second > max {
        return None;
    }
    t.fraction = parse_fraction(c)?.0;
    Some(t)
}

pub fn parse_time(c: &mut Cur) -> Option<IsoTime> {
    let t = parse_clock(c, true)?;
    let second = t.second.min(59) as u8;
    Some(IsoTime {
        hour: t.hour as u8,
        minute: t.minute as u8,
        second,
        millisecond: (t.fraction / 1_000_000) as u16,
        microsecond: (t.fraction / 1000 % 1000) as u16,
        nanosecond: (t.fraction % 1000) as u16,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedOffset {
    pub ns: i128,
    pub sub_minute: bool,
}

pub fn parse_offset(c: &mut Cur, allow_sub_minute: bool) -> Option<ParsedOffset> {
    let sign = match c.peek()? {
        '+' => 1,
        '-' | MINUS => -1,
        _ => return None,
    };
    c.bump();
    let t = parse_clock(c, false)?;
    let sub = t.has_seconds;
    if sub && !allow_sub_minute {
        return None;
    }
    let ns = (t.hour as i128 * 3600 + t.minute as i128 * 60 + t.second as i128) * NS_PER_SEC + t.fraction as i128;
    Some(ParsedOffset { ns: sign * ns, sub_minute: sub })
}
