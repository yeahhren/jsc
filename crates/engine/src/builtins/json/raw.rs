use crate::value::View;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::PropKey;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub struct RawJson;

pub fn is_raw_json(v: &Value) -> bool {
    match v.view() {
        View::Obj(o) => matches!(&o.borrow().class, Class::Host(h) if h.is::<RawJson>()),
        _ => false,
    }
}

fn forbidden_edge(c: u16) -> bool {
    matches!(c, 0x09 | 0x0A | 0x0D | 0x20)
}

pub fn raw_json(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let text: JsStr = vm.to_string(&arg(args, 0))?;
    let units = text.units();
    if units.is_empty() || forbidden_edge(units[0]) || forbidden_edge(units[units.len() - 1]) {
        return vm.syntax_error("Invalid value for JSON.rawJSON");
    }
    if matches!(units[0], 0x7B | 0x5B) {
        return vm.syntax_error("Invalid value for JSON.rawJSON");
    }
    super::parse::parse_text(vm, &text)?;
    let o = Obj::new(None, Class::Host(Box::new(RawJson)));
    o.set_raw(PropKey::name("rawJSON"), Value::Str(text), crate::property::ALL);
    vm.freeze_object(&o);
    Ok(Value::Obj(o))
}

pub fn is_raw(_vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    Ok(Value::Bool(is_raw_json(&arg(args, 0))))
}

crate::host_leaf!(RawJson);
