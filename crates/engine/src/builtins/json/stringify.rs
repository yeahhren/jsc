use crate::value::View;
use crate::builtins::array::is_array;
use crate::convert::number_to_jsstr;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::PropKey;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

struct State {
    replacer: Option<Value>,
    allowed: Option<Vec<PropKey>>,
    gap: Vec<u16>,
    indent: Vec<u16>,
    stack: Vec<Obj>,
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub fn quote(units: &[u16]) -> Vec<u16> {
    let mut out = vec![0x22];
    let mut i = 0;
    while i < units.len() {
        let c = units[i];
        match c {
            0x22 => out.extend(utf16("\\\"")),
            0x5C => out.extend(utf16("\\\\")),
            0x08 => out.extend(utf16("\\b")),
            0x09 => out.extend(utf16("\\t")),
            0x0A => out.extend(utf16("\\n")),
            0x0C => out.extend(utf16("\\f")),
            0x0D => out.extend(utf16("\\r")),
            c if c < 0x20 => out.extend(utf16(&format!("\\u{c:04x}"))),
            0xD800..=0xDBFF if i + 1 < units.len() && (0xDC00..=0xDFFF).contains(&units[i + 1]) => {
                out.push(c);
                out.push(units[i + 1]);
                i += 1;
            }
            0xD800..=0xDFFF => out.extend(utf16(&format!("\\u{c:04x}"))),
            c => out.push(c),
        }
        i += 1;
    }
    out.push(0x22);
    out
}

fn property_value(vm: &mut Vm, st: &mut State, holder: &Obj, key: &PropKey) -> JsResult<Option<Vec<u16>>> {
    let mut value = vm.get(holder, key)?;
    if value.is_object() || matches!(value.view(), View::BigInt(_)) {
        let to_json = vm.get_v(&value, &PropKey::name("toJSON"))?;
        if to_json.is_callable() {
            value = vm.call(&to_json, &value, &[key.to_value()])?;
        }
    }
    if let Some(r) = &st.replacer {
        value = vm.call(r, &Value::Obj(holder.clone()), &[key.to_value(), value])?;
    }
    if super::raw::is_raw_json(&value) {
        if let View::Obj(o) = (&value).view() {
            if let View::Str(s) = vm.get_str(o, "rawJSON")?.view() {
                return Ok(Some(s.units().to_vec()));
            }
        }
    }
    if let View::Obj(o) = (&value).view() {
        let unwrapped = match &o.borrow().class {
            Class::Number(_) => Some(0),
            Class::String(_) => Some(1),
            Class::Boolean(b) => Some(if *b { 2 } else { 3 }),
            Class::BigInt(_) => Some(4),
            _ => None,
        };
        value = match unwrapped {
            Some(0) => Value::Num(vm.to_number(&value)?),
            Some(1) => Value::Str(vm.to_string(&value)?),
            Some(2) => Value::Bool(true),
            Some(4) => match &o.borrow().class {
                Class::BigInt(b) => Value::BigInt(b.clone()),
                _ => Value::Undefined,
            },
            Some(_) => Value::Bool(false),
            None => value,
        };
    }
    Ok(match (&value).view() {
        View::Null => Some(utf16("null")),
        View::Bool(true) => Some(utf16("true")),
        View::Bool(false) => Some(utf16("false")),
        View::Str(s) => Some(quote(s.units())),
        View::BigInt(_) => return vm.type_error("Do not know how to serialize a BigInt"),
        View::Num(n) => Some(if n.is_finite() { number_to_jsstr(*n).units().to_vec() } else { utf16("null") }),
        View::Obj(o) if !o.is_callable() => {
            if is_array(vm, &value)? {
                Some(serialize_array(vm, st, o)?)
            } else {
                Some(serialize_object(vm, st, o)?)
            }
        }
        _ => None,
    })
}

fn enter(vm: &mut Vm, st: &mut State, o: &Obj) -> JsResult<Vec<u16>> {
    if st.stack.iter().any(|s| s.ptr_eq(o)) {
        return vm.type_error("Converting circular structure to JSON");
    }
    st.stack.push(o.clone());
    let stepback = st.indent.clone();
    st.indent.extend_from_slice(&st.gap.clone());
    Ok(stepback)
}

fn wrap(st: &State, open: u16, close: u16, parts: Vec<Vec<u16>>, stepback: &[u16]) -> Vec<u16> {
    let mut out = vec![open];
    if parts.is_empty() {
        out.push(close);
        return out;
    }
    if st.gap.is_empty() {
        for (i, p) in parts.iter().enumerate() {
            if i > 0 {
                out.push(0x2C);
            }
            out.extend_from_slice(p);
        }
    } else {
        let mut sep = vec![0x2C, 0x0A];
        sep.extend_from_slice(&st.indent);
        out.push(0x0A);
        out.extend_from_slice(&st.indent);
        for (i, p) in parts.iter().enumerate() {
            if i > 0 {
                out.extend_from_slice(&sep);
            }
            out.extend_from_slice(p);
        }
        out.push(0x0A);
        out.extend_from_slice(stepback);
    }
    out.push(close);
    out
}

fn serialize_object(vm: &mut Vm, st: &mut State, o: &Obj) -> JsResult<Vec<u16>> {
    let stepback = enter(vm, st, o)?;
    let keys: Vec<PropKey> = match &st.allowed {
        Some(list) => list.clone(),
        None => {
            let mut keys = Vec::new();
            for k in vm.own_keys(o)? {
                if !k.is_symbol() && vm.get_own_property(o, &k)?.is_some_and(|p| p.enumerable()) {
                    keys.push(k);
                }
            }
            keys
        }
    };
    let mut parts = Vec::new();
    for k in keys {
        if let Some(v) = property_value(vm, st, o, &k)? {
            let name = k.as_jsstr().unwrap_or_else(JsStr::empty);
            let mut member = quote(name.units());
            member.push(0x3A);
            if !st.gap.is_empty() {
                member.push(0x20);
            }
            member.extend(v);
            parts.push(member);
        }
    }
    st.stack.pop();
    let out = wrap(st, 0x7B, 0x7D, parts, &stepback);
    st.indent = stepback;
    Ok(out)
}

fn serialize_array(vm: &mut Vm, st: &mut State, o: &Obj) -> JsResult<Vec<u16>> {
    let stepback = enter(vm, st, o)?;
    let len_v = vm.get_str(o, "length")?;
    let len = vm.to_length(&len_v)? as u32;
    let mut parts = Vec::new();
    for i in 0..len {
        parts.push(property_value(vm, st, o, &PropKey::Index(i))?.unwrap_or_else(|| utf16("null")));
    }
    st.stack.pop();
    let out = wrap(st, 0x5B, 0x5D, parts, &stepback);
    st.indent = stepback;
    Ok(out)
}

fn build_allowed(vm: &mut Vm, list: &Obj) -> JsResult<Vec<PropKey>> {
    let len_v = vm.get_str(list, "length")?;
    let len = vm.to_length(&len_v)? as u32;
    let mut keys: Vec<PropKey> = Vec::new();
    for i in 0..len {
        let v = vm.get(list, &PropKey::Index(i))?;
        let item = match (&v).view() {
            View::Str(_) | View::Num(_) => Some(vm.to_string(&v)?),
            View::Obj(o) if matches!(o.borrow().class, Class::String(_) | Class::Number(_)) => Some(vm.to_string(&v)?),
            _ => None,
        };
        if let Some(s) = item {
            let k = PropKey::from_jsstr(s);
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    Ok(keys)
}

pub fn stringify(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let mut st = State { replacer: None, allowed: None, gap: Vec::new(), indent: Vec::new(), stack: Vec::new() };
    if let View::Obj(r) = (&arg(args, 1)).view() {
        if r.is_callable() {
            st.replacer = Some(Value::Obj(r.clone()));
        } else if is_array(vm, &Value::Obj(r.clone()))? {
            st.allowed = Some(build_allowed(vm, r)?);
        }
    }
    let mut space = arg(args, 2);
    if let View::Obj(o) = (&space).view() {
        let kind = match &o.borrow().class {
            Class::Number(_) => 1,
            Class::String(_) => 2,
            _ => 0,
        };
        space = match kind {
            1 => Value::Num(vm.to_number(&space)?),
            2 => Value::Str(vm.to_string(&space)?),
            _ => space,
        };
    }
    match (&space).view() {
        View::Num(n) => {
            let count = n.trunc().clamp(0.0, 10.0) as usize;
            st.gap = vec![0x20; count];
        }
        View::Str(s) => st.gap = s.units().iter().take(10).copied().collect(),
        _ => {}
    }
    let wrapper = vm.new_object();
    wrapper.set_raw("", arg(args, 0), crate::property::ALL);
    match property_value(vm, &mut st, &wrapper, &PropKey::name(""))? {
        Some(units) => Ok(Value::Str(JsStr::new(units))),
        None => Ok(Value::Undefined),
    }
}
