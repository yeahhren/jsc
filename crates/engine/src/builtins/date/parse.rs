use super::format::MONTHS;
use super::time::{make_date, make_day, make_time, time_clip, utc_from_local};

struct Cursor<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Cursor<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn digits(&mut self, n: usize) -> Option<f64> {
        let end = self.i + n;
        let slice = self.s.get(self.i..end)?;
        if !slice.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.i = end;
        Some(slice.iter().fold(0.0, |a, d| a * 10.0 + f64::from(d - b'0')))
    }

    fn done(&self) -> bool {
        self.i >= self.s.len()
    }
}

fn parse_iso(s: &str) -> Option<f64> {
    let mut c = Cursor { s: s.as_bytes(), i: 0 };
    let year = if c.peek() == Some(b'+') || c.peek() == Some(b'-') {
        let neg = c.peek() == Some(b'-');
        c.i += 1;
        let y = c.digits(6)?;
        if neg && y == 0.0 {
            return None;
        }
        if neg {
            -y
        } else {
            y
        }
    } else {
        c.digits(4)?
    };
    let mut month = 1.0;
    let mut date = 1.0;
    if c.eat(b'-') {
        month = c.digits(2)?;
        if c.eat(b'-') {
            date = c.digits(2)?;
        }
    }
    if !(1.0..=12.0).contains(&month) || !(1.0..=31.0).contains(&date) {
        return None;
    }
    let (mut h, mut mi, mut sec, mut ms) = (0.0, 0.0, 0.0, 0.0);
    let mut has_time = false;
    let mut offset: Option<f64> = None;
    if c.eat(b'T') || c.eat(b't') || c.eat(b' ') {
        has_time = true;
        h = c.digits(2)?;
        if !c.eat(b':') {
            return None;
        }
        mi = c.digits(2)?;
        if c.eat(b':') {
            sec = c.digits(2)?;
            if c.eat(b'.') {
                let start = c.i;
                while c.peek().is_some_and(|b| b.is_ascii_digit()) {
                    c.i += 1;
                }
                if c.i == start {
                    return None;
                }
                let frac = &s[start..c.i];
                let padded: String = frac.chars().chain("000".chars()).take(3).collect();
                ms = padded.parse().ok()?;
            }
        }
        if c.eat(b'Z') || c.eat(b'z') {
            offset = Some(0.0);
        } else if matches!(c.peek(), Some(b'+') | Some(b'-')) {
            let neg = c.peek() == Some(b'-');
            c.i += 1;
            let oh = c.digits(2)?;
            c.eat(b':');
            let om = c.digits(2)?;
            let total = (oh * 60.0 + om) * 60_000.0;
            offset = Some(if neg { -total } else { total });
        }
    }
    if !c.done() {
        return None;
    }
    if h > 24.0 || mi > 59.0 || sec > 59.0 || (h == 24.0 && (mi > 0.0 || sec > 0.0 || ms > 0.0)) {
        return None;
    }
    let t = make_date(make_day(year, month - 1.0, date), make_time(h, mi, sec, ms));
    let utc = match offset {
        Some(o) => t - o,
        None if has_time => utc_from_local(t),
        None => t,
    };
    Some(time_clip(utc))
}

fn month_index(word: &str) -> Option<f64> {
    if word.len() < 3 {
        return None;
    }
    let lower = word.to_ascii_lowercase();
    MONTHS.iter().position(|m| lower.starts_with(&m.to_ascii_lowercase())).map(|i| i as f64)
}

fn parse_legacy(s: &str) -> Option<f64> {
    let mut month: Option<f64> = None;
    let (mut h, mut mi, mut sec, mut ms) = (0.0, 0.0, 0.0, 0.0);
    let mut offset: Option<f64> = None;
    let mut pm: Option<bool> = None;
    let mut time_seen = false;
    let mut numbers: Vec<f64> = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'(' {
            while i < bytes.len() && bytes[i] != b')' {
                i += 1;
            }
            i += 1;
        } else if b.is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let word = &s[start..i];
            let lower = word.to_ascii_lowercase();
            match lower.as_str() {
                "am" => pm = Some(false),
                "pm" => pm = Some(true),
                "gmt" | "utc" | "ut" | "z" => offset = offset.or(Some(0.0)),
                _ => {
                    if let Some(m) = month_index(word) {
                        month = Some(m);
                    } else if !["sun", "mon", "tue", "wed", "thu", "fri", "sat", "at", "t"]
                        .iter()
                        .any(|d| lower.starts_with(d))
                    {
                        return None;
                    }
                }
            }
        } else if b.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let n: f64 = s[start..i].parse().ok()?;
            if i < bytes.len() && bytes[i] == b':' && h == 0.0 && mi == 0.0 {
                h = n;
                time_seen = true;
                i += 1;
                let ms_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                mi = s[ms_start..i].parse().ok()?;
                if i < bytes.len() && bytes[i] == b':' {
                    i += 1;
                    let ss = i;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    sec = s[ss..i].parse().ok()?;
                    if i < bytes.len() && bytes[i] == b'.' {
                        i += 1;
                        let fs = i;
                        while i < bytes.len() && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                        let frac: String = s[fs..i].chars().chain("000".chars()).take(3).collect();
                        ms = frac.parse().ok()?;
                    }
                }
            } else {
                numbers.push(n);
                if i < bytes.len() && (bytes[i] == b'/' || bytes[i] == b'-' || bytes[i] == b',' || bytes[i] == b'.') {
                    i += 1;
                }
            }
        } else if (b == b'+' || b == b'-') && (offset.is_some() || time_seen) {
            let neg = b == b'-';
            i += 1;
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b':') {
                i += 1;
            }
            let digits: String = s[start..i].chars().filter(char::is_ascii_digit).collect();
            let v: f64 = digits.parse().ok()?;
            let (oh, om) = if digits.len() <= 2 { (v, 0.0) } else { ((v / 100.0).floor(), v % 100.0) };
            let total = (oh * 60.0 + om) * 60_000.0;
            offset = Some(if neg { -total } else { total });
        } else {
            i += 1;
        }
    }
    let (mut year, day) = match (month, numbers.as_slice()) {
        (Some(_), [d, y]) if *d > 31.0 => (*d, *y),
        (Some(_), [d, y]) => (*y, *d),
        (Some(_), [d]) => (2001.0, *d),
        (None, [m, d, y]) if *m > 31.0 => {
            month = Some(*d - 1.0);
            (*m, *y)
        }
        (None, [m, d, y]) => {
            month = Some(*m - 1.0);
            (*y, *d)
        }
        _ => return None,
    };
    if year < 50.0 {
        year += 2000.0;
    } else if year < 100.0 {
        year += 1900.0;
    }
    if let Some(p) = pm {
        if p && h < 12.0 {
            h += 12.0;
        } else if !p && h == 12.0 {
            h = 0.0;
        }
    }
    let month = month?;
    if !(0.0..12.0).contains(&month) || !(1.0..=31.0).contains(&day) || h > 24.0 || mi > 59.0 || sec > 59.0 {
        return None;
    }
    let t = make_date(make_day(year, month, day), make_time(h, mi, sec, ms));
    let utc = match offset {
        Some(o) => t - o,
        None => utc_from_local(t),
    };
    Some(time_clip(utc))
}

pub fn parse(s: &str) -> f64 {
    let s = s.trim();
    if let Some(v) = parse_iso(s) {
        return v;
    }
    if looks_iso(s) {
        return f64::NAN;
    }
    parse_legacy(s).unwrap_or(f64::NAN)
}

fn looks_iso(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| r.into_iter().all(|i| b.get(i).is_some_and(u8::is_ascii_digit));
    digits(0..4) && b.get(4) == Some(&b'-') && digits(5..7) && b.get(7) == Some(&b'-') && digits(8..10) && b.get(10) == Some(&b'T')
}
