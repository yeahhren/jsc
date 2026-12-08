use crate::value::View;
use super::host::slot;
use super::service::ctor_key;
use crate::object::Obj;
use crate::property::{Desc, PropKey};
use crate::string::JsStr;
use crate::symbol::Symbol;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

const HOLDER: &str = "Intl.fallbackSymbol";

fn fallback_symbol(vm: &mut Vm) -> Symbol {
    if let Some(holder) = vm.intr.protos.get(HOLDER) {
        if let Some(s) = holder.get_own(&PropKey::name("symbol")).and_then(|p| match p.into_slot() { crate::property::Slot::Data(v) => v.as_sym().cloned(), _ => None })
        {
            return s;
        }
    }
    let symbol = Symbol::new(Some(JsStr::from("IntlLegacyConstructedSymbol")));
    let holder = vm.new_object();
    holder.set_raw(PropKey::name("symbol"), Value::Sym(symbol.clone()), 0);
    vm.intr.protos.insert(HOLDER, holder);
    symbol
}

pub fn chain(vm: &mut Vm, name: &str, created: Obj, this: &Value, new_target: Option<&Obj>) -> JsResult<Value> {
    if new_target.is_none() {
        let ctor = vm.intr.ctors.get(ctor_key(name).as_str()).cloned().map_or(Value::Undefined, Value::Obj);
        if vm.ordinary_has_instance(&ctor, this)? {
            if let View::Obj(o) = this.view() {
                let key = PropKey::Sym(fallback_symbol(vm));
                if !vm.define_own_property(o, &key, &Desc::data(Value::Obj(created), 0))? {
                    return vm.type_error("Cannot define the legacy constructed symbol");
                }
                return Ok(this.clone());
            }
        }
    }
    Ok(Value::Obj(created))
}

pub fn unwrap<T: crate::gc::trace::Slots>(vm: &mut Vm, name: &str, this: &Value, method: &str) -> JsResult<Rc<T>> {
    if let Some(d) = slot::<T>(this) {
        return Ok(d);
    }
    if let View::Obj(o) = this.view() {
        let ctor = vm.intr.ctors.get(ctor_key(name).as_str()).cloned().map_or(Value::Undefined, Value::Obj);
        if vm.ordinary_has_instance(&ctor, this)? {
            let key = PropKey::Sym(fallback_symbol(vm));
            let inner = vm.get(o, &key)?;
            if let Some(d) = slot::<T>(&inner) {
                return Ok(d);
            }
        }
    }
    vm.type_error(&format!("Intl.{name}.prototype.{method} called on incompatible receiver"))
}
