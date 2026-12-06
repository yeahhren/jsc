use super::LocaleData;
use crate::builtins::arraybuffer::def_getter;
use crate::builtins::intl::host::this_slot;
use crate::builtins::intl::tag::keyword;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::Value;
use crate::vm::Vm;
use icu_locale::Locale;
use std::rc::Rc;

fn getter(vm: &mut Vm, proto: &Obj, name: &'static str, f: impl Fn(&Locale) -> Value + 'static) {
    def_getter(vm, proto, PropKey::name(name), name, move |vm, this| {
        let data: Rc<LocaleData> = this_slot(vm, this, &format!("Intl.Locale.prototype.{name}"))?;
        Ok(f(&data.0))
    });
}

fn optional(s: Option<String>) -> Value {
    s.map_or(Value::Undefined, |s| Value::str(&s))
}

fn keyword_getter(vm: &mut Vm, proto: &Obj, name: &'static str, key: &'static str) {
    getter(vm, proto, name, move |l| optional(keyword(l, key)));
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    getter(vm, proto, "baseName", |l| Value::str(&l.id.to_string()));
    getter(vm, proto, "language", |l| Value::str(l.id.language.as_str()));
    getter(vm, proto, "script", |l| optional(l.id.script.map(|s| s.to_string())));
    getter(vm, proto, "region", |l| optional(l.id.region.map(|s| s.to_string())));
    getter(vm, proto, "variants", |l| {
        if l.id.variants.is_empty() {
            Value::Undefined
        } else {
            let parts: Vec<&str> = l.id.variants.iter().map(|v| v.as_str()).collect();
            Value::str(&parts.join("-"))
        }
    });
    keyword_getter(vm, proto, "calendar", "ca");
    keyword_getter(vm, proto, "collation", "co");
    keyword_getter(vm, proto, "hourCycle", "hc");
    keyword_getter(vm, proto, "caseFirst", "kf");
    keyword_getter(vm, proto, "numberingSystem", "nu");
    keyword_getter(vm, proto, "firstDayOfWeek", "fw");
    getter(vm, proto, "numeric", |l| Value::Bool(matches!(keyword(l, "kn"), Some(v) if v.is_empty() || v == "true")));
}
