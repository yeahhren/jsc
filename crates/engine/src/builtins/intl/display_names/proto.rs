use super::lookup::lookup;
use super::validate::{validate, Code};
use super::DisplayNamesData;
use crate::builtins::intl::host::this_slot;
use crate::native::arg;
use crate::object::Obj;
use crate::property::{PropKey, ALL};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

fn this_names(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<DisplayNamesData>> {
    this_slot(vm, this, &format!("Intl.DisplayNames.prototype.{method}"))
}

fn set(o: &Obj, key: &str, v: Value) {
    o.set_raw(PropKey::name(key), v, ALL);
}

fn canonical_text(code: &Code, raw: &str) -> String {
    match code {
        Code::Language(l) => l.to_string(),
        Code::Plain(s) => {
            let _ = raw;
            s.clone()
        }
    }
}

fn of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let data = this_names(vm, this, "of")?;
    let raw = vm.to_string(&arg(args, 0))?.to_rust();
    let Some(code) = validate(&data.kind, &raw) else {
        return vm.range_error("invalid code for Intl.DisplayNames.prototype.of");
    };
    let canonical = canonical_text(&code, &raw);
    Ok(match lookup(&data, &code, &canonical) {
        Some(name) => Value::str(&name),
        None if data.fallback_code => Value::str(&canonical),
        None => Value::Undefined,
    })
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "of", 1, |vm, this, args, _| of(vm, this, args));
    vm.def_fn(proto, "resolvedOptions", 0, |vm, this, _, _| {
        let data = this_names(vm, this, "resolvedOptions")?;
        let o = vm.new_object();
        set(&o, "locale", Value::str(&data.locale.to_string()));
        set(&o, "style", Value::str(&data.style));
        set(&o, "type", Value::str(&data.kind));
        set(&o, "fallback", Value::str(if data.fallback_code { "code" } else { "none" }));
        if data.kind == "language" {
            set(&o, "languageDisplay", Value::str(if data.dialect { "dialect" } else { "standard" }));
        }
        Ok(Value::Obj(o))
    });
}
