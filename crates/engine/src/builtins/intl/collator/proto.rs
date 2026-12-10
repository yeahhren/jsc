use super::CollatorData;
use crate::builtins::arraybuffer::def_getter;
use crate::builtins::intl::host::this_slot;
use crate::native::arg;
use crate::object::Obj;
use crate::property::{PropKey, ALL};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::cmp::Ordering;
use std::rc::Rc;

fn this_collator(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<CollatorData>> {
    this_slot(vm, this, &format!("Intl.Collator.prototype.{method}"))
}

fn bound_compare(vm: &mut Vm, data: &Rc<CollatorData>) -> Obj {
    if let Some(f) = data.bound.borrow().as_ref() {
        return f.clone();
    }
    let captured = data.clone();
    let f = vm.native_fn("", 2, move |vm, _, args, _| {
        let x = vm.to_string(&arg(args, 0))?;
        let y = vm.to_string(&arg(args, 1))?;
        Ok(Value::Num(match captured.collator.as_borrowed().compare_utf16(&x.units(), &y.units()) {
            Ordering::Less => -1.0,
            Ordering::Equal => 0.0,
            Ordering::Greater => 1.0,
        }))
    });
    *data.bound.borrow_mut() = Some(f.clone());
    f
}

fn set(o: &Obj, key: &str, v: Value) {
    o.set_raw(PropKey::name(key), v, ALL);
}

fn resolved_options(vm: &mut Vm, data: &CollatorData) -> Value {
    let s = &data.settings;
    let o = vm.new_object();
    set(&o, "locale", Value::str(&s.locale.to_string()));
    set(&o, "usage", Value::str(&s.usage));
    set(&o, "sensitivity", Value::str(&s.sensitivity));
    set(&o, "ignorePunctuation", Value::Bool(s.ignore_punctuation));
    set(&o, "collation", Value::str(&s.collation));
    set(&o, "numeric", Value::Bool(s.numeric));
    set(&o, "caseFirst", Value::str(&s.case_first));
    Value::Obj(o)
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    def_getter(vm, proto, PropKey::name("compare"), "compare", |vm, this| {
        let data = this_collator(vm, this, "compare")?;
        let f = bound_compare(vm, &data);
        if let Some(o) = this.as_object() {
            o.0.barrier();
        }
        Ok(Value::Obj(f))
    });
    vm.def_fn(proto, "resolvedOptions", 0, |vm, this, _, _| {
        let data = this_collator(vm, this, "resolvedOptions")?;
        Ok(resolved_options(vm, &data))
    });
}
