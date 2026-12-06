use super::datetime::MINUS;
use super::scan::Cur;
use crate::builtins::temporal::dur::{time_fields_from_ns, Dur};
use crate::builtins::temporal::units::Unit;

struct Number {
    whole: i128,
    fraction: Option<i128>,
}

fn number(c: &mut Cur, allow_fraction: bool) -> Option<Number> {
    let mut whole: i128 = 0;
    let mut count = 0;
    while c.next_is_digit() {
        whole = whole.checked_mul(10)?.checked_add(c.bump()?.to_digit(10)? as i128)?;
        if whole >= 1_000_000_000_000_000_000_000_000_000_000 {
            return None;
        }
        count += 1;
    }
    if count == 0 {
        return None;
    }
    let mut fraction = None;
    if allow_fraction && matches!(c.peek(), Some('.' | ',')) {
        c.bump();
        let mut v: i128 = 0;
        let mut n = 0;
        while c.next_is_digit() {
            if n == 9 {
                return None;
            }
            v = v * 10 + c.bump()?.to_digit(10)? as i128;
            n += 1;
        }
        if n == 0 {
            return None;
        }
        fraction = Some(v * 10i128.pow(9 - n));
    }
    Some(Number { whole, fraction })
}

fn designator(c: &mut Cur) -> Option<char> {
    let ch = c.peek()?.to_ascii_uppercase();
    c.bump();
    Some(ch)
}

pub fn parse_duration(s: &str) -> Option<Dur> {
    let mut c = Cur::new(s);
    let sign: i128 = match c.peek()? {
        '-' | MINUS => -1,
        _ => 1,
    };
    c.eat_any(&['+', '-', MINUS]);
    if !c.eat_any(&['P', 'p']).is_some() {
        return None;
    }
    let mut d = Dur::default();
    let mut any = false;
    let mut last_date = 0;
    while c.next_is_digit() {
        let n = number(&mut c, false)?;
        let (rank, slot) = match designator(&mut c)? {
            'Y' => (1, &mut d.years),
            'M' => (2, &mut d.months),
            'W' => (3, &mut d.weeks),
            'D' => (4, &mut d.days),
            _ => return None,
        };
        if rank <= last_date {
            return None;
        }
        last_date = rank;
        *slot = n.whole * sign;
        any = true;
    }
    if c.eat_any(&['T', 't']).is_some() {
        let mut last = 0;
        let mut time_any = false;
        let mut fraction_seen = false;
        while c.next_is_digit() {
            if fraction_seen {
                return None;
            }
            let n = number(&mut c, true)?;
            let ch = designator(&mut c)?;
            let (rank, unit_ns) = match ch {
                'H' => (1, Unit::Hour.ns()),
                'M' => (2, Unit::Minute.ns()),
                'S' => (3, Unit::Second.ns()),
                _ => return None,
            };
            if rank <= last {
                return None;
            }
            last = rank;
            time_any = true;
            match rank {
                1 => d.hours = n.whole * sign,
                2 => d.minutes = n.whole * sign,
                _ => d.seconds = n.whole * sign,
            }
            if let Some(f) = n.fraction {
                fraction_seen = true;
                let ns = f * unit_ns / 1_000_000_000 * sign;
                let t = time_fields_from_ns(ns, Unit::Minute);
                match rank {
                    1 => {
                        d.minutes = t[1];
                        d.seconds = t[2];
                    }
                    2 => d.seconds = t[2],
                    _ => {}
                }
                d.milliseconds = t[3];
                d.microseconds = t[4];
                d.nanoseconds = t[5];
            }
        }
        if !time_any {
            return None;
        }
        any = true;
    }
    (any && c.done() && d.is_valid()).then_some(d)
}
