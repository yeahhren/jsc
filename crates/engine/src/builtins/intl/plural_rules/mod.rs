mod proto;
mod resolve;
mod select;

use super::host::{new_instance, proto_for};
use super::number_format::Formatter;
use super::service::define_service;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_plurals::{PluralRules, PluralRulesWithRanges};

pub struct PluralRulesData {
    pub ordinal: bool,
    pub formatter: Formatter,
    pub rules: PluralRules,
    pub ranges: Option<PluralRulesWithRanges<PluralRules>>,
}

fn create(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Constructor Intl.PluralRules requires 'new'");
    };
    let proto = proto_for(vm, "Intl.PluralRules.prototype", Some(nt))?;
    let locales = args.first().cloned().unwrap_or(Value::Undefined);
    let options = args.get(1).cloned().unwrap_or(Value::Undefined);
    let data = resolve::initialize(vm, &locales, &options)?;
    Ok(Value::Obj(new_instance(proto, data)))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (_, proto) = define_service(vm, ns, "PluralRules", 0, |vm, _, args, nt| create(vm, args, nt));
    proto::init(vm, &proto);
}

crate::slots_leaf!(PluralRulesData);
