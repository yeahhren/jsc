mod adjust;
mod build;
pub mod components;
mod day_period;
mod fieldset;
mod format;
mod input;
pub mod locale_data;
mod names;
mod options;
mod plan;
mod proto;
mod range;
mod render;
mod resolved;
pub mod temporal;
mod zone;

use super::host::{new_instance, proto_for};
use super::legacy;
use super::service::define_service;
use crate::builtins::temporal::timezone::TimeZone;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use build::Built;
use components::{Components, Defaults, Kind, Required};
use icu_locale::Locale;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::rc::Rc;

pub struct DateTimeFormatData {
    pub locale: Locale,
    pub data_locale: Locale,
    pub calendar: String,
    pub numbering: String,
    pub hour_cycle: &'static str,
    pub zone: TimeZone,
    pub explicit: Components,
    pub date_style: Option<&'static str>,
    pub time_style: Option<&'static str>,
    pub required: Required,
    pub defaults: Defaults,
    pub bound: RefCell<Option<Obj>>,
    pub built: RefCell<FxHashMap<Kind, Option<Rc<Built>>>>,
}

pub fn create(
    vm: &mut Vm,
    locales: &Value,
    options: &Value,
    nt: Option<&Obj>,
    required: Required,
    defaults: Defaults,
) -> JsResult<Obj> {
    let proto = proto_for(vm, "Intl.DateTimeFormat.prototype", nt)?;
    let data = options::initialize(vm, locales, options, required, defaults)?;
    Ok(new_instance(proto, data))
}

pub fn format_millis(
    vm: &mut Vm,
    ms: f64,
    locales: &Value,
    options: &Value,
    required: Required,
    defaults: Defaults,
) -> JsResult<Value> {
    let created = create(vm, locales, options, None, required, defaults)?;
    let data = super::host::this_slot::<DateTimeFormatData>(vm, &Value::Obj(created), "toLocaleString")?;
    let input = input::from_millis(vm, &data, ms)?;
    let built = format::built_for(vm, &data, input.kind)?;
    Ok(Value::str(&format::text(&built.pieces(&data, &input))))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (_, proto) = define_service(vm, ns, "DateTimeFormat", 0, |vm, this, args, nt| {
        let locales = args.first().cloned().unwrap_or(Value::Undefined);
        let options = args.get(1).cloned().unwrap_or(Value::Undefined);
        let created = create(vm, &locales, &options, nt, Required::Any, Defaults::Date)?;
        legacy::chain(vm, "DateTimeFormat", created, this, nt)
    });
    proto::init(vm, &proto);
}

impl crate::gc::trace::Slots for DateTimeFormatData {
    fn trace_slots(&self, t: &mut dyn crate::gc::trace::Tracer) {
        crate::gc::trace::Trace::trace(&self.bound, t);
    }
}
