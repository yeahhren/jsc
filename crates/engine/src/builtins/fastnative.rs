use crate::value::View;
use crate::convert::{same_value_zero, strict_equals};
use crate::elems::Elems;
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
        View::Num(n) if n >= 0.0 && n < 65536.0 && n.fract() == 0.0 => put(out, Value::Str(JsStr::single(n as u16))),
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


unsafe fn arr_of<'a>(this: *const Value) -> Option<&'a Obj> {
    match (&*this).view() {
        View::Obj(o) => Some(o),
        _ => None,
    }
}

fn rel_index(x: f64, len: f64) -> f64 {
    if x < 0.0 {
        (len + x).max(0.0)
    } else {
        x.min(len)
    }
}

fn int_needle(n: f64) -> Option<i32> {
    if n == 0.0 {
        Some(0)
    } else {
        crate::elems::as_i32(n)
    }
}

unsafe extern "C" fn arr_index_of(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(o) = arr_of(this) else { return DECLINE };
    if argc == 0 {
        return DECLINE;
    }
    let Some(from) = int_arg(args, argc, 1, 0.0) else { return DECLINE };
    let d = o.borrow();
    if !matches!(d.class, Class::Array) || d.props.is_sparse() {
        return DECLINE;
    }
    let e = d.props.elems();
    let len = e.len();
    let start = rel_index(from, len as f64) as usize;
    let needle = &*args;
    let found = match (e.f64s(), needle.view()) {
        (Some(xs), View::Num(n)) => {
            xs[start..].iter().position(|&x| x == n).map(|i| i + start)
        }
        (None, View::Num(n)) if e.i32s().is_some() => {
            let xs = e.i32s().unwrap_or(&[]);
            match int_needle(n) {
                Some(k) => xs[start..].iter().position(|&x| x == k).map(|i| i + start),
                None => None,
            }
        }
        _ => {
            let mut r = None;
            for i in start..len {
                if let Some(v) = e.get(i) {
                    if strict_equals(&v, needle) {
                        r = Some(i);
                        break;
                    }
                }
            }
            r
        }
    };
    drop(d);
    put(out, Value::Num(found.map_or(-1.0, |i| i as f64)))
}

unsafe extern "C" fn arr_last_index_of(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(o) = arr_of(this) else { return DECLINE };
    if argc != 1 {
        return DECLINE;
    }
    let d = o.borrow();
    if !matches!(d.class, Class::Array) || d.props.is_sparse() || !d.props.array_plain() {
        return DECLINE;
    }
    let e = d.props.elems();
    let needle = &*args;
    let mut found = -1.0;
    for i in (0..e.len()).rev() {
        if let Some(v) = e.get(i) {
            if strict_equals(&v, needle) {
                found = i as f64;
                break;
            }
        }
    }
    drop(d);
    put(out, Value::Num(found))
}

unsafe extern "C" fn arr_includes(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(o) = arr_of(this) else { return DECLINE };
    if argc == 0 {
        return DECLINE;
    }
    let Some(from) = int_arg(args, argc, 1, 0.0) else { return DECLINE };
    let d = o.borrow();
    if !matches!(d.class, Class::Array) || d.props.is_sparse() || !d.props.array_plain() {
        return DECLINE;
    }
    let e = d.props.elems();
    let len = e.len();
    let start = rel_index(from, len as f64) as usize;
    let needle = &*args;
    let hit = match (e.f64s(), needle.view()) {
        (Some(xs), View::Num(n)) => {
            if n.is_nan() {
                xs[start..].iter().any(|x| x.is_nan() && x.to_bits() != crate::elems::HOLE_BITS)
            } else {
                xs[start..].iter().any(|&x| x == n)
            }
        }
        (None, View::Num(n)) if e.i32s().is_some() => {
            let xs = e.i32s().unwrap_or(&[]);
            match int_needle(n) {
                Some(k) => xs[start..].iter().any(|&x| x == k),
                None => false,
            }
        }
        _ => {
            let undef = needle.is_undefined();
            let mut r = false;
            for i in start..len {
                match e.get(i) {
                    Some(v) => {
                        if same_value_zero(&v, needle) {
                            r = true;
                            break;
                        }
                    }
                    None if undef => return DECLINE,
                    None => {}
                }
            }
            r
        }
    };
    drop(d);
    put(out, Value::Bool(hit))
}

unsafe extern "C" fn arr_at(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(o) = arr_of(this) else { return DECLINE };
    let Some(i) = int_arg(args, argc, 0, 0.0) else { return DECLINE };
    let d = o.borrow();
    if !matches!(d.class, Class::Array) || d.props.is_sparse() || !d.props.array_plain() {
        return DECLINE;
    }
    let e = d.props.elems();
    let len = e.len() as f64;
    let k = if i < 0.0 { len + i } else { i };
    if k < 0.0 || k >= len {
        drop(d);
        return put(out, Value::Undefined);
    }
    match e.get(k as usize) {
        Some(v) => {
            drop(d);
            put(out, v)
        }
        None => DECLINE,
    }
}

unsafe fn plain_array(vm: *mut Vm, o: &Obj) -> bool {
    let d = o.borrow();
    matches!(d.class, Class::Array) && d.props.array_plain() && d.proto.as_ref().is_some_and(|p| p.ptr_eq(&(*vm).intr.array_proto))
}

unsafe fn finish_array(vm: *mut Vm, out_elems: Elems, n: usize, out: *mut Value) -> u32 {
    let arr = (*vm).new_array(Vec::new());
    let _ = arr.borrow_mut().props.array_install_elems(out_elems, n as f64);
    put(out, Value::Obj(arr))
}

unsafe extern "C" fn arr_slice(vm: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(o) = arr_of(this) else { return DECLINE };
    if !plain_array(vm, o) {
        return DECLINE;
    }
    let d = o.borrow();
    let e = d.props.elems();
    let len = e.len() as f64;
    let Some(a) = int_arg(args, argc, 0, 0.0) else { return DECLINE };
    let Some(b) = int_arg(args, argc, 1, len) else { return DECLINE };
    let from = rel_index(a, len) as usize;
    let to = rel_index(b, len) as usize;
    let mut res = Elems::default();
    if to > from {
        res.append_range(e, from, to);
    }
    let n = to.saturating_sub(from);
    drop(d);
    finish_array(vm, res, n, out)
}

unsafe extern "C" fn arr_concat(vm: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(o) = arr_of(this) else { return DECLINE };
    if !plain_array(vm, o) {
        return DECLINE;
    }
    for i in 0..argc as usize {
        match (&*args.add(i)).view() {
            View::Obj(x) => {
                if !plain_array(vm, x) {
                    return DECLINE;
                }
            }
            View::Num(_) | View::Bool(_) | View::Str(_) | View::Undefined | View::Null => {}
            _ => return DECLINE,
        }
    }
    let mut res = Elems::default();
    {
        let d = o.borrow();
        let e = d.props.elems();
        res.append_range(e, 0, e.len());
    }
    for i in 0..argc as usize {
        let a = &*args.add(i);
        match a.view() {
            View::Obj(x) => {
                if x.ptr_eq(o) {
                    let d = o.borrow();
                    let e = d.props.elems();
                    let n = e.len();
                    let mut tmp = Elems::default();
                    tmp.append_range(e, 0, n);
                    res.append_range(&tmp, 0, n);
                } else {
                    let d = x.borrow();
                    let e = d.props.elems();
                    res.append_range(e, 0, e.len());
                }
            }
            _ => res.push(a.clone()),
        }
    }
    let n = res.len();
    finish_array(vm, res, n, out)
}

unsafe extern "C" fn arr_reverse(vm: *mut Vm, this: *const Value, _: *const Value, _: u32, out: *mut Value) -> u32 {
    let Some(o) = arr_of(this) else { return DECLINE };
    if !plain_array(vm, o) {
        return DECLINE;
    }
    {
        let mut d = o.borrow_mut();
        if !d.props.extensible {
            return DECLINE;
        }
        d.props.elems_mut().reverse();
    }
    put(out, (*this).clone())
}

unsafe extern "C" fn arr_shift(_: *mut Vm, this: *const Value, _: *const Value, _: u32, out: *mut Value) -> u32 {
    let Some(o) = arr_of(this) else { return DECLINE };
    let mut d = o.borrow_mut();
    if !matches!(d.class, Class::Array) {
        return DECLINE;
    }
    match d.props.array_shift() {
        Some(v) => {
            drop(d);
            put(out, v)
        }
        None => DECLINE,
    }
}

unsafe extern "C" fn arr_fill(vm: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some(o) = arr_of(this) else { return DECLINE };
    if argc == 0 || !plain_array(vm, o) {
        return DECLINE;
    }
    let len = o.borrow().props.elems().len() as f64;
    let Some(a) = int_arg(args, argc, 1, 0.0) else { return DECLINE };
    let Some(b) = int_arg(args, argc, 2, len) else { return DECLINE };
    let from = rel_index(a, len) as usize;
    let to = rel_index(b, len) as usize;
    {
        let mut d = o.borrow_mut();
        if !d.props.extensible {
            return DECLINE;
        }
        let v = &*args;
        let e = d.props.elems_mut();
        if to > from {
            e.fill(from, to, v);
        }
    }
    put(out, (*this).clone())
}

unsafe extern "C" fn arr_is_array(_: *mut Vm, _: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    if argc == 0 {
        return put(out, Value::Bool(false));
    }
    match (&*args).view() {
        View::Obj(o) => match &o.borrow().class {
            Class::Array => put(out, Value::Bool(true)),
            Class::Ordinary | Class::Function(_) => put(out, Value::Bool(false)),
            _ => DECLINE,
        },
        _ => put(out, Value::Bool(false)),
    }
}

unsafe extern "C" fn num_is_integer(_: *mut Vm, _: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let r = argc > 0 && matches!((&*args).view(), View::Num(n) if n.is_finite() && n.fract() == 0.0);
    put(out, Value::Bool(r))
}

unsafe extern "C" fn num_is_safe_integer(_: *mut Vm, _: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let r = argc > 0 && matches!((&*args).view(), View::Num(n) if n.is_finite() && n.fract() == 0.0 && n.abs() <= 9007199254740991.0);
    put(out, Value::Bool(r))
}

unsafe extern "C" fn num_is_finite(_: *mut Vm, _: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let r = argc > 0 && matches!((&*args).view(), View::Num(n) if n.is_finite());
    put(out, Value::Bool(r))
}

unsafe extern "C" fn num_is_nan(_: *mut Vm, _: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let r = argc > 0 && matches!((&*args).view(), View::Num(n) if n.is_nan());
    put(out, Value::Bool(r))
}

fn is_ws(c: u16) -> bool {
    matches!(c, 9..=13 | 32 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff)
}

unsafe fn trim_with(this: *const Value, out: *mut Value, front: bool, back: bool) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    let u = s.units();
    let mut a = 0;
    let mut b = u.len();
    if front {
        while a < b && is_ws(u[a]) {
            a += 1;
        }
    }
    if back {
        while b > a && is_ws(u[b - 1]) {
            b -= 1;
        }
    }
    let v = if a == 0 && b == u.len() {
        s.clone()
    } else if a == b {
        JsStr::empty()
    } else {
        s.slice(a, b)
    };
    put(out, Value::Str(v))
}

unsafe extern "C" fn str_trim(_: *mut Vm, this: *const Value, _: *const Value, _: u32, out: *mut Value) -> u32 {
    trim_with(this, out, true, true)
}

unsafe extern "C" fn str_trim_start(_: *mut Vm, this: *const Value, _: *const Value, _: u32, out: *mut Value) -> u32 {
    trim_with(this, out, true, false)
}

unsafe extern "C" fn str_trim_end(_: *mut Vm, this: *const Value, _: *const Value, _: u32, out: *mut Value) -> u32 {
    trim_with(this, out, false, true)
}

unsafe fn needle_args<'a>(this: *const Value, args: *const Value, argc: u32) -> Option<(&'a [u16], &'a [u16])> {
    let View::Str(s) = (&*this).view() else { return None };
    if argc == 0 {
        return None;
    }
    let View::Str(n) = (&*args).view() else { return None };
    Some((s.units(), n.units()))
}

unsafe extern "C" fn str_starts_with(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some((h, n)) = needle_args(this, args, argc) else { return DECLINE };
    let Some(pos) = int_arg(args, argc, 1, 0.0) else { return DECLINE };
    let from = pos.max(0.0).min(h.len() as f64) as usize;
    put(out, Value::Bool(h[from..].starts_with(n)))
}

unsafe extern "C" fn str_ends_with(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some((h, n)) = needle_args(this, args, argc) else { return DECLINE };
    let Some(end) = int_arg(args, argc, 1, h.len() as f64) else { return DECLINE };
    let to = end.max(0.0).min(h.len() as f64) as usize;
    put(out, Value::Bool(h[..to].ends_with(n)))
}

unsafe extern "C" fn str_includes(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let Some((h, n)) = needle_args(this, args, argc) else { return DECLINE };
    let Some(pos) = int_arg(args, argc, 1, 0.0) else { return DECLINE };
    let from = pos.max(0.0).min(h.len() as f64) as usize;
    let hay = &h[from..];
    let hit = if n.is_empty() {
        true
    } else if n.len() == 1 {
        hay.contains(&n[0])
    } else {
        hay.windows(n.len()).any(|w| w == n)
    };
    put(out, Value::Bool(hit))
}

unsafe extern "C" fn str_last_index_of(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    if argc != 1 {
        return DECLINE;
    }
    let Some((h, n)) = needle_args(this, args, argc) else { return DECLINE };
    let r = if n.is_empty() {
        Some(h.len())
    } else if n.len() > h.len() {
        None
    } else {
        h.windows(n.len()).rposition(|w| w == n)
    };
    put(out, Value::Num(r.map_or(-1.0, |i| i as f64)))
}

unsafe extern "C" fn str_at(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    let Some(i) = int_arg(args, argc, 0, 0.0) else { return DECLINE };
    let len = s.len() as f64;
    let k = if i < 0.0 { len + i } else { i };
    if k < 0.0 || k >= len {
        return put(out, Value::Undefined);
    }
    put(out, Value::Str(JsStr::single(s.units()[k as usize])))
}

unsafe fn case_map(this: *const Value, out: *mut Value, upper: bool) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    let u = s.units();
    if u.iter().any(|&c| c >= 128) {
        return DECLINE;
    }
    let changed = if upper { u.iter().any(|&c| (b'a' as u16..=b'z' as u16).contains(&c)) } else { u.iter().any(|&c| (b'A' as u16..=b'Z' as u16).contains(&c)) };
    if !changed {
        return put(out, Value::Str(s.clone()));
    }
    let v: Vec<u16> = u
        .iter()
        .map(|&c| {
            if upper && (b'a' as u16..=b'z' as u16).contains(&c) {
                c - 32
            } else if !upper && (b'A' as u16..=b'Z' as u16).contains(&c) {
                c + 32
            } else {
                c
            }
        })
        .collect();
    put(out, Value::Str(JsStr::new(v)))
}

unsafe extern "C" fn str_to_lower(_: *mut Vm, this: *const Value, _: *const Value, _: u32, out: *mut Value) -> u32 {
    case_map(this, out, false)
}

unsafe extern "C" fn str_to_upper(_: *mut Vm, this: *const Value, _: *const Value, _: u32, out: *mut Value) -> u32 {
    case_map(this, out, true)
}

unsafe extern "C" fn str_repeat(_: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    let Some(n) = int_arg(args, argc, 0, 0.0) else { return DECLINE };
    if n < 0.0 || n * s.len() as f64 > 268435456.0 {
        return DECLINE;
    }
    let n = n as usize;
    if n == 0 || s.is_empty() {
        return put(out, Value::Str(JsStr::empty()));
    }
    let mut v: Vec<u16> = Vec::with_capacity(s.len() * n);
    for _ in 0..n {
        v.extend_from_slice(s.units());
    }
    put(out, Value::Str(JsStr::new(v)))
}

unsafe extern "C" fn str_split(vm: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Str(s) = (&*this).view() else { return DECLINE };
    if argc != 1 {
        return DECLINE;
    }
    let View::Str(sep) = (&*args).view() else { return DECLINE };
    let (h, p) = (s.units(), sep.units());
    let mut parts: Vec<Value> = Vec::new();
    if p.is_empty() {
        for &c in h {
            parts.push(Value::Str(JsStr::single(c)));
        }
    } else {
        let mut start = 0;
        let mut i = 0;
        while i + p.len() <= h.len() {
            if h[i] == p[0] && &h[i..i + p.len()] == p {
                parts.push(Value::Str(s.slice(start, i)));
                i += p.len();
                start = i;
            } else {
                i += 1;
            }
        }
        parts.push(Value::Str(s.slice(start, h.len())));
    }
    let arr = (*vm).new_array(parts);
    put(out, Value::Obj(arr))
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

pub const HOF_NAMES: [&str; 8] = ["map", "filter", "forEach", "reduce", "some", "every", "find", "findIndex"];

pub fn hof_guard(vm: &mut Vm, recv: &Value, id: u32) -> bool {
    let Some(name) = HOF_NAMES.get(id as usize) else { return false };
    let View::Obj(o) = recv.view() else { return false };
    if !unsafe { plain_array(vm as *mut Vm, o) } {
        return false;
    }
    let Some(want) = vm.intr.protos.get(hof_key(id)) else { return false };
    let ap = &vm.intr.array_proto;
    if !ap.borrow().props.no_indexed() || !vm.intr.object_proto.borrow().props.no_indexed() {
        return false;
    }
    let Some(p) = ap.get_own(&PropKey::from(*name)) else { return false };
    let Slot::Data(fv) = p.into_slot() else { return false };
    match fv.view() {
        View::Obj(f) if f.ptr_eq(want) => {}
        _ => return false,
    }
    if id < 2 {
        let Some(ctor) = vm.intr.ctors.get("Array") else { return false };
        let Some(p) = ap.get_own(&PropKey::from("constructor")) else { return false };
        let Slot::Data(cv) = p.into_slot() else { return false };
        if !matches!(cv.view(), View::Obj(c) if c.ptr_eq(ctor)) {
            return false;
        }
        let Some(want) = vm.intr.protos.get("Array.species") else { return false };
        let key = PropKey::Sym(vm.sym.species.clone());
        let d = ctor.borrow();
        match d.props.get(&key) {
            Some(crate::property::PropRef::Stored(p)) => match p.slot() {
                crate::property::SlotRef::Accessor(a) if a.get.as_ref().is_some_and(|g| g.ptr_eq(want)) => {}
                _ => return false,
            },
            _ => return false,
        }
    }
    true
}

fn hof_key(id: u32) -> &'static str {
    match id {
        0 => "Array.prototype.map",
        1 => "Array.prototype.filter",
        2 => "Array.prototype.forEach",
        3 => "Array.prototype.reduce",
        4 => "Array.prototype.some",
        5 => "Array.prototype.every",
        6 => "Array.prototype.find",
        _ => "Array.prototype.findIndex",
    }
}

fn register_hofs(vm: &mut Vm) {
    let arrays = vm.intr.array_proto.clone();
    for (i, name) in HOF_NAMES.iter().enumerate() {
        let Some(p) = arrays.get_own(&PropKey::from(*name)) else { continue };
        let Slot::Data(fv) = p.into_slot() else { continue };
        if let View::Obj(f) = fv.view() {
            vm.intr.protos.insert(hof_key(i as u32), f.clone());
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
    register_hofs(vm);
    inline_id(&strings, "charCodeAt", 30);
    mark(&arrays, "push", push);
    inline_id(&arrays, "push", 32);
    mark(&arrays, "pop", pop);
    let array_table: [(&str, Fast); 9] = [
        ("indexOf", arr_index_of),
        ("lastIndexOf", arr_last_index_of),
        ("includes", arr_includes),
        ("at", arr_at),
        ("slice", arr_slice),
        ("concat", arr_concat),
        ("reverse", arr_reverse),
        ("shift", arr_shift),
        ("fill", arr_fill),
    ];
    for (name, f) in array_table {
        mark(&arrays, name, f);
    }
    let string_table: [(&str, Fast); 12] = [
        ("trim", str_trim),
        ("trimStart", str_trim_start),
        ("trimEnd", str_trim_end),
        ("startsWith", str_starts_with),
        ("endsWith", str_ends_with),
        ("includes", str_includes),
        ("lastIndexOf", str_last_index_of),
        ("at", str_at),
        ("toLowerCase", str_to_lower),
        ("toUpperCase", str_to_upper),
        ("repeat", str_repeat),
        ("split", str_split),
    ];
    for (name, f) in string_table {
        mark(&strings, name, f);
    }
    if let Some(ctor) = vm.intr.ctors.get("Array").cloned() {
        mark(&ctor, "isArray", arr_is_array);
    }
    if let Some(ctor) = vm.intr.ctors.get("Object").cloned() {
        for (name, f) in super::object::fast_entries() {
            mark(&ctor, name, f);
        }
    }
    if let Some(ctor) = vm.intr.ctors.get("Number").cloned() {
        mark(&ctor, "isInteger", num_is_integer);
        mark(&ctor, "isSafeInteger", num_is_safe_integer);
        mark(&ctor, "isFinite", num_is_finite);
        mark(&ctor, "isNaN", num_is_nan);
    }
    if let Some(ctor) = vm.intr.ctors.get("String").cloned() {
        mark(&ctor, "fromCharCode", from_char_code);
        inline_id(&ctor, "fromCharCode", 31);
    }
    if let Some(p) = vm.intr.regexp_proto.clone() {
        for (name, f) in super::regexp::fast_entries() {
            mark(&p, name, f);
        }
    }
    for (proto, name, f) in super::collections::fast::entries() {
        if let Some(p) = vm.intr.protos.get(proto).cloned() {
            mark(&p, name, f);
        }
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
