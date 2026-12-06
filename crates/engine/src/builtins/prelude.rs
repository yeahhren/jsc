use crate::iter::IterRecord;
use crate::native::arg;
use crate::property::{PropKey, HIDDEN};
use crate::value::Value;
use crate::vm::Vm;

const SOURCE: &str = include_str!("prelude.js");

pub fn init(vm: &mut Vm) {
    let is_constructor = vm.native_fn("isConstructor", 1, |_, _, args, _| {
        Ok(Value::Bool(matches!(arg(args, 0), Value::Obj(o) if o.is_constructor())))
    });
    let from_sync = vm.native_fn("asyncFromSync", 1, |vm, _, args, _| {
        let iter = arg(args, 0);
        let next = vm.get_v(&iter, &PropKey::name("next"))?;
        Ok(super::async_from_sync::wrap(vm, IterRecord { iter, next }).iter)
    });
    let factory = match vm.run_script(SOURCE) {
        Ok(f) => f,
        Err(_) => return,
    };
    let Ok(from_async) = vm.call(&factory, &Value::Undefined, &[Value::Obj(is_constructor), Value::Obj(from_sync)])
    else {
        return;
    };
    if let (Value::Obj(f), Value::Obj(array)) = (&from_async, &vm.intr_ctor("Array")) {
        f.borrow_mut().proto = Some(vm.intr.function_proto.clone());
        array.set_raw("fromAsync", from_async.clone(), HIDDEN);
    }
}
