use super::datetime::{parse_offset, MINUS};
use super::scan::Cur;
use super::Parsed;

fn valid_key(k: &str) -> bool {
    let mut it = k.chars();
    match it.next() {
        Some(c) if c.is_ascii_lowercase() || c == '_' => {}
        _ => return false,
    }
    it.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

pub fn valid_calendar_value(v: &str) -> bool {
    !v.is_empty() && v.split('-').all(|p| (3..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn valid_iana_component(p: &str) -> bool {
    if p.is_empty() || p.len() > 14 || p == "." || p == ".." {
        return false;
    }
    let mut it = p.chars();
    let first = it.next().unwrap_or(' ');
    if !(first.is_ascii_alphabetic() || first == '.' || first == '_') {
        return false;
    }
    it.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
}

pub fn valid_tz_annotation(s: &str) -> bool {
    if s.starts_with(['+', '-', MINUS]) {
        let mut c = Cur::new(s);
        return parse_offset(&mut c, false).is_some() && c.done();
    }
    s.split('/').all(valid_iana_component)
}

pub fn parse_annotations(c: &mut Cur, p: &mut Parsed) -> Option<()> {
    let mut first = true;
    let mut calendars = 0;
    let mut critical_calendar = false;
    while c.peek() == Some('[') {
        c.bump();
        let critical = c.eat('!');
        let start = c.pos;
        while c.peek().is_some_and(|ch| ch != ']') {
            c.bump();
        }
        let content = c.rest_from(start);
        if !c.eat(']') {
            return None;
        }
        match content.split_once('=') {
            Some((key, value)) => {
                if !valid_key(key) || !valid_calendar_value(value) {
                    return None;
                }
                if key == "u-ca" {
                    calendars += 1;
                    critical_calendar |= critical;
                    if p.calendar.is_none() {
                        p.calendar = Some(value.to_string());
                    }
                } else if critical {
                    return None;
                }
            }
            None => {
                if !first || !valid_tz_annotation(&content) {
                    return None;
                }
                p.tz = Some(content);
            }
        }
        first = false;
    }
    if calendars > 1 && critical_calendar {
        return None;
    }
    Some(())
}
