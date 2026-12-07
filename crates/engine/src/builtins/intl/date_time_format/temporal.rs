use crate::value::View;
use super::components::{Defaults, Kind, Required};
use super::format::{built_for, text};
use super::input::{at_instant, check_calendar, plain, FormatInput, EPOCH_DATE, EPOCH_TIME};
use super::{create, DateTimeFormatData};
use crate::builtins::intl::host::this_slot;
use crate::builtins::temporal::cal::Cal;
use crate::builtins::temporal::iso::{IsoDate, IsoDateTime, IsoTime};
use crate::builtins::temporal::timezone::TimeZone;
use crate::object::Obj;
use crate::property::{Desc, PropKey, ALL};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub enum Temporal {
    Instant(i128),
    PlainDate(IsoDate, Cal),
    PlainTime(IsoTime),
    PlainDateTime(IsoDateTime, Cal),
    PlainYearMonth(IsoDate, Cal),
    PlainMonthDay(IsoDate, Cal),
    Zoned(i128, TimeZone, Cal),
}

fn plain_input(t: &Temporal) -> Option<FormatInput> {
    Some(match t {
        Temporal::PlainDate(d, cal) => plain(Kind::PlainDate, *d, EPOCH_TIME, *cal),
        Temporal::PlainTime(x) => plain(Kind::PlainTime, EPOCH_DATE, *x, Cal::Iso),
        Temporal::PlainDateTime(d, cal) => plain(Kind::PlainDateTime, d.date, d.time, *cal),
        Temporal::PlainYearMonth(d, cal) => plain(Kind::PlainYearMonth, *d, EPOCH_TIME, *cal),
        Temporal::PlainMonthDay(d, cal) => plain(Kind::PlainMonthDay, *d, EPOCH_TIME, *cal),
        _ => return None,
    })
}

const FORMAT_KEYS: &[&str] = &[
    "weekday",
    "era",
    "year",
    "month",
    "day",
    "dayPeriod",
    "hour",
    "minute",
    "second",
    "fractionalSecondDigits",
    "timeZoneName",
    "dateStyle",
    "timeStyle",
];

fn zoned_options(vm: &mut Vm, options: &Value, tz: &TimeZone) -> JsResult<Value> {
    let source = match options.view() {
        View::Undefined => None,
        other => Some(vm.to_object(&other.to_value())?),
    };
    let read = |vm: &mut Vm, key: &str| -> JsResult<Value> {
        match &source {
            Some(o) => vm.get(o, &PropKey::name(key)),
            None => Ok(Value::Undefined),
        }
    };
    if !read(vm, "timeZone")?.is_undefined() {
        return vm.type_error("ZonedDateTime.toLocaleString does not accept a timeZone option");
    }
    let mut explicit = false;
    for key in FORMAT_KEYS {
        explicit |= !read(vm, key)?.is_undefined();
    }
    let derived =
        Obj::new(source.clone().or_else(|| Some(vm.intr.object_proto.clone())), crate::object::Class::Ordinary);
    let zone_id = super::zone::display_id(tz);
    vm.define_own_property(&derived, &PropKey::name("timeZone"), &Desc::data(Value::str(&zone_id), ALL))?;
    if !explicit {
        vm.define_own_property(&derived, &PropKey::name("timeZoneName"), &Desc::data(Value::str("short"), ALL))?;
    }
    Ok(Value::Obj(derived))
}

pub fn to_locale_string(vm: &mut Vm, t: Temporal, locales: &Value, options: &Value) -> JsResult<Value> {
    let options = match &t {
        Temporal::Zoned(_, tz, _) => zoned_options(vm, options, tz)?,
        _ => options.clone(),
    };
    let defaults = match t {
        Temporal::Instant(_) | Temporal::Zoned(..) => Defaults::All,
        _ => Defaults::Date,
    };
    let created = create(vm, locales, &options, None, Required::Any, defaults)?;
    let data = this_slot::<DateTimeFormatData>(vm, &Value::Obj(created), "toLocaleString")?;
    let input = match &t {
        Temporal::Instant(ns) => at_instant(&data, *ns, Kind::Moment),
        Temporal::Zoned(ns, _, cal) => FormatInput { cal: *cal, ..at_instant(&data, *ns, Kind::Instant) },
        other => plain_input(other).unwrap_or_else(|| plain(Kind::PlainDate, EPOCH_DATE, EPOCH_TIME, Cal::Iso)),
    };
    let conflicting = match input.kind {
        Kind::PlainDate | Kind::PlainYearMonth | Kind::PlainMonthDay => data.time_style.is_some(),
        Kind::PlainTime => data.date_style.is_some(),
        _ => false,
    };
    if conflicting {
        return vm.type_error("dateStyle or timeStyle does not match the Temporal object");
    }
    check_calendar(vm, &data, input.cal, input.kind)?;
    let built = built_for(vm, &data, input.kind)?;
    Ok(Value::str(&text(&built.pieces(&data, &input))))
}
