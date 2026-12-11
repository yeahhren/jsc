use super::{call_original, mkdecl, finish, lower as l, out, val, view, Decl, Eff, Entry, Holder, Ty};
use crate::convert::{same_value_zero, strict_equals, to_int32_f64, to_uint32_f64};
use crate::object::Class;
use crate::string::JsStr;
use crate::value::{Value, View, UNDEFINED_BITS};
use crate::vm::Vm;
use std::cell::Cell;

const P: Eff = Eff::PURE;
const A: Eff = Eff::ALLOCS;
const J: Eff = Eff::CALLS_JS;
const RAND: Eff = Eff::SIDE;
const MR: Eff = Eff::READS.with(Eff::THROWS).with(Eff::GC);
const PJ: Eff = Eff::ALLOCS.with(Eff::THROWS).with(Eff::GC);
const MW: Eff = Eff::READS.with(Eff::WRITES).with(Eff::THROWS).with(Eff::GC);

macro_rules! unary {
    ($($sym:ident => $f:expr;)*) => {
        $(
            #[no_mangle]
            pub unsafe extern "C" fn $sym(_: *mut Vm, x: f64) -> f64 {
                let f: fn(f64) -> f64 = $f;
                f(x)
            }
        )*
    };
}

macro_rules! binary {
    ($($sym:ident => $f:expr;)*) => {
        $(
            #[no_mangle]
            pub unsafe extern "C" fn $sym(_: *mut Vm, x: f64, y: f64) -> f64 {
                let f: fn(f64, f64) -> f64 = $f;
                f(x, y)
            }
        )*
    };
}

unary! {
    ov_tni_math_abs => f64::abs;
    ov_tni_math_acos => f64::acos;
    ov_tni_math_acosh => f64::acosh;
    ov_tni_math_asin => f64::asin;
    ov_tni_math_asinh => f64::asinh;
    ov_tni_math_atan => f64::atan;
    ov_tni_math_atanh => f64::atanh;
    ov_tni_math_cbrt => f64::cbrt;
    ov_tni_math_ceil => f64::ceil;
    ov_tni_math_cos => f64::cos;
    ov_tni_math_cosh => f64::cosh;
    ov_tni_math_exp => f64::exp;
    ov_tni_math_expm1 => f64::exp_m1;
    ov_tni_math_floor => f64::floor;
    ov_tni_math_log => f64::ln;
    ov_tni_math_log1p => f64::ln_1p;
    ov_tni_math_log10 => f64::log10;
    ov_tni_math_log2 => f64::log2;
    ov_tni_math_round => crate::builtins::math::js_round;
    ov_tni_math_sign => crate::builtins::math::js_sign;
    ov_tni_math_sin => f64::sin;
    ov_tni_math_sinh => f64::sinh;
    ov_tni_math_sqrt => f64::sqrt;
    ov_tni_math_tan => f64::tan;
    ov_tni_math_tanh => f64::tanh;
    ov_tni_math_trunc => f64::trunc;
    ov_tni_math_fround => |x| x as f32 as f64;
    ov_tni_math_f16round => crate::builtins::typedarray::round_to_f16;
    ov_tni_math_clz32 => |x| to_uint32_f64(x).leading_zeros() as f64;
    ov_tni_math_max1 => |x| x;
    ov_tni_math_min1 => |x| x;
    ov_tni_math_hypot1 => f64::abs;
}

binary! {
    ov_tni_math_atan2 => f64::atan2;
    ov_tni_math_pow => crate::arith::js_pow;
    ov_tni_math_imul => |x, y| to_int32_f64(x).wrapping_mul(to_int32_f64(y)) as f64;
    ov_tni_math_max2 => max2;
    ov_tni_math_min2 => min2;
    ov_tni_math_hypot2 => |x, y| hypot(&[x, y]);
}

pub fn max2(x: f64, y: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x == 0.0 && y == 0.0 {
        return if x.is_sign_negative() { y } else { x };
    }
    if x > y {
        x
    } else {
        y
    }
}

pub fn min2(x: f64, y: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x == 0.0 && y == 0.0 {
        return if x.is_sign_negative() { x } else { y };
    }
    if x < y {
        x
    } else {
        y
    }
}

fn hypot(xs: &[f64]) -> f64 {
    if xs.iter().any(|v| v.is_infinite()) {
        return f64::INFINITY;
    }
    if xs.iter().any(|v| v.is_nan()) {
        return f64::NAN;
    }
    let max = xs.iter().fold(0f64, |m, v| m.max(v.abs()));
    if max == 0.0 {
        return 0.0;
    }
    let sum: f64 = xs.iter().map(|v| (v / max) * (v / max)).sum();
    sum.sqrt() * max
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_math_max3(_: *mut Vm, x: f64, y: f64, z: f64) -> f64 {
    max2(max2(x, y), z)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_math_min3(_: *mut Vm, x: f64, y: f64, z: f64) -> f64 {
    min2(min2(x, y), z)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_math_hypot3(_: *mut Vm, x: f64, y: f64, z: f64) -> f64 {
    hypot(&[x, y, z])
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_math_max0(_: *mut Vm) -> f64 {
    f64::NEG_INFINITY
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_math_min0(_: *mut Vm) -> f64 {
    f64::INFINITY
}

thread_local! {
    static RNG: Cell<u64> = Cell::new({
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x9E37_79B9_7F4A_7C15);
        (nanos ^ 0x5DEE_CE66_D1CE_4E5B) | 1
    });
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_math_random(_: *mut Vm) -> f64 {
    RNG.with(|s| {
        let mut x = s.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.set(x);
        (x >> 11) as f64 / (1u64 << 53) as f64
    })
}

fn integral(n: f64) -> bool {
    n.is_finite() && n.trunc() == n
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_num_is_nan(_: *mut Vm, v: u64) -> i32 {
    matches!(view(&v), View::Num(n) if n.is_nan()) as i32
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_num_is_finite(_: *mut Vm, v: u64) -> i32 {
    matches!(view(&v), View::Num(n) if n.is_finite()) as i32
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_num_is_integer(_: *mut Vm, v: u64) -> i32 {
    matches!(view(&v), View::Num(n) if integral(n)) as i32
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_num_is_safe_integer(_: *mut Vm, v: u64) -> i32 {
    matches!(view(&v), View::Num(n) if integral(n) && n.abs() <= 9007199254740991.0) as i32
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_global_is_nan(_: *mut Vm, x: f64) -> i32 {
    x.is_nan() as i32
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_global_is_finite(_: *mut Vm, x: f64) -> i32 {
    x.is_finite() as i32
}

unsafe fn sref(w: &u64) -> &JsStr {
    &*(w as *const u64 as *const JsStr)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_parse_float(_: *mut Vm, s: u64) -> f64 {
    crate::builtins::number::parse_float_str(sref(&s))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_parse_int(_: *mut Vm, s: u64) -> f64 {
    crate::builtins::number::parse_int_str(sref(&s), 0)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_parse_int_radix(_: *mut Vm, s: u64, r: f64) -> f64 {
    crate::builtins::number::parse_int_str(sref(&s), to_int32_f64(r))
}

fn to_int(x: f64) -> f64 {
    if x.is_nan() {
        0.0
    } else {
        x.trunc() + 0.0
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_char_code_at(_: *mut Vm, s: u64, i: f64) -> f64 {
    let s = sref(&s);
    let k = to_int(i);
    if k >= 0.0 && k < s.len() as f64 {
        s.at(k as usize) as f64
    } else {
        f64::NAN
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_char_at(_: *mut Vm, s: u64, i: f64) -> u64 {
    let s = sref(&s);
    let k = to_int(i);
    if k >= 0.0 && k < s.len() as f64 {
        out(Value::Str(JsStr::single(s.at(k as usize))))
    } else {
        out(Value::Str(JsStr::empty()))
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_code_point_at(_: *mut Vm, s: u64, i: f64) -> u64 {
    let s = sref(&s);
    let k = to_int(i);
    if k >= 0.0 && k < s.len() as f64 {
        out(super::number(crate::builtins::string::code_point_at_repr(s.repr(), k as usize).0 as f64))
    } else {
        UNDEFINED_BITS
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_at(_: *mut Vm, s: u64, i: f64) -> u64 {
    let s = sref(&s);
    let len = s.len() as f64;
    let r = to_int(i);
    let k = if r < 0.0 { len + r } else { r };
    if k >= 0.0 && k < len {
        out(Value::Str(JsStr::single(s.at(k as usize))))
    } else {
        UNDEFINED_BITS
    }
}

fn clamp_pos(x: f64, len: usize) -> usize {
    to_int(x).max(0.0).min(len as f64) as usize
}

unsafe fn find(s: u64, n: u64, p: Option<f64>) -> Option<usize> {
    let (h, n) = (sref(&s), sref(&n));
    let from = p.map_or(0, |p| clamp_pos(p, h.len()));
    h.repr().find(n.repr(), from)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_index_of(_: *mut Vm, s: u64, n: u64) -> f64 {
    find(s, n, None).map_or(-1.0, |i| i as f64)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_index_of2(_: *mut Vm, s: u64, n: u64, p: f64) -> f64 {
    find(s, n, Some(p)).map_or(-1.0, |i| i as f64)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_includes(_: *mut Vm, s: u64, n: u64) -> i32 {
    find(s, n, None).is_some() as i32
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_includes2(_: *mut Vm, s: u64, n: u64, p: f64) -> i32 {
    find(s, n, Some(p)).is_some() as i32
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_starts_with(_: *mut Vm, s: u64, n: u64) -> i32 {
    sref(&s).repr().starts_with(sref(&n).repr(), 0) as i32
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_starts_with2(_: *mut Vm, s: u64, n: u64, p: f64) -> i32 {
    let h = sref(&s);
    h.repr().starts_with(sref(&n).repr(), clamp_pos(p, h.len())) as i32
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_ends_with(_: *mut Vm, s: u64, n: u64) -> i32 {
    let (h, n) = (sref(&s), sref(&n));
    (n.len() <= h.len() && h.repr().starts_with(n.repr(), h.len() - n.len())) as i32
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_ends_with2(_: *mut Vm, s: u64, n: u64, p: f64) -> i32 {
    let (h, n) = (sref(&s), sref(&n));
    let e = clamp_pos(p, h.len());
    (n.len() <= e && h.repr().starts_with(n.repr(), e - n.len())) as i32
}

fn substr(s: &JsStr, from: usize, to: usize) -> u64 {
    let v = if from >= to {
        JsStr::empty()
    } else if from == 0 && to == s.len() {
        s.clone()
    } else {
        s.slice(from, to)
    };
    out(Value::Str(v))
}

fn rel(x: f64, len: usize) -> usize {
    let n = to_int(x);
    let l = len as f64;
    (if n < 0.0 { (l + n).max(0.0) } else { n.min(l) }) as usize
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_slice(_: *mut Vm, s: u64, a: f64) -> u64 {
    let s = sref(&s);
    substr(s, rel(a, s.len()), s.len())
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_slice2(_: *mut Vm, s: u64, a: f64, b: f64) -> u64 {
    let s = sref(&s);
    substr(s, rel(a, s.len()), rel(b, s.len()))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_substring(_: *mut Vm, s: u64, a: f64) -> u64 {
    let s = sref(&s);
    substr(s, clamp_pos(a, s.len()), s.len())
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_str_substring2(_: *mut Vm, s: u64, a: f64, b: f64) -> u64 {
    let s = sref(&s);
    let (x, y) = (clamp_pos(a, s.len()), clamp_pos(b, s.len()));
    substr(s, x.min(y), x.max(y))
}

const fn id_of(sym: &str) -> usize {
    let mut i = 0;
    while i < TABLE_SYMS.len() {
        if eq(TABLE_SYMS[i], sym) {
            return i;
        }
        i += 1;
    }
    usize::MAX
}

const fn eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

const ARR_PUSH: usize = id_of("ov_tni_arr_push");
const ARR_POP: usize = id_of("ov_tni_arr_pop");
const ARR_INDEX_OF: usize = id_of("ov_tni_arr_index_of");
const ARR_INDEX_OF2: usize = id_of("ov_tni_arr_index_of2");
const ARR_INCLUDES: usize = id_of("ov_tni_arr_includes");
const ARR_INCLUDES2: usize = id_of("ov_tni_arr_includes2");

unsafe fn plain_array<'a>(o: &'a u64) -> Option<&'a crate::object::Obj> {
    let v = val(o);
    let ob = v.as_object()?;
    matches!(ob.borrow().class, Class::Array).then_some(ob)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_arr_push(vm: *mut Vm, o: u64, v: u64) -> u64 {
    if let Some(ob) = plain_array(&o) {
        let mut d = ob.borrow_mut();
        if d.props.extensible && d.props.array_push(val(&v).clone()) {
            let n = d.props.array_len().unwrap_or(0) as f64;
            return out(super::number(n));
        }
    }
    let args = [val(&v).clone()];
    finish(vm, call_original(&mut *vm, ARR_PUSH, val(&o), &args))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_arr_pop(vm: *mut Vm, o: u64) -> u64 {
    if let Some(ob) = plain_array(&o) {
        let mut d = ob.borrow_mut();
        if let Some(v) = d.props.array_pop() {
            if !v.is_empty() {
                return out(v);
            }
        }
    }
    finish(vm, call_original(&mut *vm, ARR_POP, val(&o), &[]))
}

enum Scan {
    Done(Option<usize>),
    Slow,
}

unsafe fn scan(vm: *mut Vm, o: &u64, needle: &Value, from: Option<f64>, zero: bool) -> Scan {
    let Some(ob) = plain_array(o) else { return Scan::Slow };
    if !crate::builtins::array::dense_source(&*vm, ob) {
        return Scan::Slow;
    }
    let d = ob.borrow();
    if d.props.is_sparse() || !d.props.array_plain() {
        return Scan::Slow;
    }
    let e = d.props.elems();
    let len = e.len();
    let start = match from {
        None => 0,
        Some(f) => {
            let n = to_int(f);
            (if n < 0.0 { (len as f64 + n).max(0.0) } else { n.min(len as f64) }) as usize
        }
    };
    if let (Some(xs), View::Num(n)) = (e.f64s(), needle.view()) {
        let n = n;
        if zero && n.is_nan() {
            return Scan::Done(xs[start..].iter().position(|x| x.is_nan() && x.to_bits() != crate::elems::HOLE_BITS).map(|i| i + start));
        }
        return Scan::Done(xs[start..].iter().position(|&x| x == n).map(|i| i + start));
    }
    if let (Some(xs), View::Num(n)) = (e.i32s(), needle.view()) {
        let k = if n == 0.0 { Some(0) } else { crate::elems::as_i32(n) };
        return Scan::Done(k.and_then(|k| xs[start..].iter().position(|&x| x == k).map(|i| i + start)));
    }
    if let Some(vs) = e.vals() {
        let nb = needle.to_bits();
        if matches!(needle.view(), View::Obj(_) | View::Bool(_) | View::Undefined | View::Null) {
            let tail = vs.get(start..).unwrap_or(&[]);
            let hit = tail.iter().position(|v| v.to_bits() == nb);
            let upto = hit.unwrap_or(tail.len());
            if tail[..upto].iter().any(|v| v.is_empty()) {
                return Scan::Slow;
            }
            return Scan::Done(hit.map(|p| p + start));
        }
        for (i, v) in vs.iter().enumerate().skip(start) {
            if v.is_empty() {
                return Scan::Slow;
            }
            if if zero { same_value_zero(v, needle) } else { strict_equals(v, needle) } {
                return Scan::Done(Some(i));
            }
        }
        return Scan::Done(None);
    }
    let mut i = start;
    while i < len {
        match e.get(i) {
            Some(v) => {
                if if zero { same_value_zero(&v, needle) } else { strict_equals(&v, needle) } {
                    return Scan::Done(Some(i));
                }
            }
            None => return Scan::Slow,
        }
        i += 1;
    }
    Scan::Done(None)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_arr_index_of(vm: *mut Vm, o: u64, n: u64) -> f64 {
    if let Scan::Done(r) = scan(vm, &o, val(&n), None, false) {
        return r.map_or(-1.0, |i| i as f64);
    }
    let args = [val(&n).clone()];
    slow_num(vm, ARR_INDEX_OF, &o, &args)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_arr_index_of2(vm: *mut Vm, o: u64, n: u64, p: f64) -> f64 {
    if let Scan::Done(r) = scan(vm, &o, val(&n), Some(p), false) {
        return r.map_or(-1.0, |i| i as f64);
    }
    let args = [val(&n).clone(), Value::Num(p)];
    slow_num(vm, ARR_INDEX_OF2, &o, &args)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_arr_includes(vm: *mut Vm, o: u64, n: u64) -> i32 {
    if let Scan::Done(r) = scan(vm, &o, val(&n), None, true) {
        return r.is_some() as i32;
    }
    let args = [val(&n).clone()];
    slow_bool(vm, ARR_INCLUDES, &o, &args)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_arr_includes2(vm: *mut Vm, o: u64, n: u64, p: f64) -> i32 {
    if let Scan::Done(r) = scan(vm, &o, val(&n), Some(p), true) {
        return r.is_some() as i32;
    }
    let args = [val(&n).clone(), Value::Num(p)];
    slow_bool(vm, ARR_INCLUDES2, &o, &args)
}

unsafe fn slow_num(vm: *mut Vm, id: usize, o: &u64, args: &[Value]) -> f64 {
    match call_original(&mut *vm, id, val(o), args) {
        Ok(v) => v.as_num().unwrap_or(f64::NAN),
        Err(e) => {
            super::fail(vm, e);
            0.0
        }
    }
}

const MAP_GET: usize = id_of("ov_tni_map_get");
const MAP_SET: usize = id_of("ov_tni_map_set");
const MAP_HAS: usize = id_of("ov_tni_map_has");
const MAP_DELETE: usize = id_of("ov_tni_map_delete");
const SET_ADD: usize = id_of("ov_tni_set_add");
const SET_HAS: usize = id_of("ov_tni_set_has");
const SET_DELETE: usize = id_of("ov_tni_set_delete");

#[inline(always)]
unsafe fn learn_vt(vm: *mut Vm, o: u64, is_map: bool) {
    let View::Obj(ob) = val(&o).view() else { return };
    let d = &*ob.0.data.as_ptr();
    let Class::Host(h) = &d.class else { return };
    let fat: *const dyn crate::gc::trace::HostData = &**h;
    let (_, vt): (usize, usize) = std::mem::transmute(fat);
    if (*vm).tni != super::empty_table() {
        *((*vm).tni as *mut u64).add(if is_map { super::VT_MAP } else { super::VT_SET }) = vt as u64;
    }
}

#[inline(always)]
unsafe fn with_table<R>(o: &u64, is_map: bool, f: impl FnOnce(&mut crate::builtins::collections::Table) -> R) -> Option<R> {
    use crate::builtins::collections::{fast, MapData, SetData};
    let p = o as *const u64 as *const Value;
    let t = if is_map { fast::table_mut::<MapData>(p, |m: &mut MapData| &mut m.0) } else { fast::table_mut::<SetData>(p, |s: &mut SetData| &mut s.0) }?;
    Some(f(t))
}

#[inline(always)]
unsafe fn read_table<R>(o: &u64, is_map: bool, f: impl FnOnce(&crate::builtins::collections::Table) -> R) -> Option<R> {
    use crate::builtins::collections::{fast, MapData, SetData};
    let p = o as *const u64 as *const Value;
    let t = if is_map { fast::table_of::<MapData>(p, |m: &MapData| &m.0) } else { fast::table_of::<SetData>(p, |s: &SetData| &s.0) }?;
    Some(f(t))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_map_get(vm: *mut Vm, o: u64, k: u64) -> u64 {
    if let Some(r) = read_table(&o, true, |t| t.get(val(&k)).cloned()) {
        learn_vt(vm, o, true);
        return out(r.unwrap_or(Value::Undefined));
    }
    finish(vm, call_original(&mut *vm, MAP_GET, val(&o), std::slice::from_ref(val(&k))))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_map_set(vm: *mut Vm, o: u64, k: u64, v: u64) -> u64 {
    if with_table(&o, true, |t| t.set(val(&k).clone(), val(&v).clone())).is_some() {
        learn_vt(vm, o, true);
        return out(val(&o).clone());
    }
    let args = [val(&k).clone(), val(&v).clone()];
    finish(vm, call_original(&mut *vm, MAP_SET, val(&o), &args))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_map_has(vm: *mut Vm, o: u64, k: u64) -> i32 {
    if let Some(r) = read_table(&o, true, |t| t.has(val(&k))) {
        learn_vt(vm, o, true);
        return r as i32;
    }
    slow_bool(vm, MAP_HAS, &o, std::slice::from_ref(val(&k)))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_map_delete(vm: *mut Vm, o: u64, k: u64) -> i32 {
    if let Some(r) = with_table(&o, true, |t| t.delete(val(&k))) {
        return r as i32;
    }
    slow_bool(vm, MAP_DELETE, &o, std::slice::from_ref(val(&k)))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_set_add(vm: *mut Vm, o: u64, k: u64) -> u64 {
    if with_table(&o, false, |t| t.set(val(&k).clone(), Value::Undefined)).is_some() {
        return out(val(&o).clone());
    }
    finish(vm, call_original(&mut *vm, SET_ADD, val(&o), std::slice::from_ref(val(&k))))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_set_has(vm: *mut Vm, o: u64, k: u64) -> i32 {
    if let Some(r) = read_table(&o, false, |t| t.has(val(&k))) {
        learn_vt(vm, o, false);
        return r as i32;
    }
    slow_bool(vm, SET_HAS, &o, std::slice::from_ref(val(&k)))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_set_delete(vm: *mut Vm, o: u64, k: u64) -> i32 {
    if let Some(r) = with_table(&o, false, |t| t.delete(val(&k))) {
        return r as i32;
    }
    slow_bool(vm, SET_DELETE, &o, std::slice::from_ref(val(&k)))
}

const JSON_PARSE: usize = id_of("ov_tni_json_parse");
const JSON_STRINGIFY: usize = id_of("ov_tni_json_stringify");

#[no_mangle]
pub unsafe extern "C" fn ov_tni_json_parse(vm: *mut Vm, text: u64) -> u64 {
    finish(vm, call_original(&mut *vm, JSON_PARSE, &Value::Undefined, std::slice::from_ref(val(&text))))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_json_stringify(vm: *mut Vm, v: u64) -> u64 {
    finish(vm, call_original(&mut *vm, JSON_STRINGIFY, &Value::Undefined, std::slice::from_ref(val(&v))))
}

const OBJ_KEYS: usize = id_of("ov_tni_obj_keys");
const OBJ_VALUES: usize = id_of("ov_tni_obj_values");
const OBJ_ENTRIES: usize = id_of("ov_tni_obj_entries");

unsafe fn own_list(vm: *mut Vm, o: u64, kind: u8, id: usize) -> u64 {
    if let Some(ob) = val(&o).as_object() {
        if let Some(v) = crate::builtins::object::own_list_fast(&mut *vm, ob, kind) {
            return out(v);
        }
    }
    finish(vm, call_original(&mut *vm, id, &Value::Undefined, std::slice::from_ref(val(&o))))
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_obj_keys(vm: *mut Vm, o: u64) -> u64 {
    own_list(vm, o, 0, OBJ_KEYS)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_obj_values(vm: *mut Vm, o: u64) -> u64 {
    own_list(vm, o, 1, OBJ_VALUES)
}

#[no_mangle]
pub unsafe extern "C" fn ov_tni_obj_entries(vm: *mut Vm, o: u64) -> u64 {
    own_list(vm, o, 2, OBJ_ENTRIES)
}

unsafe fn slow_bool(vm: *mut Vm, id: usize, o: &u64, args: &[Value]) -> i32 {
    match call_original(&mut *vm, id, val(o), args) {
        Ok(v) => v.to_boolean() as i32,
        Err(e) => {
            super::fail(vm, e);
            0
        }
    }
}

macro_rules! table {
    ($($sym:ident, $holder:ident, $name:literal, $recv:ident, [$($p:ident),*], $ret:ident, $eff:expr, $lower:expr;)*) => {
        const TABLE_SYMS: &[&str] = &[$(stringify!($sym)),*];
        pub static TABLE: &[Decl] = &[$(mkdecl!($sym, $holder, $name, $recv, [$($p),*], $ret, $eff, $lower, $sym, None)),*];
    };
}

table! {
    ov_tni_math_abs, Math, "abs", Void, [F64], F64, P, l::ABS;
    ov_tni_math_acos, Math, "acos", Void, [F64], F64, P, l::NONE;
    ov_tni_math_acosh, Math, "acosh", Void, [F64], F64, P, l::NONE;
    ov_tni_math_asin, Math, "asin", Void, [F64], F64, P, l::NONE;
    ov_tni_math_asinh, Math, "asinh", Void, [F64], F64, P, l::NONE;
    ov_tni_math_atan, Math, "atan", Void, [F64], F64, P, l::NONE;
    ov_tni_math_atanh, Math, "atanh", Void, [F64], F64, P, l::NONE;
    ov_tni_math_cbrt, Math, "cbrt", Void, [F64], F64, P, l::NONE;
    ov_tni_math_ceil, Math, "ceil", Void, [F64], F64, P, l::CEIL;
    ov_tni_math_cos, Math, "cos", Void, [F64], F64, P, l::NONE;
    ov_tni_math_cosh, Math, "cosh", Void, [F64], F64, P, l::NONE;
    ov_tni_math_exp, Math, "exp", Void, [F64], F64, P, l::NONE;
    ov_tni_math_expm1, Math, "expm1", Void, [F64], F64, P, l::NONE;
    ov_tni_math_floor, Math, "floor", Void, [F64], F64, P, l::FLOOR;
    ov_tni_math_log, Math, "log", Void, [F64], F64, P, l::NONE;
    ov_tni_math_log1p, Math, "log1p", Void, [F64], F64, P, l::NONE;
    ov_tni_math_log10, Math, "log10", Void, [F64], F64, P, l::NONE;
    ov_tni_math_log2, Math, "log2", Void, [F64], F64, P, l::NONE;
    ov_tni_math_round, Math, "round", Void, [F64], F64, P, l::NONE;
    ov_tni_math_sign, Math, "sign", Void, [F64], F64, P, l::SIGN;
    ov_tni_math_sin, Math, "sin", Void, [F64], F64, P, l::NONE;
    ov_tni_math_sinh, Math, "sinh", Void, [F64], F64, P, l::NONE;
    ov_tni_math_sqrt, Math, "sqrt", Void, [F64], F64, P, l::SQRT;
    ov_tni_math_tan, Math, "tan", Void, [F64], F64, P, l::NONE;
    ov_tni_math_tanh, Math, "tanh", Void, [F64], F64, P, l::NONE;
    ov_tni_math_trunc, Math, "trunc", Void, [F64], F64, P, l::TRUNC;
    ov_tni_math_fround, Math, "fround", Void, [F64], F64, P, l::FROUND;
    ov_tni_math_f16round, Math, "f16round", Void, [F64], F64, P, l::NONE;
    ov_tni_math_clz32, Math, "clz32", Void, [F64], F64, P, l::CLZ32;
    ov_tni_math_atan2, Math, "atan2", Void, [F64, F64], F64, P, l::NONE;
    ov_tni_math_pow, Math, "pow", Void, [F64, F64], F64, P, l::NONE;
    ov_tni_math_imul, Math, "imul", Void, [F64, F64], F64, P, l::IMUL;
    ov_tni_math_max0, Math, "max", Void, [], F64, P, l::NONE;
    ov_tni_math_max1, Math, "max", Void, [F64], F64, P, l::NONE;
    ov_tni_math_max2, Math, "max", Void, [F64, F64], F64, P, l::MAX;
    ov_tni_math_max3, Math, "max", Void, [F64, F64, F64], F64, P, l::NONE;
    ov_tni_math_min0, Math, "min", Void, [], F64, P, l::NONE;
    ov_tni_math_min1, Math, "min", Void, [F64], F64, P, l::NONE;
    ov_tni_math_min2, Math, "min", Void, [F64, F64], F64, P, l::MIN;
    ov_tni_math_min3, Math, "min", Void, [F64, F64, F64], F64, P, l::NONE;
    ov_tni_math_hypot1, Math, "hypot", Void, [F64], F64, P, l::NONE;
    ov_tni_math_hypot2, Math, "hypot", Void, [F64, F64], F64, P, l::NONE;
    ov_tni_math_hypot3, Math, "hypot", Void, [F64, F64, F64], F64, P, l::NONE;
    ov_tni_math_random, Math, "random", Void, [], F64, RAND, l::NONE;
    ov_tni_num_is_nan, Number, "isNaN", Void, [Any], Bool, P, l::IS_NAN;
    ov_tni_num_is_finite, Number, "isFinite", Void, [Any], Bool, P, l::IS_FINITE;
    ov_tni_num_is_integer, Number, "isInteger", Void, [Any], Bool, P, l::IS_INTEGER;
    ov_tni_num_is_safe_integer, Number, "isSafeInteger", Void, [Any], Bool, P, l::IS_SAFE_INTEGER;
    ov_tni_global_is_nan, Global, "isNaN", Void, [F64], Bool, P, l::NONE;
    ov_tni_global_is_finite, Global, "isFinite", Void, [F64], Bool, P, l::NONE;
    ov_tni_parse_float, Global, "parseFloat", Void, [Str], F64, P, l::NONE;
    ov_tni_parse_int, Global, "parseInt", Void, [Str], F64, P, l::NONE;
    ov_tni_parse_int_radix, Global, "parseInt", Void, [Str, F64], F64, P, l::NONE;
    ov_tni_str_char_code_at, StringProto, "charCodeAt", Str, [F64], F64, P, l::CHAR_CODE_AT;
    ov_tni_str_char_at, StringProto, "charAt", Str, [F64], Str, A, l::NONE;
    ov_tni_str_code_point_at, StringProto, "codePointAt", Str, [F64], Any, P, l::NONE;
    ov_tni_str_at, StringProto, "at", Str, [F64], Any, A, l::NONE;
    ov_tni_str_index_of, StringProto, "indexOf", Str, [Str], F64, P, l::NONE;
    ov_tni_str_index_of2, StringProto, "indexOf", Str, [Str, F64], F64, P, l::NONE;
    ov_tni_str_includes, StringProto, "includes", Str, [Str], Bool, P, l::NONE;
    ov_tni_str_includes2, StringProto, "includes", Str, [Str, F64], Bool, P, l::NONE;
    ov_tni_str_starts_with, StringProto, "startsWith", Str, [Str], Bool, P, l::NONE;
    ov_tni_str_starts_with2, StringProto, "startsWith", Str, [Str, F64], Bool, P, l::NONE;
    ov_tni_str_ends_with, StringProto, "endsWith", Str, [Str], Bool, P, l::NONE;
    ov_tni_str_ends_with2, StringProto, "endsWith", Str, [Str, F64], Bool, P, l::NONE;
    ov_tni_str_slice, StringProto, "slice", Str, [F64], Str, A, l::NONE;
    ov_tni_str_slice2, StringProto, "slice", Str, [F64, F64], Str, A, l::NONE;
    ov_tni_str_substring, StringProto, "substring", Str, [F64], Str, A, l::NONE;
    ov_tni_str_substring2, StringProto, "substring", Str, [F64, F64], Str, A, l::NONE;
    ov_tni_arr_push, ArrayProto, "push", Obj, [Any], Any, J, l::ARRAY_PUSH;
    ov_tni_arr_pop, ArrayProto, "pop", Obj, [], Any, J, l::NONE;
    ov_tni_arr_index_of, ArrayProto, "indexOf", Obj, [Any], F64, J, l::NONE;
    ov_tni_arr_index_of2, ArrayProto, "indexOf", Obj, [Any, F64], F64, J, l::NONE;
    ov_tni_arr_includes, ArrayProto, "includes", Obj, [Any], Bool, J, l::NONE;
    ov_tni_arr_includes2, ArrayProto, "includes", Obj, [Any, F64], Bool, J, l::NONE;
    ov_tni_map_get, MapProto, "get", Obj, [Any], Any, MR, l::MAP_GET;
    ov_tni_map_set, MapProto, "set", Obj, [Any, Any], Any, MW, l::MAP_SET;
    ov_tni_map_has, MapProto, "has", Obj, [Any], Bool, MR, l::MAP_HAS;
    ov_tni_map_delete, MapProto, "delete", Obj, [Any], Bool, MW, l::NONE;
    ov_tni_set_add, SetProto, "add", Obj, [Any], Any, MW, l::NONE;
    ov_tni_set_has, SetProto, "has", Obj, [Any], Bool, MR, l::SET_HAS;
    ov_tni_set_delete, SetProto, "delete", Obj, [Any], Bool, MW, l::NONE;
    ov_tni_json_parse, Json, "parse", Void, [Str], Any, PJ, l::NONE;
    ov_tni_json_stringify, Json, "stringify", Void, [Any], Any, J, l::NONE;
    ov_tni_obj_keys, ObjectCtor, "keys", Void, [Obj], Any, J, l::NONE;
    ov_tni_obj_values, ObjectCtor, "values", Void, [Obj], Any, J, l::NONE;
    ov_tni_obj_entries, ObjectCtor, "entries", Void, [Obj], Any, J, l::NONE;
}

const _: () = assert!(ARR_PUSH != usize::MAX && ARR_POP != usize::MAX && ARR_INDEX_OF2 != usize::MAX && ARR_INCLUDES2 != usize::MAX);
