mod case;
mod pattern;
mod transform;

use crate::value::View;
use super::iterator::{define_iterator_proto, host_state};
use super::link_constructor;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, HIDDEN};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub use pattern::{get_substitution, MAX_STRING_LENGTH};
pub use transform::is_regexp;

pub fn this_str(vm: &mut Vm, this: &Value) -> JsResult<JsStr> {
    match this.view() {
        View::Str(s) => Ok(s.clone()),
        View::Undefined | View::Null => vm.type_error("String.prototype method called on null or undefined"),
        other => vm.to_string(&other.to_value()),
    }
}

fn this_string_value(vm: &mut Vm, this: &Value) -> JsResult<JsStr> {
    match this.view() {
        View::Str(s) => return Ok(s.clone()),
        View::Obj(o) => {
            if let Class::String(s) = &o.borrow().class {
                return Ok(s.clone());
            }
        }
        _ => {}
    }
    vm.type_error("String.prototype method called on incompatible receiver")
}

pub fn code_point_at(units: &[u16], i: usize) -> (u32, usize) {
    let c = units[i];
    if (0xD800..0xDC00).contains(&c) && i + 1 < units.len() && (0xDC00..0xE000).contains(&units[i + 1]) {
        let cp = 0x10000 + (((c as u32) - 0xD800) << 10) + (units[i + 1] as u32 - 0xDC00);
        return (cp, 2);
    }
    (c as u32, 1)
}

pub fn code_point_at_repr(r: crate::string::Repr<'_>, i: usize) -> (u32, usize) {
    match r {
        crate::string::Repr::L(b) => (b[i] as u32, 1),
        crate::string::Repr::W(u) => code_point_at(u, i),
    }
}

fn push_code_point(out: &mut Vec<u16>, cp: u32) {
    if cp >= 0x10000 {
        let c = cp - 0x10000;
        out.push(0xD800 + (c >> 10) as u16);
        out.push(0xDC00 + (c & 0x3FF) as u16);
    } else {
        out.push(cp as u16);
    }
}

struct StringIter {
    s: JsStr,
    pos: usize,
}

fn string_iterator(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let s = this_str(vm, this)?;
    let proto = vm.intr.protos.get("StringIterator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    Ok(Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(StringIter { s, pos: 0 })))))
}

thread_local! {
    static STR_NEXT: std::cell::Cell<Option<Obj>> = const { std::cell::Cell::new(None) };
}

pub fn iterator_of(vm: &Vm, s: &JsStr) -> Option<Value> {
    let sp = vm.intr.string_proto;
    if !crate::watch::intact(crate::watch::P_STR_ITER, || Some(sp), || PropKey::Sym(vm.sym.iterator.clone()), || vm.intr.protos.get("String.prototype[Symbol.iterator]").copied()) {
        return None;
    }
    let proto = vm.intr.protos.get("StringIterator.prototype")?;
    Some(Value::Obj(Obj::new(Some(*proto), Class::Host(Box::new(StringIter { s: s.clone(), pos: 0 })))))
}

pub fn step_fast(iter: &Value, next_fn: &Value) -> Option<JsResult<Option<Value>>> {
    let View::Obj(nf) = next_fn.view() else { return None };
    if !STR_NEXT.with(|c| c.get()).is_some_and(|g| g.ptr_eq(nf)) {
        return None;
    }
    host_state::<StringIter, _>(iter, |st| {
        if st.pos >= st.s.len() {
            return None;
        }
        let (_, n) = code_point_at_repr(st.s.repr(), st.pos);
        let piece = st.s.slice(st.pos, st.pos + n);
        st.pos += n;
        Some(Value::Str(piece))
    })
    .map(Ok)
}

fn string_iterator_next(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let step = host_state::<StringIter, _>(this, |st| {
        if st.pos >= st.s.len() {
            return None;
        }
        let (_, n) = code_point_at_repr(st.s.repr(), st.pos);
        let piece = st.s.slice(st.pos, st.pos + n);
        st.pos += n;
        Some(piece)
    });
    match step {
        None => vm.type_error("next method called on incompatible receiver"),
        Some(None) => Ok(vm.create_iter_result(Value::Undefined, true)),
        Some(Some(piece)) => Ok(vm.create_iter_result(Value::Str(piece), false)),
    }
}

fn from_char_code(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    if let [v] = args {
      if let Some(n) = v.as_num() {
        let n = &n;
        if *n >= 0.0 && *n < 256.0 && n.fract() == 0.0 {
            return Ok(Value::Str(JsStr::single(*n as u16)));
        }
      }
    }
    let mut units = Vec::with_capacity(args.len());
    for a in args {
        units.push(vm.to_uint32(a)? as u16);
    }
    Ok(Value::Str(JsStr::new(units)))
}

fn from_code_point(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let mut units = Vec::new();
    for a in args {
        let n = vm.to_number(a)?;
        if n.fract() != 0.0 || !(0.0..=1114111.0).contains(&n) {
            return vm.range_error(&format!("Invalid code point {}", crate::convert::number_to_jsstr(n)));
        }
        push_code_point(&mut units, n as u32);
    }
    Ok(Value::Str(JsStr::new(units)))
}

fn raw(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let cooked = vm.to_object(&arg(args, 0))?;
    let raw_value = vm.get_str(&cooked, "raw")?;
    let raw_obj = vm.to_object(&raw_value)?;
    let len_value = vm.get_str(&raw_obj, "length")?;
    let len = vm.to_length(&len_value)? as usize;
    let mut out: Vec<u16> = Vec::new();
    for i in 0..len {
        let seg = vm.get(&raw_obj, &PropKey::Index(i as u32))?;
        out.extend_from_slice(&vm.to_string(&seg)?.units());
        if i + 1 < len {
            if let Some(sub) = args.get(i + 1) {
                out.extend_from_slice(&vm.to_string(sub)?.units());
            }
        }
    }
    Ok(Value::Str(JsStr::new(out)))
}

fn construct(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let s = match (args.first(), nt) {
        (None, _) => JsStr::empty(),
        (Some(v), None) if v.is_sym() => super::symbol::descriptive_string(v.as_sym().unwrap()),
        (Some(v), _) => vm.to_string(v)?,
    };
    let Some(nt) = nt else {
        return Ok(Value::Str(s));
    };
    let default = vm.intr.string_proto.clone();
    let proto = vm.proto_from_constructor(nt, &default)?;
    let o = Obj::new(Some(proto), Class::String(s.clone()));
    o.set_raw("length", Value::Num(s.len() as f64), 0);
    Ok(Value::Obj(o))
}

pub fn init(vm: &mut Vm) {
    let proto = vm.intr.string_proto.clone();
    proto.set_raw("length", Value::Num(0.0), 0);
    let ctor = vm.native_ctor("String", 1, |vm, _, args, nt| construct(vm, args, nt));
    link_constructor(vm, "String", "String.prototype", &ctor, &proto);
    gate!("String__fromCharCode", vm, ctor, vm.def_fn(&ctor, "fromCharCode", 1, |vm, _, args, _| from_char_code(vm, args)));
    gate!("String__fromCodePoint", vm, ctor, vm.def_fn(&ctor, "fromCodePoint", 1, |vm, _, args, _| from_code_point(vm, args)));
    gate!("String__raw", vm, ctor, vm.def_fn(&ctor, "raw", 1, |vm, _, args, _| raw(vm, args)));
    vm.def_fn(&proto, "toString", 0, |vm, this, _, _| Ok(Value::Str(this_string_value(vm, this)?)));
    vm.def_fn(&proto, "valueOf", 0, |vm, this, _, _| Ok(Value::Str(this_string_value(vm, this)?)));
    let ip = define_iterator_proto(vm, "StringIterator.prototype", "String Iterator", string_iterator_next);
    if let Some(p) = ip.get_own(&PropKey::name("next")) {
        if let crate::property::Slot::Data(v) = p.into_slot() {
            if let View::Obj(f) = v.view() {
                vm.intr.protos.insert("StringIterator.next", *f);
                STR_NEXT.with(|c| c.set(Some(*f)));
            }
        }
    }
    let iter = vm.native_fn("[Symbol.iterator]", 0, |vm, this, _, _| string_iterator(vm, this));
    vm.intr.protos.insert("String.prototype[Symbol.iterator]", iter);
    let key = PropKey::Sym(vm.sym.iterator.clone());
    proto.borrow_mut().props.insert(key, Prop::data(Value::Obj(iter), HIDDEN));
    transform::init(vm, &proto);
    pattern::init(vm, &proto);
    case::init(vm, &proto);
}

impl crate::gc::trace::Trace for StringIter {
    fn trace(&self, t: &mut dyn crate::gc::trace::Tracer) {
        crate::gc::trace::Trace::trace(&self.s, t);
    }
}

crate::host_traced!(StringIter);
