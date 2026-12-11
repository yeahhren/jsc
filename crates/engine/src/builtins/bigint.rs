use crate::value::View;
use super::link_constructor;
use crate::bigint;
use crate::convert::Hint;
use crate::native::arg;
use crate::object::Class;
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use num_bigint::BigInt;

pub fn to_bigint(vm: &mut Vm, v: &Value) -> JsResult<bigint::BigRef> {
    let prim = vm.to_primitive(v, Hint::Number)?;
    match (&prim).view() {
        View::BigInt(_) => Ok(prim.as_big_ref().expect("bigint")),
        View::Bool(b) => Ok(bigint::BigRef::new(BigInt::from(*b as u8))),
        View::Str(s) => match bigint::string_to_bigint(&s.units()) {
            Some(b) => Ok(bigint::BigRef::new(b)),
            None => vm.syntax_error(&format!("Cannot convert {} to a BigInt", s.to_rust())),
        },
        View::Num(_) => vm.type_error("Cannot convert a Number to a BigInt"),
        View::Sym(_) => vm.type_error("Cannot convert a Symbol to a BigInt"),
        _ => vm.type_error("Cannot convert value to a BigInt"),
    }
}

fn this_bigint(vm: &mut Vm, this: &Value) -> JsResult<bigint::BigRef> {
    match this.view() {
        View::BigInt(_) => return Ok(this.as_big_ref().expect("bigint")),
        View::Obj(o) => {
            if let Class::BigInt(b) = &o.borrow().class {
                return Ok(*b);
            }
        }
        _ => {}
    }
    vm.type_error("BigInt.prototype method called on incompatible receiver")
}

fn to_index(vm: &mut Vm, v: &Value) -> JsResult<u64> {
    let n = vm.to_integer_or_infinity(v)?;
    if !(0.0..=9007199254740991.0).contains(&n) {
        return vm.range_error("Invalid value: not (convertible to) a safe integer");
    }
    Ok(n as u64)
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("BigInt", 1, |vm, _, args, nt| {
        if nt.is_some() {
            return vm.type_error("BigInt is not a constructor");
        }
        let prim = vm.to_primitive(&arg(args, 0), Hint::Number)?;
        if let View::Num(n) = prim.view() {
            return match bigint::from_f64(n) {
                Some(b) => Ok(Value::BigInt(crate::bigint::BigRef::new(b))),
                None => vm.range_error("The number cannot be converted to a BigInt because it is not an integer"),
            };
        }
        Ok(Value::BigInt(to_bigint(vm, &prim)?))
    });
    link_constructor(vm, "BigInt", "BigInt.prototype", &ctor, &proto);
    gate!("BigInt__asIntN", vm, ctor, vm.def_fn(&ctor, "asIntN", 2, |vm, _, args, _| {
        let bits = to_index(vm, &arg(args, 0))?;
        let b = to_bigint(vm, &arg(args, 1))?;
        if bits > bigint::MAX_BITS && b.bits() >= bits {
            return vm.range_error("Maximum BigInt size exceeded");
        }
        Ok(Value::BigInt(crate::bigint::BigRef::new(bigint::as_int_n(bits, &b))))
    }));
    gate!("BigInt__asUintN", vm, ctor, vm.def_fn(&ctor, "asUintN", 2, |vm, _, args, _| {
        let bits = to_index(vm, &arg(args, 0))?;
        let b = to_bigint(vm, &arg(args, 1))?;
        if bits > bigint::MAX_BITS && num_traits::Signed::is_negative(&*b) {
            return vm.range_error("Maximum BigInt size exceeded");
        }
        Ok(Value::BigInt(crate::bigint::BigRef::new(bigint::as_uint_n(bits, &b))))
    }));
    gate!("BigInt_prototype__toString", vm, proto, vm.def_fn(&proto, "toString", 0, |vm, this, args, _| {
        let b = this_bigint(vm, this)?;
        let radix = match arg(args, 0).view() {
            View::Undefined => 10.0,
            r => vm.to_integer_or_infinity(&r.to_value())?,
        };
        if !(2.0..=36.0).contains(&radix) {
            return vm.range_error("toString() radix must be between 2 and 36");
        }
        Ok(Value::str(&bigint::to_string_radix(&b, radix as u32)))
    }));
    gate!("BigInt_prototype__toLocaleString", vm, proto, vm.def_fn(&proto, "toLocaleString", 0, |vm, this, args, _| {
        let b = this_bigint(vm, this)?;
        crate::features::locale_fns::bigint_to_locale_string(vm, &b.to_string(), args)
    }));
    gate!("BigInt_prototype__valueOf", vm, proto, vm.def_fn(&proto, "valueOf", 0, |vm, this, _, _| Ok(Value::BigInt(this_bigint(vm, this)?))));
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(tag, Prop::data(Value::str("BigInt"), CONFIGURABLE));
}
