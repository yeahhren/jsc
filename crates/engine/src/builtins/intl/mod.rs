mod available;
mod casing;
mod collator;
mod data;
mod date_time_format;
mod display_names;
mod duration_format;
pub mod hooks;
mod host;
mod legacy;
mod list_format;
mod locale;
mod locale_list;
mod number_format;
mod options;
mod plural_rules;
mod relative_time_format;
mod resolve;
mod segmenter;
mod service;
mod tag;
mod values;
mod wparts;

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
    collator::init(vm, &ns);
    date_time_format::init(vm, &ns);
    display_names::init(vm, &ns);
    duration_format::init(vm, &ns);
    list_format::init(vm, &ns);
    number_format::init(vm, &ns);
    plural_rules::init(vm, &ns);
    relative_time_format::init(vm, &ns);
    segmenter::init(vm, &ns);
    install_global(vm, "Intl", Value::Obj(ns));
}
