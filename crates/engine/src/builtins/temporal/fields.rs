use crate::value::View;
use super::cal::{info, Cal};
use super::calendar::{parse_month_code, resolve_month};
use super::convert::{offset_from_string, time_zone_from_value};
use super::iso::IsoDate;
use super::numeric::{to_integer_with_truncation, to_positive_integer_with_truncation};
use super::timezone::TimeZone;
use crate::convert::Hint;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub const DAY: u16 = 1;
pub const HOUR: u16 = 2;
pub const MICROSECOND: u16 = 4;
pub const MILLISECOND: u16 = 8;
pub const MINUTE: u16 = 16;
pub const MONTH: u16 = 32;
pub const MONTH_CODE: u16 = 64;
pub const NANOSECOND: u16 = 128;
pub const OFFSET: u16 = 256;
pub const SECOND: u16 = 512;
pub const TIME_ZONE: u16 = 1024;
pub const YEAR: u16 = 2048;
pub const ERA: u16 = 4096;
pub const ERA_YEAR: u16 = 8192;

pub const DATE_FIELDS: u16 = DAY | MONTH | MONTH_CODE | YEAR;
pub fn era_bits(cal: Cal) -> u16 {
    if cal.has_eras() {
        ERA | ERA_YEAR
    } else {
        0
    }
}

pub fn date_fields(cal: Cal) -> u16 {
    DATE_FIELDS | era_bits(cal)
}

pub const TIME_FIELDS: u16 = HOUR | MINUTE | SECOND | MILLISECOND | MICROSECOND | NANOSECOND;

const ORDER: [(u16, &str); 14] = [
    (DAY, "day"),
    (ERA, "era"),
    (ERA_YEAR, "eraYear"),
    (HOUR, "hour"),
    (MICROSECOND, "microsecond"),
    (MILLISECOND, "millisecond"),
    (MINUTE, "minute"),
    (MONTH, "month"),
    (MONTH_CODE, "monthCode"),
    (NANOSECOND, "nanosecond"),
    (OFFSET, "offset"),
    (SECOND, "second"),
    (TIME_ZONE, "timeZone"),
    (YEAR, "year"),
];

#[derive(Default, Clone)]
pub struct Fields {
    pub era: Option<String>,
    pub era_year: Option<i128>,
    pub year: Option<i128>,
    pub month: Option<i128>,
    pub month_code: Option<(u8, bool)>,
    pub day: Option<i128>,
    pub hour: Option<i128>,
    pub minute: Option<i128>,
    pub second: Option<i128>,
    pub millisecond: Option<i128>,
    pub microsecond: Option<i128>,
    pub nanosecond: Option<i128>,
    pub offset: Option<i128>,
    pub time_zone: Option<TimeZone>,
}

impl Fields {
    pub fn time_parts(&self) -> [i128; 6] {
        [
            self.hour.unwrap_or(0),
            self.minute.unwrap_or(0),
            self.second.unwrap_or(0),
            self.millisecond.unwrap_or(0),
            self.microsecond.unwrap_or(0),
            self.nanosecond.unwrap_or(0),
        ]
    }
}

pub fn require_string(vm: &mut Vm, v: &Value) -> JsResult<String> {
    let p = vm.to_primitive(v, Hint::String)?;
    match p.view() {
        View::Str(s) => Ok(s.to_rust()),
        _ => vm.type_error("value must be a string"),
    }
}

fn convert(vm: &mut Vm, bit: u16, v: &Value, f: &mut Fields) -> JsResult<()> {
    match bit {
        DAY => f.day = Some(to_positive_integer_with_truncation(vm, v)?),
        MONTH => f.month = Some(to_positive_integer_with_truncation(vm, v)?),
        YEAR => f.year = Some(to_integer_with_truncation(vm, v)?),
        ERA => f.era = Some(vm.to_string(v)?.to_rust()),
        ERA_YEAR => f.era_year = Some(to_integer_with_truncation(vm, v)?),
        HOUR => f.hour = Some(to_integer_with_truncation(vm, v)?),
        MINUTE => f.minute = Some(to_integer_with_truncation(vm, v)?),
        SECOND => f.second = Some(to_integer_with_truncation(vm, v)?),
        MILLISECOND => f.millisecond = Some(to_integer_with_truncation(vm, v)?),
        MICROSECOND => f.microsecond = Some(to_integer_with_truncation(vm, v)?),
        NANOSECOND => f.nanosecond = Some(to_integer_with_truncation(vm, v)?),
        MONTH_CODE => {
            let s = require_string(vm, v)?;
            match parse_month_code(&s) {
                Some(code) => f.month_code = Some(code),
                None => return vm.range_error("invalid monthCode"),
            }
        }
        OFFSET => {
            let s = require_string(vm, v)?;
            f.offset = Some(offset_from_string(vm, &s)?);
        }
        _ => f.time_zone = Some(time_zone_from_value(vm, v)?),
    }
    Ok(())
}

pub fn read_fields(vm: &mut Vm, obj: &Obj, want: u16, required: u16, partial: bool) -> JsResult<Fields> {
    let mut f = Fields::default();
    let mut any = false;
    for (bit, name) in ORDER {
        if want & bit == 0 {
            continue;
        }
        let v = vm.get(obj, &PropKey::name(name))?;
        if v.is_undefined() {
            if required & bit != 0 {
                return vm.type_error(&format!("property {name} is required"));
            }
            continue;
        }
        any = true;
        convert(vm, bit, &v, &mut f)?;
    }
    if partial && !any {
        return vm.type_error("at least one recognized property is required");
    }
    Ok(f)
}

pub fn resolved_month(vm: &mut Vm, f: &Fields) -> JsResult<i128> {
    resolve_month(vm, f.month, f.month_code)
}

pub fn date_to_fields(cal: Cal, date: IsoDate) -> Fields {
    if cal.is_iso() {
        return Fields {
            year: Some(date.year as i128),
            month: Some(date.month as i128),
            day: Some(date.day as i128),
            ..Fields::default()
        };
    }
    let i = info(cal, date);
    Fields {
        era: i.era,
        era_year: i.era_year.map(|y| y as i128),
        year: Some(i.year as i128),
        month_code: parse_month_code(&i.month_code),
        day: Some(i.day as i128),
        ..Fields::default()
    }
}

pub fn merge_date_fields(mut base: Fields, partial: &Fields) -> Fields {
    if partial.year.is_some() || partial.era.is_some() || partial.era_year.is_some() {
        base.year = partial.year;
        base.era = partial.era.clone();
        base.era_year = partial.era_year;
    }
    if partial.month.is_some() || partial.month_code.is_some() {
        base.month = partial.month;
        base.month_code = partial.month_code;
    }
    if partial.day.is_some() {
        base.day = partial.day;
    }
    base
}

pub fn month_day_to_fields(cal: Cal, date: IsoDate) -> Fields {
    if cal.is_iso() {
        return Fields { month_code: Some((date.month, false)), day: Some(date.day as i128), ..Fields::default() };
    }
    let i = info(cal, date);
    Fields { month_code: parse_month_code(&i.month_code), day: Some(i.day as i128), ..Fields::default() }
}

pub fn year_month_to_fields(cal: Cal, date: IsoDate) -> Fields {
    if cal.is_iso() {
        return Fields { year: Some(date.year as i128), month: Some(date.month as i128), ..Fields::default() };
    }
    let i = info(cal, date);
    Fields {
        era: i.era,
        era_year: i.era_year.map(|y| y as i128),
        year: Some(i.year as i128),
        month_code: parse_month_code(&i.month_code),
        ..Fields::default()
    }
}
