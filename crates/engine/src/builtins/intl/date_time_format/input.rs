use super::components::Kind;
use super::DateTimeFormatData;
use crate::builtins::temporal::cal::Cal;
use crate::builtins::temporal::host::{
    brand_of, InstantData, PlainDateData, PlainDateTimeData, PlainMonthDayData, PlainTimeData, PlainYearMonthData,
    ZonedData,
};
use crate::builtins::temporal::iso::{IsoDate, IsoDateTime, IsoTime, NS_PER_MS, NS_PER_SEC};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug)]
pub struct FormatInput {
    pub kind: Kind,
    pub cal: Cal,
    pub local: IsoDateTime,
    pub instant_ns: Option<i128>,
    pub offset_seconds: i32,
}

pub const EPOCH_DATE: IsoDate = IsoDate { year: 1972, month: 1, day: 1 };
pub const EPOCH_TIME: IsoTime =
    IsoTime { hour: 0, minute: 0, second: 0, millisecond: 0, microsecond: 0, nanosecond: 0 };

pub fn now_ms() -> f64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as f64,
        Err(e) => -(e.duration().as_millis() as f64),
    }
}

pub fn time_clip(ms: f64) -> Option<f64> {
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return None;
    }
    Some(ms.trunc() + 0.0)
}

pub fn at_instant(data: &DateTimeFormatData, ns: i128, kind: Kind) -> FormatInput {
    let local = data.zone.iso_date_time_for(ns);
    let offset = data.zone.offset_ns_at(ns).div_euclid(NS_PER_SEC) as i32;
    FormatInput { kind, cal: Cal::Iso, local, instant_ns: Some(ns), offset_seconds: offset }
}

pub fn plain(kind: Kind, date: IsoDate, time: IsoTime, cal: Cal) -> FormatInput {
    FormatInput { kind, cal, local: IsoDateTime { date, time }, instant_ns: None, offset_seconds: 0 }
}

pub fn from_millis(vm: &mut Vm, data: &DateTimeFormatData, ms: f64) -> JsResult<FormatInput> {
    match time_clip(ms) {
        Some(t) => Ok(at_instant(data, t as i128 * NS_PER_MS, Kind::Instant)),
        None => vm.range_error("Invalid time value"),
    }
}

pub enum Pending {
    Legacy(f64),
    Instant(i128),
    Plain(FormatInput),
    Zoned,
}

pub fn read_value(vm: &mut Vm, v: &Value) -> JsResult<Pending> {
    if v.is_undefined() {
        return Ok(Pending::Legacy(now_ms()));
    }
    if let Some(i) = brand_of::<InstantData>(v) {
        return Ok(Pending::Instant(i.0));
    }
    if let Some(d) = brand_of::<PlainDateData>(v) {
        return Ok(Pending::Plain(plain(Kind::PlainDate, d.0, EPOCH_TIME, d.1)));
    }
    if let Some(d) = brand_of::<PlainDateTimeData>(v) {
        return Ok(Pending::Plain(plain(Kind::PlainDateTime, d.0.date, d.0.time, d.1)));
    }
    if let Some(t) = brand_of::<PlainTimeData>(v) {
        return Ok(Pending::Plain(plain(Kind::PlainTime, EPOCH_DATE, t.0, Cal::Iso)));
    }
    if let Some(d) = brand_of::<PlainYearMonthData>(v) {
        return Ok(Pending::Plain(plain(Kind::PlainYearMonth, d.0, EPOCH_TIME, d.1)));
    }
    if let Some(d) = brand_of::<PlainMonthDayData>(v) {
        return Ok(Pending::Plain(plain(Kind::PlainMonthDay, d.0, EPOCH_TIME, d.1)));
    }
    if brand_of::<ZonedData>(v).is_some() {
        return Ok(Pending::Zoned);
    }
    Ok(Pending::Legacy(vm.to_number(v)?))
}

pub fn resolve(vm: &mut Vm, data: &DateTimeFormatData, pending: Pending) -> JsResult<FormatInput> {
    match pending {
        Pending::Legacy(ms) => from_millis(vm, data, ms),
        Pending::Instant(ns) => Ok(at_instant(data, ns, Kind::Moment)),
        Pending::Plain(input) => {
            check_calendar(vm, data, input.cal, input.kind)?;
            Ok(input)
        }
        Pending::Zoned => vm.type_error("ZonedDateTime cannot be formatted by Intl.DateTimeFormat"),
    }
}

pub fn to_input(vm: &mut Vm, data: &DateTimeFormatData, v: &Value) -> JsResult<FormatInput> {
    let pending = read_value(vm, v)?;
    resolve(vm, data, pending)
}

impl Pending {
    pub fn family(&self) -> Option<(bool, Kind)> {
        match self {
            Pending::Legacy(_) => Some((true, Kind::Instant)),
            Pending::Instant(_) => Some((false, Kind::Moment)),
            Pending::Plain(p) => Some((false, p.kind)),
            Pending::Zoned => None,
        }
    }
}

pub fn check_calendar(vm: &mut Vm, data: &DateTimeFormatData, cal: Cal, kind: Kind) -> JsResult<()> {
    let exact = matches!(kind, Kind::PlainYearMonth | Kind::PlainMonthDay);
    if (cal.is_iso() && !exact) || cal.id() == data.calendar {
        return Ok(());
    }
    vm.range_error("calendar of the Temporal object does not match the DateTimeFormat calendar")
}
