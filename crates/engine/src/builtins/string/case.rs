use crate::value::View;
use super::this_str;
use crate::native::arg;
use crate::object::Obj;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use unicode_normalization::UnicodeNormalization;

fn map_runs(units: &[u16], f: impl Fn(&str) -> String) -> JsStr {
    let mut out: Vec<u16> = Vec::with_capacity(units.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut Vec<u16>| {
        if !run.is_empty() {
            out.extend(f(run).encode_utf16());
            run.clear();
        }
    };
    for decoded in char::decode_utf16(units.iter().copied()) {
        match decoded {
            Ok(c) => run.push(c),
            Err(e) => {
                flush(&mut run, &mut out);
                out.push(e.unpaired_surrogate());
            }
        }
    }
    flush(&mut run, &mut out);
    JsStr::new(out)
}

fn upper(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    Ok(Value::Str(map_runs(&s.units(), |t| t.to_uppercase())))
}

fn lower(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    Ok(Value::Str(map_runs(&s.units(), |t| t.to_lowercase())))
}

fn normalize(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let form = match arg(args, 0).view() {
        View::Undefined => "NFC".to_string(),
        v => vm.to_string(&v.to_value())?.to_rust(),
    };
    let apply: fn(&str) -> String = match form.as_str() {
        "NFC" => |t| t.nfc().collect(),
        "NFD" => |t| t.nfd().collect(),
        "NFKC" => |t| t.nfkc().collect(),
        "NFKD" => |t| t.nfkd().collect(),
        _ => return vm.range_error("The normalization form should be one of NFC, NFD, NFKC, NFKD."),
    };
    Ok(Value::Str(map_runs(&s.units(), apply)))
}

fn locale_compare(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let a = this_str(vm, this)?;
    let b = vm.to_string(&arg(args, 0))?;
    let rest = [arg(args, 1), arg(args, 2)];
    Ok(Value::Num(crate::features::locale_fns::locale_compare(vm, &a, &b, &rest)?))
}

fn is_well_formed(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    Ok(Value::Bool(char::decode_utf16(s.units().iter().copied()).all(|r| r.is_ok())))
}

fn to_well_formed(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let mut out = Vec::with_capacity(s.len());
    for r in char::decode_utf16(s.units().iter().copied()) {
        let c = r.unwrap_or('\u{FFFD}');
        let mut buf = [0u16; 2];
        out.extend_from_slice(c.encode_utf16(&mut buf));
    }
    Ok(Value::Str(JsStr::new(out)))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    gate!("String_prototype__toUpperCase", vm, proto, vm.def_fn(proto, "toUpperCase", 0, |vm, this, _, _| upper(vm, this)));
    gate!("String_prototype__toLowerCase", vm, proto, vm.def_fn(proto, "toLowerCase", 0, |vm, this, _, _| lower(vm, this)));
    gate!("String_prototype__toLocaleUpperCase", vm, proto, vm.def_fn(proto, "toLocaleUpperCase", 0, |vm, this, args, _| {
        let s = this_str(vm, this)?;
        Ok(Value::Str(crate::features::locale_fns::to_locale_case(vm, &s, &arg(args, 0), true)?))
    }));
    gate!("String_prototype__toLocaleLowerCase", vm, proto, vm.def_fn(proto, "toLocaleLowerCase", 0, |vm, this, args, _| {
        let s = this_str(vm, this)?;
        Ok(Value::Str(crate::features::locale_fns::to_locale_case(vm, &s, &arg(args, 0), false)?))
    }));
    gate!("String_prototype__normalize", vm, proto, vm.def_fn(proto, "normalize", 0, |vm, this, args, _| normalize(vm, this, args)));
    gate!("String_prototype__localeCompare", vm, proto, vm.def_fn(proto, "localeCompare", 1, |vm, this, args, _| locale_compare(vm, this, args)));
    gate!("String_prototype__isWellFormed", vm, proto, vm.def_fn(proto, "isWellFormed", 0, |vm, this, _, _| is_well_formed(vm, this)));
    gate!("String_prototype__toWellFormed", vm, proto, vm.def_fn(proto, "toWellFormed", 0, |vm, this, _, _| to_well_formed(vm, this)));
}
