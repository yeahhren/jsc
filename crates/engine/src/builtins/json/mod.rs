pub(crate) mod parse;
pub mod raw;
pub(crate) mod stringify;

use super::install_global;
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::Value;
use crate::vm::Vm;

pub fn init(vm: &mut Vm) {
    let json = vm.new_object();
    gate!("JSON__parse", vm, json, vm.def_fn(&json, "parse", 2, |vm, _, args, _| parse::parse(vm, args)));
    gate!("JSON__rawJSON", vm, json, vm.def_fn(&json, "rawJSON", 1, |vm, _, args, _| raw::raw_json(vm, args)));
    gate!("JSON__isRawJSON", vm, json, vm.def_fn(&json, "isRawJSON", 1, |vm, _, args, _| raw::is_raw(vm, args)));
    gate!("JSON__stringify", vm, json, vm.def_fn(&json, "stringify", 3, |vm, _, args, _| stringify::stringify(vm, args)));
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    json.borrow_mut().props.insert(tag, Prop::data(Value::str("JSON"), CONFIGURABLE));
    install_global(vm, "JSON", Value::Obj(json));
}
