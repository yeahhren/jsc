mod options;
mod partition;
mod proto;
mod record;

use super::host::{new_instance, proto_for};
use super::service::define_service;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::Locale;

pub const UNITS: [&str; 10] =
    ["years", "months", "weeks", "days", "hours", "minutes", "seconds", "milliseconds", "microseconds", "nanoseconds"];

#[derive(Clone)]
pub struct UnitOption {
    pub style: &'static str,
    pub always: bool,
}

pub struct DurationFormatData {
    pub locale: Locale,
    pub data_locale: Locale,
    pub numbering: String,
    pub style: String,
    pub units: Vec<UnitOption>,
    pub fractional_digits: Option<u32>,
}

fn create(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Constructor Intl.DurationFormat requires 'new'");
    };
    let proto = proto_for(vm, "Intl.DurationFormat.prototype", Some(nt))?;
    let locales = args.first().cloned().unwrap_or(Value::Undefined);
    let options = args.get(1).cloned().unwrap_or(Value::Undefined);
    let data = options::initialize(vm, &locales, &options)?;
    Ok(Value::Obj(new_instance(proto, data)))
}

pub fn format_dur(
    vm: &mut Vm,
    d: &crate::builtins::temporal::dur::Dur,
    locales: &Value,
    options: &Value,
) -> JsResult<Value> {
    let data = options::initialize(vm, locales, options)?;
    let pieces = partition::partition(&data, &record::from_dur(d));
    let text: String = pieces.iter().map(|p| p.text.as_str()).collect();
    Ok(Value::str(&text))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (_, proto) = define_service(vm, ns, "DurationFormat", 0, |vm, _, args, nt| create(vm, args, nt));
    proto::init(vm, &proto);
}

crate::slots_leaf!(DurationFormatData);
