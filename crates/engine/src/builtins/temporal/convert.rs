use crate::value::View;
use super::cal::Cal;
use super::host::{
    brand_of, DurationData, InstantData, PlainDateData, PlainDateTimeData, PlainMonthDayData, PlainTimeData,
    PlainYearMonthData, ZonedData,
};
use super::iso::NS_PER_MIN;
use super::parse::{parse_calendar_string, parse_offset_only, parse_zone_identifier};
use super::timezone::TimeZone;
use super::tzdata;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn offset_from_string(vm: &mut Vm, s: &str) -> JsResult<i128> {
    match parse_offset_only(s) {
        Some(o) => Ok(o.ns),
        None => vm.range_error("invalid UTC offset string"),
    }
}

pub fn time_zone_from_id(vm: &mut Vm, id: &str) -> JsResult<TimeZone> {
    if id.starts_with(['+', '-']) {
        return match parse_offset_only(id) {
            Some(o) => Ok(TimeZone::Offset((o.ns / NS_PER_MIN) as i64)),
            None => vm.range_error("invalid time zone offset"),
        };
    }
    match tzdata::canonical_name(id) {
        Some(name) => Ok(TimeZone::Named(name)),
        None => vm.range_error(&format!("unknown time zone: {id}")),
    }
}

pub fn time_zone_from_value(vm: &mut Vm, v: &Value) -> JsResult<TimeZone> {
    if let Some(z) = brand_of::<ZonedData>(v) {
        return Ok(z.tz);
    }
    let View::Str(s) = v.view() else {
        return vm.type_error("time zone must be a string");
    };
    match parse_zone_identifier(&s.to_rust()) {
        Some(id) => time_zone_from_id(vm, &id),
        None => vm.range_error("invalid time zone identifier"),
    }
}

pub fn check_calendar_id(vm: &mut Vm, id: &str) -> JsResult<Cal> {
    match Cal::parse(id) {
        Some(cal) => Ok(cal),
        None => vm.range_error(&format!("unsupported calendar: {id}")),
    }
}

pub fn optional_calendar(vm: &mut Vm, id: &Option<String>) -> JsResult<Cal> {
    match id {
        Some(id) => check_calendar_id(vm, id),
        None => Ok(Cal::Iso),
    }
}

pub fn calendar_argument(vm: &mut Vm, v: &Value) -> JsResult<Cal> {
    match v.view() {
        View::Undefined => Ok(Cal::Iso),
        View::Str(s) => check_calendar_id(vm, &s.to_rust()),
        _ => vm.type_error("calendar must be a string"),
    }
}

pub fn calendar_from_value(vm: &mut Vm, v: &Value) -> JsResult<Cal> {
    if let Some(cal) = calendar_slot(v) {
        return Ok(cal);
    }
    let View::Str(s) = v.view() else {
        return vm.type_error("calendar must be a string");
    };
    match parse_calendar_string(&s.to_rust()) {
        Some(Some(id)) => check_calendar_id(vm, &id),
        Some(None) => Ok(Cal::Iso),
        None => vm.range_error("invalid calendar identifier"),
    }
}

pub fn calendar_slot(v: &Value) -> Option<Cal> {
    if let Some(d) = brand_of::<PlainDateData>(v) {
        return Some(d.1);
    }
    if let Some(d) = brand_of::<PlainDateTimeData>(v) {
        return Some(d.1);
    }
    if let Some(d) = brand_of::<PlainMonthDayData>(v) {
        return Some(d.1);
    }
    if let Some(d) = brand_of::<PlainYearMonthData>(v) {
        return Some(d.1);
    }
    brand_of::<ZonedData>(v).map(|z| z.cal)
}

pub fn has_calendar_slot(v: &Value) -> bool {
    calendar_slot(v).is_some()
}

pub fn calendar_of_item(vm: &mut Vm, item: &Obj) -> JsResult<Cal> {
    if let Some(cal) = calendar_slot(&Value::Obj(item.clone())) {
        return Ok(cal);
    }
    let v = vm.get(item, &PropKey::name("calendar"))?;
    if v.is_undefined() {
        return Ok(Cal::Iso);
    }
    calendar_from_value(vm, &v)
}

pub fn is_temporal_object(v: &Value) -> bool {
    has_calendar_slot(v)
        || brand_of::<PlainTimeData>(v).is_some()
        || brand_of::<InstantData>(v).is_some()
        || brand_of::<DurationData>(v).is_some()
}

pub fn reject_calendar_or_zone(vm: &mut Vm, item: &Obj) -> JsResult<()> {
    if is_temporal_object(&Value::Obj(item.clone())) {
        return vm.type_error("argument must not be a Temporal object with a calendar");
    }
    if !vm.get(item, &PropKey::name("calendar"))?.is_undefined() {
        return vm.type_error("calendar property is not allowed here");
    }
    if !vm.get(item, &PropKey::name("timeZone"))?.is_undefined() {
        return vm.type_error("timeZone property is not allowed here");
    }
    Ok(())
}
