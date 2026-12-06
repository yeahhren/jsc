use super::format::pieces;
use super::RelativeTimeData;
use crate::builtins::intl::host::this_slot;
use crate::builtins::intl::number_format::part::part_object;
use crate::native::arg;
use crate::object::Obj;
use crate::property::{PropKey, ALL};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

fn this_rtf(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<RelativeTimeData>> {
    this_slot(vm, this, &format!("Intl.RelativeTimeFormat.prototype.{method}"))
}

fn set(o: &Obj, key: &str, v: Value) {
    o.set_raw(PropKey::name(key), v, ALL);
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "format", 2, |vm, this, args, _| {
        let data = this_rtf(vm, this, "format")?;
        let value = vm.to_number(&arg(args, 0))?;
        let list = pieces(vm, &data, value, &arg(args, 1))?;
        let text: String = list.iter().map(|p| p.part.text.as_str()).collect();
        Ok(Value::str(&text))
    });
    vm.def_fn(proto, "formatToParts", 2, |vm, this, args, _| {
        let data = this_rtf(vm, this, "formatToParts")?;
        let value = vm.to_number(&arg(args, 0))?;
        let list = pieces(vm, &data, value, &arg(args, 1))?;
        let items: Vec<Value> = list
            .iter()
            .map(|p| {
                let o = part_object(vm, p.part.kind.name(), &p.part.text, None);
                if let Some(unit) = p.unit {
                    set(&o, "unit", Value::str(unit));
                }
                Value::Obj(o)
            })
            .collect();
        Ok(Value::Obj(vm.new_array(items)))
    });
    vm.def_fn(proto, "resolvedOptions", 0, |vm, this, _, _| {
        let data = this_rtf(vm, this, "resolvedOptions")?;
        let o = vm.new_object();
        set(&o, "locale", Value::str(&data.locale.to_string()));
        set(&o, "style", Value::str(&data.style));
        set(&o, "numeric", Value::str(if data.auto { "auto" } else { "always" }));
        set(&o, "numberingSystem", Value::str(&data.numbering));
        Ok(Value::Obj(o))
    });
}
