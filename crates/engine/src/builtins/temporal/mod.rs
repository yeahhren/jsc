mod arith;
mod calendar;
mod convert;
mod diff;
mod difference;
pub(crate) mod dur;
pub(crate) mod duration;
mod fields;
mod format;
mod getters;
pub(crate) mod host;
mod instant;
pub(crate) mod iso;
mod now;
mod numeric;
mod options;
mod parse;
mod plain_date;
mod plain_date_time;
mod plain_month_day;
mod plain_year_month;
mod plain_time;
mod resolve;
mod round;
mod settings;
pub(crate) mod timezone;
pub(crate) mod tzdata;
mod units;
mod zoned;

use super::arraybuffer::def_tag;
use super::install_global;
use crate::value::Value;
use crate::vm::Vm;

pub fn init(vm: &mut Vm) {
    let ns = vm.new_object();
    def_tag(vm, &ns, "Temporal");
    duration::init(vm, &ns);
    instant::init(vm, &ns);
    plain_time::init(vm, &ns);
    plain_date::init(vm, &ns);
    plain_date_time::init(vm, &ns);
    plain_year_month::init(vm, &ns);
    plain_month_day::init(vm, &ns);
    zoned::init(vm, &ns);
    now::init(vm, &ns);
    install_global(vm, "Temporal", Value::Obj(ns));
}
