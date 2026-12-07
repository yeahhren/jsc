use crate::value::View;
use super::interpret::{interpret_offset, start_of_day, Behaviour, Interpret, MatchMode};
use crate::builtins::temporal::convert::{calendar_of_item, optional_calendar, time_zone_from_id};
use crate::builtins::temporal::fields::{date_fields, read_fields, OFFSET, TIME_FIELDS, TIME_ZONE};
use crate::builtins::temporal::host::{brand_of, ZonedData};
use crate::builtins::temporal::iso::{date_time_within_limits, date_within_limits, IsoDate, IsoDateTime};
use crate::builtins::temporal::options::{
    get_disambiguation, get_offset_option, get_overflow, options_object, OffsetOpt, Opts,
};
use crate::builtins::temporal::parse::parse_zoned;
use crate::builtins::temporal::resolve::date_time_from_fields;
use crate::builtins::temporal::timezone::{Disambiguation, TimeZone};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub struct ZonedOptions {
    pub disambiguation: Disambiguation,
    pub offset: OffsetOpt,
}

pub fn read_zoned_options(vm: &mut Vm, opts: &Opts) -> JsResult<ZonedOptions> {
    let disambiguation = get_disambiguation(vm, opts)?;
    let offset = get_offset_option(vm, opts, OffsetOpt::Reject)?;
    Ok(ZonedOptions { disambiguation, offset })
}

pub fn to_zoned(vm: &mut Vm, item: &Value, options: &Value) -> JsResult<ZonedData> {
    if let Some(z) = brand_of::<ZonedData>(item) {
        let opts = options_object(vm, options)?;
        read_zoned_options(vm, &opts)?;
        get_overflow(vm, &opts)?;
        return Ok(z);
    }
    match item.view() {
        View::Obj(o) => {
            let cal = calendar_of_item(vm, o)?;
            let want = date_fields(cal) | TIME_FIELDS | OFFSET | TIME_ZONE;
            let f = read_fields(vm, o, want, TIME_ZONE, false)?;
            let opts = options_object(vm, options)?;
            let zo = read_zoned_options(vm, &opts)?;
            let overflow = get_overflow(vm, &opts)?;
            let dt = date_time_from_fields(vm, cal, &f, overflow)?;
            let tz = f.time_zone.unwrap_or_else(TimeZone::utc);
            let (behaviour, offset_ns) = match f.offset {
                Some(ns) => (Behaviour::Option, ns),
                None => (Behaviour::Wall, 0),
            };
            let i = Interpret {
                behaviour,
                offset_ns,
                disambiguation: zo.disambiguation,
                offset_opt: zo.offset,
                mode: MatchMode::Exactly,
            };
            let ns = interpret_offset(vm, &dt, &tz, &i)?;
            Ok(ZonedData { ns, tz, cal })
        }
        View::Str(s) => from_string(vm, &s.to_rust(), options),
        _ => vm.type_error("ZonedDateTime argument must be an object or string"),
    }
}

fn from_string(vm: &mut Vm, s: &str, options: &Value) -> JsResult<ZonedData> {
    let Some(p) = parse_zoned(s) else {
        return vm.range_error("invalid ZonedDateTime string");
    };
    let tz_id = p.tz.clone().unwrap_or_default();
    let tz = time_zone_from_id(vm, &tz_id)?;
    let cal = optional_calendar(vm, &p.calendar)?;
    let opts = options_object(vm, options)?;
    let zo = read_zoned_options(vm, &opts)?;
    get_overflow(vm, &opts)?;
    let date = IsoDate { year: p.year.unwrap_or(0), month: p.month.unwrap_or(1), day: p.day.unwrap_or(1) };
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
            let i = Interpret { behaviour, offset_ns, disambiguation: zo.disambiguation, offset_opt: zo.offset, mode };
            interpret_offset(vm, &dt, &tz, &i)?
        }
        None => {
            if !date_within_limits(date) {
                return vm.range_error("date is outside the supported range");
            }
            start_of_day(vm, &tz, date)?
        }
    };
    Ok(ZonedData { ns, tz, cal })
}
