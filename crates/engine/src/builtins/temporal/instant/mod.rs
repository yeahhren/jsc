mod methods;

use crate::value::View;
use super::convert::time_zone_from_value;
use super::host::{brand_of, create, create_from_new_target, define_class, def_value_of, getter, InstantData, ZonedData};
use super::iso::{date_epoch_days, IsoDate, NS_PER_DAY, NS_PER_MS};
use super::parse::parse_instant;
use super::timezone::is_valid_epoch_ns;
use crate::builtins::bigint::to_bigint;
use crate::convert::Hint;
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use num_bigint::BigInt;
use num_traits::ToPrimitive;

pub fn bigint_to_epoch(vm: &mut Vm, b: &BigInt) -> JsResult<i128> {
    match b.to_i128() {
        Some(ns) if is_valid_epoch_ns(ns) => Ok(ns),
        _ => vm.range_error("epoch nanoseconds are out of range"),
    }
}

pub fn epoch_to_value(ns: i128) -> Value {
    Value::BigInt(crate::bigint::BigRef::new(BigInt::from(ns)))
}

pub fn new_instant(vm: &mut Vm, ns: i128) -> JsResult<Value> {
    if !is_valid_epoch_ns(ns) {
        return vm.range_error("epoch nanoseconds are out of range");
    }
    Ok(create(vm, InstantData(ns)))
}

pub fn parse_instant_string(vm: &mut Vm, s: &str) -> JsResult<i128> {
    let Some(p) = parse_instant(s) else {
        return vm.range_error("invalid Instant string");
    };
    let date = IsoDate { year: p.year.unwrap_or(0), month: p.month.unwrap_or(1), day: p.day.unwrap_or(1) };
    let time = p.time.unwrap_or(super::iso::IsoTime::MIDNIGHT);
    let offset = if p.z { 0 } else { p.offset.map(|o| o.ns).unwrap_or(0) };
    let local = date_epoch_days(date) as i128 * NS_PER_DAY + time.to_ns() as i128;
    let ns = local - offset;
    if !is_valid_epoch_ns(ns) {
        return vm.range_error("Instant is outside the representable range");
    }
    Ok(ns)
}

pub fn to_instant(vm: &mut Vm, item: &Value) -> JsResult<i128> {
    if let Some(i) = brand_of::<InstantData>(item) {
        return Ok(i.0);
    }
    if let Some(z) = brand_of::<ZonedData>(item) {
        return Ok(z.ns);
    }
    let prim = vm.to_primitive(item, Hint::String)?;
    let View::Str(s) = prim.view() else {
        return vm.type_error("Instant argument must be a string or Temporal object");
    };
    parse_instant_string(vm, &s.to_rust())
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (ctor, proto) = define_class::<InstantData>(vm, ns, 1, |vm, args, nt| {
        let b = to_bigint(vm, &arg(args, 0))?;
        let ns = bigint_to_epoch(vm, &b)?;
        create_from_new_target(vm, InstantData(ns), nt)
    });
    vm.def_fn(&ctor, "from", 1, |vm, _, args, _| {
        let ns = to_instant(vm, &arg(args, 0))?;
        Ok(create(vm, InstantData(ns)))
    });
    vm.def_fn(&ctor, "fromEpochMilliseconds", 1, |vm, _, args, _| {
        let n = vm.to_number(&arg(args, 0))?;
        if !n.is_finite() || n.fract() != 0.0 {
            return vm.range_error("epoch milliseconds must be an integer");
        }
        if n.abs() > 8.64e15 {
            return vm.range_error("epoch milliseconds are out of range");
        }
        new_instant(vm, n as i128 * NS_PER_MS)
    });
    vm.def_fn(&ctor, "fromEpochNanoseconds", 1, |vm, _, args, _| {
        let b = to_bigint(vm, &arg(args, 0))?;
        let ns = bigint_to_epoch(vm, &b)?;
        Ok(create(vm, InstantData(ns)))
    });
    vm.def_fn(&ctor, "compare", 2, |vm, _, args, _| {
        let a = to_instant(vm, &arg(args, 0))?;
        let b = to_instant(vm, &arg(args, 1))?;
        Ok(Value::Num(a.cmp(&b) as i32 as f64))
    });
    getter::<InstantData>(vm, &proto, "epochMilliseconds", |_, i| {
        Ok(Value::Num(i.0.div_euclid(NS_PER_MS) as f64))
    });
    getter::<InstantData>(vm, &proto, "epochNanoseconds", |_, i| Ok(epoch_to_value(i.0)));
    methods::init(vm, &proto);
    def_value_of::<InstantData>(vm, &proto);
}

pub fn zone_from_arg(vm: &mut Vm, v: &Value) -> JsResult<super::timezone::TimeZone> {
    time_zone_from_value(vm, v)
}
