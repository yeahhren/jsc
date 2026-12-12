use crate::value::View;
use crate::fast::FastCtx;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, ALL, WRITABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub const KIND_OWN_READ: u32 = 1;
pub const KIND_PROTO_READ: u32 = 2;
pub const KIND_OWN_WRITE: u32 = 3;
pub const KIND_ADD_CHECKED: u32 = 4;
pub const KIND_ADD_PLAIN: u32 = 6;
pub const KIND_STR_PROTO: u32 = 7;
pub const KIND_TA_LEN: u32 = 8;
pub const KIND_ABSENT: u32 = 9;
pub const KIND_ADD_CHAIN: u32 = 10;
pub const KIND_LIT: u32 = 11;
pub const KIND_ARR_LEN: u32 = 12;
pub const KIND_PROTO_DEEP: u32 = 13;
pub const KIND_HAS_OWN: u32 = 14;
pub const KIND_HAS_PROTO: u32 = 15;
pub const KIND_HAS_ABSENT: u32 = 16;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct PropCache {
    pub shape: usize,
    pub to: usize,
    pub holder: usize,
    pub hshape: usize,
    pub h2shape: usize,
    pub idx: u32,
    pub kind: u32,
    pub h2: usize,
    pub chain: usize,
    pub poly: usize,
    pub wset: usize,
}

pub const PC_SHAPE: i32 = 0;
pub const PC_HOLDER: i32 = 16;
pub const PC_HSHAPE: i32 = 24;
pub const PC_TO: i32 = 8;
pub const PC_IDX: i32 = 40;
pub const PC_KIND: i32 = 44;
pub const PC_H2: i32 = 48;
pub const PC_H2SHAPE: i32 = 32;

pub const PROP_CACHE_SIZE: usize = std::mem::size_of::<PropCache>();

pub fn new_prop_cache() -> usize {
    crate::gc::pin(Box::new(PropCache { shape: 0, to: 0, holder: 0, hshape: 0, h2shape: 0, idx: 0, kind: 0, h2: 0, chain: 0, poly: 0, wset: 0 })) as usize
}

pub fn obj_raw(o: &Obj) -> usize {
    o.0.word() as usize
}

unsafe fn take(p: *mut Value) -> Value {
    std::mem::replace(&mut *p, Value::Undefined)
}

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

fn code<'a>(ctx: *const FastCtx) -> &'a crate::bytecode::FuncCode {
    unsafe { &*(*ctx).code }
}

fn named_ok(c: &Class) -> bool {
    crate::object::named_class(c)
}

pub(crate) fn numeric_key(key: &PropKey) -> bool {
    match key {
        PropKey::Index(_) => true,
        PropKey::Str(s) => crate::builtins::typedarray::exotic::canonical_numeric(s).is_some(),
        PropKey::Sym(_) => false,
    }
}

#[inline]
unsafe fn plain_dict(o: &Obj) -> bool {
    let d = &*o.0.data.as_ptr();
    d.props.has_dict() && matches!(d.class, Class::Ordinary)
}

unsafe fn dict_chain_get(o: &Obj, key: &PropKey) -> Option<Value> {
    if !matches!(key, PropKey::Str(_) | PropKey::Sym(_)) || !plain_dict(o) {
        return None;
    }
    let d = &*o.0.data.as_ptr();
    if let Some(p) = d.props.get(key) {
        return match p {
            crate::property::PropRef::Stored(p) => p.val().filter(|v| !v.is_empty()).cloned(),
            crate::property::PropRef::Elem(_) => None,
        };
    }
    let mut cur = d.proto.as_ref();
    let mut n = 0;
    while let Some(p) = cur {
        let pd = &*p.0.data.as_ptr();
        n += 1;
        if n > 16 || !matches!(pd.class, Class::Ordinary | Class::Function(_)) {
            return None;
        }
        match pd.props.get(key) {
            Some(crate::property::PropRef::Stored(pp)) => return pp.val().filter(|v| !v.is_empty()).cloned(),
            Some(crate::property::PropRef::Elem(_)) => return None,
            None => {}
        }
        cur = pd.proto.as_ref();
    }
    Some(Value::Undefined)
}

unsafe fn dict_chain_has(o: &Obj, key: &PropKey) -> Option<bool> {
    if !matches!(key, PropKey::Str(_) | PropKey::Sym(_)) || !plain_dict(o) {
        return None;
    }
    let d = &*o.0.data.as_ptr();
    if d.props.get(key).is_some() {
        return Some(true);
    }
    let mut cur = d.proto.as_ref();
    let mut n = 0;
    while let Some(p) = cur {
        let pd = &*p.0.data.as_ptr();
        n += 1;
        if n > 16 || !matches!(pd.class, Class::Ordinary | Class::Function(_)) {
            return None;
        }
        if pd.props.get(key).is_some() {
            return Some(true);
        }
        cur = pd.proto.as_ref();
    }
    Some(false)
}

unsafe fn chain_clear(mut p: Option<&Obj>, key: &PropKey) -> bool {
    let mut n = 0;
    while let Some(o) = p {
        let d = &*o.0.data.as_ptr();
        n += 1;
        if n > 8 || !matches!(d.class, Class::Ordinary | Class::Function(_)) || d.props.get(key).is_some() {
            return false;
        }
        p = d.proto.as_ref();
    }
    true
}

unsafe fn dict_store(o: &Obj, key: &PropKey, v: *mut Value) -> bool {
    let d = &mut *o.0.data.as_ptr();
    if !d.props.has_dict() || !matches!(d.class, Class::Ordinary) || matches!(key, PropKey::Index(_)) {
        return false;
    }
    o.0.barrier();
    let val = (*v).clone();
    match d.props.dict_set_data(key, val) {
        Ok(true) => true,
        Ok(false) => {
            if !chain_clear(d.proto.as_ref(), key) {
                return false;
            }
            let d = &mut *o.0.data.as_ptr();
            d.props.dict_add(key.clone(), (*v).clone());
            true
        }
        Err(_) => false,
    }
}

fn class_ok(c: &Class) -> bool {
    matches!(c, Class::Ordinary | Class::Array)
}

fn data_at(d: &crate::object::ObjData, i: usize) -> Option<&Value> {
    match d.props.val_at(i) {
        Some(p) => p.val().filter(|v| !v.is_empty()),
        _ => None,
    }
}

unsafe fn chain_slot(c: &mut PropCache) -> &mut Chain {
    if c.chain == 0 {
        c.chain = Box::into_raw(Box::new(Chain { n: 0, v: [(0, 0); 8] })) as usize;
    }
    &mut *(c.chain as *mut Chain)
}

unsafe fn absent_chain(d: &crate::object::ObjData, key: &PropKey, out: &mut Chain) -> bool {
    let mut cur = d.proto.clone();
    let mut n = 0usize;
    while let Some(p) = cur {
        let h = &*p.0.data.as_ptr();
        let ha = h.props.shape_addr();
        if ha == 0 || n >= 8 || !matches!(h.class, Class::Ordinary) || !h.props.no_indexed() || h.props.find_named(key).is_some() {
            return false;
        }
        out.v[n] = (obj_raw(&p), ha);
        n += 1;
        cur = h.proto.clone();
    }
    out.n = n as u32;
    true
}

unsafe fn chain_valid(d: &crate::object::ObjData, ch: &Chain) -> bool {
    let mut cur = d.proto.as_ref();
    for k in 0..ch.n as usize {
        let (raw, sh) = ch.v[k];
        match cur {
            Some(p) if obj_raw(p) == raw && (&*p.0.data.as_ptr()).props.shape_addr() == sh => cur = (&*p.0.data.as_ptr()).proto.as_ref(),
            _ => return false,
        }
    }
    cur.is_none()
}

unsafe fn retire(c: &mut PropCache) {
    if c.wset != 0 {
        crate::watch::release(c.wset);
        crate::poly_ic::forget_saved(c, c.wset);
        c.wset = 0;
    }
}

unsafe fn fill_read(o: &Obj, key: &PropKey, c: &mut PropCache) {
    if numeric_key(key) {
        return;
    }
    let d = &*o.0.data.as_ptr();
    let addr = d.props.shape_addr();
    if addr == 0 || !named_ok(&d.class) {
        return;
    }
    if let Some(i) = d.props.find_named(key) {
        if data_at(d, i).is_some() {
            retire(c);
            c.kind = KIND_OWN_READ;
            c.shape = addr;
            c.idx = i as u32;
        }
        return;
    }
    if d.props.get(key).is_some() || (matches!(d.class, Class::TypedArray(_)) && key == &PropKey::name("length")) {
        return;
    }
    fill_proto(d.proto.as_ref(), key, addr, c, false);
}

unsafe fn fill_proto(start: Option<&Obj>, key: &PropKey, addr: usize, c: &mut PropCache, str_recv: bool) -> bool {
    use crate::watch::Lookup;
    let Some(ch) = crate::watch::chain(start, key) else { return false };
    let (kind, holder, idx) = match ch.found {
        Lookup::Hit(h, i) => (if ch.conds.len() == 1 { KIND_PROTO_READ } else { KIND_PROTO_DEEP }, Some(h), i),
        Lookup::Miss => (KIND_ABSENT, None, 0),
        Lookup::Accessor(..) => return false,
    };
    if str_recv && kind == KIND_ABSENT {
        return false;
    }
    let kind = if str_recv { KIND_STR_PROTO } else { kind };
    let Some(id) = crate::watch::install(ch.conds, crate::watch::Dep::Cache(c as *mut PropCache)) else { return false };
    retire(c);
    c.shape = addr;
    c.h2 = ch.first as usize;
    c.idx = idx;
    match holder {
        Some(h) => {
            c.holder = obj_raw(&h);
            c.hshape = if kind == KIND_PROTO_READ { (&*h.0.data.as_ptr()).props.shape_addr() } else { 0 };
        }
        None => {
            c.holder = 0;
            c.hshape = 0;
        }
    }
    c.kind = kind;
    c.wset = id;
    true
}

struct Chain {
    n: u32,
    v: [(usize, usize); 8],
}

unsafe fn fill_ta_len(o: &Obj, c: &mut PropCache) {
    let d = &*o.0.data.as_ptr();
    if !matches!(d.class, Class::TypedArray(_)) {
        return;
    }
    let addr = d.props.shape_addr();
    let len = PropKey::name("length");
    if addr == 0 || d.props.find_named(&len).is_some() {
        return;
    }
    let mut chain: Vec<(usize, usize)> = Vec::new();
    let mut cur = d.proto.clone();
    while let Some(p) = cur {
        let h = &*p.0.data.as_ptr();
        let ha = h.props.shape_addr();
        if ha == 0 || chain.len() >= 8 {
            return;
        }
        chain.push((obj_raw(&p), ha));
        if h.props.find_named(&len).is_some() {
            c.kind = KIND_TA_LEN;
            c.shape = addr;
            let mut ch = Chain { n: chain.len() as u32, v: [(0, 0); 8] };
            ch.v[..chain.len()].copy_from_slice(&chain);
            c.holder = Box::into_raw(Box::new(ch)) as usize;
            return;
        }
        cur = h.proto.clone();
    }
}

pub fn kind_desc(v: &Value) -> &'static str {
    match v.view() {
        View::Obj(_) => "obj",
        View::Str(_) => "str",
        _ => if v.is_num() { "num" } else { "other" },
    }
}

pub fn callee_desc(v: &Value) -> String {
    if let View::Obj(o) = v.view() {
        let d = unsafe { &*o.0.data.as_ptr() };
        if let Class::Function(f) = &d.class {
            return match &**f {
                crate::object::FuncKind::Closure(c) => format!("js {}", c.code.name),
                crate::object::FuncKind::Native(_) => {
                    let nm = d.props.get(&PropKey::name("name")).and_then(|p| match p { crate::property::PropRef::Stored(v) => v.val().cloned(), _ => None });
                    let this = unsafe { &*(v as *const Value).add(1) };
                    let td = match this.view() { View::Obj(t) => match &unsafe { &*t.0.data.as_ptr() }.class { Class::Function(_) => { let tn = unsafe { &*t.0.data.as_ptr() }.props.get(&PropKey::name("name")).and_then(|p| match p { crate::property::PropRef::Stored(v) => v.val().cloned(), _ => None }); format!("fn {}", tn.map(|x| crate::exec::describe(&x)).unwrap_or_default()) }, Class::Array => "arr".into(), _ => "obj".into() }, View::Str(_) => "str".into(), _ => "prim".into() };
                    format!("native {} this={td}", nm.map(|x| crate::exec::describe(&x)).unwrap_or_default())
                }
                crate::object::FuncKind::Bound(_) => "bound".to_string(),
            };
        }
        return "obj".to_string();
    }
    "nonobj".to_string()
}

#[inline(always)]
pub fn icstat_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OV_ICSTAT").is_some())
}

pub fn icstat(key: &str, path: &'static str) {
    thread_local! { static M: std::cell::RefCell<(u64, std::collections::HashMap<(String, &'static str), u64>)> = Default::default(); }
    M.with(|m| {
        let mut m = m.borrow_mut();
        *m.1.entry((key.to_string(), path)).or_insert(0) += 1;
        m.0 += 1;
        if m.0 % 2_000_000 == 0 {
            let mut v: Vec<_> = m.1.iter().map(|(k, n)| (k.clone(), *n)).collect();
            v.sort_by(|a, b| b.1.cmp(&a.1));
            eprintln!("--- icstat {}", m.0);
            for ((k, p), n) in v.iter().take(40) { eprintln!("{n:9} {p:10} {k}"); }
        }
    });
}

pub(crate) unsafe fn inline_get(vm: *mut Vm, c: &PropCache, v: &Value) -> Option<Value> {
    if let View::Obj(o) = v.view() {
        if c.kind == KIND_OWN_READ || c.kind == KIND_PROTO_READ || c.kind == KIND_PROTO_DEEP || c.kind == KIND_ABSENT {
            let d = &*o.0.data.as_ptr();
            if d.props.shape_addr() == c.shape && named_ok(&d.class) {
                if c.kind == KIND_OWN_READ {
                    if let Some(v) = data_at(d, c.idx as usize) {
                        return Some(v.clone());
                    }
                } else if d.proto.as_ref().map_or(0, obj_raw) == c.h2 {
                    if c.kind == KIND_ABSENT {
                        return Some(Value::Undefined);
                    }
                    if let Some(v) = holder_slot(c) {
                        return Some(v);
                    }
                }
            }
        }
    }
    if c.kind == KIND_TA_LEN {
        if let View::Obj(o) = v.view() {
            let d = &*o.0.data.as_ptr();
            if d.props.shape_addr() == c.shape {
                let chain = &*(c.holder as *const Chain);
                let mut cur = d.proto.as_ref();
                let mut ok = true;
                for k in 0..chain.n as usize {
                    let (raw, sh) = chain.v[k];
                    match cur {
                        Some(p) if obj_raw(p) == raw && (&*p.0.data.as_ptr()).props.shape_addr() == sh => cur = (&*p.0.data.as_ptr()).proto.as_ref(),
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    if let Some(n) = crate::builtins::typedarray::direct::length(o) {
                        return Some(Value::Num(n as f64));
                    }
                }
            }
        }
    }
    if let View::Str(_) = v.view() {
        if c.kind == KIND_STR_PROTO {
            let _ = vm;
            return holder_slot(c);
        }
    }
    None
}

#[inline(always)]
unsafe fn holder_slot(c: &PropCache) -> Option<Value> {
    if c.holder == 0 {
        return None;
    }
    let h = Obj(crate::objref::ObjRef::from_word(c.holder as u64));
    data_at(&*h.0.data.as_ptr(), c.idx as usize).cloned()
}

unsafe fn fill_has(o: &Obj, key: &PropKey, c: &mut PropCache) -> bool {
    use crate::watch::Lookup;
    if numeric_key(key) {
        return false;
    }
    let d = &*o.0.data.as_ptr();
    let addr = d.props.shape_addr();
    if addr == 0 || !d.props.named {
        return false;
    }
    if d.props.find_named(key).is_some() {
        retire(c);
        c.kind = KIND_HAS_OWN;
        c.shape = addr;
        c.h2 = 0;
        c.holder = 0;
        c.hshape = 0;
        return true;
    }
    if d.props.get(key).is_some() {
        return false;
    }
    let Some(ch) = crate::watch::chain(d.proto.as_ref(), key) else { return false };
    let kind = match ch.found {
        Lookup::Hit(..) | Lookup::Accessor(..) => KIND_HAS_PROTO,
        Lookup::Miss => KIND_HAS_ABSENT,
    };
    let Some(id) = crate::watch::install(ch.conds, crate::watch::Dep::Cache(c as *mut PropCache)) else { return false };
    retire(c);
    c.shape = addr;
    c.h2 = ch.first as usize;
    c.holder = 0;
    c.hshape = 0;
    c.kind = kind;
    c.wset = id;
    true
}

#[inline(always)]
pub(crate) unsafe fn inline_has(c: &PropCache, v: &Value) -> Option<bool> {
    let View::Obj(o) = v.view() else { return None };
    let d = &*o.0.data.as_ptr();
    if c.kind < KIND_HAS_OWN || d.props.shape_addr() != c.shape || !d.props.named {
        return None;
    }
    if c.kind == KIND_HAS_OWN {
        return Some(true);
    }
    if d.proto.as_ref().map_or(0, obj_raw) != c.h2 {
        return None;
    }
    Some(c.kind == KIND_HAS_PROTO)
}

unsafe fn has_slow(vm: *mut Vm, c: &mut PropCache, key: &PropKey, recv: &Value) -> JsResult<bool> {
    let View::Obj(o) = recv.view() else {
        return (*vm).type_error("Cannot use 'in' operator to search for a key in a non-object");
    };
    if let Some(r) = dict_chain_has(o, key) {
        return Ok(r);
    }
    if c.kind == 0 && fill_has(o, key, c) {
        if let Some(r) = inline_has(c, recv) {
            return Ok(r);
        }
    }
    if let Some(r) = crate::poly_ic::has_site(&*vm, c, key, recv) {
        return Ok(r);
    }
    (*vm).has_property(o, key)
}

unsafe fn put_bool(r: JsResult<bool>, dst: *mut Value, exc: *mut Value) -> u32 {
    match r {
        Ok(b) => {
            std::ptr::write(dst, Value::Bool(b));
            0
        }
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_hasprop_ic(vm: *mut Vm, ctx: *const FastCtx, idx: u32, slot: *mut Value, exc: *mut Value, cache: *mut PropCache) -> u32 {
    let c = &mut *cache;
    let o = take(slot);
    if let Some(r) = inline_has(c, &o) {
        std::ptr::write(slot, Value::Bool(r));
        return 0;
    }
    let key = PropKey::from_jsstr(code(ctx).strs[idx as usize].clone());
    put_bool(has_slow(vm, c, &key, &o), slot, exc)
}

unsafe fn pin_key(c: &mut PropCache, k: &Value) {
    if c.to == k.to_bits() as usize {
        return;
    }
    crate::gc::root::perm(k.to_bits());
    c.to = k.to_bits() as usize;
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_in_ic(vm: *mut Vm, base: *mut Value, exc: *mut Value, cache: *mut PropCache) -> u32 {
    let c = &mut *cache;
    let k = take(base);
    let o = take(base.add(1));
    let atom = matches!(k.view(), View::Str(s) if s.is_atom());
    if atom && c.to == k.to_bits() as usize {
        if let Some(r) = inline_has(c, &o) {
            std::ptr::write(base, Value::Bool(r));
            return 0;
        }
    }
    let r = (|| -> JsResult<bool> {
        let View::Obj(ob) = o.view() else {
            return (*vm).type_error("Cannot use 'in' operator to search for a key in a non-object");
        };
        let key = (*vm).to_property_key(&k)?;
        if let Some(r) = dict_chain_has(ob, &key) {
            return Ok(r);
        }
        let refill = atom
            && (c.kind == 0 || {
                c.idx += 1;
                c.idx >= 16
            });
        if refill && fill_has(ob, &key, c) {
            c.idx = 0;
            pin_key(c, &k);
            if let Some(r) = inline_has(c, &o) {
                return Ok(r);
            }
        }
        if let Some(r) = crate::poly_ic::has_key(&*vm, &o, &key) {
            return Ok(r);
        }
        (*vm).has_property(ob, &key)
    })();
    put_bool(r, base, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_instanceof(vm: *mut Vm, base: *mut Value, exc: *mut Value) -> u32 {
    let v = take(base);
    let t = take(base.add(1));
    let r = (*vm).instance_of(&v, &t);
    put_bool(r, base, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_getprop_ic(vm: *mut Vm, ctx: *const FastCtx, idx: u32, slot: *mut Value, exc: *mut Value, cache: *mut PropCache) -> u32 {
    let c = &mut *cache;
    let st = icstat_on();
    let tag = |path: &'static str| { if st { icstat(&format!("{} k={} poly={} in {}", code(ctx).strs[idx as usize], (*cache).kind, (*cache).poly != 0, code(ctx).name), path); } };
    let prim = !matches!((&*slot).view(), View::Obj(_));
    if let Some(r) = inline_get(vm, c, &*slot) {
        tag(if prim { "get-prim:rt-hit" } else { "get:rt-hit" });
        std::ptr::drop_in_place(slot);
        std::ptr::write(slot, r);
        return 0;
    }
    if let View::Obj(o) = (&*slot).view() {
        if plain_dict(o) {
            if let Some(r) = dict_chain_get(o, &PropKey::from_jsstr(code(ctx).strs[idx as usize].clone())) {
                tag("get:dict");
                std::ptr::drop_in_place(slot);
                std::ptr::write(slot, r);
                return 0;
            }
        }
    }
    match crate::poly_ic::get(vm, c, || PropKey::from_jsstr(code(ctx).strs[idx as usize].clone()), &*slot) {
        crate::poly_ic::Out::Done(r) => {
            tag(if prim { "get-prim:poly" } else { "get:poly" });
            std::ptr::drop_in_place(slot);
            std::ptr::write(slot, Value::Undefined);
            return done(r, slot, exc);
        }
        crate::poly_ic::Out::Generic => {
            tag(if prim { "get-prim:generic" } else { "get:generic" });
            let key = PropKey::from_jsstr(code(ctx).strs[idx as usize].clone());
            let o = take(slot);
            return done((*vm).get_v(&o, &key), slot, exc);
        }
        crate::poly_ic::Out::Legacy => {}
    }
    tag(if prim { "get-prim:fill" } else { "get:fill" });
    let key = PropKey::from_jsstr(code(ctx).strs[idx as usize].clone());
    let o = take(slot);
    if let View::Obj(ob) = (&o).view() {
        fill_read(ob, &key, c);
        if c.kind != KIND_TA_LEN && key == PropKey::name("length") {
            fill_ta_len(ob, c);
        }
    } else if let View::Str(_) = (&o).view() {
        if !numeric_key(&key) && key != PropKey::name("length") {
            let sp = (*vm).intr.string_proto;
            fill_proto(Some(&sp), &key, 0, c, true);
        }
    }
    if c.kind == 0 && c.poly == 0 {
        if let Some(r) = crate::poly_ic::register_get(vm, c, &key, &o) {
            return done(r, slot, exc);
        }
    }
    done((*vm).get_v(&o, &key), slot, exc)
}

unsafe fn chain_ok(vm: &Vm, d: &crate::object::ObjData, c: &PropCache) -> bool {
    let Some(p) = &d.proto else { return false };
    if obj_raw(p) != c.holder {
        return false;
    }
    let h = &*p.0.data.as_ptr();
    if h.props.shape_addr() != c.hshape {
        return false;
    }
    let op = &vm.intr.object_proto;
    if p.ptr_eq(op) {
        return true;
    }
    match &h.proto {
        Some(pp) if pp.ptr_eq(op) => (&*op.0.data.as_ptr()).props.shape_addr() == c.h2shape,
        _ => false,
    }
}

unsafe fn fill_add_chain(o: &Obj, key: &PropKey, before: usize, c: &mut PropCache) {
    if matches!(key, PropKey::Index(_)) || before == 0 || numeric_key(key) {
        return;
    }
    let d = &*o.0.data.as_ptr();
    let after = d.props.shape_addr();
    if after == 0 || after == before || !matches!(d.class, Class::Ordinary) || !d.props.extensible || d.props.watch != 0 {
        return;
    }
    let mut tmp = Chain { n: 0, v: [(0, 0); 8] };
    if !absent_chain(d, key, &mut tmp) {
        return;
    }
    *chain_slot(c) = tmp;
    c.kind = KIND_ADD_CHAIN;
    c.shape = if before == 1 { 0 } else { before };
    c.to = after;
}

unsafe fn fill_add_checked(vm: &Vm, o: &Obj, key: &PropKey, before: usize, c: &mut PropCache) {
    let k0 = c.kind;
    c.kind = 0;
    fill_add_checked2(vm, o, key, before, c);
    if c.kind == 0 {
        fill_add_chain(o, key, before, c);
    }
    if c.kind == 0 {
        c.kind = k0;
    }
}

unsafe fn fill_add_checked2(vm: &Vm, o: &Obj, key: &PropKey, before: usize, c: &mut PropCache) {
    if matches!(key, PropKey::Index(_)) || before == 0 {
        return;
    }
    let d = &*o.0.data.as_ptr();
    let after = d.props.shape_addr();
    if after == 0 || after == before || !matches!(d.class, Class::Ordinary) || !d.props.extensible || d.props.watch != 0 {
        return;
    }
    let Some(p) = &d.proto else { return };
    let h = &*p.0.data.as_ptr();
    let op = &vm.intr.object_proto;
    let ha = h.props.shape_addr();
    if ha == 0 || !named_ok(&h.class) || h.props.find_named(key).is_some() {
        return;
    }
    let (h2, h2o) = if p.ptr_eq(op) {
        (ha, 0)
    } else {
        match &h.proto {
            Some(pp) if pp.ptr_eq(op) => {
                let od = &*op.0.data.as_ptr();
                let oa = od.props.shape_addr();
                if oa == 0 || od.props.find_named(key).is_some() {
                    return;
                }
                (oa, obj_raw(pp))
            }
            _ => return,
        }
    };
    c.h2 = h2o;
    c.kind = KIND_ADD_CHECKED;
    c.shape = if before == 1 { 0 } else { before };
    c.to = after;
    c.holder = obj_raw(p);
    c.hshape = ha;
    c.h2shape = h2;
}

pub(crate) unsafe fn inline_set_probe(vm: *mut Vm, c: &PropCache, o: &Obj) -> bool {
    if c.kind != KIND_OWN_WRITE && c.kind != KIND_ADD_CHECKED && c.kind != KIND_ADD_CHAIN {
        return false;
    }
    let d = &*o.0.data.as_ptr();
    let sa = d.props.shape_addr();
    if sa == 0 || (if sa == 1 { 0 } else { sa }) != c.shape || d.props.has_dict() || !named_ok(&d.class) {
        return false;
    }
    if c.kind == KIND_OWN_WRITE {
        return d.props.val_at(c.idx as usize).is_some_and(|p| p.flags & WRITABLE != 0 && p.val().is_some());
    }
    d.props.extensible && (if c.kind == KIND_ADD_CHAIN { matches!(d.class, Class::Ordinary) && chain_valid(d, &*(c.chain as *const Chain)) } else { chain_ok(&*vm, d, c) })
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_setprop_ic(vm: *mut Vm, ctx: *const FastCtx, idx: u32, base: *mut Value, exc: *mut Value, cache: *mut PropCache) -> u32 {
    let c = &mut *cache;
    if icstat_on() { icstat(&code(ctx).strs[idx as usize].to_string(), "set"); }
    if c.kind == KIND_ARR_LEN {
        if let (View::Obj(o), Some(n)) = ((&*base).view(), crate::ops::uint32_of(&*base.add(1))) {
            let d = &mut *o.0.data.as_ptr();
            if matches!(d.class, Class::Array) && d.props.array_set_len(n) {
                let v = take(base.add(1));
                std::ptr::drop_in_place(base);
                std::ptr::write(base, v);
                return 0;
            }
        }
    }
    if let View::Obj(o) = (&*base).view() {
        if inline_set_probe(vm, c, o) {
            o.0.barrier();
            let d = &mut *o.0.data.as_ptr();
            let v = take(base.add(1));
            if c.kind == KIND_OWN_WRITE {
                *d.props.val_at_mut(c.idx as usize).unwrap().val_mut().unwrap() = v.clone();
            } else {
                d.props.push_with_shape(c.to, v.clone());
            }
            std::ptr::drop_in_place(base);
            std::ptr::write(base, v);
            return 0;
        }
    }
    let cd = code(ctx);
    match crate::poly_ic::set(vm, c, || PropKey::from_jsstr(cd.strs[idx as usize].clone()), &*base, &*base.add(1), cd.strict) {
        crate::poly_ic::Out::Done(r) => {
            let v = take(base.add(1));
            std::ptr::drop_in_place(base);
            std::ptr::write(base, Value::Undefined);
            return done(r.map(|_| v), base, exc);
        }
        crate::poly_ic::Out::Generic => {
            let key = PropKey::from_jsstr(cd.strs[idx as usize].clone());
            let o = take(base);
            let v = take(base.add(1));
            let r = crate::exec::put_value(&mut *vm, &o, &key, v.clone(), cd.strict).map(|_| v);
            return done(r, base, exc);
        }
        crate::poly_ic::Out::Legacy => {}
    }
    let key = PropKey::from_jsstr(cd.strs[idx as usize].clone());
    let o = take(base);
    let v = take(base.add(1));
    let mut before = 0;
    let mut own = false;
    if let View::Obj(ob) = (&o).view() {
        let d = &*ob.0.data.as_ptr();
        if d.props.watch != 0 {
            let r = crate::exec::put_value(&mut *vm, &o, &key, v.clone(), cd.strict).map(|_| v);
            return done(r, base, exc);
        }
        before = d.props.shape_addr();
        if before != 0 && named_ok(&d.class) && !matches!(key, PropKey::Index(_)) && d.props.watch < crate::watch::LEVEL_VALUE {
            if let Some(i) = d.props.find_named(&key) {
                if let Some(p) = d.props.val_at(i).filter(|p| p.val().is_some()) {
                    if p.flags & WRITABLE != 0 && !(matches!(d.class, Class::Array) && i == 0) {
                        c.kind = KIND_OWN_WRITE;
                        c.shape = before;
                        c.idx = i as u32;
                        own = true;
                    }
                }
            }
        }
    }
    let r = crate::exec::put_value(&mut *vm, &o, &key, v.clone(), cd.strict).map(|_| v);
    if r.is_ok() && c.kind == 0 && c.poly == 0 && crate::ops::is_length_key(&key) && matches!((&o).view(), View::Obj(ob) if matches!(ob.borrow().class, Class::Array)) {
        c.kind = KIND_ARR_LEN;
        return done(r, base, exc);
    }
    if r.is_ok() && !own {
        if let View::Obj(ob) = (&o).view() {
            fill_add_checked(&*vm, ob, &key, before, c);
        }
    }
    if r.is_ok() && c.kind == 0 && c.poly == 0 {
        crate::poly_ic::register_set(vm, c, &key, &o);
    }
    done(r, base, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_initprop_ic(vm: *mut Vm, ctx: *const FastCtx, idx: u32, base: *mut Value, exc: *mut Value, cache: *mut PropCache) -> u32 {
    let c = &mut *cache;
    if let View::Obj(o) = (&*base).view() {
        if c.kind == KIND_ADD_PLAIN {
            o.0.barrier();
            let d = &mut *o.0.data.as_ptr();
            if d.props.shape_word() == c.shape && !d.props.has_dict() && d.props.extensible && matches!(d.class, Class::Ordinary) {
                let v = take(base.add(1));
                d.props.push_with_shape(c.to, v);
                return 0;
            }
        }
    }
    let key = PropKey::from_jsstr(code(ctx).strs[idx as usize].clone());
    let v = take(base.add(1));
    let binding = (*base).clone();
    let View::Obj(o) = binding.view() else { return 0 };
    let before = (&*o.0.data.as_ptr()).props.shape_addr();
    match (*vm).define_value_prop(&o, &key, v) {
        Ok(()) => {
            let d = &*o.0.data.as_ptr();
            let after = d.props.shape_addr();
            if before != 0 && after > 1 && after != before && matches!(d.class, Class::Ordinary) && !matches!(key, PropKey::Index(_)) && d.props.watch == 0 {
                c.kind = KIND_ADD_PLAIN;
                c.shape = if before == 1 { 0 } else { before };
                c.to = after;
            }
            0
        }
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_newobject(vm: *mut Vm, dst: *mut Value, cap: u32) {
    let o = Obj::with_inline(Some((*vm).intr.object_proto.clone()), Class::Ordinary, cap as usize);
    std::ptr::write(dst, Value::Obj(o));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_materialize_object(vm: *mut Vm, buf: *mut Value, n: u32, shape: u64, cap: u32) {
    let n = n as usize;
    let o = Obj::with_inline(Some((*vm).intr.object_proto.clone()), Class::Ordinary, n.max(cap as usize));
    if n > 0 {
        let d = &mut *o.0.data.as_ptr();
        d.props.reserve_named(n);
        for i in 0..n {
            d.props.push_with_shape(shape as usize, std::ptr::read(buf.add(i)));
        }
    }
    std::ptr::write(buf, Value::Obj(o));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_materialize_array(vm: *mut Vm, buf: *mut Value, n: u32) {
    let a = (*vm).new_array(Vec::new());
    for i in 0..n as usize {
        (*vm).array_append(&a, std::ptr::read(buf.add(i)));
    }
    std::ptr::write(buf, Value::Obj(a));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_newarray(vm: *mut Vm, dst: *mut Value) {
    std::ptr::write(dst, Value::Obj((*vm).new_array(Vec::new())));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_newarray_n(vm: *mut Vm, n: u32, nums: u32, dst: *mut Value) {
    if n as usize <= crate::elems::INLINE_MAX {
        let a = Obj::array_inline(Some((*vm).intr.array_proto.clone()), 1, n as usize);
        (*a.0.data.as_ptr()).props.init_array_keep(0.0);
        std::ptr::write(dst, Value::Obj(a));
        return;
    }
    let a = (*vm).new_array(Vec::new());
    {
        let mut d = a.borrow_mut();
        let e = d.props.elems_mut();
        if nums != 0 {
            e.reserve_nums(n as usize);
        } else {
            e.reserve_total(n as usize);
        }
    }
    std::ptr::write(dst, Value::Obj(a));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_barrier(cell: *mut u8) {
    crate::gc::collect::barrier(cell as usize);
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_arraypush(vm: *mut Vm, base: *mut Value) {
    let v = take(base.add(1));
    if let View::Obj(a) = (&*base).view() {
        (*vm).array_append(a, v);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_objspread(vm: *mut Vm, base: *mut Value, exc: *mut Value) -> u32 {
    let r = match (&*base).view() {
        View::Obj(o) => (*vm).copy_data_properties(o, &*base.add(1), &[]),
        _ => Ok(()),
    };
    take(base.add(1));
    match r {
        Ok(()) => 0,
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_getelem_ic(vm: *mut Vm, base: *mut Value, exc: *mut Value) -> u32 {
    if let (View::Obj(o), View::Num(n)) = ((&*base).view(), (&*base.add(1)).view()) {
        let i = n as usize;
        if i as f64 == n {
            let d = &*o.0.data.as_ptr();
            if class_ok(&d.class) && !d.props.is_sparse() {
                if let Some(r) = d.props.elems().get(i) {
                    std::ptr::drop_in_place(base);
                    std::ptr::write(base, r);
                    return 0;
                }
            }
        }
    }
    if let (View::Obj(o), View::Num(n)) = ((&*base).view(), (&*base.add(1)).view()) {
        let i = n as usize;
        if i as f64 == n {
            if let Some(x) = crate::builtins::typedarray::direct::get(o, n) {
                std::ptr::drop_in_place(base);
                std::ptr::write(base, Value::Num(x));
                return 0;
            }
        }
    }
    if let (View::Str(s), View::Num(n)) = ((&*base).view(), (&*base.add(1)).view()) {
        let i = n as usize;
        if i as f64 == n && i < s.len() {
            let r = Value::Str(crate::string::JsStr::single(s.at(i)));
            std::ptr::drop_in_place(base);
            std::ptr::write(base, r);
            return 0;
        }
    }
    if let (View::Obj(o), View::Str(k)) = ((&*base).view(), (&*base.add(1)).view()) {
        if let Some(v) = crate::objops::forin_hint(&*vm, o, k) {
            take(base.add(1));
            std::ptr::drop_in_place(base);
            std::ptr::write(base, v);
            return 0;
        }
    }
    if icstat_on() {
        if let (View::Obj(o), View::Str(k)) = ((&*base).view(), (&*base.add(1)).view()) {
            let plain = o.borrow().props.has_dict();
            icstat(&format!("{} dict={} {}", k, plain, crate::poly_ic::word_desc(false, &*base, k)), "getelem:str");
        } else {
            icstat(&format!("{}/{}", kind_desc(&*base), kind_desc(&*base.add(1))), "getelem:other");
        }
    }
    if let (View::Obj(_), View::Str(k)) = ((&*base).view(), (&*base.add(1)).view()) {
        if let Some(r) = crate::poly_ic::get_word(vm, &*base, k) {
            take(base.add(1));
            std::ptr::drop_in_place(base);
            std::ptr::write(base, Value::Undefined);
            return done(r, base, exc);
        }
    }
    if let (View::Obj(o), View::Str(k)) = ((&*base).view(), (&*base.add(1)).view()) {
        let key = PropKey::from_jsstr(k.clone());
        if let Some(v) = dict_chain_get(o, &key) {
            take(base.add(1));
            std::ptr::drop_in_place(base);
            std::ptr::write(base, v);
            return 0;
        }
        if let Some(r) = crate::poly_ic::get_key(vm, &*base, &key, Some(k)) {
            take(base.add(1));
            std::ptr::drop_in_place(base);
            std::ptr::write(base, Value::Undefined);
            return done(r, base, exc);
        }
    }
    crate::fast::ov_f_getelem(vm, base, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_setelem_ic(vm: *mut Vm, ctx: *const FastCtx, base: *mut Value, exc: *mut Value) -> u32 {
    if let (View::Obj(o), View::Num(n)) = ((&*base).view(), (&*base.add(1)).view()) {
        let i = n as usize;
        if i as f64 == n {
            o.0.barrier();
            let d = &mut *o.0.data.as_ptr();
            if class_ok(&d.class) && d.props.extensible && !d.props.is_sparse() {
                let len = d.props.elems().len();
                if i < len {
                    if d.props.elems().present(i) {
                        let v = take(base.add(2));
                        d.props.elems_mut().set(i, v.clone());
                        std::ptr::drop_in_place(base);
                        std::ptr::write(base, v);
                        return 0;
                    }
                } else if i == len && matches!(d.class, Class::Array) {
                    let v = take(base.add(2));
                    if d.props.array_push(v.clone()) {
                        std::ptr::drop_in_place(base);
                        std::ptr::write(base, v);
                        return 0;
                    }
                    std::ptr::write(base.add(2), v);
                }
                if matches!(d.class, Class::Array) && d.proto.as_ref().is_some_and(|p| p.ptr_eq(&(*vm).intr.array_proto)) && (*vm).intr.array_proto.borrow().props.no_indexed() && (*vm).intr.object_proto.borrow().props.no_indexed() {
                    let v = take(base.add(2));
                    match d.props.array_store_hole(i, v.clone()) {
                        Ok(()) => {
                            std::ptr::drop_in_place(base);
                            std::ptr::write(base, v);
                            return 0;
                        }
                        Err(_) => std::ptr::write(base.add(2), v),
                    }
                }
            }
        }
    }
    if let (View::Obj(o), View::Num(n), View::Num(x)) = ((&*base).view(), (&*base.add(1)).view(), (&*base.add(2)).view()) {
        let i = n as usize;
        if i as f64 == n && crate::builtins::typedarray::direct::set(o, n, x) {
            let v = Value::Num(x);
            std::ptr::drop_in_place(base);
            std::ptr::write(base, v);
            return 0;
        }
    }
    if icstat_on() {
        if let (View::Obj(o), View::Str(k)) = ((&*base).view(), (&*base.add(1)).view()) {
            let plain = o.borrow().props.has_dict();
            icstat(&format!("{} dict={} {}", k, plain, crate::poly_ic::word_desc(true, &*base, k)), "setelem:str");
        } else {
            icstat(&format!("{}/{}", kind_desc(&*base), kind_desc(&*base.add(1))), "setelem:other");
        }
    }
    if let (View::Obj(_), View::Str(k)) = ((&*base).view(), (&*base.add(1)).view()) {
        if let Some(r) = crate::poly_ic::set_word(vm, &*base, k, &*base.add(2)) {
            let v = take(base.add(2));
            take(base.add(1));
            std::ptr::drop_in_place(base);
            std::ptr::write(base, Value::Undefined);
            return done(r.map(|_| v), base, exc);
        }
    }
    if let (View::Obj(o), View::Str(k)) = ((&*base).view(), (&*base.add(1)).view()) {
        let key = PropKey::from_jsstr(k.clone());
        if dict_store(o, &key, base.add(2)) {
            let v = take(base.add(2));
            take(base.add(1));
            std::ptr::drop_in_place(base);
            std::ptr::write(base, v);
            return 0;
        }
        if let Some(r) = crate::poly_ic::set_key(vm, &*base, &key, Some(k), &*base.add(2), code(ctx).strict) {
            let v = take(base.add(2));
            take(base.add(1));
            std::ptr::drop_in_place(base);
            std::ptr::write(base, Value::Undefined);
            return done(r.map(|_| v), base, exc);
        }
    }
    crate::fast::ov_f_setelem(vm, ctx, base, exc)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_hofguard(vm: *mut Vm, v: *const Value, id: u32) -> u32 {
    crate::builtins::fastnative::hof_guard(&mut *vm, &*v, id) as u32
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_hofelem(vm: *mut Vm, base: *mut Value) -> u32 {
    let (o, i) = match ((&*base).view(), (&*base.add(1)).view()) {
        (View::Obj(o), View::Num(n)) => (o.clone(), n),
        _ => {
            std::ptr::drop_in_place(base);
            std::ptr::write(base, Value::Undefined);
            return 1;
        }
    };
    let found = {
        let d = &*o.0.data.as_ptr();
        if d.props.is_sparse() {
            None
        } else if i >= 0.0 && (i as usize) as f64 == i {
            Some(d.props.elems().get(i as usize))
        } else {
            Some(None)
        }
    };
    let r = match found {
        Some(r) => r,
        None => match crate::builtins::array::has_index(&mut *vm, &o, i) {
            Ok(true) => crate::builtins::array::get_index(&mut *vm, &o, i).ok(),
            _ => None,
        },
    };
    std::ptr::drop_in_place(base);
    match r {
        Some(v) => {
            std::ptr::write(base, v);
            0
        }
        None => {
            std::ptr::write(base, Value::Undefined);
            1
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_forof_arr(vm: *mut Vm, base: *mut Value) -> u32 {
    let View::Obj(a) = (&*base).view() else { return 0 };
    if !crate::builtins::array::indexed_forof(&*vm, a) {
        return 0;
    }
    let arr = std::ptr::read(base);
    std::ptr::write(base, Value::int(0));
    std::ptr::write(base.add(1), arr);
    1
}

unsafe fn generic_step(vm: &mut Vm, base: *mut Value) -> JsResult<Option<Value>> {
    match crate::generator::step_fast(vm, &*base, &*base.add(1)).or_else(|| crate::builtins::array::step_fast(vm, &*base, &*base.add(1))).or_else(|| crate::builtins::string::step_fast(&*base, &*base.add(1))).or_else(|| crate::builtins::regexp_step_fast(vm, &*base, &*base.add(1))) {
        Some(r) => r,
        None if matches!((&*base.add(1)).view(), View::Obj(f) if crate::builtins::collections::is_collection_next(vm, f)) => {
            match crate::builtins::collections::iter_step(vm, &*base) {
                Some(r) => Ok(r),
                None => {
                    let rec = crate::iter::IterRecord { iter: (*base).clone(), next: (*base.add(1)).clone() };
                    vm.iterator_step(&rec)
                }
            }
        }
        None => {
            let rec = crate::iter::IterRecord { iter: (*base).clone(), next: (*base.add(1)).clone() };
            vm.iterator_step(&rec)
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_forof_next(vm: *mut Vm, base: *mut Value, exc: *mut Value) -> u32 {
    let vm = &mut *vm;
    let stepped = if (&*base).is_num() {
        let r = crate::builtins::array::index_step(vm, &mut *base, &*base.add(1));
        if let Ok(None) = r {
            std::ptr::write(base, Value::Undefined);
            std::ptr::drop_in_place(base.add(1));
            std::ptr::write(base.add(1), Value::Undefined);
            return 2;
        }
        r
    } else if let Some(v) = crate::builtins::array::step_values(vm, &*base, &*base.add(1)) {
        std::ptr::write(base.add(2), v);
        return 0;
    } else {
        generic_step(vm, base)
    };
    match stepped {
        Ok(Some(v)) => {
            std::ptr::write(base.add(2), v);
            0
        }
        Ok(None) => {
            crate::builtins::array::recycle_iter(vm, &*base);
            std::ptr::drop_in_place(base);
            std::ptr::write(base, Value::Undefined);
            std::ptr::drop_in_place(base.add(1));
            std::ptr::write(base.add(1), Value::Undefined);
            2
        }
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_forof_pair(vm: *mut Vm, base: *mut Value, out: *mut Value) -> u32 {
    let vm = &mut *vm;
    if !matches!((&*base.add(1)).view(), View::Obj(f) if crate::builtins::collections::is_collection_next(vm, f)) || !crate::builtins::array::pair_pristine(vm) {
        return 3;
    }
    match crate::builtins::collections::pair_step(&*base) {
        None => 3,
        Some(None) => {
            std::ptr::drop_in_place(base);
            std::ptr::write(base, Value::Undefined);
            std::ptr::drop_in_place(base.add(1));
            std::ptr::write(base.add(1), Value::Undefined);
            2
        }
        Some(Some((k, v))) => {
            std::ptr::write(out, k);
            std::ptr::write(out.add(1), v);
            0
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_destr(vm: *mut Vm, val: *const Value, out: *mut Value, k: u32) -> u32 {
    let vm = &mut *vm;
    let View::Obj(o) = (&*val).view() else { return 3 };
    let k = k as usize;
    {
        let d = o.borrow();
        if !matches!(d.class, Class::Array) || !d.proto.as_ref().is_some_and(|p| p.ptr_eq(&vm.intr.array_proto)) || !d.props.array_plain() {
            return 3;
        }
        let e = d.props.elems();
        if (0..k.min(e.len())).any(|i| !e.present(i)) {
            return 3;
        }
    }
    if !crate::builtins::array::pair_pristine(vm) {
        return 3;
    }
    let d = o.borrow();
    let e = d.props.elems();
    for i in 0..k {
        std::ptr::write(out.add(i), e.get(i).unwrap_or(Value::Undefined));
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_pack2(vm: *mut Vm, src: *mut Value, dst: *mut Value) {
    let a = std::ptr::read(src);
    let b = std::ptr::read(src.add(1));
    std::ptr::write(src, Value::Undefined);
    std::ptr::write(src.add(1), Value::Undefined);
    let arr = (*vm).new_pair(a, b);
    std::ptr::write(dst, Value::Obj(arr));
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_vecloop(_vm: *mut Vm, ctx: *const FastCtx, k: u32, base: *mut Value, _exc: *mut Value) -> u32 {
    let m = (k & 0xff) as usize;
    let r = ((k >> 8) & 0xff) as usize;
    let idx = (k >> 16) as usize;
    let code = &*(*ctx).code;
    let vals = std::slice::from_raw_parts_mut(base, m);
    let done = code.strs.get(idx).and_then(|s| crate::vecloop::decode(&s.units())).and_then(|kern| crate::vecloop::run(&kern, vals));
    let keep = match done {
        Some(n) if n == r => r,
        _ => 0,
    };
    for i in keep..m {
        std::ptr::drop_in_place(base.add(i));
        std::ptr::write(base.add(i), Value::Undefined);
    }
    if keep == r && done.is_some() {
        0
    } else {
        2
    }
}

pub fn symbols() -> Vec<(&'static str, usize)> {
    vec![
        ("ov_f_getprop_ic", ov_f_getprop_ic as *const () as usize),
        ("ov_f_hasprop_ic", ov_f_hasprop_ic as *const () as usize),
        ("ov_f_in_ic", ov_f_in_ic as *const () as usize),
        ("ov_f_instanceof", ov_f_instanceof as *const () as usize),
        ("ov_f_setprop_ic", ov_f_setprop_ic as *const () as usize),
        ("ov_f_initprop_ic", ov_f_initprop_ic as *const () as usize),
        ("ov_f_newobject", ov_f_newobject as *const () as usize),
        ("ov_f_newarray", ov_f_newarray as *const () as usize),
        ("ov_f_materialize_object", ov_f_materialize_object as *const () as usize),
        ("ov_f_materialize_array", ov_f_materialize_array as *const () as usize),
        ("ov_f_newarray_n", ov_f_newarray_n as *const () as usize),
        ("ov_f_arraypush", ov_f_arraypush as *const () as usize),
        ("ov_f_objspread", ov_f_objspread as *const () as usize),
        ("ov_f_barrier", ov_f_barrier as *const () as usize),
        ("ov_gc_alloc_slow", crate::gc::abi::ov_gc_alloc_slow as *const () as usize),
        ("ov_gc_alloc_abi", crate::gc::abi::ov_gc_alloc_abi as *const () as usize),
        ("ov_f_getelem_ic", ov_f_getelem_ic as *const () as usize),
        ("ov_f_setelem_ic", ov_f_setelem_ic as *const () as usize),
        ("ov_f_hofguard", ov_f_hofguard as *const () as usize),
        ("ov_f_hofelem", ov_f_hofelem as *const () as usize),
        ("ov_f_forof_next", ov_f_forof_next as *const () as usize),
        ("ov_f_forof_pair", ov_f_forof_pair as *const () as usize),
        ("ov_f_forof_arr", ov_f_forof_arr as *const () as usize),
        ("ov_f_destr", ov_f_destr as *const () as usize),
        ("ov_f_pack2", ov_f_pack2 as *const () as usize),
        ("ov_f_vecloop", ov_f_vecloop as *const () as usize),
    ]
}
