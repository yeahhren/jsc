mod fields;
mod lookup;
mod proto;
mod resolve;
mod validate;

use super::host::{new_instance, proto_for};
use super::service::define_service;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::Locale;

pub struct DisplayNamesData {
    pub locale: Locale,
    pub data_locale: Locale,
    pub style: String,
    pub kind: String,
    pub fallback_code: bool,
    pub dialect: bool,
}

fn create(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Constructor Intl.DisplayNames requires 'new'");
    };
    let proto = proto_for(vm, "Intl.DisplayNames.prototype", Some(nt))?;
    let locales = args.first().cloned().unwrap_or(Value::Undefined);
    let options = args.get(1).cloned().unwrap_or(Value::Undefined);
    let data = resolve::initialize(vm, &locales, &options)?;
    Ok(Value::Obj(new_instance(proto, data)))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (_, proto) = define_service(vm, ns, "DisplayNames", 2, |vm, _, args, nt| create(vm, args, nt));
    proto::init(vm, &proto);
}

crate::slots_leaf!(DisplayNamesData);
