use crate::value::View;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::regexp::UNSET;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

#[derive(Default)]
pub enum LegacyRegExp {
    #[default]
    Initial,
    Matched { input: JsStr, caps: Vec<usize> },
    Invalid,
}

pub fn record(vm: &mut Vm, o: &Obj, input: &JsStr, caps: &[usize]) {
    let enabled = matches!(&o.borrow().class, Class::RegExp(d) if d.legacy && d.realm == vm.realm);
    if enabled {
        record_enabled(vm, input, caps);
    } else {
        vm.intr.legacy_regexp = LegacyRegExp::Invalid;
    }
}

pub fn record_enabled(vm: &mut Vm, input: &JsStr, caps: &[usize]) {
    if let LegacyRegExp::Matched { input: i, caps: c } = &mut vm.intr.legacy_regexp {
        if !i.ptr_eq(input) {
            *i = input.clone();
        }
        c.clear();
        c.extend_from_slice(caps);
        return;
    }
    vm.intr.legacy_regexp = LegacyRegExp::Matched { input: input.clone(), caps: caps.to_vec() };
}

#[derive(Clone, Copy)]
enum Field {
    Input,
    LastMatch,
    LastParen,
    LeftContext,
    RightContext,
    Paren(usize),
}

fn capture(input: &JsStr, caps: &[usize], group: usize) -> JsStr {
    match (caps.get(2 * group), caps.get(2 * group + 1)) {
        (Some(&s), Some(&e)) if s != UNSET && e != UNSET => input.slice(s, e),
        _ => JsStr::empty(),
    }
}

fn read(vm: &mut Vm, this: &Value, field: Field) -> JsResult<Value> {
    let is_constructor = match (this.view(), vm.intr.ctors.get("RegExp")) {
        (View::Obj(o), Some(c)) => o.ptr_eq(c),
        _ => false,
    };
    if !is_constructor {
        return vm.type_error("RegExp legacy static property accessed on an invalid receiver");
    }
    let (input, caps) = match &vm.intr.legacy_regexp {
        LegacyRegExp::Initial => return Ok(Value::Str(JsStr::empty())),
        LegacyRegExp::Invalid => return vm.type_error("RegExp legacy static properties are not available"),
        LegacyRegExp::Matched { input, caps } => (input.clone(), caps.clone()),
    };
    let groups = caps.len() / 2;
    let text = match field {
        Field::Input => input,
        Field::LastMatch => capture(&input, &caps, 0),
        Field::LastParen => {
            if groups <= 1 {
                JsStr::empty()
            } else {
                capture(&input, &caps, groups - 1)
            }
        }
        Field::LeftContext => input.slice(0, caps[0]),
        Field::RightContext => input.slice(caps[1], input.len()),
        Field::Paren(n) => {
            if n < groups {
                capture(&input, &caps, n)
            } else {
                JsStr::empty()
            }
        }
    };
    Ok(Value::Str(text))
}

fn define(vm: &mut Vm, ctor: &Obj, names: &[&str], field: Field, settable: bool) {
    for name in names {
        let getter = vm.native_fn(&format!("get {name}"), 0, move |vm, this, _, _| read(vm, this, field));
        let setter = settable.then(|| {
            vm.native_fn(&format!("set {name}"), 1, |vm, this, args, _| {
                let is_constructor = match (this.view(), vm.intr.ctors.get("RegExp")) {
                    (View::Obj(o), Some(c)) => o.ptr_eq(c),
                    _ => false,
                };
                if !is_constructor {
                    return vm.type_error("RegExp legacy static property set on an invalid receiver");
                }
                let value = vm.to_string(&args.first().cloned().unwrap_or(Value::Undefined))?;
                let caps = match &vm.intr.legacy_regexp {
                    LegacyRegExp::Matched { caps, .. } => caps.clone(),
                    _ => vec![0, 0],
                };
                vm.intr.legacy_regexp = LegacyRegExp::Matched { input: value, caps };
                Ok(Value::Undefined)
            })
        });
        ctor.borrow_mut().props.insert(PropKey::name(name), Prop::accessor(Some(getter), setter, CONFIGURABLE));
    }
}

pub fn init(vm: &mut Vm, ctor: &Obj) {
    define(vm, ctor, &["input", "$_"], Field::Input, true);
    define(vm, ctor, &["lastMatch", "$&"], Field::LastMatch, false);
    define(vm, ctor, &["lastParen", "$+"], Field::LastParen, false);
    define(vm, ctor, &["leftContext", "$`"], Field::LeftContext, false);
    define(vm, ctor, &["rightContext", "$'"], Field::RightContext, false);
    for n in 1..=9 {
        define(vm, ctor, &[&format!("${n}")], Field::Paren(n), false);
    }
}
