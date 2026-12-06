use super::arith::add_internal_date;
use super::cal::Cal;
use super::diff::difference_date;
use super::dur::Internal;
use super::iso::{add_days, local_epoch_ns, IsoDate, IsoDateTime, NS_PER_DAY};
use super::numeric::{ratio_f64, sign_of};
use super::options::Overflow;
use super::timezone::{epoch_ns_for, Disambiguation, TimeZone};
use super::units::{round_to_increment, round_up_decision, RoundingMode, Unit};
use crate::value::JsResult;
use crate::vm::Vm;

#[derive(Clone, Copy)]
pub struct Origin<'a> {
    pub tz: &'a TimeZone,
    pub ns: i128,
}

pub struct Nudged {
    pub dur: Internal,
    pub ns: i128,
    pub expanded: bool,
}

pub struct Progress {
    pub base: i128,
    pub num: i128,
    pub den: i128,
    pub step: i128,
}

impl Progress {
    pub fn total(&self) -> f64 {
        if self.den == 0 {
            return self.base as f64;
        }
        ratio_f64(self.base * self.den + self.num * self.step, self.den)
    }
}

fn trunc_to(x: i128, inc: i128) -> i128 {
    x / inc * inc
}

fn local_or_zoned(vm: &mut Vm, origin: Option<Origin>, date: IsoDate, dt: &IsoDateTime) -> JsResult<i128> {
    let combined = IsoDateTime { date, time: dt.time };
    match origin {
        Some(o) if date == dt.date => Ok(o.ns),
        Some(o) => epoch_ns_for(vm, o.tz, &combined, Disambiguation::Compatible),
        None => Ok(local_epoch_ns(&combined)),
    }
}

pub fn nudge_to_calendar_unit(
    vm: &mut Vm,
    sign: i128,
    d: &Internal,
    dest: i128,
    dt: &IsoDateTime,
    cal: Cal,
    tz: Option<Origin>,
    inc: i128,
    unit: Unit,
    mode: RoundingMode,
) -> JsResult<(Nudged, Progress)> {
    let mut start = Internal::default();
    let r1;
    match unit {
        Unit::Year => {
            r1 = trunc_to(d.years, inc);
            start.years = r1;
        }
        Unit::Month => {
            r1 = trunc_to(d.months, inc);
            start.years = d.years;
            start.months = r1;
        }
        Unit::Week => {
            let ym = Internal { years: d.years, months: d.months, ..Internal::default() };
            let weeks_start = add_internal_date(vm, cal, dt.date, &ym, Overflow::Constrain)?;
            let weeks_end = add_days(weeks_start, d.days as i64);
            let until = difference_date(cal, weeks_start, weeks_end, Unit::Week);
            r1 = trunc_to(d.weeks + until.weeks, inc);
            start = Internal { years: d.years, months: d.months, weeks: r1, ..Internal::default() };
        }
        _ => {
            r1 = trunc_to(d.days, inc);
            start = Internal { years: d.years, months: d.months, weeks: d.weeks, days: r1, time: 0 };
        }
    }
    let r2 = r1 + inc * sign;
    let mut end = start;
    match unit {
        Unit::Year => end.years = r2,
        Unit::Month => end.months = r2,
        Unit::Week => end.weeks = r2,
        _ => end.days = r2,
    }
    let start_date = add_internal_date(vm, cal, dt.date, &start, Overflow::Constrain)?;
    let end_date = add_internal_date(vm, cal, dt.date, &end, Overflow::Constrain)?;
    let start_ns = local_or_zoned(vm, tz, start_date, dt)?;
    let end_ns = local_or_zoned(vm, tz, end_date, dt)?;
    let (mut num, mut den) = (dest - start_ns, end_ns - start_ns);
    if den < 0 {
        num = -num;
        den = -den;
    }
    let progress = Progress { base: r1, num, den, step: inc * sign };
    let expand = if den == 0 || num >= den {
        true
    } else if num <= 0 {
        false
    } else {
        round_up_decision(mode, sign < 0, (num * 2).cmp(&den), (r1.abs() / inc) % 2 == 1)
    };
    let nudged = if expand {
        Nudged { dur: end, ns: end_ns, expanded: true }
    } else {
        Nudged { dur: start, ns: start_ns, expanded: false }
    };
    Ok((nudged, progress))
}

fn nudge_to_zoned_time(
    vm: &mut Vm,
    sign: i128,
    d: &Internal,
    dt: &IsoDateTime,
    cal: Cal,
    tz: Origin,
    inc: i128,
    unit: Unit,
    mode: RoundingMode,
) -> JsResult<Nudged> {
    let start_date = add_internal_date(vm, cal, dt.date, &Internal { time: 0, ..*d }, Overflow::Constrain)?;
    let end_date = add_days(start_date, sign as i64);
    let start_ns = local_or_zoned(vm, Some(tz), start_date, dt)?;
    let end_ns = local_or_zoned(vm, Some(tz), end_date, dt)?;
    let day_span = end_ns - start_ns;
    let unit_len = unit.ns() * inc;
    let mut rounded = round_to_increment(d.time, unit_len, mode);
    let beyond = rounded - day_span;
    let mut delta = 0;
    let base_ns;
    if sign_of(beyond) as i128 != -sign {
        delta = sign;
        rounded = round_to_increment(beyond, unit_len, mode);
        base_ns = end_ns;
    } else {
        base_ns = start_ns;
    }
    let dur = Internal { days: d.days + delta, time: rounded, ..*d };
    Ok(Nudged { dur, ns: base_ns + rounded, expanded: delta != 0 })
}

fn nudge_to_day_or_time(d: &Internal, dest: i128, largest: Unit, inc: i128, unit: Unit, mode: RoundingMode) -> Nudged {
    let time = d.time + d.days * NS_PER_DAY;
    let rounded = round_to_increment(time, unit.ns() * inc, mode);
    let diff = rounded - time;
    let whole = time / NS_PER_DAY;
    let rounded_whole = rounded / NS_PER_DAY;
    let delta = rounded_whole - whole;
    let expanded = delta != 0 && sign_of(delta) == sign_of(time);
    let (days, rest) =
        if largest >= Unit::Day { (rounded_whole, rounded - rounded_whole * NS_PER_DAY) } else { (0, rounded) };
    Nudged { dur: Internal { days, time: rest, ..*d }, ns: dest + diff, expanded }
}

fn bubble(
    vm: &mut Vm,
    mut d: Internal,
    nudged_ns: i128,
    largest: Unit,
    smallest: Unit,
    dt: &IsoDateTime,
    cal: Cal,
    tz: Option<Origin>,
    sign: i128,
) -> JsResult<Internal> {
    let start = smallest.max(Unit::Day);
    for unit in [Unit::Week, Unit::Month, Unit::Year] {
        if unit <= start || unit > largest || (unit == Unit::Week && largest != Unit::Week) {
            continue;
        }
        let end = match unit {
            Unit::Year => Internal { years: d.years + sign, ..Internal::default() },
            Unit::Month => Internal { years: d.years, months: d.months + sign, ..Internal::default() },
            _ => Internal { years: d.years, months: d.months, weeks: d.weeks + sign, ..Internal::default() },
        };
        let end_date = add_internal_date(vm, cal, dt.date, &end, Overflow::Constrain)?;
        let end_ns = local_or_zoned(vm, tz, end_date, dt)?;
        if sign_of(nudged_ns - end_ns) as i128 == -sign {
            break;
        }
        d = end;
    }
    Ok(d)
}

pub fn round_relative(
    vm: &mut Vm,
    d: Internal,
    dest: i128,
    dt: &IsoDateTime,
    cal: Cal,
    tz: Option<Origin>,
    largest: Unit,
    inc: i128,
    smallest: Unit,
    mode: RoundingMode,
) -> JsResult<Internal> {
    let sign: i128 = if d.sign() < 0 { -1 } else { 1 };
    let irregular = smallest.is_calendar() || (tz.is_some() && smallest == Unit::Day);
    let nudged = if irregular {
        nudge_to_calendar_unit(vm, sign, &d, dest, dt, cal, tz, inc, smallest, mode)?.0
    } else if let Some(tz) = tz {
        nudge_to_zoned_time(vm, sign, &d, dt, cal, tz, inc, smallest, mode)?
    } else {
        nudge_to_day_or_time(&d, dest, largest, inc, smallest, mode)
    };
    if nudged.expanded && smallest != Unit::Week {
        return bubble(vm, nudged.dur, nudged.ns, largest, smallest, dt, cal, tz, sign);
    }
    Ok(nudged.dur)
}

pub fn total_relative(
    vm: &mut Vm,
    d: Internal,
    dest: i128,
    dt: &IsoDateTime,
    cal: Cal,
    tz: Option<Origin>,
    unit: Unit,
) -> JsResult<f64> {
    if unit.is_calendar() || (tz.is_some() && unit == Unit::Day) {
        let sign: i128 = if d.sign() < 0 { -1 } else { 1 };
        let (_, p) = nudge_to_calendar_unit(vm, sign, &d, dest, dt, cal, tz, 1, unit, RoundingMode::Trunc)?;
        return Ok(p.total());
    }
    let time = d.time + d.days * NS_PER_DAY;
    Ok(ratio_f64(time, unit.ns()))
}
