use crate::value::View;
use crate::arith::Arith;
use crate::bytecode::{FuncCode, Op};
use crate::convert::strict_equals;
use crate::env::Env;
use crate::object::{Class, FuncKind, Obj};
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

#[repr(C)]
pub struct FastCtx {
    pub code: *const FuncCode,
    pub env: *const Option<Env>,
    pub this: *const Value,
    pub func: *const Obj,
    pub nt: *const Obj,
}

pub type FastFn = unsafe extern "C" fn(*mut Vm, *const FastCtx, *const Value, u32, *mut Value) -> u32;

pub const VALUE_SIZE: usize = std::mem::size_of::<Value>();

pub fn layout_ok() -> bool {
    use crate::value::*;
    let n = Value::Num(1.5);
    let b = Value::Bool(true);
    VALUE_SIZE == 8
        && n.to_bits() == 1.5f64.to_bits()
        && b.to_bits() == (T_BOOL << TAG_SHIFT) | 1
        && Value::Bool(false).to_bits() == T_BOOL << TAG_SHIFT
        && Value::Undefined.to_bits() == UNDEFINED_BITS
        && Value::Null.to_bits() == NULL_BITS
        && Value::Empty.to_bits() == EMPTY_BITS
        && Value::Num(f64::NAN).is_num()
        && Value::Num(-f64::NAN).is_num()
        && (0.0f64 / std::hint::black_box(0.0f64)).to_bits() < NUM_LIMIT
}

#[inline]
unsafe fn take(p: *mut Value) -> Value {
    std::mem::replace(&mut *p, Value::Undefined)
}

#[inline]
unsafe fn done(r: JsResult<Value>, dst: *mut Value, exc: *mut Value) -> u32 {
    match r {
        Ok(v) => {
            std::ptr::write(dst, v);
            0
        }
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

#[inline]
unsafe fn done_unit(r: JsResult<()>, exc: *mut Value) -> u32 {
    match r {
        Ok(()) => 0,
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

fn code<'a>(ctx: *const FastCtx) -> &'a FuncCode {
    unsafe { &*(*ctx).code }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_str(ctx: *const FastCtx, idx: u32, dst: *mut Value) {
    std::ptr::write(dst, Value::Str(code(ctx).strs[idx as usize].clone()));
}

#[inline(always)]
fn str_eq_fast(a: &crate::string::JsStr, b: &crate::string::JsStr) -> bool {
    a.same(b) || (a.len() == b.len() && !(a.is_atom() && b.is_atom()) && a == b)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_streq_k(ctx: *const FastCtx, idx: u32, a: *const Value) -> u32 {
    match (&*a).view() {
        View::Str(s) => str_eq_fast(s, &code(ctx).strs[idx as usize]) as u32,
        _ => 0,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_typeof_is(vm: *mut Vm, ctx: *const FastCtx, idx: u32, a: *const Value) -> u32 {
    let t = (*vm).typeof_value(&*a);
    code(ctx).strs[idx as usize].eq_str(t) as u32
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_binop(vm: *mut Vm, op: u32, a: *mut Value, b: *mut Value, dst: *mut Value, exc: *mut Value) -> u32 {
    if crate::fast_ic::icstat_on() { crate::fast_ic::icstat(&format!("op{op} {}/{}", crate::fast_ic::kind_desc(&*a), crate::fast_ic::kind_desc(&*b)), "binop"); }
    if op == 0 {
        if let (View::Str(x), View::Str(y)) = ((&*a).view(), (&*b).view()) {
            let r = Value::Str(x.concat(y));
            take(a);
            take(b);
            std::ptr::write(dst, r);
            return 0;
        }
    }
    let vm = &mut *vm;
    let (x, y) = (take(a), take(b));
    let r = match op {
        0 => vm.op_add(x, y),
        1 => vm.op_arith(Arith::Sub, x, y),
        2 => vm.op_arith(Arith::Mul, x, y),
        3 => vm.op_arith(Arith::Div, x, y),
        4 => vm.op_arith(Arith::Mod, x, y),
        5 => vm.op_arith(Arith::Exp, x, y),
        6 => vm.op_arith(Arith::BitAnd, x, y),
        7 => vm.op_arith(Arith::BitOr, x, y),
        8 => vm.op_arith(Arith::BitXor, x, y),
        9 => vm.op_arith(Arith::Shl, x, y),
        10 => vm.op_arith(Arith::Shr, x, y),
        _ => vm.op_arith(Arith::UShr, x, y),
    };
    done(r, dst, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_concat(vm: *mut Vm, at: *mut Value, n: u32, exc: *mut Value) -> u32 {
    let parts = std::slice::from_raw_parts_mut(at, n as usize);
    let r = crate::string::JsStr::concat_values(parts);
    for p in parts.iter_mut() {
        take(p);
    }
    match r {
        Some(s) => {
            std::ptr::write(at, Value::Str(s));
            0
        }
        None => done((*vm).range_error("Invalid string length"), at, exc),
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_tostr(vm: *mut Vm, a: *mut Value, exc: *mut Value) -> u32 {
    let v = take(a);
    let r = (*vm).to_string(&v).map(Value::Str);
    done(r, a, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_cmp(vm: *mut Vm, op: u32, a: *mut Value, b: *mut Value, exc: *mut Value) -> u32 {
    let vm = &mut *vm;
    let (x, y) = (take(a), take(b));
    let r = match op {
        0 => vm.loose_equals(&x, &y),
        1 => vm.loose_equals(&x, &y).map(|r| !r),
        2 => Ok(strict_equals(&x, &y)),
        3 => Ok(!strict_equals(&x, &y)),
        4 => vm.op_lt(&x, &y),
        5 => vm.op_le(&x, &y),
        6 => vm.op_gt(&x, &y),
        _ => vm.op_ge(&x, &y),
    };
    match r {
        Ok(v) => v as u32,
        Err(e) => {
            std::ptr::write(exc, e);
            2
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_unop(vm: *mut Vm, op: u32, a: *mut Value, exc: *mut Value) -> u32 {
    let vm = &mut *vm;
    if crate::fast_ic::icstat_on() { crate::fast_ic::icstat(&format!("op{} {}", op, crate::fast_ic::kind_desc(&*a)), "unop"); }
    let v = take(a);
    let r = match op {
        0 => vm.op_neg(v),
        1 => vm.to_number(&v).map(Value::Num),
        2 => Ok(Value::Bool(!v.to_boolean())),
        3 => vm.op_bitnot(v),
        4 => Ok(vm.typeof_str(&v)),
        5 => vm.op_inc(v, 1.0),
        6 => vm.op_inc(v, -1.0),
        8 => vm.to_string(&v).map(Value::Str),
        _ => vm.to_numeric(&v),
    };
    done(r, a, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_truthy(a: *mut Value) -> u32 {
    take(a).to_boolean() as u32
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_coercible(vm: *mut Vm, a: *const Value, exc: *mut Value) -> u32 {
    let v = &*a;
    if !v.is_nullish() {
        return 0;
    }
    let what = if v.is_null() { "null" } else { "undefined" };
    let e = (*vm).type_error::<()>(&format!("Cannot destructure '{what}' as it is {what}.")).err().unwrap_or(Value::Undefined);
    std::ptr::write(exc, e);
    1
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_truthy_ref(a: *const Value) -> u32 {
    (*a).to_boolean() as u32
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_getglobal(vm: *mut Vm, ctx: *const FastCtx, idx: u32, dst: *mut Value, exc: *mut Value) -> u32 {
    let name = code(ctx).strs[idx as usize].clone();
    done((*vm).get_global(&name, false), dst, exc)
}

#[repr(C)]
pub struct GlobalCache {
    pub slot: usize,
    pub gen: u32,
    pub epoch: u32,
    pub realm: u32,
    pub kind: u32,
}

pub const GC_SLOT: i32 = 0;
pub const GC_GEN: i32 = 8;
pub const GC_EPOCH: i32 = 12;
pub const GC_REALM: i32 = 16;
pub const GC_KIND: i32 = 20;
pub const GK_LEX: u32 = 1;
pub const GK_DICT: u32 = 2;

pub fn new_global_cache() -> usize {
    crate::gc::pin(Box::new(GlobalCache { slot: 0, gen: 0, epoch: 0, realm: 0, kind: 0 })) as usize
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_getglobal_cached(
    vm: *mut Vm,
    ctx: *const FastCtx,
    idx: u32,
    dst: *mut Value,
    exc: *mut Value,
    cache: *mut GlobalCache,
) -> u32 {
    let vm = &mut *vm;
    let name = &code(ctx).strs[idx as usize];
    let c = &mut *cache;
    if c.slot != 0 && c.epoch == vm.lex_epoch && c.realm == vm.realm && c.gen == vm.global.borrow().props.gen_now() {
        let cur = &*(c.slot as *const Value);
        if !cur.is_empty() && cur.tag() < crate::property::T_ACC {
            std::ptr::write(dst, cur.clone());
            return 0;
        }
    }
    let r = vm.get_global(name, false);
    if r.is_ok() {
        fill_global_cache(vm, name, c);
    }
    done(r, dst, exc)
}

unsafe fn fill_global_cache(vm: &mut Vm, name: &crate::string::JsStr, c: &mut GlobalCache) {
    let gen = vm.global.borrow_mut().props.stable_gen();
    let slot = if let Some(b) = vm.global_lex.get(name) {
        Some((&b.value as *const Value as usize, if b.mutable { GK_LEX } else { 0 }))
    } else {
        let key = PropKey::from_jsstr(name.clone());
        vm.global.borrow().props.dict_value_ptr(&key).map(|s| (s, GK_DICT))
    };
    if let Some((s, kind)) = slot {
        c.slot = s;
        c.kind = kind;
        c.gen = gen;
        c.epoch = vm.lex_epoch;
        c.realm = vm.realm;
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_setglobal_cached(vm: *mut Vm, ctx: *const FastCtx, idx: u32, src: *mut Value, exc: *mut Value, cache: *mut GlobalCache) -> u32 {
    let vm = &mut *vm;
    let c = code(ctx);
    let name = c.strs[idx as usize].clone();
    let r = vm.set_global(&name, take(src), c.strict);
    if r.is_ok() {
        fill_global_cache(vm, &name, &mut *cache);
    }
    done_unit(r, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_typeofglobal(vm: *mut Vm, ctx: *const FastCtx, idx: u32, dst: *mut Value, exc: *mut Value) -> u32 {
    let name = code(ctx).strs[idx as usize].clone();
    done((*vm).get_global(&name, true), dst, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_str_eq(ctx: *const FastCtx, idx: u32, a: *const Value) -> u32 {
    match (*a).as_str() {
        Some(x) => str_eq_fast(x, &code(ctx).strs[idx as usize]) as u32,
        None => 0,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_typeof_obj(a: *const Value) -> u32 {
    match (*a).as_object() {
        Some(o) if o.is_html_dda() => 2,
        Some(o) if o.is_callable() => 1,
        _ => 0,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_setglobal(vm: *mut Vm, ctx: *const FastCtx, idx: u32, src: *mut Value, exc: *mut Value) -> u32 {
    let c = code(ctx);
    let name = c.strs[idx as usize].clone();
    done_unit((*vm).set_global(&name, take(src), c.strict), exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_getprop(vm: *mut Vm, ctx: *const FastCtx, idx: u32, slot: *mut Value, exc: *mut Value) -> u32 {
    let key = PropKey::from_jsstr(code(ctx).strs[idx as usize].clone());
    let o = take(slot);
    done((*vm).get_v(&o, &key), slot, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_setprop(vm: *mut Vm, ctx: *const FastCtx, idx: u32, base: *mut Value, exc: *mut Value) -> u32 {
    let c = code(ctx);
    let key = PropKey::from_jsstr(c.strs[idx as usize].clone());
    let o = take(base);
    let v = take(base.add(1));
    let r = crate::exec::put_value(&mut *vm, &o, &key, v.clone(), c.strict).map(|_| v);
    done(r, base, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_getelem(vm: *mut Vm, base: *mut Value, exc: *mut Value) -> u32 {
    if let (View::Obj(o), View::Num(i)) = ((&*base).view(), (&*base.add(1)).view()) {
        if let Some(x) = crate::builtins::typedarray::direct::get(o, i) {
            take(base);
            std::ptr::write(base, Value::Num(x));
            return 0;
        }
    }
    let vm = &mut *vm;
    let o = take(base);
    let k = take(base.add(1));
    let r = (|| {
        crate::exec::require_object_coercible(vm, &o)?;
        let key = vm.to_property_key(&k)?;
        let v = vm.get_v(&o, &key)?;
        crate::strip::check_elem(vm, &o, &key, &v)?;
        Ok(v)
    })();
    done(r, base, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_setelem(vm: *mut Vm, ctx: *const FastCtx, base: *mut Value, exc: *mut Value) -> u32 {
    if let (View::Obj(o), View::Num(i), View::Num(x)) = ((&*base).view(), (&*base.add(1)).view(), (&*base.add(2)).view()) {
        if crate::builtins::typedarray::direct::set(o, i, x) {
            take(base);
            std::ptr::write(base, Value::Num(x));
            return 0;
        }
    }
    let vm = &mut *vm;
    let strict = code(ctx).strict;
    let o = take(base);
    let k = take(base.add(1));
    let v = take(base.add(2));
    let r = (|| {
        if o.is_nullish() {
            return vm.type_error("Cannot set properties of undefined or null");
        }
        let key = vm.to_property_key(&k)?;
        crate::exec::put_value(vm, &o, &key, v.clone(), strict)?;
        Ok(v)
    })();
    done(r, base, exc)
}

#[repr(C)]
pub struct CallCache {
    pub obj: usize,
    pub ff: usize,
    pub code: usize,
    pub env: usize,
    pub realm: u32,
    pub pad: u32,
    pub keep: Option<std::rc::Rc<FuncCode>>,
    pub nobj: usize,
    pub intr: u32,
    pub narity: u32,
    pub nf: usize,
    pub nfast: usize,
    pub nctx: usize,
    pub mono: u32,
    pub spare: u32,
    pub link: usize,
}

pub const CC_OBJ: i32 = 0;
pub const CC_FF: i32 = 8;
pub const CC_CODE: i32 = 16;
pub const CC_ENV: i32 = 24;
pub const CC_REALM: i32 = 32;
pub const CC_KEEP: i32 = 40;
pub const CC_NOBJ: i32 = 48;
pub const CC_INTR: i32 = 56;
pub const CC_NARITY: i32 = 60;
pub const CC_NF: i32 = 64;
pub const CC_NFAST: i32 = std::mem::offset_of!(CallCache, nfast) as i32;
pub const CC_NCTX: i32 = std::mem::offset_of!(CallCache, nctx) as i32;
pub const CC_MONO: i32 = std::mem::offset_of!(CallCache, mono) as i32;
pub const CC_LINK: i32 = std::mem::offset_of!(CallCache, link) as i32;
pub const VM_NRET: i32 = std::mem::offset_of!(Vm, nret) as i32;
pub const VM_TA_EPOCH: i32 = std::mem::offset_of!(Vm, ta_epoch) as i32;
pub const VM_NFLAG: i32 = std::mem::offset_of!(Vm, nflag) as i32;
pub const VM_SINGLES: i32 = std::mem::offset_of!(Vm, singles) as i32;
pub const VM_TNI: i32 = std::mem::offset_of!(Vm, tni) as i32;
pub const VM_TYPEOFS: i32 = std::mem::offset_of!(Vm, typeofs) as i32;
const _: () = assert!(std::mem::offset_of!(CallCache, nobj) == CC_NOBJ as usize);
const _: () = assert!(std::mem::offset_of!(CallCache, intr) == CC_INTR as usize);
const _: () = assert!(std::mem::offset_of!(CallCache, narity) == CC_NARITY as usize);
const _: () = assert!(std::mem::offset_of!(CallCache, nf) == CC_NF as usize);
pub const VM_DEPTH: i32 = std::mem::offset_of!(Vm, depth) as i32;
pub const VM_MAX_DEPTH: i32 = std::mem::offset_of!(Vm, max_depth) as i32;
pub const VM_STACK_LIMIT: i32 = std::mem::offset_of!(Vm, stack_limit) as i32;
pub const VM_AP_WORD: i32 = std::mem::offset_of!(Vm, ap_word) as i32;
pub const VM_OP_WORD: i32 = std::mem::offset_of!(Vm, op_word) as i32;
pub const VM_REALM: i32 = std::mem::offset_of!(Vm, realm) as i32;
pub const VM_EPOCH: i32 = std::mem::offset_of!(Vm, lex_epoch) as i32;
pub const VM_FORIN_HINT: i32 = std::mem::offset_of!(Vm, forin_hint) as i32;
pub const VM_WORDS: i32 = std::mem::offset_of!(Vm, words) as i32;
pub const VM_INST: i32 = std::mem::offset_of!(Vm, inst) as i32;
pub const VM_AWAIT_CALLEE: i32 = std::mem::offset_of!(Vm, await_callee) as i32;
pub const VM_CO_CUR: i32 = std::mem::offset_of!(Vm, co_cur) as i32;
pub const FI_INDEX: i32 = std::mem::offset_of!(crate::objops::ForInState, index) as i32;
pub const FI_LEN: i32 = std::mem::offset_of!(crate::objops::ForInState, len) as i32;
pub const FI_KEYS: i32 = std::mem::offset_of!(crate::objops::ForInState, keys_ptr) as i32;
pub const FI_SHAPE: i32 = std::mem::offset_of!(crate::objops::ForInState, shape) as i32;
pub const FI_OBJ: i32 = std::mem::offset_of!(crate::objops::ForInState, obj) as i32;
pub const FI_HSHAPE: i32 = std::mem::offset_of!(crate::objops::ForInState, hshape) as i32;
pub const FI_SLOTS: i32 = std::mem::offset_of!(crate::objops::ForInState, slots_ptr) as i32;
pub const VM_GLOBAL: i32 = std::mem::offset_of!(Vm, global) as i32;
pub const FK_CLOSURE: i64 = 0;
pub const FK_CODE: i32 = (std::mem::align_of::<crate::object::Closure>() + std::mem::offset_of!(crate::object::Closure, code)) as i32;
pub const FK_ENV: i32 = (std::mem::align_of::<crate::object::Closure>() + std::mem::offset_of!(crate::object::Closure, env)) as i32;
pub const FK_REALM: i32 = (std::mem::align_of::<crate::object::Closure>() + std::mem::offset_of!(crate::object::Closure, realm)) as i32;
pub const FC_FAST: i32 = std::mem::offset_of!(FuncCode, fast) as i32;
pub const FC_NUM: i32 = std::mem::offset_of!(FuncCode, num) as i32;
pub const FC_PARAMS: i32 = std::mem::offset_of!(FuncCode, param_count) as i32;
pub const FC_CTOR: i32 = std::mem::offset_of!(FuncCode, is_class_constructor) as i32;


static mut FILLED_CACHES: Vec<usize> = Vec::new();

unsafe fn root_cache(cache: *mut CallCache) {
    if (*cache).spare == 0 {
        (*cache).spare = 1;
        (*std::ptr::addr_of_mut!(FILLED_CACHES)).push(cache as usize);
    }
}

pub unsafe fn clear_dead_call_caches(dead: &dyn Fn(usize) -> bool) {
    for &a in (*std::ptr::addr_of!(FILLED_CACHES)).iter() {
        let c = &mut *(a as *mut CallCache);
        if c.obj != 0 && dead(c.obj & crate::gc::handle::PTR_MASK as usize) {
            c.obj = 0;
            c.env = 0;
        }
        if c.nobj != 0 && dead(c.nobj & crate::gc::handle::PTR_MASK as usize) {
            c.nobj = 0;
            c.nctx = 0;
        }
    }
}

pub fn new_call_cache() -> usize {
    Box::into_raw(Box::new(CallCache { obj: 0, ff: 0, code: 0, env: 0, realm: 0, pad: 0, keep: None, nobj: 0, intr: 0, narity: 0, nf: 0, nfast: 0, nctx: 0, mono: 0, spare: 0, link: 0 })) as usize
}

unsafe fn fill_cache(cache: *mut CallCache, o: &Obj) {
    let b = o.borrow();
    let crate::object::Class::Function(k) = &b.class else { return };
    if let crate::object::FuncKind::Native(n) = &**k {
        let cache = &mut *cache;
        cache.obj = 0;
        cache.nobj = *(o as *const Obj as *const usize);
        cache.intr = n.intr.get() as u32;
        cache.nfast = if n.fast.get() != 0 { n.fast.get() } else { ov_native_shim as usize };
        cache.nctx = n as *const crate::object::NativeFunc as usize;
        drop(b);
        root_cache(cache);
        return;
    }
    let crate::object::FuncKind::Closure(c) = &**k else { return };
    let Some(ff) = c.code.fast.get() else { return };
    if c.code.is_class_constructor {
        return;
    }
    let cache = &mut *cache;
    cache.nobj = 0;
    cache.intr = 0;
    cache.obj = *(o as *const Obj as *const usize);
    cache.ff = ff as usize;
    cache.code = &*c.code as *const FuncCode as usize;
    cache.env = &c.env as *const Option<Env> as usize;
    cache.realm = c.realm;
    cache.nf = c.code.num.get();
    cache.narity = c.code.param_count;
    if cache.keep.as_ref().map_or(true, |k| !std::rc::Rc::ptr_eq(k, &c.code)) {
        cache.keep = Some(c.code.clone());
    }
    drop(b);
    root_cache(cache);
}

#[no_mangle]
#[no_mangle]
pub unsafe extern "C" fn ov_native_shim(vm: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value, ctx: *const crate::object::NativeFunc) -> u32 {
    let vm = &mut *vm;
    let n = &*ctx;
    if n.realm != vm.realm {
        return 2;
    }
    let args = std::slice::from_raw_parts(args, argc as usize);
    match (n.call)(vm, &*this, args, None) {
        Ok(v) => {
            std::ptr::write(out, v);
            0
        }
        Err(e) => {
            std::ptr::write(out, e);
            1
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_call_cached(vm: *mut Vm, argc: u32, base: *mut Value, exc: *mut Value, cache: *mut CallCache) -> u32 {
    if crate::fast_ic::icstat_on() { crate::fast_ic::icstat(&format!("{} obj={} hit={}", crate::fast_ic::callee_desc(&*base), (*cache).obj != 0, matches!((&*base).view(), View::Obj(o) if *(o as *const Obj as *const usize) == (*cache).obj)), "callc"); }
    if let View::Obj(o) = (&*base).view() {
        let c = &mut *cache;
        let w = *(o as *const Obj as *const usize);
        let v = &mut *vm;
        if v.depth < v.max_depth {
            if w == c.nobj && c.nfast != 0 {
                let f: NativeFastFn = std::mem::transmute(c.nfast);
                let mut out = std::mem::MaybeUninit::<Value>::uninit();
                v.depth += 1;
                let st = f(vm, base.add(1), base.add(2), argc, out.as_mut_ptr(), c.nctx as *const crate::object::NativeFunc);
                (*vm).depth -= 1;
                if st != 2 {
                    let r = out.assume_init();
                    return finish_direct(if st == 0 { Ok(r) } else { Err(r) }, argc, base, exc);
                }
            } else if w == c.obj && c.ff != 0 && c.realm == v.realm {
                let ff: FastFn = std::mem::transmute(c.ff);
                let ctx = FastCtx { code: c.code as *const FuncCode, env: c.env as *const Option<Env>, this: base.add(1), func: o as *const Obj, nt: std::ptr::null() };
                let mut out = std::mem::MaybeUninit::<Value>::uninit();
                v.depth += 1;
                let st = ff(vm, &ctx, base.add(2), argc, out.as_mut_ptr());
                (*vm).depth -= 1;
                let r = out.assume_init();
                return finish_direct(if st == 0 { Ok(r) } else { Err(r) }, argc, base, exc);
            }
        }
        c.pad = c.pad.wrapping_add(1);
        if c.pad & 15 == 1 {
            fill_cache(cache, o);
        }
    }
    ov_f_call(vm, argc, base, exc)
}

pub type NativeFastFn = unsafe extern "C" fn(*mut Vm, *const Value, *const Value, u32, *mut Value, *const crate::object::NativeFunc) -> u32;

#[inline(always)]
unsafe fn finish_direct(r: JsResult<Value>, argc: u32, base: *mut Value, exc: *mut Value) -> u32 {
    take(base);
    take(base.add(1));
    for i in 0..argc as usize {
        take(base.add(2 + i));
    }
    done(r, base, exc)
}

#[no_mangle]
pub extern "C" fn ov_f_numop(op: u32, x: f64, y: f64) -> f64 {
    use crate::convert::{to_int32_f64, to_uint32_f64};
    match op {
        4 => x % y,
        6 => (to_int32_f64(x) & to_int32_f64(y)) as f64,
        7 => (to_int32_f64(x) | to_int32_f64(y)) as f64,
        8 => (to_int32_f64(x) ^ to_int32_f64(y)) as f64,
        9 => to_int32_f64(x).wrapping_shl(to_uint32_f64(y) & 31) as f64,
        10 => to_int32_f64(x).wrapping_shr(to_uint32_f64(y) & 31) as f64,
        11 => to_uint32_f64(x).wrapping_shr(to_uint32_f64(y) & 31) as f64,
        20 => x.sin(),
        21 => x.cos(),
        22 => x.exp(),
        23 => x.ln(),
        24 => crate::builtins::math::js_round(x),
        25 => crate::arith::js_pow(x, y),
        26 => x.atan2(y),
        27 => to_int32_f64(x).wrapping_mul(to_int32_f64(y)) as f64,
        28 => x.tan(),
        29 => x.atan(),
        40 => x.log2(),
        41 => x.log10(),
        42 => x.ln_1p(),
        43 => x.exp_m1(),
        44 => x.cbrt(),
        45 => crate::builtins::math::js_sign(x),
        46 => x as f32 as f64,
        47 => x.asin(),
        48 => x.acos(),
        49 => x.sinh(),
        50 => x.cosh(),
        51 => x.tanh(),
        52 => x.asinh(),
        53 => x.acosh(),
        54 => x.atanh(),
        55 => to_uint32_f64(x).leading_zeros() as f64,
        60 => x.hypot(y),
        _ => f64::NAN,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_overflow(vm: *mut Vm) {
    let vm = &mut *vm;
    if let Err(e) = vm.range_error::<()>("Maximum call stack size exceeded") {
        vm.nret = e;
        vm.nflag = 1;
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_call(vm: *mut Vm, argc: u32, base: *mut Value, exc: *mut Value) -> u32 {
    if crate::fast_ic::icstat_on() { crate::fast_ic::icstat(&crate::fast_ic::callee_desc(&*base), "call"); }
    let vm = &mut *vm;
    let func = take(base);
    let this = take(base.add(1));
    let n = argc as usize;
    let args = std::slice::from_raw_parts(base.add(2), n);
    let r = if func.is_callable() {
        vm.call(&func, &this, args)
    } else {
        vm.type_error(&format!("{} is not a function", crate::exec::describe(&func)))
    };
    for i in 0..n {
        take(base.add(2 + i));
    }
    done(r, base, exc)
}

thread_local! {
    static CTOR_HINT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static PROTO_AT: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
    static PROTOTYPE_KEY: PropKey = PropKey::name("prototype");
}

fn default_derived(code: &FuncCode) -> bool {
    !code.has_fields && code.ops.len() <= 12 && matches!(code.ops.get(2), Some(Op::GetRestArgs(0))) && matches!(code.ops.get(3), Some(Op::SuperCallSpread))
}

unsafe fn proto_of_target(vm: &Vm, nt: &Obj) -> Option<Obj> {
    let nd = &*nt.0.data.as_ptr();
    if !matches!(nd.class, crate::object::Class::Function(_)) {
        return None;
    }
    let sa = nd.props.shape_addr();
    let (cs, ci) = PROTO_AT.with(|c| c.get());
    let i = if sa > 1 && sa == cs && nd.props.shaped_key_at(ci).is_some_and(|k| PROTOTYPE_KEY.with(|p| k == p)) {
        ci
    } else {
        let i = PROTOTYPE_KEY.with(|key| nd.props.find_named(key))?;
        if sa > 1 {
            PROTO_AT.with(|c| c.set((sa, i)));
        }
        i
    };
    let lazy = match nd.props.val_at(i) {
        Some(p) => match p.val().map(|v| v.view()) {
            Some(View::Obj(o)) => return Some(o.clone()),
            Some(View::Empty) => true,
            _ => false,
        },
        None => false,
    };
    if lazy {
        return vm.materialize_proto(nt);
    }
    None
}

pub(crate) unsafe fn construct_fast(vm: &mut Vm, f: &Obj, args: &[Value], nt: &Obj) -> Option<JsResult<Value>> {
    use crate::object::{Class, ClosureKind, FuncKind};
    let fd = &*f.0.data.as_ptr();
    let Class::Function(k) = &fd.class else { return None };
    let FuncKind::Closure(c) = &**k else { return None };
    if c.realm != vm.realm || vm.depth >= vm.max_depth {
        return None;
    }
    let code: &FuncCode = &c.code;
    match c.kind {
        ClosureKind::Normal | ClosureKind::ClassConstructor => {
            let ff = code.fast.get()?;
            let proto = proto_of_target(vm, nt)?;
            let hint = CTOR_HINT.with(|h| h.replace(0));
            let cap = (code.ctor_cap.get() as usize).max(hint);
            let obj = Obj::with_inline(Some(proto), Class::Ordinary, if cap > 0 { cap } else { 4 });
            if code.has_fields {
                if let Err(e) = vm.initialize_fields(&obj, f) {
                    return Some(Err(e));
                }
            }
            let this = Value::Obj(obj);
            let ctx = FastCtx { code: code as *const FuncCode, env: &c.env, this: &this, func: f, nt };
            let mut out = std::mem::MaybeUninit::<Value>::uninit();
            vm.depth += 1;
            let st = ff(vm, &ctx, args.as_ptr(), args.len() as u32, out.as_mut_ptr());
            vm.depth -= 1;
            let v = out.assume_init();
            if st != 0 {
                return Some(Err(v));
            }
            if let View::Obj(o) = (&this).view() {
                let n = o.borrow().props.named_count();
                if n > code.ctor_cap.get() as usize && n < 64 {
                    code.ctor_cap.set(n as u8);
                }
            }
            Some(Ok(if v.is_object() { v } else { this }))
        }
        ClosureKind::DerivedConstructor if default_derived(code) => {
            let parent = fd.proto.clone()?;
            if !parent.is_constructor() {
                return None;
            }
            vm.depth += 1;
            let r = match construct_fast(vm, &parent, args, nt) {
                Some(r) => r,
                None => vm.construct(&Value::Obj(parent), args, Some(nt)),
            };
            vm.depth -= 1;
            Some(r)
        }
        ClosureKind::DerivedConstructor => {
            let ff = code.fast.get()?;
            let empty = Value::Empty;
            let ctx = FastCtx { code: code as *const FuncCode, env: &c.env, this: &empty, func: f, nt };
            let mut out = std::mem::MaybeUninit::<Value>::uninit();
            CTOR_HINT.with(|h| h.set(code.ctor_cap.get() as usize));
            vm.depth += 1;
            let st = ff(vm, &ctx, args.as_ptr(), args.len() as u32, out.as_mut_ptr());
            vm.depth -= 1;
            CTOR_HINT.with(|h| h.set(0));
            let v = out.assume_init();
            if st != 0 {
                return Some(Err(v));
            }
            if let View::Obj(o) = (&v).view() {
                let n = o.borrow().props.named_count();
                if n > code.ctor_cap.get() as usize && n < 64 {
                    code.ctor_cap.set(n as u8);
                }
            }
            Some(Ok(v))
        }
        _ => None,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_supercall(vm: *mut Vm, argc: u32, base: *mut Value, exc: *mut Value) -> u32 {
    let vm = &mut *vm;
    let func = take(base);
    let nt = take(base.add(1));
    let n = argc as usize;
    let args = std::slice::from_raw_parts(base.add(2), n);
    let r = match (&func).view() {
        View::Obj(fo) => match vm.get_prototype_of(fo) {
            Ok(Some(p)) if p.is_constructor() => {
                let nto = nt.as_object().cloned();
                vm.construct(&Value::Obj(p), args, nto.as_ref())
            }
            Ok(_) => vm.type_error("Super constructor is not a constructor"),
            Err(e) => Err(e),
        },
        _ => vm.syntax_error("'super' keyword unexpected here"),
    };
    for i in 0..n {
        take(base.add(2 + i));
    }
    done(r, base, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_new(vm: *mut Vm, argc: u32, base: *mut Value, exc: *mut Value) -> u32 {
    let vm = &mut *vm;
    let ctor = take(base);
    let n = argc as usize;
    let args = std::slice::from_raw_parts(base.add(1), n);
    if let View::Obj(f) = (&ctor).view() {
        if let Some(r) = construct_fast(vm, f, args, f) {
            for i in 0..n {
                take(base.add(1 + i));
            }
            return done(r, base, exc);
        }
    }
    let r = if matches!((&ctor).view(), View::Obj(o) if o.is_constructor()) {
        vm.construct(&ctor, args, None)
    } else {
        vm.type_error(&format!("{} is not a constructor", crate::exec::describe(&ctor)))
    };
    for i in 0..n {
        take(base.add(1 + i));
    }
    done(r, base, exc)
}

fn env_word(e: Env) -> usize {
    unsafe { std::mem::transmute::<Env, usize>(e) }
}

unsafe fn env_owned(w: usize) -> Env {
    std::mem::transmute::<usize, Env>(w)
}

unsafe fn env_borrowed(w: usize) -> std::mem::ManuallyDrop<Env> {
    std::mem::ManuallyDrop::new(env_owned(w))
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_env_enter(vm: *mut Vm, ctx: *const FastCtx, out: *mut usize, exc: *mut Value) -> u32 {
    let c = code(ctx);
    let cenv = (*(*ctx).env).clone();
    let env = Env::new(c.fn_layout.clone(), cenv);
    std::ptr::write(out, env_word(env));
    let st = ov_f_env_specials(vm, ctx, env.word() as usize, exc);
    if st != 0 {
        std::ptr::write(out, 0);
    }
    st
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_env_specials(vm: *mut Vm, ctx: *const FastCtx, cur: usize, exc: *mut Value) -> u32 {
    let c = code(ctx);
    let env = *env_borrowed(cur);
    let this = &*(*ctx).this;
    let r: JsResult<()> = (|| {
        if let Some(s) = c.this_slot {
            let t = if c.strict {
                this.clone()
            } else {
                match this.view() {
                    View::Undefined | View::Null | View::Empty => Value::Obj((*vm).global.clone()),
                    View::Obj(_) => this.clone(),
                    _ => Value::Obj((*vm).to_object(this)?),
                }
            };
            env.set(s as usize, t);
        }
        Ok(())
    })();
    if let Some(s) = c.new_target_slot {
        let nt = (*ctx).nt;
        env.set(s as usize, if nt.is_null() { Value::Undefined } else { Value::Obj((*nt).clone()) });
    }
    if let Some(s) = c.func_slot {
        env.set(s as usize, Value::Obj((*(*ctx).func).clone()));
    }
    if let Some(s) = c.self_slot {
        env.set(s as usize, Value::Obj((*(*ctx).func).clone()));
    }
    if let Some(s) = c.home_slot {
        let h = match &(*(*ctx).func).borrow().class {
            Class::Function(k) => match &**k {
                FuncKind::Closure(cl) => cl.home.clone().map_or(Value::Undefined, Value::Obj),
                _ => Value::Undefined,
            },
            _ => Value::Undefined,
        };
        env.set(s as usize, h);
    }
    match r {
        Ok(()) => 0,
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_derived_ret_env(vm: *mut Vm, ctx: *const FastCtx, out: *mut Value, cur: usize, exc: *mut Value) -> u32 {
    let c = code(ctx);
    let mut e = (*env_borrowed(cur)).clone();
    loop {
        if Rc::ptr_eq(&e.borrow().layout, &c.fn_layout) {
            break;
        }
        match e.parent() {
            Some(p) => e = p,
            None => break,
        }
    }
    let this = match c.this_slot {
        Some(s) => e.get(s as usize),
        None => Value::Empty,
    };
    ov_f_derived_ret(vm, out, &this, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_derived_ret(vm: *mut Vm, out: *mut Value, this: *const Value, exc: *mut Value) -> u32 {
    let v = std::ptr::read(out);
    let r: JsResult<Value> = if v.is_object() {
        Ok(v)
    } else if v.is_undefined() {
        if (*this).is_empty() {
            (*vm).reference_error("Must call super constructor in derived class before accessing 'this' or returning from derived constructor")
        } else {
            Ok((*this).clone())
        }
    } else {
        (*vm).type_error("Derived constructors may only return object or undefined")
    };
    done(r, out, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_createargs(vm: *mut Vm, ctx: *const FastCtx, args: *const Value, argc: u32, dst: *mut Value) {
    let c = code(ctx);
    let list: &[Value] = if argc == 0 { &[] } else { std::slice::from_raw_parts(args, argc as usize) };
    let a = (*vm).create_arguments(list, Some((*(*ctx).func).clone()), c.strict || !c.simple_params);
    *dst = Value::Obj(a);
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_restargs(vm: *mut Vm, args: *const Value, argc: u32, from: u32, dst: *mut Value) {
    let from = from as usize;
    let n = (argc as usize).saturating_sub(from);
    std::ptr::write(dst, Value::Obj((*vm).new_array_with(n, |i| (*args.add(from + i)).clone())));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_env_push(ctx: *const FastCtx, layout: u32, cur: usize, out: *mut usize) {
    let l = code(ctx).layouts[layout as usize].clone();
    std::ptr::write(out, env_word(Env::new(l, Some(env_owned(cur)))));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_env_pop(cur: usize, out: *mut usize) {
    let e = env_owned(cur);
    std::ptr::write(out, env_word(e.parent().expect("scope chain")));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_env_copy(cur: usize, out: *mut usize) {
    let e = env_owned(cur);
    std::ptr::write(out, env_word(e.copy()));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_env_put(cur: usize, slot: u32, src: *const Value) {
    (*env_borrowed(cur)).set(slot as usize, (*src).clone());
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_env_release(cur: usize) {
    if cur != 0 {
        env_owned(cur);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_closure(vm: *mut Vm, ctx: *const FastCtx, idx: u32, cur: usize, dst: *mut Value) {
    let c = code(ctx).funcs[idx as usize].clone();
    let env = (*env_borrowed(cur)).clone();
    std::ptr::write(dst, Value::Obj((*vm).make_function(c, Some(env))));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_closure_plain(vm: *mut Vm, ctx: *const FastCtx, idx: u32, dst: *mut Value) {
    let c = code(ctx).funcs[idx as usize].clone();
    let env = (*(*ctx).env).clone();
    std::ptr::write(dst, Value::Obj((*vm).make_function(c, env)));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_getvar_env(vm: *mut Vm, cur: usize, hops: u32, slot: u32, dst: *mut Value, exc: *mut Value) -> u32 {
    let env = env_borrowed(cur);
    let v = env.read_at(hops as usize, slot as usize);
    if v.is_empty() {
        let e = env.ancestor(hops as usize);
        let name = e.borrow().layout.names[slot as usize].clone();
        let r: JsResult<()> = if name.to_rust() == "%this" {
            (*vm).reference_error(
                "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
            )
        } else {
            (*vm).tdz_error(&name)
        };
        return done_unit(r, exc);
    }
    std::ptr::write(dst, v);
    0
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_setvar_env(vm: *mut Vm, cur: usize, hops: u32, slot: u32, src: *mut Value, exc: *mut Value) -> u32 {
    let v = take(src);
    let env = env_borrowed(cur);
    if !env.write_at(hops as usize, slot as usize, v) {
        let name = env.ancestor(hops as usize).borrow().layout.names[slot as usize].clone();
        let r: JsResult<()> = (*vm).tdz_error(&name);
        return done_unit(r, exc);
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_tdz(vm: *mut Vm, ctx: *const FastCtx, layout: u32, slot: u32, exc: *mut Value) -> u32 {
    let c = code(ctx);
    let name = if layout == u32::MAX { c.fn_layout.names[slot as usize].clone() } else { c.layouts[layout as usize].names[slot as usize].clone() };
    let r: JsResult<()> = if name.to_rust() == "%this" {
        (*vm).reference_error(
            "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
        )
    } else {
        (*vm).tdz_error(&name)
    };
    done_unit(r, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_getouter(vm: *mut Vm, ctx: *const FastCtx, hops: u32, slot: u32, dst: *mut Value, exc: *mut Value) -> u32 {
    if crate::fast_ic::icstat_on() { crate::fast_ic::icstat(&format!("h{hops}"), "getouter"); }
    let env = (*(*ctx).env).as_ref().expect("scope chain").ancestor(hops as usize);
    let v = env.get(slot as usize);
    if v.is_empty() {
        let name = env.borrow().layout.names[slot as usize].clone();
        let r: JsResult<()> = (*vm).tdz_error(&name);
        return done_unit(r, exc);
    }
    std::ptr::write(dst, v);
    0
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_setouter(vm: *mut Vm, ctx: *const FastCtx, hops: u32, slot: u32, src: *mut Value, exc: *mut Value) -> u32 {
    let v = take(src);
    let env = (*(*ctx).env).as_ref().expect("scope chain");
    if !env.write_at(hops as usize, slot as usize, v) {
        let name = env.ancestor(hops as usize).borrow().layout.names[slot as usize].clone();
        let r: JsResult<()> = (*vm).tdz_error(&name);
        return done_unit(r, exc);
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_special(vm: *mut Vm, ctx: *const FastCtx, kind: u32, dst: *mut Value, exc: *mut Value) -> u32 {
    let c = &*ctx;
    let r: JsResult<Value> = match kind {
        0 => {
            let this = &*c.this;
            if code(ctx).strict {
                Ok(this.clone())
            } else {
                match this.view() {
                    View::Undefined | View::Null | View::Empty => Ok(Value::Obj((*vm).global.clone())),
                    View::Obj(_) => Ok(this.clone()),
                    _ => (*vm).to_object(this).map(Value::Obj),
                }
            }
        }
        1 => Ok(if c.nt.is_null() { Value::Undefined } else { Value::Obj((*c.nt).clone()) }),
        3 => Ok(match &(*c.func).borrow().class {
            Class::Function(k) => match &**k {
                FuncKind::Closure(cl) => cl.home.clone().map_or(Value::Undefined, Value::Obj),
                _ => Value::Undefined,
            },
            _ => Value::Undefined,
        }),
        _ => Ok(Value::Obj((*c.func).clone())),
    };
    done(r, dst, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_loadthis(vm: *mut Vm, dst: *mut Value) {
    std::ptr::write(dst, Value::Obj((*vm).global.clone()));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_tick(vm: *mut Vm, exc: *mut Value, ctx: *const FastCtx, pc: u32) -> u32 {
    let osr = crate::tier::tick((*ctx).code, pc);
    let vm = &mut *vm;
    vm.ticks = vm.ticks.wrapping_add(1024);
    crate::gc::collect::poll(vm);
    if vm.deadline_exceeded() {
        let r: JsResult<()> = vm.range_error("Execution time limit exceeded");
        return done_unit(r, exc);
    }
    if osr {
        2
    } else {
        0
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_cleanup(slots: *mut Value, n: u32) {
    for i in 0..n as usize {
        std::ptr::drop_in_place(slots.add(i));
        std::ptr::write(slots.add(i), Value::Undefined);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_unwind(slots: *mut Value, n: u32, exc: *mut Value, out: *mut Value) {
    std::ptr::write(out, take(exc));
    ov_f_cleanup(slots, n);
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_forin_start(vm: *mut Vm, a: *mut Value, exc: *mut Value) -> u32 {
    let v = take(a);
    done((*vm).for_in_start(&v), a, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_await_mark(vm: *mut Vm, f: *const Value) {
    let vm = &mut *vm;
    match (*f).view() {
        View::Obj(o) => {
            vm.await_callee = o.0.word();
            vm.await_serial = crate::gc::handle::serial_of(o.0.addr());
            vm.await_realm = vm.realm;
        }
        _ => vm.await_callee = 0,
    }
}

pub fn await_marked(vm: &mut Vm, f: &Obj) -> bool {
    std::mem::take(&mut vm.await_callee) == f.0.word() && vm.await_serial == crate::gc::handle::serial_of(f.0.addr()) && vm.await_realm == vm.realm
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_forin_state(it: *const Value) -> *mut crate::objops::ForInState {
    crate::objops::forin_state(&*it)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_forin_fast(vm: *mut Vm, a: *mut Value) -> *mut crate::objops::ForInState {
    let View::Obj(o) = (*a).view() else { return std::ptr::null_mut() };
    let o = *o;
    match (*vm).for_in_fast(&o) {
        Some((v, p)) => {
            *a = v;
            p
        }
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_forin_end(vm: *mut Vm, it: *mut Value) {
    let v = take(it);
    (*vm).forin_release(&v);
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_forin_next(vm: *mut Vm, it: *mut Value, dst: *mut Value, exc: *mut Value) -> u32 {
    match (*vm).for_in_next(&*it) {
        Ok(Some(k)) => {
            std::ptr::write(dst, k);
            0
        }
        Ok(None) => {
            take(it);
            2
        }
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

#[repr(C)]
pub struct GenFrame {
    pub live: u8,
    frame: std::mem::MaybeUninit<crate::interp::Frame>,
}

pub const GEN_FRAME_SIZE: usize = std::mem::size_of::<GenFrame>();

#[no_mangle]
pub unsafe extern "C" fn ov_f_op(
    vm: *mut Vm,
    ctx: *const FastCtx,
    gf: *mut GenFrame,
    base: *mut Value,
    depth: u32,
    cap: u32,
    pc: u32,
    exc: *mut Value,
) -> u32 {
    generic_op(vm, ctx, gf, base, depth, cap, pc, exc, 0)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_op_env(
    vm: *mut Vm,
    ctx: *const FastCtx,
    gf: *mut GenFrame,
    base: *mut Value,
    depth: u32,
    cap: u32,
    pc: u32,
    exc: *mut Value,
    cur: usize,
) -> u32 {
    generic_op(vm, ctx, gf, base, depth, cap, pc, exc, cur)
}

#[allow(clippy::too_many_arguments)]
unsafe fn generic_op(
    vm: *mut Vm,
    ctx: *const FastCtx,
    gf: *mut GenFrame,
    base: *mut Value,
    depth: u32,
    cap: u32,
    pc: u32,
    exc: *mut Value,
    cur: usize,
) -> u32 {
    let vm = &mut *vm;
    let gf = &mut *gf;
    let c = &*ctx;
    if gf.live == 0 {
        Rc::increment_strong_count(c.code);
        gf.frame.write(crate::interp::Frame {
            code: Rc::from_raw(c.code),
            pc: 0,
            stack: Vec::from_raw_parts(base, 0, cap as usize),
            env: (*c.env).clone(),
            fn_env: None,
            handlers: Vec::new(),
            args: Vec::new(),
            retval: Value::Undefined,
            func: None,
            delegate: crate::interp::Delegate::Idle,
        });
        gf.live = 1;
    }
    let f = gf.frame.assume_init_mut();
    if cur != 0 {
        f.env = Some((*env_borrowed(cur)).clone());
    }
    f.stack.set_len(depth as usize);
    f.pc = pc as usize;
    let r = crate::exec::step_slow(vm, f, &*c.code);
    let after = f.stack.len();
    for i in after..cap as usize {
        std::ptr::write(base.add(i), Value::Undefined);
    }
    match r {
        Ok(crate::interp::Flow::Next) => 0,
        Ok(_) => {
            let e = vm.type_error::<()>("unsupported operation in compiled code").err().unwrap_or(Value::Undefined);
            std::ptr::write(exc, e);
            1
        }
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_bind_twice(vm: *mut Vm, exc: *mut Value) {
    let r: JsResult<()> = (*vm).reference_error("Super constructor may only be called once");
    if let Err(e) = r {
        std::ptr::write(exc, e);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_gen_drop(gf: *mut GenFrame) {
    let gf = &mut *gf;
    if gf.live != 0 {
        gf.live = 0;
        let f = gf.frame.assume_init_mut();
        std::mem::forget(std::mem::take(&mut f.stack));
        std::ptr::drop_in_place(f);
    }
}

pub fn symbols() -> Vec<(&'static str, usize)> {
    let mut v = symbols_core();
    v.extend(crate::fast_ic::symbols());
    v.extend(crate::inline_alloc::symbols());
    v.extend(crate::fwd::symbols());
    v.extend(crate::call_link::symbols());
    v
}

fn symbols_core() -> Vec<(&'static str, usize)> {
    vec![
        ("ov_f_op", ov_f_op as *const () as usize),
        ("ov_f_streq_k", ov_f_streq_k as *const () as usize),
        ("ov_f_typeof_is", ov_f_typeof_is as *const () as usize),
        ("ov_f_op_env", ov_f_op_env as *const () as usize),
        ("ov_f_bind_twice", ov_f_bind_twice as *const () as usize),
        ("ov_f_restargs", ov_f_restargs as *const () as usize),
        ("ov_f_createargs", ov_f_createargs as *const () as usize),
        ("ov_f_derived_ret", ov_f_derived_ret as *const () as usize),
        ("ov_f_derived_ret_env", ov_f_derived_ret_env as *const () as usize),
        ("ov_f_gen_drop", ov_f_gen_drop as *const () as usize),
        ("ov_f_str", ov_f_str as usize),
        ("ov_f_binop", ov_f_binop as usize),
        ("ov_f_concat", ov_f_concat as usize),
        ("ov_f_tostr", ov_f_tostr as usize),
        ("ov_f_cmp", ov_f_cmp as usize),
        ("ov_f_unop", ov_f_unop as usize),
        ("ov_f_truthy", ov_f_truthy as usize),
        ("ov_f_truthy_ref", ov_f_truthy_ref as usize),
        ("ov_f_coercible", ov_f_coercible as usize),
        ("ov_f_getglobal", ov_f_getglobal as usize),
        ("ov_f_setglobal", ov_f_setglobal as usize),
        ("ov_f_setglobal_cached", ov_f_setglobal_cached as usize),
        ("ov_f_typeofglobal", ov_f_typeofglobal as usize),
        ("ov_f_typeof_obj", ov_f_typeof_obj as usize),
        ("ov_f_str_eq", ov_f_str_eq as usize),
        ("ov_f_getglobal_cached", ov_f_getglobal_cached as usize),
        ("ov_f_getprop", ov_f_getprop as usize),
        ("ov_f_setprop", ov_f_setprop as usize),
        ("ov_f_getelem", ov_f_getelem as usize),
        ("ov_f_setelem", ov_f_setelem as usize),
        ("ov_f_numop", ov_f_numop as usize),
        ("ov_f_overflow", ov_f_overflow as usize),
        ("ov_f_call", ov_f_call as usize),
        ("ov_f_call_cached", ov_f_call_cached as usize),
        ("ov_f_new", ov_f_new as usize),
        ("ov_f_supercall", ov_f_supercall as usize),
        ("ov_f_tdz", ov_f_tdz as usize),
        ("ov_f_env_enter", ov_f_env_enter as usize),
        ("ov_f_env_specials", ov_f_env_specials as usize),
        ("ov_f_env_push", ov_f_env_push as usize),
        ("ov_f_env_pop", ov_f_env_pop as usize),
        ("ov_f_env_copy", ov_f_env_copy as usize),
        ("ov_f_env_release", ov_f_env_release as usize),
        ("ov_f_env_put", ov_f_env_put as usize),
        ("ov_f_closure", ov_f_closure as usize),
        ("ov_f_closure_plain", ov_f_closure_plain as usize),
        ("ov_f_getvar_env", ov_f_getvar_env as usize),
        ("ov_f_setvar_env", ov_f_setvar_env as usize),
        ("ov_f_getouter", ov_f_getouter as usize),
        ("ov_f_setouter", ov_f_setouter as usize),
        ("ov_f_special", ov_f_special as usize),
        ("ov_f_loadthis", ov_f_loadthis as usize),
        ("ov_f_tick", ov_f_tick as usize),
        ("ov_f_hot", crate::tier::ov_f_hot as usize),
        ("ov_f_guardcode", ov_f_guardcode as usize),
        ("ov_f_guardfn", ov_f_guardfn as usize),
        ("ov_f_guardprop", ov_f_guardprop as usize),
        ("ov_f_cleanup", ov_f_cleanup as usize),
        ("ov_f_unwind", ov_f_unwind as usize),
        ("ov_f_forin_start", ov_f_forin_start as usize),
        ("ov_f_forin_next", ov_f_forin_next as usize),
        ("ov_f_forin_state", ov_f_forin_state as usize),
        ("ov_f_forin_fast", ov_f_forin_fast as usize),
        ("ov_f_forin_end", ov_f_forin_end as usize),
        ("ov_f_await_mark", ov_f_await_mark as usize),
        ("ov_f_forawait_result", crate::delegate::ov_f_forawait_result as usize),
    ]
}

pub fn attach_num(root: &Rc<FuncCode>, nums: &[usize]) {
    for (code, n) in crate::aot::flatten(root).iter().zip(nums) {
        code.num.set(*n);
    }
}

pub fn attach_fast(root: &Rc<FuncCode>, fns: &[Option<FastFn>]) {
    for (code, f) in crate::aot::flatten(root).iter().zip(fns) {
        if f.is_some() {
            if crate::coro::resumable(code) {
                code.resume.set(*f);
            } else {
                code.fast.set(*f);
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_guardfn(vm: *mut Vm, v: *const Value, want: usize) -> u32 {
    use crate::object::{Class, FuncKind};
    let View::Obj(o) = (&*v).view() else { return 0 };
    let d = &*o.0.data.as_ptr();
    let Class::Function(k) = &d.class else { return 0 };
    let FuncKind::Closure(c) = &**k else { return 0 };
    (c.realm == (*vm).realm && c.code.fast.get().map(|f| f as usize) == Some(want)) as u32
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_guardcode(vm: *mut Vm, v: *const Value, want: usize) -> u32 {
    use crate::object::{Class, FuncKind};
    let View::Obj(o) = (&*v).view() else { return 0 };
    let d = &*o.0.data.as_ptr();
    let Class::Function(k) = &d.class else { return 0 };
    let FuncKind::Closure(c) = &**k else { return 0 };
    (c.realm == (*vm).realm && &*c.code as *const FuncCode as usize == want) as u32
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_guardprop(_vm: *mut Vm, ctx: *const FastCtx, idx: u32, v: *const Value) -> u32 {
    use crate::object::Class;
    let key = PropKey::from_jsstr(code(ctx).strs[idx as usize].clone());
    let View::Obj(o) = (&*v).view() else { return 0 };
    let mut cur = *o;
    loop {
        if matches!(cur.borrow().class, Class::Proxy(_)) || cur.get_own(&key).is_some() {
            return 0;
        }
        let p = cur.borrow().proto;
        match p {
            Some(p) => cur = p,
            None => return 1,
        }
    }
}
