use super::partition::partition;
use super::record::to_record;
use super::{DurationFormatData, UNITS};
use crate::builtins::intl::host::this_slot;
use crate::builtins::intl::number_format::part::part_object;
use crate::native::arg;
use crate::object::Obj;
use crate::property::{PropKey, ALL};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

fn this_format(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<DurationFormatData>> {
    this_slot(vm, this, &format!("Intl.DurationFormat.prototype.{method}"))
}

fn set(o: &Obj, key: &str, v: Value) {
    o.set_raw(PropKey::name(key), v, ALL);
}

fn resolved_options(vm: &mut Vm, data: &DurationFormatData) -> Value {
    let o = vm.new_object();
    set(&o, "locale", Value::str(&data.locale.to_string()));
    set(&o, "numberingSystem", Value::str(&data.numbering));
    set(&o, "style", Value::str(&data.style));
    for (index, name) in UNITS.iter().enumerate() {
        let unit = &data.units[index];
        let style = if unit.style == "fractional" { "numeric" } else { unit.style };
        set(&o, name, Value::str(style));
        set(&o, &format!("{name}Display"), Value::str(if unit.always { "always" } else { "auto" }));
    }
    if let Some(n) = data.fractional_digits {
        set(&o, "fractionalDigits", Value::Num(n as f64));
    }
    Value::Obj(o)
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "format", 1, |vm, this, args, _| {
        let data = this_format(vm, this, "format")?;
        let record = to_record(vm, &arg(args, 0))?;
        let text: String = partition(&data, &record).iter().map(|p| p.text.as_str()).collect();
        Ok(Value::str(&text))
    });
    vm.def_fn(proto, "formatToParts", 1, |vm, this, args, _| {
        let data = this_format(vm, this, "formatToParts")?;
        let record = to_record(vm, &arg(args, 0))?;
        let items: Vec<Value> = partition(&data, &record)
            .iter()
            .map(|p| {
                let o = part_object(vm, p.kind.name(), &p.text, None);
                if let Some(unit) = p.unit {
                    set(&o, "unit", Value::str(unit));
                }
                Value::Obj(o)
            })
            .collect();
        Ok(Value::Obj(vm.new_array(items)))
    });
    vm.def_fn(proto, "resolvedOptions", 0, |vm, this, _, _| {
        let data = this_format(vm, this, "resolvedOptions")?;
        Ok(resolved_options(vm, &data))
    });
}
