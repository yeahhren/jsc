use crate::value::View;
use super::{pristine_flags, regexp_flags, regexp_parts};
use crate::object::Obj;
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub(crate) fn escape_source(source: &str) -> String {
    if source.is_empty() {
        return "(?:)".to_string();
    }
    let mut out = String::with_capacity(source.len());
    let mut in_class = false;
    let mut escaped = false;
    for c in source.chars() {
        if escaped {
            escaped = false;
            match c {
                '\n' => out.push('n'),
                '\r' => out.push('r'),
                '\u{2028}' => out.push_str("u2028"),
                '\u{2029}' => out.push_str("u2029"),
                other => out.push(other),
            }
            continue;
        }
        match c {
            '\\' => {
                escaped = true;
                out.push(c);
            }
            '[' => {
                in_class = true;
                out.push(c);
            }
            ']' => {
                in_class = false;
                out.push(c);
            }
            '/' if !in_class => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            other => out.push(other),
        }
    }
    out
}

fn flag_getter(vm: &mut Vm, this: &Value, name: &str, pick: fn(&crate::regexp::Flags) -> bool) -> JsResult<Value> {
    let View::Obj(o) = this.view() else {
        return vm.type_error(&format!("RegExp.prototype.{name} getter called on non-object"));
    };
    match regexp_flags(o) {
        Some(f) => Ok(Value::Bool(pick(&f))),
        None => {
            let is_proto = vm.intr.protos.get("RegExp.prototype").is_some_and(|p| p.ptr_eq(o));
            if is_proto {
                Ok(Value::Undefined)
            } else {
                vm.type_error(&format!("RegExp.prototype.{name} getter called on incompatible receiver"))
            }
        }
    }
}

fn define_getter(vm: &mut Vm, target: &Obj, name: &str, f: impl Fn(&mut Vm, &Value) -> JsResult<Value> + 'static) {
    let getter = vm.native_fn(&format!("get {name}"), 0, move |vm, this, _, _| f(vm, this));
    target.borrow_mut().props.insert(PropKey::name(name), Prop::accessor(Some(getter), None, CONFIGURABLE));
}

pub fn init(vm: &mut Vm, ctor: &Obj, proto: &Obj) {
    let flags: [(&'static str, fn(&crate::regexp::Flags) -> bool); 8] = [
        ("hasIndices", |f| f.has_indices),
        ("global", |f| f.global),
        ("ignoreCase", |f| f.ignore_case),
        ("multiline", |f| f.multiline),
        ("dotAll", |f| f.dot_all),
        ("unicode", |f| f.unicode),
        ("unicodeSets", |f| f.unicode_sets),
        ("sticky", |f| f.sticky),
    ];
    for (name, pick) in flags {
        define_getter(vm, proto, name, move |vm, this| flag_getter(vm, this, name, pick));
    }
    define_getter(vm, proto, "flags", |vm, this| {
        let View::Obj(o) = this.view() else {
            return vm.type_error("RegExp.prototype.flags getter called on non-object");
        };
        if let Some(f) = pristine_flags(vm, o) {
            return Ok(Value::Str(super::flag_string(&f)));
        }
        let mut out = String::new();
        for (name, c) in [
            ("hasIndices", 'd'),
            ("global", 'g'),
            ("ignoreCase", 'i'),
            ("multiline", 'm'),
            ("dotAll", 's'),
            ("unicode", 'u'),
            ("unicodeSets", 'v'),
            ("sticky", 'y'),
        ] {
            if vm.get_str(o, name)?.to_boolean() {
                out.push(c);
            }
        }
        Ok(Value::str(&out))
    });
    define_getter(vm, proto, "source", |vm, this| {
        let View::Obj(o) = this.view() else {
            return vm.type_error("RegExp.prototype.source getter called on non-object");
        };
        match regexp_parts(o) {
            Some(c) => Ok(Value::str(&escape_source(&String::from_utf16_lossy(&c.source.units())))),
            None if vm.intr.protos.get("RegExp.prototype").is_some_and(|p| p.ptr_eq(o)) => Ok(Value::str("(?:)")),
            None => vm.type_error("RegExp.prototype.source getter called on incompatible receiver"),
        }
    });
    let species = vm.native_fn("get [Symbol.species]", 0, |_, this, _, _| Ok(this.clone()));
    let key = PropKey::Sym(vm.sym.species.clone());
    ctor.borrow_mut().props.insert(key, Prop::accessor(Some(species), None, CONFIGURABLE));
}
