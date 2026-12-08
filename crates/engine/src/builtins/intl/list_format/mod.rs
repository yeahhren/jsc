pub mod format;
mod proto;
pub mod resolve;

use super::host::{new_instance, proto_for};
use super::service::define_service;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_list::ListFormatter;
use icu_locale::Locale;

pub struct ListFormatData {
    pub locale: Locale,
    pub kind: String,
    pub style: String,
    pub formatter: ListFormatter,
}

fn create(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Constructor Intl.ListFormat requires 'new'");
    };
    let proto = proto_for(vm, "Intl.ListFormat.prototype", Some(nt))?;
    let locales = args.first().cloned().unwrap_or(Value::Undefined);
    let options = args.get(1).cloned().unwrap_or(Value::Undefined);
    let data = resolve::initialize(vm, &locales, &options)?;
    Ok(Value::Obj(new_instance(proto, data)))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (_, proto) = define_service(vm, ns, "ListFormat", 0, |vm, _, args, nt| create(vm, args, nt));
    proto::init(vm, &proto);
}

crate::slots_leaf!(ListFormatData);
