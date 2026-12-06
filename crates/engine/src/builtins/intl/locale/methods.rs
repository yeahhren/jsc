use super::LocaleData;
use crate::builtins::intl::host::{new_instance, proto_for, this_slot};
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::subtags::{language, region, script};
use icu_locale::LocaleExpander;
use std::rc::Rc;

fn expand(vm: &mut Vm, this: &Value, maximize: bool) -> JsResult<Value> {
    let name = if maximize { "maximize" } else { "minimize" };
    let data: Rc<LocaleData> = this_slot(vm, this, &format!("Intl.Locale.prototype.{name}"))?;
    let mut locale = data.0.clone();
    let expander = LocaleExpander::new_extended();
    expander.maximize(&mut locale.id);
    if locale.id.language.is_unknown() {
        locale.id.language = language!("en");
        locale.id.script.get_or_insert(script!("Latn"));
        locale.id.region.get_or_insert(region!("US"));
    }
    if !maximize {
        expander.minimize(&mut locale.id);
    }
    let proto = proto_for(vm, "Intl.Locale.prototype", None)?;
    Ok(Value::Obj(new_instance(proto, LocaleData(locale))))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "maximize", 0, |vm, this, _, _| expand(vm, this, true));
    vm.def_fn(proto, "minimize", 0, |vm, this, _, _| expand(vm, this, false));
    vm.def_fn(proto, "toString", 0, |vm, this, _, _| {
        let data: Rc<LocaleData> = this_slot(vm, this, "Intl.Locale.prototype.toString")?;
        Ok(Value::str(&data.0.to_string()))
    });
}
