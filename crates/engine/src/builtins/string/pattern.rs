use crate::value::View;
use super::transform::{find, is_regexp};
use crate::native::arg;
use crate::object::Obj;
use crate::property::PropKey;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub const MAX_STRING_LENGTH: usize = 536870888;

pub fn get_substitution(
    vm: &mut Vm,
    matched: &[u16],
    subject: &[u16],
    position: usize,
    captures: &[Value],
    named: &Value,
    replacement: &[u16],
) -> JsResult<Vec<u16>> {
    let mut out: Vec<u16> = Vec::new();
    let dollar = b'$' as u16;
    let mut i = 0;
    while i < replacement.len() {
        if out.len() > MAX_STRING_LENGTH {
            return vm.range_error("Invalid string length");
        }
        let c = replacement[i];
        if c != dollar || i + 1 >= replacement.len() {
            out.push(c);
            i += 1;
            continue;
        }
        let n = replacement[i + 1];
        match n {
            x if x == dollar => {
                out.push(dollar);
                i += 2;
            }
            x if x == b'&' as u16 => {
                out.extend_from_slice(matched);
                i += 2;
            }
            x if x == b'`' as u16 => {
                out.extend_from_slice(&subject[..position]);
                i += 2;
            }
            x if x == b'\'' as u16 => {
                let tail = (position + matched.len()).min(subject.len());
                out.extend_from_slice(&subject[tail..]);
                i += 2;
            }
            x if (b'0' as u16..=b'9' as u16).contains(&x) => {
                let d1 = (x - b'0' as u16) as usize;
                let two = replacement
                    .get(i + 2)
                    .filter(|d| (b'0' as u16..=b'9' as u16).contains(d))
                    .map(|d| d1 * 10 + (*d - b'0' as u16) as usize);
                let (index, consumed) = match two {
                    Some(v) if v >= 1 && v <= captures.len() => (v, 3),
                    _ => (d1, 2),
                };
                if index >= 1 && index <= captures.len() {
                    if let View::Str(s) = (&captures[index - 1]).view() {
                        out.extend_from_slice(s.units());
                    }
                    i += consumed;
                } else {
                    out.push(dollar);
                    i += 1;
                }
            }
            x if x == b'<' as u16 => {
                let close = replacement[i + 2..].iter().position(|u| *u == b'>' as u16);
                match (named.view(), close) {
                    (View::Undefined, _) | (_, None) => {
                        out.push(dollar);
                        i += 1;
                    }
                    (View::Obj(groups), Some(end)) => {
                        let name = JsStr::new(replacement[i + 2..i + 2 + end].to_vec());
                        let v = vm.get(groups, &PropKey::from_jsstr(name))?;
                        if !v.is_undefined() {
                            out.extend_from_slice(vm.to_string(&v)?.units());
                        }
                        i += end + 3;
                    }
                    _ => {
                        out.push(dollar);
                        i += 1;
                    }
                }
            }
            _ => {
                out.push(dollar);
                i += 1;
            }
        }
    }
    Ok(out)
}

fn dispatch(vm: &mut Vm, target: &Value, key: PropKey, args: &[Value]) -> JsResult<Option<Value>> {
    if !matches!(target.view(), View::Obj(_)) {
        return Ok(None);
    }
    match vm.get_method(target, &key)? {
        Some(f) => Ok(Some(vm.call(&f, target, args)?)),
        None => Ok(None),
    }
}

fn split(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    if this.is_nullish() {
        return vm.type_error("String.prototype.split called on null or undefined");
    }
    let sep = arg(args, 0);
    let limit = arg(args, 1);
    let key = PropKey::Sym(vm.sym.split.clone());
    if let Some(r) = dispatch(vm, &sep, key, &[this.clone(), limit.clone()])? {
        return Ok(r);
    }
    let s = vm.to_string(this)?;
    let lim = if limit.is_undefined() { u32::MAX } else { vm.to_uint32(&limit)? };
    let r = vm.to_string(&sep)?;
    if lim == 0 {
        return Ok(Value::Obj(vm.new_array(Vec::new())));
    }
    if sep.is_undefined() {
        return Ok(Value::Obj(vm.new_array(vec![Value::Str(s)])));
    }
    if s.is_empty() {
        let items = if r.is_empty() { Vec::new() } else { vec![Value::Str(s)] };
        return Ok(Value::Obj(vm.new_array(items)));
    }
    let mut parts: Vec<Value> = Vec::new();
    if r.is_empty() {
        for i in 0..s.len().min(lim as usize) {
            parts.push(Value::Str(s.slice(i, i + 1)));
        }
        return Ok(Value::Obj(vm.new_array(parts)));
    }
    let mut start = 0;
    while let Some(at) = find(s.units(), r.units(), start) {
        parts.push(Value::Str(s.slice(start, at)));
        if parts.len() as u32 >= lim {
            return Ok(Value::Obj(vm.new_array(parts)));
        }
        start = at + r.len();
    }
    parts.push(Value::Str(s.slice(start, s.len())));
    Ok(Value::Obj(vm.new_array(parts)))
}

fn replace_impl(vm: &mut Vm, this: &Value, args: &[Value], all: bool) -> JsResult<Value> {
    if this.is_nullish() {
        return vm.type_error("String.prototype.replace called on null or undefined");
    }
    let search = arg(args, 0);
    let replace = arg(args, 1);
    if !search.is_nullish() {
        if all && is_regexp(vm, &search)? {
            let flags = vm.get_v(&search, &PropKey::name("flags"))?;
            if flags.is_nullish() {
                return vm.type_error("flags is null or undefined");
            }
            if !vm.to_string(&flags)?.to_rust().contains('g') {
                return vm.type_error("replaceAll must be called with a global RegExp");
            }
        }
        let key = PropKey::Sym(vm.sym.replace.clone());
        if let Some(r) = dispatch(vm, &search, key, &[this.clone(), replace.clone()])? {
            return Ok(r);
        }
    }
    let s = vm.to_string(this)?;
    let needle = vm.to_string(&search)?;
    let functional = replace.is_callable();
    let template = if functional { JsStr::empty() } else { vm.to_string(&replace)? };
    let mut positions = Vec::new();
    let advance = needle.len().max(1);
    let mut from = 0;
    while let Some(p) = find(s.units(), needle.units(), from) {
        positions.push(p);
        if !all {
            break;
        }
        from = p + advance;
        if from > s.len() {
            break;
        }
    }
    let mut out: Vec<u16> = Vec::new();
    let mut end_of_last = 0;
    for p in positions {
        out.extend_from_slice(&s.units()[end_of_last..p]);
        let replacement = if functional {
            let r = vm.call(
                &replace,
                &Value::Undefined,
                &[Value::Str(needle.clone()), Value::Num(p as f64), Value::Str(s.clone())],
            )?;
            vm.to_string(&r)?.units().to_vec()
        } else {
            get_substitution(vm, needle.units(), s.units(), p, &[], &Value::Undefined, template.units())?
        };
        out.extend_from_slice(&replacement);
        if out.len() > MAX_STRING_LENGTH {
            return vm.range_error("Invalid string length");
        }
        end_of_last = p + needle.len();
    }
    out.extend_from_slice(&s.units()[end_of_last.min(s.len())..]);
    Ok(Value::Str(JsStr::new(out)))
}

fn regexp_create(vm: &mut Vm, pattern: &Value, flags: &str) -> JsResult<Value> {
    let ctor = vm.intr_ctor("RegExp");
    vm.construct(&ctor, &[pattern.clone(), Value::str(flags)], None)
}

fn match_method(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    if this.is_nullish() {
        return vm.type_error("String.prototype.match called on null or undefined");
    }
    let regexp = arg(args, 0);
    let key = PropKey::Sym(vm.sym.match_.clone());
    if let Some(r) = dispatch(vm, &regexp, key, &[this.clone()])? {
        return Ok(r);
    }
    let s = vm.to_string(this)?;
    let rx = regexp_create(vm, &regexp, "")?;
    let key = PropKey::Sym(vm.sym.match_.clone());
    let f = vm.get_v(&rx, &key)?;
    vm.call(&f, &rx, &[Value::Str(s)])
}

fn match_all(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    if this.is_nullish() {
        return vm.type_error("String.prototype.matchAll called on null or undefined");
    }
    let regexp = arg(args, 0);
    if !regexp.is_nullish() {
        if is_regexp(vm, &regexp)? {
            let flags = vm.get_v(&regexp, &PropKey::name("flags"))?;
            if flags.is_nullish() {
                return vm.type_error("flags is null or undefined");
            }
            if !vm.to_string(&flags)?.to_rust().contains('g') {
                return vm.type_error("String.prototype.matchAll called with a non-global RegExp argument");
            }
        }
        let key = PropKey::Sym(vm.sym.match_all.clone());
        if let Some(r) = dispatch(vm, &regexp, key, &[this.clone()])? {
            return Ok(r);
        }
    }
    let s = vm.to_string(this)?;
    let rx = regexp_create(vm, &regexp, "g")?;
    let key = PropKey::Sym(vm.sym.match_all.clone());
    let f = vm.get_v(&rx, &key)?;
    vm.call(&f, &rx, &[Value::Str(s)])
}

fn search(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    if this.is_nullish() {
        return vm.type_error("String.prototype.search called on null or undefined");
    }
    let regexp = arg(args, 0);
    let key = PropKey::Sym(vm.sym.search.clone());
    if let Some(r) = dispatch(vm, &regexp, key, &[this.clone()])? {
        return Ok(r);
    }
    let s = vm.to_string(this)?;
    let rx = regexp_create(vm, &regexp, "")?;
    let key = PropKey::Sym(vm.sym.search.clone());
    let f = vm.get_v(&rx, &key)?;
    vm.call(&f, &rx, &[Value::Str(s)])
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    vm.def_fn(proto, "split", 2, |vm, this, args, _| split(vm, this, args));
    vm.def_fn(proto, "replace", 2, |vm, this, args, _| replace_impl(vm, this, args, false));
    vm.def_fn(proto, "replaceAll", 2, |vm, this, args, _| replace_impl(vm, this, args, true));
    vm.def_fn(proto, "match", 1, |vm, this, args, _| match_method(vm, this, args));
    vm.def_fn(proto, "matchAll", 1, |vm, this, args, _| match_all(vm, this, args));
    vm.def_fn(proto, "search", 1, |vm, this, args, _| search(vm, this, args));
}
