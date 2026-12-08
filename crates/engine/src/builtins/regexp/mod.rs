mod accessors;
pub mod legacy;
mod symbols;

use crate::value::View;
use super::link_constructor;
use super::string::get_substitution;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{PropKey, ALL, WRITABLE};
use crate::regexp::{compile, Flags, Program, RegExpData, UNSET};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

pub struct Compiled {
    pub program: Rc<Program>,
    pub flags: Flags,
    pub source: JsStr,
}

pub fn regexp_parts(o: &Obj) -> Option<Compiled> {
    match &o.borrow().class {
        Class::RegExp(d) => Some(Compiled { program: d.program.clone(), flags: d.flags, source: d.source.clone() }),
        _ => None,
    }
}

fn this_regexp(vm: &mut Vm, this: &Value) -> JsResult<(Obj, Compiled)> {
    if let View::Obj(o) = this.view() {
        if let Some(c) = regexp_parts(o) {
            return Ok((o.clone(), c));
        }
    }
    vm.type_error("Receiver is not a RegExp object")
}

pub fn initialize(vm: &mut Vm, o: &Obj, pattern: &Value, flags: &Value, legacy: bool) -> JsResult<()> {
    let p = if pattern.is_undefined() { JsStr::empty() } else { vm.to_string(pattern)? };
    let f = if flags.is_undefined() { JsStr::empty() } else { vm.to_string(flags)? };
    let flag_text = f.to_rust();
    let Some(parsed) = Flags::parse(&flag_text) else {
        return vm.syntax_error(&format!("Invalid flags supplied to RegExp constructor '{flag_text}'"));
    };
    let pattern_text = String::from_utf16_lossy(p.units());
    let program = match compile(&pattern_text, &parsed) {
        Ok(prog) => prog,
        Err(msg) => return vm.syntax_error(&format!("Invalid regular expression: /{pattern_text}/{flag_text}: {msg}")),
    };
    o.borrow_mut().set_class(Class::RegExp(Box::new(RegExpData { source: p, flags: parsed, program: Rc::new(program), legacy, realm: vm.realm })));
    vm.put(o, "lastIndex", Value::Num(0.0))
}

fn construct(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let pattern = arg(args, 0);
    let flags = arg(args, 1);
    let pattern_is_regexp = super::string::is_regexp(vm, &pattern)?;
    let ctor = vm.intr.ctors.get("RegExp").cloned();
    if nt.is_none() && pattern_is_regexp && flags.is_undefined() {
        if let View::Obj(po) = (&pattern).view() {
            let pc = vm.get_str(po, "constructor")?;
            if let (View::Obj(pc), Some(c)) = ((&pc).view(), &ctor) {
                if pc.ptr_eq(c) {
                    return Ok(pattern);
                }
            }
        }
    }
    let (p, f) = match (&pattern).view() {
        View::Obj(po) if regexp_parts(po).is_some() => {
            let parts = regexp_parts(po).expect("regexp data");
            let f = if flags.is_undefined() { Value::Str(flag_string(&parts.flags)) } else { flags.clone() };
            (Value::Str(parts.source), f)
        }
        View::Obj(po) if pattern_is_regexp => {
            let src = vm.get_str(po, "source")?;
            let f = if flags.is_undefined() { vm.get_str(po, "flags")? } else { flags.clone() };
            (src, f)
        }
        _ => (pattern.clone(), flags.clone()),
    };
    let default = vm.intr.protos.get("RegExp.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = match nt {
        Some(nt) => vm.proto_from_constructor(nt, &default)?,
        None => match &ctor {
            Some(c) => vm.proto_from_constructor(c, &default)?,
            None => default,
        },
    };
    let o = Obj::new(Some(proto), Class::Ordinary);
    o.set_raw("lastIndex", Value::Num(0.0), WRITABLE);
    let legacy = match (nt, &ctor) {
        (Some(nt), Some(c)) => nt.ptr_eq(c),
        _ => true,
    };
    initialize(vm, &o, &p, &f, legacy)?;
    Ok(Value::Obj(o))
}

pub fn flag_string(f: &Flags) -> JsStr {
    let mut s = String::new();
    for (on, c) in [
        (f.has_indices, 'd'),
        (f.global, 'g'),
        (f.ignore_case, 'i'),
        (f.multiline, 'm'),
        (f.dot_all, 's'),
        (f.unicode, 'u'),
        (f.unicode_sets, 'v'),
        (f.sticky, 'y'),
    ] {
        if on {
            s.push(c);
        }
    }
    JsStr::from(s)
}

fn last_index(vm: &mut Vm, o: &Obj) -> JsResult<f64> {
    let v = vm.get_str(o, "lastIndex")?;
    vm.to_length(&v)
}

fn set_last_index(vm: &mut Vm, o: &Obj, n: f64) -> JsResult<()> {
    vm.put(o, "lastIndex", Value::Num(n))
}

fn capture_value(input: &JsStr, caps: &[usize], g: usize) -> Value {
    let (s, e) = (caps[2 * g], caps[2 * g + 1]);
    if s == UNSET || e == UNSET {
        Value::Undefined
    } else {
        Value::Str(input.slice(s, e))
    }
}

fn builtin_exec(vm: &mut Vm, o: &Obj, c: &Compiled, input: &JsStr) -> JsResult<Value> {
    let mut index = last_index(vm, o)?;
    let use_last = c.flags.global || c.flags.sticky;
    if !use_last {
        index = 0.0;
    }
    if index > input.len() as f64 {
        if use_last {
            set_last_index(vm, o, 0.0)?;
        }
        return Ok(Value::Null);
    }
    let Some(caps) = c.program.search(input.units(), index as usize, c.flags.sticky) else {
        if use_last {
            set_last_index(vm, o, 0.0)?;
        }
        return Ok(Value::Null);
    };
    if use_last {
        set_last_index(vm, o, caps[1] as f64)?;
    }
    legacy::record(vm, o, input, &caps);
    build_match(vm, c, input, &caps)
}

fn build_match(vm: &mut Vm, c: &Compiled, input: &JsStr, caps: &[usize]) -> JsResult<Value> {
    let count = c.program.group_count;
    let items: Vec<Value> = (0..count).map(|g| capture_value(input, caps, g)).collect();
    let a = vm.new_array(items.clone());
    a.set_raw("index", Value::Num(caps[0] as f64), ALL);
    a.set_raw("input", Value::Str(input.clone()), ALL);
    let groups = named_groups(vm, c, &items);
    a.set_raw("groups", groups.clone(), ALL);
    if c.flags.has_indices {
        let pairs: Vec<Value> = (0..count)
            .map(|g| {
                if caps[2 * g] == UNSET || caps[2 * g + 1] == UNSET {
                    Value::Undefined
                } else {
                    Value::Obj(vm.new_array(vec![Value::Num(caps[2 * g] as f64), Value::Num(caps[2 * g + 1] as f64)]))
                }
            })
            .collect();
        let indices = vm.new_array(pairs.clone());
        let index_groups = if c.program.names.is_empty() {
            Value::Undefined
        } else {
            let og = Obj::new(None, Class::Ordinary);
            for (name, g) in &c.program.names {
                let key = PropKey::name(name);
                if matches!(pairs[*g].view(), View::Obj(_)) || !og.borrow().props.contains_key(&key) {
                    og.set_raw(key, pairs[*g].clone(), ALL);
                }
            }
            Value::Obj(og)
        };
        indices.set_raw("groups", index_groups, ALL);
        a.set_raw("indices", Value::Obj(indices), ALL);
    }
    Ok(Value::Obj(a))
}

fn named_groups(_vm: &mut Vm, c: &Compiled, items: &[Value]) -> Value {
    if c.program.names.is_empty() {
        return Value::Undefined;
    }
    let groups = Obj::new(None, Class::Ordinary);
    for (name, g) in &c.program.names {
        let key = PropKey::name(name);
        let defined = !items[*g].is_undefined();
        if defined || !groups.borrow().props.contains_key(&key) {
            groups.set_raw(key, items[*g].clone(), ALL);
        }
    }
    Value::Obj(groups)
}

pub fn regexp_exec(vm: &mut Vm, r: &Obj, s: &JsStr) -> JsResult<Value> {
    let exec = vm.get_str(r, "exec")?;
    if exec.is_callable() {
        let result = vm.call(&exec, &Value::Obj(r.clone()), &[Value::Str(s.clone())])?;
        if !result.is_object() && !result.is_null() {
            return vm.type_error("object null is not a function");
        }
        return Ok(result);
    }
    match regexp_parts(r) {
        Some(c) => builtin_exec(vm, r, &c, s),
        None => vm.type_error("RegExp exec method called on incompatible receiver"),
    }
}

pub fn advance_index(s: &JsStr, index: f64, unicode: bool) -> f64 {
    let i = index as usize;
    if unicode
        && i + 1 < s.len()
        && (0xD800..0xDC00).contains(&s.units()[i])
        && (0xDC00..0xE000).contains(&s.units()[i + 1])
    {
        index + 2.0
    } else {
        index + 1.0
    }
}

pub fn expand_replacement(
    vm: &mut Vm,
    matched: &JsStr,
    input: &JsStr,
    position: usize,
    captures: &[Value],
    named: &Value,
    replace: &Value,
    template: &JsStr,
) -> JsResult<Vec<u16>> {
    if replace.is_callable() {
        let mut args = vec![Value::Str(matched.clone())];
        args.extend_from_slice(captures);
        args.push(Value::Num(position as f64));
        args.push(Value::Str(input.clone()));
        if !named.is_undefined() {
            args.push(named.clone());
        }
        let r = vm.call(replace, &Value::Undefined, &args)?;
        return Ok(vm.to_string(&r)?.units().to_vec());
    }
    let named = if named.is_undefined() { Value::Undefined } else { Value::Obj(vm.to_object(named)?) };
    get_substitution(vm, matched.units(), input.units(), position, captures, &named, template.units())
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("RegExp", 2, |vm, _, args, nt| construct(vm, args, nt));
    link_constructor(vm, "RegExp", "RegExp.prototype", &ctor, &proto);
    vm.def_fn(&proto, "exec", 1, |vm, this, args, _| {
        let (o, c) = this_regexp(vm, this)?;
        let s = vm.to_string(&arg(args, 0))?;
        builtin_exec(vm, &o, &c, &s)
    });
    vm.def_fn(&proto, "test", 1, |vm, this, args, _| {
        let View::Obj(o) = this.view() else {
            return vm.type_error("RegExp.prototype.test called on incompatible receiver");
        };
        let s = vm.to_string(&arg(args, 0))?;
        Ok(Value::Bool(!regexp_exec(vm, o, &s)?.is_null()))
    });
    vm.def_fn(&proto, "toString", 0, |vm, this, _, _| {
        let View::Obj(o) = this.view() else {
            return vm.type_error("RegExp.prototype.toString called on incompatible receiver");
        };
        let source = vm.get_str(o, "source")?;
        let s = vm.to_string(&source)?;
        let flags = vm.get_str(o, "flags")?;
        let f = vm.to_string(&flags)?;
        Ok(Value::str(&format!("/{s}/{f}")))
    });
    vm.def_fn(&proto, "compile", 2, |vm, this, args, _| {
        let (o, _) = this_regexp(vm, this)?;
        let allowed = matches!(&o.borrow().class, Class::RegExp(d) if d.legacy && d.realm == vm.realm);
        if !allowed {
            return vm.type_error("RegExp.prototype.compile cannot be used on this receiver");
        }
        let (p, f) = match (&arg(args, 0)).view() {
            View::Obj(po) if regexp_parts(po).is_some() => {
                if !arg(args, 1).is_undefined() {
                    return vm.type_error("flags must be undefined when pattern is a RegExp");
                }
                let parts = regexp_parts(po).expect("regexp data");
                (Value::Str(parts.source), Value::Str(flag_string(&parts.flags)))
            }
            other => (other.to_value(), arg(args, 1)),
        };
        initialize(vm, &o, &p, &f, true)?;
        Ok(this.clone())
    });
    accessors::init(vm, &ctor, &proto);
    legacy::init(vm, &ctor);
    symbols::init(vm, &proto);
}
