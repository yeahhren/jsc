use crate::value::View;
use crate::builtins::temporal::cal::Cal;
use crate::builtins::temporal::convert::{calendar_of_item, optional_calendar, time_zone_from_id};
use crate::builtins::temporal::fields::{date_fields, read_fields, OFFSET, TIME_FIELDS, TIME_ZONE};
use crate::builtins::temporal::host::{brand_of, PlainDateData, PlainDateTimeData, ZonedData};
use crate::builtins::temporal::iso::{date_time_within_limits, date_within_limits, IsoDate, IsoDateTime};
use crate::builtins::temporal::options::{OffsetOpt, Opts, Overflow};
use crate::builtins::temporal::parse::parse_date_time;
use crate::builtins::temporal::resolve::{date_from_fields, time_from_fields};
use crate::builtins::temporal::timezone::Disambiguation;
use crate::builtins::temporal::zoned::interpret::{interpret_offset, start_of_day, Behaviour, Interpret, MatchMode};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub enum Relative {
    None,
    Plain(IsoDate, Cal),
    Zoned(ZonedData),
}

pub fn get_relative_to(vm: &mut Vm, opts: &Opts) -> JsResult<Relative> {
    let v = opts.get(vm, "relativeTo")?;
    match (&v).view() {
        View::Undefined => Ok(Relative::None),
        View::Obj(o) => {
            if let Some(z) = brand_of::<ZonedData>(&v) {
                return Ok(Relative::Zoned(z));
            }
            if let Some(d) = brand_of::<PlainDateData>(&v) {
                return Ok(Relative::Plain(d.0, d.1));
            }
            if let Some(dt) = brand_of::<PlainDateTimeData>(&v) {
                return Ok(Relative::Plain(dt.0.date, dt.1));
            }
            let cal = calendar_of_item(vm, o)?;
            let want = date_fields(cal) | TIME_FIELDS | OFFSET | TIME_ZONE;
            let f = read_fields(vm, o, want, 0, false)?;
            let date = date_from_fields(vm, cal, &f, Overflow::Constrain)?;
            let time = time_from_fields(vm, &f, Overflow::Constrain)?;
            let dt = IsoDateTime { date, time };
            let Some(tz) = f.time_zone.clone() else {
                return Ok(Relative::Plain(dt.date, cal));
            };
            let (behaviour, offset_ns) = match f.offset {
                Some(ns) => (Behaviour::Option, ns),
                None => (Behaviour::Wall, 0),
            };
            let i = Interpret {
                behaviour,
                offset_ns,
                disambiguation: Disambiguation::Compatible,
                offset_opt: OffsetOpt::Reject,
                mode: MatchMode::Exactly,
            };
            let ns = interpret_offset(vm, &dt, &tz, &i)?;
            Ok(Relative::Zoned(ZonedData { ns, tz, cal }))
        }
        View::Str(s) => from_string(vm, &s.to_rust()),
        _ => vm.type_error("relativeTo must be an object or string"),
    }
}

fn from_string(vm: &mut Vm, s: &str) -> JsResult<Relative> {
    let Some(p) = parse_date_time(s) else {
        return vm.range_error("invalid relativeTo string");
    };
    let cal = optional_calendar(vm, &p.calendar)?;
    let date = IsoDate { year: p.year.unwrap_or(0), month: p.month.unwrap_or(1), day: p.day.unwrap_or(1) };
    let Some(tz_id) = &p.tz else {
        if p.z {
            return vm.range_error("UTC designator requires a time zone annotation");
        }
        if !date_within_limits(date) {
            return vm.range_error("date is outside the supported range");
        }
        return Ok(Relative::Plain(date, cal));
    };
    let tz = time_zone_from_id(vm, tz_id)?;
    let (behaviour, offset_ns, mode) = match (&p.offset, p.z) {
        (_, true) => (Behaviour::Exact, 0, MatchMode::Minutes),
        (Some(o), _) => (Behaviour::Option, o.ns, if o.sub_minute { MatchMode::Exactly } else { MatchMode::Minutes }),
        _ => (Behaviour::Wall, 0, MatchMode::Minutes),
    };
    let ns = match p.time {
        Some(time) => {
            let dt = IsoDateTime { date, time };
            if !date_time_within_limits(&dt) {
                return vm.range_error("date-time is outside the supported range");
            }
            let i = Interpret {
                behaviour,
                offset_ns,
                disambiguation: Disambiguation::Compatible,
                offset_opt: OffsetOpt::Reject,
                mode,
            };
            interpret_offset(vm, &dt, &tz, &i)?
        }
        None => {
            if !date_within_limits(date) {
                return vm.range_error("date is outside the supported range");
            }
            start_of_day(vm, &tz, date)?
        }
    };
    Ok(Relative::Zoned(ZonedData { ns, tz, cal }))
}
