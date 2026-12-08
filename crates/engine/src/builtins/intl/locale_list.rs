use crate::value::View;
use super::host::slot;
use super::locale::LocaleData;
use super::tag::parse_canonical;
use crate::builtins::array::length_of;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::Locale;

fn element_locale(vm: &mut Vm, v: &Value) -> JsResult<Locale> {
    if let Some(l) = slot::<LocaleData>(v) {
        return Ok(l.0.clone());
    }
    let text = vm.to_string(v)?.to_rust();
    match parse_canonical(&text) {
        Some(l) => Ok(l),
        None => vm.range_error(&format!("Incorrect locale information provided: {text}")),
    }
}

pub fn canonicalize_locale_list(vm: &mut Vm, locales: &Value) -> JsResult<Vec<Locale>> {
    let mut seen: Vec<Locale> = Vec::new();
    if locales.is_undefined() {
        return Ok(seen);
    }
    if matches!(locales.view(), View::Str(_)) || slot::<LocaleData>(locales).is_some() {
        seen.push(element_locale(vm, locales)?);
        return Ok(seen);
    }
    let o = vm.to_object(locales)?;
    let len = length_of(vm, &o)?;
    let mut k = 0.0;
    while k < len {
        let key = crate::builtins::array::index_key(k);
        if vm.has_property(&o, &key)? {
            let v = vm.get(&o, &key)?;
            if !matches!(v.view(), View::Str(_) | View::Obj(_)) {
                return vm.type_error("Locale must be a string or object");
            }
            let l = element_locale(vm, &v)?;
            if !seen.contains(&l) {
                seen.push(l);
            }
        }
        k += 1.0;
    }
    Ok(seen)
}

pub fn locale_strings(list: &[Locale]) -> Vec<Value> {
    list.iter().map(|l| Value::str(&l.to_string())).collect()
}
