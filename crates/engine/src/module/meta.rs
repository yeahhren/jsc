use crate::object::{Class, Obj};
use crate::value::Value;
use crate::vm::Vm;
use std::rc::Rc;

pub fn import_meta(vm: &mut Vm, origin: &Rc<str>) -> Value {
    let Some(m) = vm.modules.get(origin).cloned() else {
        return Value::Undefined;
    };
    let existing = m.meta.borrow().clone();
    let obj = existing.unwrap_or_else(|| {
        let o = Obj::new(None, Class::Ordinary);
        *m.meta.borrow_mut() = Some(o.clone());
        o
    });
    Value::Obj(obj)
}
