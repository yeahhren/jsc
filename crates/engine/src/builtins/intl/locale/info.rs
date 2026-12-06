use super::{calendars, hour_cycles, region, text, week, zones, LocaleData};
use crate::builtins::intl::collator::collations;
use crate::builtins::intl::host::this_slot;
use crate::builtins::intl::number_format::numbering;
use crate::builtins::intl::tag::keyword;
use crate::object::Obj;
use crate::property::{PropKey, ALL};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::Locale;
use std::rc::Rc;

fn strings(vm: &mut Vm, items: Vec<String>) -> Value {
    let values = items.iter().map(|s| Value::str(s)).collect();
    Value::Obj(vm.new_array(values))
}

fn explicit(locale: &Locale, key: &str) -> Option<Vec<String>> {
    keyword(locale, key).map(|v| vec![v])
}

fn calendars_of(locale: &Locale) -> Vec<String> {
    explicit(locale, "ca")
        .unwrap_or_else(|| calendars::for_region(&region::preferred(locale)).iter().map(|s| s.to_string()).collect())
}

fn hour_cycles_of(locale: &Locale) -> Vec<String> {
    explicit(locale, "hc")
        .unwrap_or_else(|| vec![hour_cycles::for_region(locale, &region::preferred(locale)).to_string()])
}

fn collations_of(locale: &Locale) -> Vec<String> {
    explicit(locale, "co").unwrap_or_else(|| {
        let mut list = collations::allowed(locale);
        list.retain(|c| !c.is_empty());
        list
    })
}

fn extra_systems(language: &str) -> &'static [&'static str] {
    match language {
        "ar" => &["arab"],
        "fa" | "ps" | "ur" => &["arabext"],
        "hi" | "mr" | "ne" => &["deva"],
        "bn" | "as" => &["beng"],
        "my" => &["mymr"],
        _ => &[],
    }
}

fn numbering_of(locale: &Locale) -> Vec<String> {
    if let Some(list) = explicit(locale, "nu") {
        return list;
    }
    if !crate::builtins::intl::available::is_available(locale) {
        return vec!["latn".to_string()];
    }
    let default = numbering::default_system(locale);
    if default != "latn" {
        return vec![default];
    }
    let mut list = vec![default];
    list.extend(extra_systems(locale.id.language.as_str()).iter().map(|s| s.to_string()));
    list
}

fn set(o: &Obj, key: &str, v: Value) {
    o.set_raw(PropKey::name(key), v, ALL);
}

fn week_info(vm: &mut Vm, locale: &Locale) -> Value {
    let info = week::for_region(&region::preferred(locale));
    let first = keyword(locale, "fw").and_then(|v| week::day_number(&v)).unwrap_or(info.first_day);
    let o = vm.new_object();
    set(&o, "firstDay", Value::Num(first as f64));
    let weekend = info.weekend.iter().map(|d| Value::Num(*d as f64)).collect();
    set(&o, "weekend", Value::Obj(vm.new_array(weekend)));
    Value::Obj(o)
}

fn text_info(vm: &mut Vm, locale: &Locale) -> Value {
    let o = vm.new_object();
    if let Some(direction) = text::direction(locale) {
        set(&o, "direction", Value::str(direction));
    }
    Value::Obj(o)
}

fn time_zones(vm: &mut Vm, locale: &Locale) -> Value {
    let Some(region) = locale.id.region else {
        return Value::Undefined;
    };
    let names = zones::for_region(region.as_str()).unwrap_or_default();
    strings(vm, names.iter().map(|s| s.to_string()).collect())
}

fn define(vm: &mut Vm, proto: &Obj, name: &'static str, f: fn(&mut Vm, &Locale) -> Value) {
    vm.def_fn(proto, name, 0, move |vm, this, _, _| -> JsResult<Value> {
        let data: Rc<LocaleData> = this_slot(vm, this, &format!("Intl.Locale.prototype.{name}"))?;
        Ok(f(vm, &data.0))
    });
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    define(vm, proto, "getCalendars", |vm, l| strings(vm, calendars_of(l)));
    define(vm, proto, "getCollations", |vm, l| strings(vm, collations_of(l)));
    define(vm, proto, "getHourCycles", |vm, l| strings(vm, hour_cycles_of(l)));
    define(vm, proto, "getNumberingSystems", |vm, l| strings(vm, numbering_of(l)));
    define(vm, proto, "getTimeZones", time_zones);
    define(vm, proto, "getTextInfo", text_info);
    define(vm, proto, "getWeekInfo", week_info);
}
