use crate::value::View;
use crate::builtins::array::is_array;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{PropKey, PropRef, SlotRef};
use crate::shape::Shape;
use crate::string::{JsStr, Repr, StrBuf};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

struct State {
    replacer: Option<Value>,
    allowed: Option<crate::gc::root::Rooted<Vec<PropKey>>>,
    gap: Vec<u16>,
    indent: Vec<u16>,
    stack: crate::gc::root::Rooted<Vec<Obj>>,
    out: StrBuf,
}

thread_local! {
    static KEYS: (PropKey, PropKey) = (PropKey::name("toJSON"), PropKey::name("length"));
}

fn push_ascii(out: &mut StrBuf, s: &[u8]) {
    out.push_latin1(s);
}

fn push_u_escape(out: &mut StrBuf, c: u16) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut b = [b'\\', b'u', 0, 0, 0, 0];
    for (k, shift) in [12, 8, 4, 0].into_iter().enumerate() {
        b[2 + k] = HEX[((c >> shift) & 0xF) as usize];
    }
    out.push_latin1(&b);
}

fn push_escape(out: &mut StrBuf, c: u16) {
    match c {
        0x22 => push_ascii(out, b"\\\""),
        0x5C => push_ascii(out, b"\\\\"),
        0x08 => push_ascii(out, b"\\b"),
        0x09 => push_ascii(out, b"\\t"),
        0x0A => push_ascii(out, b"\\n"),
        0x0C => push_ascii(out, b"\\f"),
        0x0D => push_ascii(out, b"\\r"),
        _ => push_u_escape(out, c),
    }
}

fn quote_l(out: &mut StrBuf, b: &[u8]) {
    out.push(0x22);
    let mut start = 0;
    for (i, &c) in b.iter().enumerate() {
        if c < 0x20 || c == 0x22 || c == 0x5C {
            out.push_latin1(&b[start..i]);
            push_escape(out, c as u16);
            start = i + 1;
        }
    }
    out.push_latin1(&b[start..]);
    out.push(0x22);
}

fn quote_repr(out: &mut StrBuf, r: Repr<'_>) {
    match r {
        Repr::L(b) => quote_l(out, b),
        Repr::W(u) => quote_into(out, u),
    }
}

fn needs_escape(c: u16) -> bool {
    c < 0x20 || c == 0x22 || c == 0x5C || (0xD800..0xE000).contains(&c)
}

fn quote_into(out: &mut StrBuf, units: &[u16]) {
    out.push(0x22);
    let mut start = 0;
    let mut i = 0;
    while i < units.len() {
        let c = units[i];
        if !needs_escape(c) {
            i += 1;
            continue;
        }
        out.push_units(&units[start..i]);
        match c {
            0xD800..=0xDBFF if i + 1 < units.len() && (0xDC00..=0xDFFF).contains(&units[i + 1]) => {
                out.push(c);
                out.push(units[i + 1]);
                i += 1;
            }
            _ => push_escape(out, c),
        }
        i += 1;
        start = i;
    }
    out.push_units(&units[start..]);
    out.push(0x22);
}

fn push_number(out: &mut StrBuf, n: f64) {
    if !n.is_finite() {
        push_ascii(out, b"null");
    } else if n.fract() == 0.0 && n.abs() < 9.0e15 {
        let mut v = n as i64;
        if v < 0 {
            out.push(0x2D);
            v = -v;
        }
        let mut buf = [0u8; 20];
        let mut p = buf.len();
        loop {
            p -= 1;
            buf[p] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        push_ascii(out, &buf[p..]);
    } else {
        push_ascii(out, overture_rt::js_num_to_string(n).as_bytes());
    }
}

fn plain(o: &Obj) -> bool {
    !o.is_proxy() && !o.is_namespace() && matches!(o.borrow().class, Class::Ordinary | Class::Array)
}

fn get_fast(vm: &mut Vm, o: &Obj, key: &PropKey, is_plain: bool) -> JsResult<Value> {
    if is_plain {
        let d = o.borrow();
        match d.props.get(key) {
            Some(PropRef::Elem(v)) => return Ok(v),
            Some(PropRef::Stored(p)) => {
                if let SlotRef::Data(v) = p.slot() {
                    return Ok(v.clone());
                }
            }
            None => {}
        }
    }
    vm.get(o, key)
}

fn serialize(vm: &mut Vm, st: &mut State, holder: &Value, key: &PropKey, mut value: Value) -> JsResult<bool> {
    if value.is_object() || matches!(value.view(), View::BigInt(_)) {
        let to_json = KEYS.with(|k| k.0.clone());
        let to_json = vm.get_v(&value, &to_json)?;
        if to_json.is_callable() {
            value = vm.call(&to_json, &value, &[key.to_value()])?;
        }
    }
    if let Some(r) = &st.replacer {
        let r = r.clone();
        value = vm.call(&r, holder, &[key.to_value(), value])?;
    }
    if super::raw::is_raw_json(&value) {
        if let View::Obj(o) = (&value).view() {
            if let View::Str(s) = vm.get_str(o, "rawJSON")?.view() {
                st.out.push_str(s);
                return Ok(true);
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
    match (&value).view() {
        View::Null => push_ascii(&mut st.out, b"null"),
        View::Bool(true) => push_ascii(&mut st.out, b"true"),
        View::Bool(false) => push_ascii(&mut st.out, b"false"),
        View::Str(s) => quote_repr(&mut st.out, s.repr()),
        View::BigInt(_) => return vm.type_error("Do not know how to serialize a BigInt"),
        View::Num(n) => push_number(&mut st.out, n),
        View::Obj(o) if !o.is_callable() => {
            if is_array(vm, &value)? {
                serialize_array(vm, st, o)?;
            } else {
                serialize_object(vm, st, o)?;
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn enter(vm: &mut Vm, st: &mut State, o: &Obj) -> JsResult<usize> {
    if st.stack.iter().any(|s| s.ptr_eq(o)) {
        return vm.type_error("Converting circular structure to JSON");
    }
    st.stack.push(o.clone());
    let stepback = st.indent.len();
    st.indent.extend_from_slice(&st.gap);
    Ok(stepback)
}

fn open_item(st: &mut State, first: bool) {
    if !first {
        st.out.push(0x2C);
    }
    if !st.gap.is_empty() {
        st.out.push(0x0A);
        st.out.push_units(&st.indent);
    }
}

fn close(st: &mut State, any: bool, stepback: usize, close: u16) {
    st.stack.pop();
    st.indent.truncate(stepback);
    if any && !st.gap.is_empty() {
        st.out.push(0x0A);
        st.out.push_units(&st.indent);
    }
    st.out.push(close);
}

const NO_SLOT: usize = usize::MAX;

type Keys = (crate::gc::root::Rooted<Vec<(PropKey, usize)>>, Option<&'static Shape>);

fn own_enumerable_keys(vm: &mut Vm, o: &Obj) -> JsResult<Keys> {
    if plain(o) {
        let d = o.borrow();
        if !d.props.is_sparse() && d.props.elems().len() == 0 {
            let shape = d.props.shaped();
            let mut keys = Vec::new();
            let mut ok = true;
            for (i, (k, p)) in d.props.named_iter().enumerate() {
                match k {
                    PropKey::Str(_) => {
                        if p.enumerable() {
                            keys.push((k.clone(), if shape.is_some() { i } else { NO_SLOT }));
                        }
                    }
                    PropKey::Sym(_) => {}
                    PropKey::Index(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                return Ok((crate::gc::root::Rooted::new(keys), shape));
            }
        }
    }
    let mut keys = crate::gc::root::Rooted::new(Vec::new());
    for k in vm.own_keys(o)? {
        if !k.is_symbol() && vm.get_own_property(o, &k)?.is_some_and(|p| p.enumerable()) {
            keys.push((k, NO_SLOT));
        }
    }
    Ok((keys, None))
}

fn read_slot(o: &Obj, shape: &Option<&'static Shape>, slot: usize) -> Option<Value> {
    let shape = (*shape)?;
    if slot == NO_SLOT {
        return None;
    }
    let d = o.borrow();
    if !d.props.shaped().is_some_and(|s| std::ptr::eq(s, shape)) {
        return None;
    }
    match d.props.shaped_prop_at(slot)?.slot() {
        SlotRef::Data(v) => Some(v.clone()),
        SlotRef::Accessor(_) => None,
    }
}

fn serialize_object(vm: &mut Vm, st: &mut State, o: &Obj) -> JsResult<()> {
    let stepback = enter(vm, st, o)?;
    let (keys, shape) = match &st.allowed {
        Some(list) => (crate::gc::root::Rooted::new(list.iter().map(|k| (k.clone(), NO_SLOT)).collect()), None),
        None => own_enumerable_keys(vm, o)?,
    };
    st.out.push(0x7B);
    let holder = Value::Obj(o.clone());
    let mut first = true;
    for (k, slot) in keys {
        let mark = st.out.len();
        open_item(st, first);
        match &k {
            PropKey::Str(s) => quote_repr(&mut st.out, s.repr()),
            PropKey::Index(i) => quote_l(&mut st.out, i.to_string().as_bytes()),
            PropKey::Sym(_) => quote_into(&mut st.out, &[]),
        }
        st.out.push(0x3A);
        if !st.gap.is_empty() {
            st.out.push(0x20);
        }
        let v = match read_slot(o, &shape, slot) {
            Some(v) => v,
            None => get_fast(vm, o, &k, plain(o))?,
        };
        if serialize(vm, st, &holder, &k, v)? {
            first = false;
        } else {
            st.out.truncate(mark);
        }
    }
    close(st, !first, stepback, 0x7D);
    Ok(())
}

fn serialize_array(vm: &mut Vm, st: &mut State, o: &Obj) -> JsResult<()> {
    let stepback = enter(vm, st, o)?;
    let len_key = KEYS.with(|k| k.1.clone());
    let len_v = vm.get(o, &len_key)?;
    let len = vm.to_length(&len_v)? as u32;
    st.out.push(0x5B);
    let holder = Value::Obj(o.clone());
    let is_plain = plain(o);
    for i in 0..len {
        open_item(st, i == 0);
        let k = PropKey::Index(i);
        let v = get_fast(vm, o, &k, is_plain)?;
        if !serialize(vm, st, &holder, &k, v)? {
            push_ascii(&mut st.out, b"null");
        }
    }
    close(st, len > 0, stepback, 0x5D);
    Ok(())
}

fn build_allowed(vm: &mut Vm, list: &Obj) -> JsResult<crate::gc::root::Rooted<Vec<PropKey>>> {
    let len_v = vm.get_str(list, "length")?;
    let len = vm.to_length(&len_v)? as u32;
    let mut keys = crate::gc::root::Rooted::new(Vec::<PropKey>::new());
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
    let mut st = State { replacer: None, allowed: None, gap: Vec::new(), indent: Vec::new(), stack: crate::gc::root::Rooted::new(Vec::new()), out: StrBuf::new() };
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
        View::Str(s) => st.gap = s.repr().iter().take(10).collect(),
        _ => {}
    }
    let holder = if st.replacer.is_some() {
        let wrapper = vm.new_object();
        wrapper.set_raw("", arg(args, 0), crate::property::ALL);
        Value::Obj(wrapper)
    } else {
        Value::Undefined
    };
    let key = PropKey::name("");
    if serialize(vm, &mut st, &holder, &key, arg(args, 0))? {
        Ok(Value::Str(st.out.finish()))
    } else {
        Ok(Value::Undefined)
    }
}
