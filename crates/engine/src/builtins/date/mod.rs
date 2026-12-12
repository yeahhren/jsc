mod format;
mod getset;
mod parse;
mod time;

use crate::value::View;
use crate::features::locale_fns as hooks;
use crate::features::DateStyle;
use super::link_constructor;
use crate::convert::Hint;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
pub(crate) use time::{fields, local_time};
use time::{make_date, make_day, make_time, now, time_clip, utc_from_local};

pub fn inspect_text(t: f64) -> String {
    if t.is_nan() {
        "Invalid Date".into()
    } else {
        format::iso(t)
    }
}

pub fn this_time(vm: &mut Vm, this: &Value) -> JsResult<(Obj, f64)> {
    if let View::Obj(o) = this.view() {
        if let Class::Date(t) = &o.borrow().class {
            return Ok((o.clone(), *t));
        }
    }
    vm.type_error("this is not a Date object.")
}

fn from_components(vm: &mut Vm, args: &[Value]) -> JsResult<f64> {
    let mut nums = [f64::NAN, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    for (slot, v) in nums.iter_mut().zip(args.iter()) {
        *slot = vm.to_number(v)?;
    }
    let mut year = nums[0];
    if !year.is_nan() {
        let yi = year.trunc();
        if (0.0..=99.0).contains(&yi) {
            year = 1900.0 + yi;
        }
    }
    Ok(make_date(make_day(year, nums[1], nums[2]), make_time(nums[3], nums[4], nums[5], nums[6])))
}

fn construct(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return Ok(Value::str(&format::to_string(now())));
    };
    let tv = match args {
        [] => now(),
        [one] => {
            let existing = match one.view() {
                View::Obj(o) => match &o.borrow().class {
                    Class::Date(t) => Some(*t),
                    _ => None,
                },
                _ => None,
            };
            match existing {
                Some(t) => t,
                None => match vm.to_primitive(one, Hint::Default)?.view() {
                    View::Str(s) => parse::parse(&s.to_rust()),
                    other => time_clip(vm.to_number(&other.to_value())?),
                },
            }
        }
        many => time_clip(utc_from_local(from_components(vm, many)?)),
    };
    let default = vm.intr.protos.get("Date.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = vm.proto_from_constructor(nt, &default)?;
    Ok(Value::Obj(Obj::new(Some(proto), Class::Date(tv))))
}

fn text_method(vm: &mut Vm, proto: &Obj, name: &str, f: fn(f64) -> String) {
    vm.def_fn(proto, name, 0, move |vm, this, _, _| {
        let (_, t) = this_time(vm, this)?;
        if t.is_nan() {
            return Ok(Value::str("Invalid Date"));
        }
        Ok(Value::str(&f(t)))
    });
}

fn locale_method(vm: &mut Vm, proto: &Obj, name: &str, style: DateStyle) {
    vm.def_fn(proto, name, 0, move |vm, this, args, _| {
        let (_, t) = this_time(vm, this)?;
        if t.is_nan() {
            return Ok(Value::str("Invalid Date"));
        }
        hooks::date_to_locale_string(vm, t, args, style)
    });
}

fn init_statics(vm: &mut Vm, ctor: &Obj) {
    gate!("Date__now", vm, ctor, vm.def_fn(ctor, "now", 0, |_, _, _, _| Ok(Value::Num(now()))));
    gate!("Date__parse", vm, ctor, vm.def_fn(ctor, "parse", 1, |vm, _, args, _| {
        let s = vm.to_string(&arg(args, 0))?;
        Ok(Value::Num(parse::parse(&s.to_rust())))
    }));
    gate!("Date__UTC", vm, ctor, vm.def_fn(ctor, "UTC", 7, |vm, _, args, _| {
        let t = from_components(vm, args)?;
        Ok(Value::Num(time_clip(t)))
    }));
}

fn init_formatting(vm: &mut Vm, proto: &Obj) {
    text_method(vm, proto, "toString", format::to_string);
    text_method(vm, proto, "toDateString", format::to_date_string);
    text_method(vm, proto, "toTimeString", |t| format::time_part(t));
    locale_method(vm, proto, "toLocaleString", DateStyle::DateTime);
    locale_method(vm, proto, "toLocaleDateString", DateStyle::Date);
    locale_method(vm, proto, "toLocaleTimeString", DateStyle::Time);
    text_method(vm, proto, "toUTCString", format::to_utc_string);
    let utc = vm.get_str(proto, "toUTCString").unwrap_or(Value::Undefined);
    proto.set_raw("toGMTString", utc, crate::property::HIDDEN);
    gate!("Date_prototype__toISOString", vm, proto, vm.def_fn(proto, "toISOString", 0, |vm, this, _, _| {
        let (_, t) = this_time(vm, this)?;
        if t.is_nan() {
            return vm.range_error("Invalid time value");
        }
        Ok(Value::str(&format::iso(t)))
    }));
    gate!("Date_prototype__toJSON", vm, proto, vm.def_fn(proto, "toJSON", 1, |vm, this, _, _| {
        let o = vm.to_object(this)?;
        let tv = vm.to_primitive(&Value::Obj(o.clone()), Hint::Number)?;
        if matches!(tv.view(), View::Num(n) if !n.is_finite()) {
            return Ok(Value::Null);
        }
        vm.invoke(&Value::Obj(o), "toISOString", &[])
    }));
    let to_prim = vm.native_fn("[Symbol.toPrimitive]", 1, |vm, this, args, _| {
        let View::Obj(o) = this.view() else {
            return vm.type_error("Date.prototype[Symbol.toPrimitive] called on non-object");
        };
        let order = match arg(args, 0).view() {
            View::Str(s) if matches!(s.to_rust().as_str(), "string" | "default") => ["toString", "valueOf"],
            View::Str(s) if s.to_rust() == "number" => ["valueOf", "toString"],
            _ => return vm.type_error("Invalid hint"),
        };
        for name in order {
            let f = vm.get_str(o, name)?;
            if f.is_callable() {
                let r = vm.call(&f, this, &[])?;
                if !r.is_object() {
                    return Ok(r);
                }
            }
        }
        vm.type_error("Cannot convert object to primitive value")
    });
    let key = PropKey::Sym(vm.sym.to_primitive.clone());
    proto.borrow_mut().props.insert(key, Prop::data(Value::Obj(to_prim), CONFIGURABLE));
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("Date", 7, |vm, _, args, nt| construct(vm, args, nt));
    link_constructor(vm, "Date", "Date.prototype", &ctor, &proto);
    init_statics(vm, &ctor);
    init_formatting(vm, &proto);
    getset::init(vm, &proto);
}
