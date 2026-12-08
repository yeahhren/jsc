pub mod collations;
mod proto;
mod resolve;

pub use resolve::initialize;

use super::host::{new_instance, proto_for};
use super::service::define_service;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_collator::Collator;
use icu_locale::Locale;
use std::cell::RefCell;

pub struct CollatorSettings {
    pub locale: Locale,
    pub usage: String,
    pub sensitivity: String,
    pub ignore_punctuation: bool,
    pub collation: String,
    pub numeric: bool,
    pub case_first: String,
}

pub struct CollatorData {
    pub settings: CollatorSettings,
    pub collator: Collator,
    pub bound: RefCell<Option<Obj>>,
}

pub fn create(vm: &mut Vm, locales: &Value, options: &Value, nt: Option<&Obj>) -> JsResult<Obj> {
    let proto = proto_for(vm, "Intl.Collator.prototype", nt)?;
    let data = initialize(vm, locales, options)?;
    Ok(new_instance(proto, data))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (_, proto) = define_service(vm, ns, "Collator", 0, |vm, _, args, nt| {
        let locales = args.first().cloned().unwrap_or(Value::Undefined);
        let options = args.get(1).cloned().unwrap_or(Value::Undefined);
        Ok(Value::Obj(create(vm, &locales, &options, nt)?))
    });
    proto::init(vm, &proto);
}

impl crate::gc::trace::Slots for CollatorData {
    fn trace_slots(&self, t: &mut dyn crate::gc::trace::Tracer) {
        crate::gc::trace::Trace::trace(&self.bound, t);
    }
}
