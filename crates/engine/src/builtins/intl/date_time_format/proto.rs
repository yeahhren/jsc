use super::format::{parts_value, pieces_for, text};
use super::range::range_pieces;
use super::resolved::resolved_options;
use super::DateTimeFormatData;
use crate::builtins::arraybuffer::def_getter;
use crate::builtins::intl::host::this_slot;
use crate::builtins::intl::legacy;
use crate::native::arg;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

fn unwrap(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<DateTimeFormatData>> {
    legacy::unwrap(vm, "DateTimeFormat", this, method)
}

fn require(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<DateTimeFormatData>> {
    this_slot(vm, this, &format!("Intl.DateTimeFormat.prototype.{method}"))
}

fn bound_format(vm: &mut Vm, data: &Rc<DateTimeFormatData>) -> Obj {
    if let Some(f) = data.bound.borrow().as_ref() {
        return f.clone();
    }
    let captured = data.clone();
    let f = vm.native_fn("", 1, move |vm, _, args, _| {
        let pieces = pieces_for(vm, &captured, &arg(args, 0))?;
        Ok(Value::str(&text(&pieces)))
    });
    *data.bound.borrow_mut() = Some(f.clone());
    f
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    def_getter(vm, proto, PropKey::name("format"), "format", |vm, this| {
        let data = unwrap(vm, this, "format")?;
        let f = bound_format(vm, &data);
        if let Some(o) = this.as_object() {
            o.0.barrier();
        }
        Ok(Value::Obj(f))
    });
    vm.def_fn(proto, "formatToParts", 1, |vm, this, args, _| {
        let data = require(vm, this, "formatToParts")?;
        let pieces = pieces_for(vm, &data, &arg(args, 0))?;
        Ok(parts_value(vm, &pieces, false))
    });
    vm.def_fn(proto, "formatRange", 2, |vm, this, args, _| {
        let data = require(vm, this, "formatRange")?;
        let pieces = range_pieces(vm, &data, &arg(args, 0), &arg(args, 1))?;
        Ok(Value::str(&text(&pieces)))
    });
    vm.def_fn(proto, "formatRangeToParts", 2, |vm, this, args, _| {
        let data = require(vm, this, "formatRangeToParts")?;
        let pieces = range_pieces(vm, &data, &arg(args, 0), &arg(args, 1))?;
        Ok(parts_value(vm, &pieces, true))
    });
    vm.def_fn(proto, "resolvedOptions", 0, |vm, this, _, _| {
        let data = unwrap(vm, this, "resolvedOptions")?;
        Ok(resolved_options(vm, &data))
    });
}
