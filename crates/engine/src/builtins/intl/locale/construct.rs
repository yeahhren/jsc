use crate::value::View;
use super::update::apply_language_options;
use super::LocaleData;
use crate::builtins::intl::host::{new_instance, proto_for, slot};
use crate::builtins::intl::options::{is_type_sequence, Opts};
use crate::builtins::intl::tag::{parse_canonical, set_keyword};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::Locale;

fn type_option(vm: &mut Vm, opts: &Opts, name: &str) -> JsResult<Option<String>> {
    let Some(s) = opts.string(vm, name, &[])? else {
        return Ok(None);
    };
    if !is_type_sequence(&s) {
        return vm.range_error(&format!("invalid {name} value"));
    }
    Ok(Some(s))
}

fn weekday_option(vm: &mut Vm, opts: &Opts) -> JsResult<Option<String>> {
    let v = opts.raw(vm, "firstDayOfWeek")?;
    if v.is_undefined() {
        return Ok(None);
    }
    let s = vm.to_string(&v)?.to_rust();
    let mapped = match s.as_str() {
        "0" | "7" => "sun",
        "1" => "mon",
        "2" => "tue",
        "3" => "wed",
        "4" => "thu",
        "5" => "fri",
        "6" => "sat",
        other => other,
    };
    if !is_type_sequence(mapped) {
        return vm.range_error("invalid firstDayOfWeek value");
    }
    Ok(Some(mapped.to_ascii_lowercase()))
}

fn apply_keyword_options(vm: &mut Vm, locale: &mut Locale, opts: &Opts) -> JsResult<()> {
    let mut pending: Vec<(&str, String)> = Vec::new();
    if let Some(v) = type_option(vm, opts, "calendar")? {
        pending.push(("ca", v));
    }
    if let Some(v) = type_option(vm, opts, "collation")? {
        pending.push(("co", v));
    }
    if let Some(v) = weekday_option(vm, opts)? {
        pending.push(("fw", v));
    }
    if let Some(v) = opts.string(vm, "hourCycle", &["h11", "h12", "h23", "h24"])? {
        pending.push(("hc", v));
    }
    if let Some(v) = opts.string(vm, "caseFirst", &["upper", "lower", "false"])? {
        pending.push(("kf", v));
    }
    if let Some(v) = opts.boolean(vm, "numeric")? {
        pending.push(("kn", v.to_string()));
    }
    if let Some(v) = type_option(vm, opts, "numberingSystem")? {
        pending.push(("nu", v));
    }
    for (key, value) in pending {
        set_keyword(locale, key, &value);
    }
    Ok(())
}

pub fn construct(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Constructor Intl.Locale requires 'new'");
    };
    let proto = proto_for(vm, "Intl.Locale.prototype", Some(nt))?;
    let tag = arg(args, 0);
    if !matches!(tag.view(), View::Str(_) | View::Obj(_)) {
        return vm.type_error("First argument to Intl.Locale constructor can't be empty or missing");
    }
    let mut locale = match slot::<LocaleData>(&tag) {
        Some(l) => l.0.clone(),
        None => {
            let text = vm.to_string(&tag)?.to_rust();
            match parse_canonical(&text) {
                Some(l) => l,
                None => return vm.range_error(&format!("Incorrect locale information provided: {text}")),
            }
        }
    };
    let opts = Opts::coerce(vm, &arg(args, 1))?;
    apply_language_options(vm, &mut locale, &opts)?;
    apply_keyword_options(vm, &mut locale, &opts)?;
    let locale = parse_canonical(&locale.to_string()).unwrap_or(locale);
    Ok(Value::Obj(new_instance(proto, LocaleData(locale))))
}
