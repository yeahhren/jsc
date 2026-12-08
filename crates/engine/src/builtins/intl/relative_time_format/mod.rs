mod format;
mod formatters;
mod proto;
mod resolve;

use super::host::{new_instance, proto_for};
use super::service::define_service;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_experimental::relativetime::RelativeTimeFormatter;
use icu_locale::Locale;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub struct RelativeTimeData {
    pub locale: Locale,
    pub data_locale: Locale,
    pub style: String,
    pub auto: bool,
    pub numbering: String,
    pub cache: RefCell<HashMap<&'static str, Rc<RelativeTimeFormatter>>>,
}

fn create(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Constructor Intl.RelativeTimeFormat requires 'new'");
    };
    let proto = proto_for(vm, "Intl.RelativeTimeFormat.prototype", Some(nt))?;
    let locales = args.first().cloned().unwrap_or(Value::Undefined);
    let options = args.get(1).cloned().unwrap_or(Value::Undefined);
    let data = resolve::initialize(vm, &locales, &options)?;
    Ok(Value::Obj(new_instance(proto, data)))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (_, proto) = define_service(vm, ns, "RelativeTimeFormat", 0, |vm, _, args, nt| create(vm, args, nt));
    proto::init(vm, &proto);
}

crate::slots_leaf!(RelativeTimeData);
