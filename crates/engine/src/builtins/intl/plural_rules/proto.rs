use super::select::{categories, select, select_range};
use super::PluralRulesData;
use crate::builtins::intl::host::this_slot;
use crate::builtins::intl::number_format::proto::{digit_fields, rounding_fields, set};
use crate::builtins::intl::number_format::settings::Notation;
use crate::builtins::intl::number_format::{to_num, Num};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

fn this_rules(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<PluralRulesData>> {
    this_slot(vm, this, &format!("Intl.PluralRules.prototype.{method}"))
}

fn range_args(vm: &mut Vm, args: &[Value]) -> JsResult<(Num, Num)> {
    let (a, b) = (arg(args, 0), arg(args, 1));
    if a.is_undefined() || b.is_undefined() {
        return vm.type_error("start and end are required");
    }
    let x = to_num(vm, &a)?;
    let y = to_num(vm, &b)?;
    if matches!(x, Num::NaN) || matches!(y, Num::NaN) {
        return vm.range_error("start and end must not be NaN");
    }
    Ok((x, y))
}

fn resolved_options(vm: &mut Vm, data: &PluralRulesData) -> Value {
    let s = &data.formatter.settings;
    let o = vm.new_object();
    set(&o, "locale", Value::str(&s.locale.to_string()));
    set(&o, "type", Value::str(if data.ordinal { "ordinal" } else { "cardinal" }));
    set(&o, "notation", Value::str(s.notation.name()));
    if s.notation == Notation::Compact {
        set(&o, "compactDisplay", Value::str(&s.compact_display));
    }
    digit_fields(&o, s);
    let names: Vec<Value> = categories(data).into_iter().map(Value::str).collect();
    set(&o, "pluralCategories", Value::Obj(vm.new_array(names)));
    rounding_fields(&o, s);
    Value::Obj(o)
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "select", 1, |vm, this, args, _| {
        let data = this_rules(vm, this, "select")?;
        let n = to_num(vm, &arg(args, 0))?;
        Ok(Value::str(select(&data, &n)))
    });
    vm.def_fn(proto, "selectRange", 2, |vm, this, args, _| {
        let data = this_rules(vm, this, "selectRange")?;
        let (x, y) = range_args(vm, args)?;
        Ok(Value::str(select_range(&data, &x, &y)))
    });
    vm.def_fn(proto, "resolvedOptions", 0, |vm, this, _, _| {
        let data = this_rules(vm, this, "resolvedOptions")?;
        Ok(resolved_options(vm, &data))
    });
}
