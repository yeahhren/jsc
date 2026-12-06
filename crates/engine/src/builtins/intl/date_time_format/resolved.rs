use super::components::Kind;
use super::plan::{has_hour, plan};
use super::zone::display_id;
use super::DateTimeFormatData;
use crate::object::Obj;
use crate::property::{PropKey, ALL};
use crate::value::Value;
use crate::vm::Vm;

fn set(o: &Obj, key: &str, v: Value) {
    o.set_raw(PropKey::name(key), v, ALL);
}

fn text(o: &Obj, key: &str, v: Option<&str>) {
    if let Some(v) = v {
        set(o, key, Value::str(v));
    }
}

pub fn resolved_options(vm: &mut Vm, data: &DateTimeFormatData) -> Value {
    let o = vm.new_object();
    set(&o, "locale", Value::str(&data.locale.to_string()));
    set(&o, "calendar", Value::str(&data.calendar));
    set(&o, "numberingSystem", Value::str(&data.numbering));
    set(&o, "timeZone", Value::str(&display_id(&data.zone)));
    let spec = plan(data, Kind::Instant).unwrap_or_default();
    if has_hour(&spec) {
        set(&o, "hourCycle", Value::str(data.hour_cycle));
        set(&o, "hour12", Value::Bool(matches!(data.hour_cycle, "h11" | "h12")));
    }
    let c = &spec.comps;
    text(&o, "weekday", c.weekday);
    text(&o, "era", c.era);
    text(&o, "year", c.year);
    text(&o, "month", c.month);
    text(&o, "day", c.day);
    text(&o, "dayPeriod", c.day_period);
    text(&o, "hour", c.hour);
    text(&o, "minute", c.minute);
    text(&o, "second", c.second);
    if let Some(n) = c.fractional {
        set(&o, "fractionalSecondDigits", Value::Num(n as f64));
    }
    text(&o, "timeZoneName", c.zone_name);
    text(&o, "dateStyle", spec.date_style);
    text(&o, "timeStyle", spec.time_style);
    Value::Obj(o)
}
