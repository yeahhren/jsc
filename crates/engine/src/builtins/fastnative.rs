use crate::value::View;
use crate::object::{Class, FuncKind, Obj};
use crate::property::{PropKey, Slot};
use crate::string::JsStr;
use crate::value::Value;
use crate::vm::Vm;

type Fast = unsafe extern "C" fn(*mut Vm, *const Value, *const Value, u32, *mut Value) -> u32;

const DONE: u32 = 0;
const DECLINE: u32 = 2;

unsafe fn int_arg(args: *const Value, argc: u32, i: u32, default: f64) -> Option<f64> {
    if i >= argc {
        return Some(default);
    }
    match (&*args.add(i as usize)).view() {
        View::Undefined => Some(default),
        View::Num(n) if n.is_nan() => Some(0.0),
        View::Num(n) => Some(n.trunc()),
        _ => None,
    }
}

unsafe fn put(out: *mut Value, v: Value) -> u32 {
    std::ptr::write(out, v);
    DONE
}

unsafe extern "C" fn char_code_at(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    let Some(i) = int_arg(args, argc, 0, 0.0) else { return DECLINE };
    let v = if i >= 0.0 && i < s.len() as f64 { s.units()[i as usize] as f64 } else { f64::NAN };
    put(out, Value::Num(v))
}

unsafe extern "C" fn code_point_at(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    let Some(i) = int_arg(args, argc, 0, 0.0) else { return DECLINE };
    if i >= 0.0 && i < s.len() as f64 {
        put(out, Value::Num(super::string::code_point_at(s.units(), i as usize).0 as f64))
    } else {
        put(out, Value::Undefined)
    }
}

unsafe extern "C" fn char_at(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    let Some(i) = int_arg(args, argc, 0, 0.0) else { return DECLINE };
    let v = if i >= 0.0 && i < s.len() as f64 { JsStr::single(s.units()[i as usize]) } else { JsStr::empty() };
    put(out, Value::Str(v))
}

unsafe extern "C" fn slice(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    let len = s.len() as f64;
    let Some(a) = int_arg(args, argc, 0, 0.0) else { return DECLINE };
    let Some(b) = int_arg(args, argc, 1, len) else { return DECLINE };
    let rel = |x: f64| if x < 0.0 { (len + x).max(0.0) } else { x.min(len) };
    let (from, to) = (rel(a), rel(b));
    let v = if from >= to {
        JsStr::empty()
    } else if from == 0.0 && to == len {
        s.clone()
    } else {
        s.slice(from as usize, to as usize)
    };
    put(out, Value::Str(v))
}

unsafe extern "C" fn substring(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    let len = s.len() as f64;
    let Some(a) = int_arg(args, argc, 0, 0.0) else { return DECLINE };
    let Some(b) = int_arg(args, argc, 1, len) else { return DECLINE };
    let (a, b) = (a.max(0.0).min(len), b.max(0.0).min(len));
    let (from, to) = if a <= b { (a, b) } else { (b, a) };
    let v = if from == to {
        JsStr::empty()
    } else if from == 0.0 && to == len {
        s.clone()
    } else {
        s.slice(from as usize, to as usize)
    };
    put(out, Value::Str(v))
}

unsafe extern "C" fn index_of(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    if argc == 0 {
        return DECLINE;
    }
    let View::Str(needle) = (&*args).view() else { return DECLINE };
    let Some(pos) = int_arg(args, argc, 1, 0.0) else { return DECLINE };
    let (h, n) = (s.units(), needle.units());
    let from = pos.max(0.0).min(h.len() as f64) as usize;
    let found = if n.is_empty() {
        Some(from)
    } else if n.len() == 1 {
        h[from..].iter().position(|&c| c == n[0]).map(|i| i + from)
    } else if from + n.len() > h.len() {
        None
    } else {
        h[from..].windows(n.len()).position(|w| w == n).map(|i| i + from)
    };
    put(out, Value::Num(found.map_or(-1.0, |i| i as f64)))
}

unsafe extern "C" fn from_char_code(_: *mut Vm, _: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    if argc != 1 {
        return DECLINE;
    }
    match (&*args).view() {
        View::Num(n) if *n >= 0.0 && *n < 65536.0 && n.fract() == 0.0 => put(out, Value::Str(JsStr::single(*n as u16))),
        _ => DECLINE,
    }
}

unsafe extern "C" fn push(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Obj(o) = (&*this).view() else { return DECLINE };
    if argc != 1 {
        return DECLINE;
    }
    let mut d = o.borrow_mut();
    if !matches!(d.class, Class::Array) || !d.props.extensible || !d.props.array_push((*args).clone()) {
        return DECLINE;
    }
    let n = d.props.array_len().unwrap_or(0) as f64;
    drop(d);
    put(out, Value::Num(n))
}

unsafe extern "C" fn pop(_: *mut Vm, this: *const Value, _: *const Value, _: u32, out: *mut Value) -> u32 {
    let View::Obj(o) = (&*this).view() else { return DECLINE };
    let mut d = o.borrow_mut();
    if !matches!(d.class, Class::Array) {
        return DECLINE;
    }
    match d.props.array_pop() {
        Some(v) => {
            drop(d);
            put(out, v)
        }
        None => DECLINE,
    }
}

fn mark(obj: &Obj, name: &str, f: Fast) {
    let Some(p) = obj.get_own(&PropKey::from(name)) else { return };
    let Slot::Data(fv) = p.into_slot() else { return };
    let Some(fo) = fv.as_object() else { return };
    let b = fo.borrow();
    if let Class::Function(k) = &b.class {
        if let FuncKind::Native(n) = &**k {
            n.fast.set(f as usize);
        }
    }
}

pub fn install(vm: &mut Vm) {
    let strings = vm.intr.string_proto.clone();
    let arrays = vm.intr.array_proto.clone();
    let table: [(&str, Fast); 6] = [
        ("charCodeAt", char_code_at),
        ("codePointAt", code_point_at),
        ("charAt", char_at),
        ("slice", slice),
        ("substring", substring),
        ("indexOf", index_of),
    ];
    for (name, f) in table {
        mark(&strings, name, f);
    }
    inline_id(&strings, "charCodeAt", 30);
    mark(&arrays, "push", push);
    inline_id(&arrays, "push", 32);
    mark(&arrays, "pop", pop);
    if let Some(ctor) = vm.intr.ctors.get("String").cloned() {
        mark(&ctor, "fromCharCode", from_char_code);
        inline_id(&ctor, "fromCharCode", 31);
    }
}

fn inline_id(obj: &Obj, name: &str, id: u8) {
    let Some(p) = obj.get_own(&PropKey::from(name)) else { return };
    let Slot::Data(fv) = p.into_slot() else { return };
    let Some(fo) = fv.as_object() else { return };
    let b = fo.borrow();
    if let Class::Function(k) = &b.class {
        if let FuncKind::Native(n) = &**k {
            n.intr.set(id);
        }
    }
}
