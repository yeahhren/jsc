use super::format::{segments, string_list};
use super::ListFormatData;
use crate::builtins::intl::host::this_slot;
use crate::native::arg;
use crate::object::Obj;
use crate::property::{PropKey, ALL};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

fn this_list(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<ListFormatData>> {
    this_slot(vm, this, &format!("Intl.ListFormat.prototype.{method}"))
}

fn part(vm: &mut Vm, element: bool, text: &str) -> Value {
    let o = vm.new_object();
    o.set_raw(PropKey::name("type"), Value::str(if element { "element" } else { "literal" }), ALL);
    o.set_raw(PropKey::name("value"), Value::str(text), ALL);
    Value::Obj(o)
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "format", 1, |vm, this, args, _| {
        let data = this_list(vm, this, "format")?;
        let list = string_list(vm, &arg(args, 0))?;
        let text: String = segments(&data, &list).into_iter().map(|(_, t)| t).collect();
        Ok(Value::str(&text))
    });
    vm.def_fn(proto, "formatToParts", 1, |vm, this, args, _| {
        let data = this_list(vm, this, "formatToParts")?;
        let list = string_list(vm, &arg(args, 0))?;
        let items: Vec<Value> = segments(&data, &list).into_iter().map(|(e, t)| part(vm, e, &t)).collect();
        Ok(Value::Obj(vm.new_array(items)))
    });
    vm.def_fn(proto, "resolvedOptions", 0, |vm, this, _, _| {
        let data = this_list(vm, this, "resolvedOptions")?;
        let o = vm.new_object();
        o.set_raw(PropKey::name("locale"), Value::str(&data.locale.to_string()), ALL);
        o.set_raw(PropKey::name("type"), Value::str(&data.kind), ALL);
        o.set_raw(PropKey::name("style"), Value::str(&data.style), ALL);
        Ok(Value::Obj(o))
    });
}
