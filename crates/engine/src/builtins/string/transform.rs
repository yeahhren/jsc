use crate::value::View;
use super::this_str;
use crate::convert::is_js_whitespace;
use crate::native::arg;
use crate::object::Obj;
use crate::property::PropKey;
use crate::string::{JsStr, Repr, StrBuf};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn is_regexp(vm: &mut Vm, v: &Value) -> JsResult<bool> {
    let View::Obj(o) = v.view() else {
        return Ok(false);
    };
    let matcher = vm.get(o, &PropKey::Sym(vm.sym.match_.clone()))?;
    if !matcher.is_undefined() {
        return Ok(matcher.to_boolean());
    }
    Ok(o.is_regexp())
}

pub fn find(hay: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    Repr::W(hay).find(Repr::W(needle), from)
}

fn clamp_index(vm: &mut Vm, v: &Value, len: usize, default: usize) -> JsResult<usize> {
    if v.is_undefined() {
        return Ok(default);
    }
    let n = vm.to_integer_or_infinity(v)?;
    Ok(n.clamp(0.0, len as f64) as usize)
}

fn relative(vm: &mut Vm, v: &Value, len: usize, default: usize) -> JsResult<usize> {
    if v.is_undefined() {
        return Ok(default);
    }
    let n = vm.to_integer_or_infinity(v)?;
    let len = len as f64;
    Ok(if n < 0.0 { (len + n).max(0.0) } else { n.min(len) } as usize)
}

fn char_at(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let p = vm.to_integer_or_infinity(&arg(args, 0))?;
    if p < 0.0 || p >= s.len() as f64 {
        return Ok(Value::str(""));
    }
    Ok(Value::Str(s.slice(p as usize, p as usize + 1)))
}

fn char_code_at(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let p = vm.to_integer_or_infinity(&arg(args, 0))?;
    if p < 0.0 || p >= s.len() as f64 {
        return Ok(Value::Num(f64::NAN));
    }
    Ok(Value::Num(s.at(p as usize) as f64))
}

fn code_point_at_method(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let p = vm.to_integer_or_infinity(&arg(args, 0))?;
    if p < 0.0 || p >= s.len() as f64 {
        return Ok(Value::Undefined);
    }
    Ok(Value::Num(super::code_point_at_repr(s.repr(), p as usize).0 as f64))
}

fn at(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let rel = vm.to_integer_or_infinity(&arg(args, 0))?;
    let k = if rel >= 0.0 { rel } else { s.len() as f64 + rel };
    if k < 0.0 || k >= s.len() as f64 {
        return Ok(Value::Undefined);
    }
    Ok(Value::Str(s.slice(k as usize, k as usize + 1)))
}

fn slice(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let from = relative(vm, &arg(args, 0), s.len(), 0)?;
    let to = relative(vm, &arg(args, 1), s.len(), s.len())?;
    Ok(Value::Str(if from >= to { JsStr::empty() } else { s.slice(from, to) }))
}

fn substring(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let a = clamp_index(vm, &arg(args, 0), s.len(), 0)?;
    let b = clamp_index(vm, &arg(args, 1), s.len(), s.len())?;
    Ok(Value::Str(s.slice(a.min(b), a.max(b))))
}

fn substr(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let start = relative(vm, &arg(args, 0), s.len(), 0)?;
    let len = match arg(args, 1).view() {
        View::Undefined => s.len() - start,
        v => vm.to_integer_or_infinity(&v.to_value())?.clamp(0.0, (s.len() - start) as f64) as usize,
    };
    Ok(Value::Str(s.slice(start, start + len)))
}

fn trim(vm: &mut Vm, this: &Value, start: bool, end: bool) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let r = s.repr();
    let mut a = 0;
    let mut b = r.len();
    if start {
        while a < b && is_js_whitespace(r.at(a)) {
            a += 1;
        }
    }
    if end {
        while b > a && is_js_whitespace(r.at(b - 1)) {
            b -= 1;
        }
    }
    Ok(Value::Str(if a == 0 && b == r.len() { s.clone() } else { s.slice(a, b) }))
}

fn pad(vm: &mut Vm, this: &Value, args: &[Value], at_start: bool) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let max = vm.to_length(&arg(args, 0))?;
    if max <= s.len() as f64 {
        return Ok(Value::Str(s));
    }
    let filler = match arg(args, 1).view() {
        View::Undefined => JsStr::from(" "),
        v => vm.to_string(&v.to_value())?,
    };
    if filler.is_empty() {
        return Ok(Value::Str(s));
    }
    if max > 536870888.0 {
        return vm.range_error("Invalid string length");
    }
    let fill_len = max as usize - s.len();
    let f = filler.repr();
    let mut out = StrBuf::with_capacity(max as usize);
    if !at_start {
        out.push_repr(s.repr());
    }
    let mut left = fill_len;
    while left > 0 {
        let k = left.min(f.len());
        out.push_repr(f.sub(0, k));
        left -= k;
    }
    if at_start {
        out.push_repr(s.repr());
    }
    Ok(Value::Str(out.finish()))
}

fn repeat(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let n = vm.to_integer_or_infinity(&arg(args, 0))?;
    if n < 0.0 || n.is_infinite() {
        return vm.range_error("Invalid count value");
    }
    if n == 0.0 || s.is_empty() {
        return Ok(Value::str(""));
    }
    if n * s.len() as f64 > 536870888.0 {
        return vm.range_error("Invalid string length");
    }
    Ok(Value::Str(s.repeat(n as usize)))
}

fn concat(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let mut s = this_str(vm, this)?;
    for a in args {
        let t = vm.to_string(a)?;
        s = s.concat(&t);
    }
    Ok(Value::Str(s))
}

fn index_of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let needle = vm.to_string(&arg(args, 0))?;
    let from = clamp_index(vm, &arg(args, 1), s.len(), 0)?;
    Ok(Value::Num(s.repr().find(needle.repr(), from).map_or(-1.0, |i| i as f64)))
}

fn last_index_of(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let needle = vm.to_string(&arg(args, 0))?;
    let n = vm.to_number(&arg(args, 1))?;
    let from = if n.is_nan() { s.len() } else { n.trunc().clamp(0.0, s.len() as f64) as usize };
    Ok(Value::Num(s.repr().rfind(needle.repr(), from).map_or(-1.0, |i| i as f64)))
}

fn search_arg(vm: &mut Vm, args: &[Value], name: &str) -> JsResult<JsStr> {
    let v = arg(args, 0);
    if is_regexp(vm, &v)? {
        return vm.type_error(&format!("First argument to String.prototype.{name} must not be a regular expression"));
    }
    vm.to_string(&v)
}

fn includes(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let needle = search_arg(vm, args, "includes")?;
    let from = clamp_index(vm, &arg(args, 1), s.len(), 0)?;
    Ok(Value::Bool(s.repr().find(needle.repr(), from).is_some()))
}

fn starts_with(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let needle = search_arg(vm, args, "startsWith")?;
    let from = clamp_index(vm, &arg(args, 1), s.len(), 0)?;
    Ok(Value::Bool(s.repr().starts_with(needle.repr(), from)))
}

fn ends_with(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let needle = search_arg(vm, args, "endsWith")?;
    let end = clamp_index(vm, &arg(args, 1), s.len(), s.len())?;
    Ok(Value::Bool(end >= needle.len() && s.repr().starts_with(needle.repr(), end - needle.len())))
}

fn html_method(vm: &mut Vm, this: &Value, args: &[Value], tag: &str, attr: Option<&str>) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let mut out = format!("<{tag}");
    if let Some(a) = attr {
        let v = vm.to_string(&arg(args, 0))?.to_rust().replace('"', "&quot;");
        out.push_str(&format!(" {a}=\"{v}\""));
    }
    out.push('>');
    out.push_str(&s.to_rust());
    out.push_str(&format!("</{tag}>"));
    Ok(Value::str(&out))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    gate!("String_prototype__charAt", vm, proto, vm.def_fn(proto, "charAt", 1, |vm, this, args, _| char_at(vm, this, args)));
    gate!("String_prototype__charCodeAt", vm, proto, vm.def_fn(proto, "charCodeAt", 1, |vm, this, args, _| char_code_at(vm, this, args)));
    gate!("String_prototype__codePointAt", vm, proto, vm.def_fn(proto, "codePointAt", 1, |vm, this, args, _| code_point_at_method(vm, this, args)));
    gate!("String_prototype__at", vm, proto, vm.def_fn(proto, "at", 1, |vm, this, args, _| at(vm, this, args)));
    gate!("String_prototype__slice", vm, proto, vm.def_fn(proto, "slice", 2, |vm, this, args, _| slice(vm, this, args)));
    gate!("String_prototype__substring", vm, proto, vm.def_fn(proto, "substring", 2, |vm, this, args, _| substring(vm, this, args)));
    gate!("String_prototype__substr", vm, proto, vm.def_fn(proto, "substr", 2, |vm, this, args, _| substr(vm, this, args)));
    gate!("String_prototype__trim", vm, proto, vm.def_fn(proto, "trim", 0, |vm, this, _, _| trim(vm, this, true, true)));
    let trim_start = vm.native_fn("trimStart", 0, |vm, this, _, _| trim(vm, this, true, false));
    let trim_end = vm.native_fn("trimEnd", 0, |vm, this, _, _| trim(vm, this, false, true));
    for (name, f) in
        [("trimStart", &trim_start), ("trimLeft", &trim_start), ("trimEnd", &trim_end), ("trimRight", &trim_end)]
    {
        proto.set_raw(name, Value::Obj(f.clone()), crate::property::HIDDEN);
    }
    gate!("String_prototype__padStart", vm, proto, vm.def_fn(proto, "padStart", 1, |vm, this, args, _| pad(vm, this, args, true)));
    gate!("String_prototype__padEnd", vm, proto, vm.def_fn(proto, "padEnd", 1, |vm, this, args, _| pad(vm, this, args, false)));
    gate!("String_prototype__repeat", vm, proto, vm.def_fn(proto, "repeat", 1, |vm, this, args, _| repeat(vm, this, args)));
    gate!("String_prototype__concat", vm, proto, vm.def_fn(proto, "concat", 1, |vm, this, args, _| concat(vm, this, args)));
    gate!("String_prototype__indexOf", vm, proto, vm.def_fn(proto, "indexOf", 1, |vm, this, args, _| index_of(vm, this, args)));
    gate!("String_prototype__lastIndexOf", vm, proto, vm.def_fn(proto, "lastIndexOf", 1, |vm, this, args, _| last_index_of(vm, this, args)));
    gate!("String_prototype__includes", vm, proto, vm.def_fn(proto, "includes", 1, |vm, this, args, _| includes(vm, this, args)));
    gate!("String_prototype__startsWith", vm, proto, vm.def_fn(proto, "startsWith", 1, |vm, this, args, _| starts_with(vm, this, args)));
    gate!("String_prototype__endsWith", vm, proto, vm.def_fn(proto, "endsWith", 1, |vm, this, args, _| ends_with(vm, this, args)));
    let html: [(&str, &str, Option<&str>); 13] = [
        ("anchor", "a", Some("name")),
        ("big", "big", None),
        ("blink", "blink", None),
        ("bold", "b", None),
        ("fixed", "tt", None),
        ("fontcolor", "font", Some("color")),
        ("fontsize", "font", Some("size")),
        ("italics", "i", None),
        ("link", "a", Some("href")),
        ("small", "small", None),
        ("strike", "strike", None),
        ("sub", "sub", None),
        ("sup", "sup", None),
    ];
    for (name, tag, attr) in html {
        vm.def_fn(proto, name, attr.is_some() as u32, move |vm, this, args, _| html_method(vm, this, args, tag, attr));
    }
}
