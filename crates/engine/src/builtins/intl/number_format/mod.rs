mod affix;
mod currency;
pub mod digits;
pub mod engine;
mod format;
mod localized;
pub mod notation;
pub mod numbering;
pub mod part;
pub mod plural;
pub mod proto;
mod range;
mod resolve;
mod rounding;
pub mod settings;
pub mod spans;
mod units;
mod value;

use super::host::{new_instance, proto_for};
use super::legacy;
use super::service::define_service;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use settings::{Digits, RoundKind, RoundMode};
use std::cell::RefCell;

pub use format::Formatter;
pub use value::{from_f64, to_num, Num};

pub struct NumberFormatData {
    pub formatter: Formatter,
    pub bound: RefCell<Option<Obj>>,
}

pub fn digits_default() -> Digits {
    Digits {
        min_int: 1,
        min_frac: 0,
        max_frac: 3,
        min_sig: 1,
        max_sig: 21,
        kind: RoundKind::Fraction,
        priority: "auto",
        increment: 1,
        mode: RoundMode::HalfExpand,
        strip_trailing: false,
    }
}

pub fn create(vm: &mut Vm, locales: &Value, options: &Value, nt: Option<&Obj>) -> JsResult<Obj> {
    let proto = proto_for(vm, "Intl.NumberFormat.prototype", nt)?;
    let settings = resolve::initialize(vm, locales, options)?;
    let data = NumberFormatData { formatter: Formatter::new(settings), bound: RefCell::new(None) };
    Ok(new_instance(proto, data))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (_, proto) = define_service(vm, ns, "NumberFormat", 0, |vm, this, args, nt| {
        let locales = args.first().cloned().unwrap_or(Value::Undefined);
        let options = args.get(1).cloned().unwrap_or(Value::Undefined);
        let created = create(vm, &locales, &options, nt)?;
        legacy::chain(vm, "NumberFormat", created, this, nt)
    });
    proto::init(vm, &proto);
}

impl crate::gc::trace::Slots for NumberFormatData {
    fn trace_slots(&self, t: &mut dyn crate::gc::trace::Tracer) {
        crate::gc::trace::Trace::trace(&self.bound, t);
    }
}
