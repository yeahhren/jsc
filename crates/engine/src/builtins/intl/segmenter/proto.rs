use super::segments::create_segments;
use super::SegmenterData;
use crate::builtins::intl::host::this_slot;
use crate::native::arg;
use crate::object::Obj;
use crate::property::{PropKey, ALL};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

fn this_segmenter(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<SegmenterData>> {
    this_slot(vm, this, &format!("Intl.Segmenter.prototype.{method}"))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "segment", 1, |vm, this, args, _| {
        let data = this_segmenter(vm, this, "segment")?;
        let string = vm.to_string(&arg(args, 0))?;
        Ok(Value::Obj(create_segments(vm, &data.granularity, string)))
    });
    vm.def_fn(proto, "resolvedOptions", 0, |vm, this, _, _| {
        let data = this_segmenter(vm, this, "resolvedOptions")?;
        let o = vm.new_object();
        o.set_raw(PropKey::name("locale"), Value::str(&data.locale.to_string()), ALL);
        o.set_raw(PropKey::name("granularity"), Value::str(&data.granularity), ALL);
        Ok(Value::Obj(o))
    });
}
