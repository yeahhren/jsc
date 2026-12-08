use crate::value::View;
use super::cal::Cal;
use super::dur::Dur;
use super::iso::{IsoDate, IsoDateTime, IsoTime};
use super::timezone::TimeZone;
use crate::builtins::arraybuffer::{def_getter, def_tag};
use crate::object::{Class, Obj};
use crate::property::{PropKey, HIDDEN};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub trait Brand: Clone + crate::gc::trace::HostData + 'static {
    const NAME: &'static str;
    const CTOR: &'static str;
    const PROTO: &'static str;
}

macro_rules! brand {
    ($ty:ident, $name:literal) => {
        crate::host_leaf!($ty);
        impl Brand for $ty {
            const NAME: &'static str = $name;
            const CTOR: &'static str = concat!("Temporal.", $name);
            const PROTO: &'static str = concat!("Temporal.", $name, ".prototype");
        }
    };
}

#[derive(Clone, Copy)]
pub struct InstantData(pub i128);
#[derive(Clone, Copy)]
pub struct PlainDateData(pub IsoDate, pub Cal);
#[derive(Clone, Copy)]
pub struct PlainTimeData(pub IsoTime);
#[derive(Clone, Copy)]
pub struct PlainDateTimeData(pub IsoDateTime, pub Cal);
#[derive(Clone, Copy)]
pub struct PlainYearMonthData(pub IsoDate, pub Cal);
#[derive(Clone, Copy)]
pub struct PlainMonthDayData(pub IsoDate, pub Cal);
#[derive(Clone)]
pub struct ZonedData {
    pub ns: i128,
    pub tz: TimeZone,
    pub cal: Cal,
}
#[derive(Clone, Copy)]
pub struct DurationData(pub Dur);

brand!(InstantData, "Instant");
brand!(PlainDateData, "PlainDate");
brand!(PlainTimeData, "PlainTime");
brand!(PlainDateTimeData, "PlainDateTime");
brand!(PlainYearMonthData, "PlainYearMonth");
brand!(PlainMonthDayData, "PlainMonthDay");
brand!(ZonedData, "ZonedDateTime");
brand!(DurationData, "Duration");

pub fn brand_of<T: Brand>(v: &Value) -> Option<T> {
    let View::Obj(o) = v.view() else {
        return None;
    };
    match &o.borrow().class {
        Class::Host(h) => h.downcast_ref::<T>().cloned(),
        _ => None,
    }
}

pub fn this_brand<T: Brand>(vm: &mut Vm, this: &Value) -> JsResult<T> {
    match brand_of::<T>(this) {
        Some(d) => Ok(d),
        None => vm.type_error(&format!("Temporal.{} method called on incompatible receiver", T::NAME)),
    }
}

pub fn default_proto<T: Brand>(vm: &Vm) -> Obj {
    vm.intr.protos.get(T::PROTO).cloned().unwrap_or_else(|| vm.intr.object_proto.clone())
}

pub fn create<T: Brand>(vm: &mut Vm, data: T) -> Value {
    let proto = default_proto::<T>(vm);
    Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(data))))
}

pub fn create_from_new_target<T: Brand>(vm: &mut Vm, data: T, nt: &Obj) -> JsResult<Value> {
    let default = default_proto::<T>(vm);
    let proto = vm.proto_from_constructor(nt, &default)?;
    Ok(Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(data)))))
}

pub fn method<T: Brand>(
    vm: &mut Vm,
    proto: &Obj,
    name: &str,
    len: u32,
    f: impl Fn(&mut Vm, T, &[Value]) -> JsResult<Value> + 'static,
) {
    vm.def_fn(proto, name, len, move |vm, this, args, _| {
        let data = this_brand::<T>(vm, this)?;
        f(vm, data, args)
    });
}

pub fn getter<T: Brand>(vm: &mut Vm, proto: &Obj, name: &str, f: impl Fn(&mut Vm, T) -> JsResult<Value> + 'static) {
    def_getter(vm, proto, PropKey::name(name), name, move |vm, this| {
        let data = this_brand::<T>(vm, this)?;
        f(vm, data)
    });
}

pub fn num_getter<T: Brand>(vm: &mut Vm, proto: &Obj, name: &str, f: impl Fn(T) -> f64 + 'static) {
    getter::<T>(vm, proto, name, move |_, d| Ok(Value::Num(f(d))));
}

pub fn define_class<T: Brand>(
    vm: &mut Vm,
    ns: &Obj,
    length: u32,
    ctor: impl Fn(&mut Vm, &[Value], &Obj) -> JsResult<Value> + 'static,
) -> (Obj, Obj) {
    let proto = vm.new_object();
    let ctor_fn = vm.native_ctor(T::NAME, length, move |vm, _, args, nt| match nt {
        Some(nt) => ctor(vm, args, nt),
        None => vm.type_error(&format!("Constructor Temporal.{} requires 'new'", T::NAME)),
    });
    ctor_fn.set_raw("prototype", Value::Obj(proto.clone()), 0);
    proto.set_raw("constructor", Value::Obj(ctor_fn.clone()), HIDDEN);
    vm.intr.ctors.insert(T::CTOR, ctor_fn.clone());
    vm.intr.protos.insert(T::PROTO, proto.clone());
    ns.set_raw(T::NAME, Value::Obj(ctor_fn.clone()), HIDDEN);
    def_tag(vm, &proto, &format!("Temporal.{}", T::NAME));
    (ctor_fn, proto)
}

pub fn def_value_of<T: Brand>(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "valueOf", 0, |vm, _, _, _| {
        vm.type_error(&format!("Temporal.{}.prototype.valueOf cannot be used; use compare or toString", T::NAME))
    });
}
