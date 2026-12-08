mod calendars;
mod construct;
mod getters;
mod hour_cycles;
mod info;
mod methods;
mod region;
mod text;
mod update;
mod week;
mod zones;

use super::service::define_class;
use crate::object::Obj;
use crate::vm::Vm;
use icu_locale::Locale;

pub struct LocaleData(pub Locale);

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (_, proto) = define_class(vm, ns, "Locale", 1, |vm, _, args, nt| construct::construct(vm, args, nt));
    getters::init(vm, &proto);
    methods::init(vm, &proto);
    info::init(vm, &proto);
}

crate::slots_leaf!(LocaleData);
