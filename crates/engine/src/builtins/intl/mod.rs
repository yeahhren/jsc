mod available;
mod data;
mod host;
mod locale;
mod locale_list;
mod options;
mod resolve;
mod service;
mod tag;
mod values;

use super::arraybuffer::def_tag;
use super::install_global;
use crate::native::arg;
use crate::value::Value;
use crate::vm::Vm;

pub fn init(vm: &mut Vm) {
    let ns = vm.new_object();
    def_tag(vm, &ns, "Intl");
    vm.def_fn(&ns, "getCanonicalLocales", 1, |vm, _, args, _| {
        let list = locale_list::canonicalize_locale_list(vm, &arg(args, 0))?;
        Ok(Value::Obj(vm.new_array(locale_list::locale_strings(&list))))
    });
    vm.def_fn(&ns, "supportedValuesOf", 1, |vm, _, args, _| values::supported_values(vm, &arg(args, 0)));
    locale::init(vm, &ns);
    install_global(vm, "Intl", Value::Obj(ns));
}
