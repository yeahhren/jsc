use crate::fast_ic::PropCache;
use crate::object::{Class, FuncKind, Obj, ObjData};
use crate::property::{Prop, PropKey, ALL, WRITABLE};
use crate::value::{JsResult, Value, View};
use crate::vm::Vm;
use crate::string::JsStr;
use std::cell::Cell;
use std::hash::Hasher;

pub const MAXD: usize = 8;
pub const POLY: usize = 8;
const SAMPLE: u32 = 32;
const K0: u32 = 16;
const KMAX: u32 = 1 << 16;
const MEGA_BITS: u32 = 12;
const NONE: usize = usize::MAX;
const STR_RECV: usize = 2;

pub const G_DATA: u8 = 1;
pub const G_GETTER: u8 = 2;
pub const G_ABSENT: u8 = 3;
pub const S_DATA: u8 = 4;
pub const S_ADD: u8 = 5;
pub const S_SETTER: u8 = 6;
pub const H_TRUE: u8 = 7;
pub const H_FALSE: u8 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Get,
    Set,
    Has,
}

#[derive(Clone, Copy)]
pub struct Ent {
    pub shape: usize,
    pub to: usize,
    pub idx: u32,
    pub kind: u8,
    pub depth: u8,
    pub chain: [usize; MAXD],
    pub p1: usize,
    pub holder: usize,
    pub set: usize,
}

const EMPTY_ENT: Ent = Ent { shape: 0, to: 0, idx: 0, kind: 0, depth: 0, chain: [0; MAXD], p1: 0, holder: 0, set: 0 };

#[inline(always)]
fn word_of(o: Option<&Obj>) -> usize {
    o.map_or(0, |p| p.0.word() as usize)
}

unsafe fn arm(e: &mut Ent, key: &PropKey) {
    e.set = 0;
    if e.depth == 0 && !matches!(e.kind, G_ABSENT | H_FALSE | S_ADD) {
        return;
    }
    let start = if e.p1 == 0 { None } else { Some(Obj(crate::objref::ObjRef::from_word(e.p1 as u64))) };
    let Some(ch) = crate::watch::chain(start.as_ref(), key) else { return };
    let ok = match &ch.found {
        crate::watch::Lookup::Hit(h, i) | crate::watch::Lookup::Accessor(h, i) => word_of(Some(h)) == e.holder && *i == e.idx,
        crate::watch::Lookup::Miss => e.holder == 0,
    };
    if !ok {
        return;
    }
    if let Some(id) = crate::watch::install(ch.conds, crate::watch::Dep::Word(&mut e.set as *mut usize)) {
        e.set = id;
    }
}

pub const POLY_ENTS: usize = POLY;
pub const SITE_ENTS: i32 = std::mem::offset_of!(Site, ents) as i32;
pub const SITE_SAMPLING: i32 = std::mem::offset_of!(Site, sampling) as i32;
pub const ENT_SIZE: i32 = std::mem::size_of::<Ent>() as i32;
pub const ENT_SHAPE: i32 = std::mem::offset_of!(Ent, shape) as i32;
pub const ENT_IDX: i32 = std::mem::offset_of!(Ent, idx) as i32;
pub const ENT_KIND: i32 = std::mem::offset_of!(Ent, kind) as i32;
pub const ENT_DEPTH: i32 = std::mem::offset_of!(Ent, depth) as i32;
pub const ENT_CHAIN: i32 = std::mem::offset_of!(Ent, chain) as i32;
pub const ENT_P1: i32 = std::mem::offset_of!(Ent, p1) as i32;
pub const ENT_HOLDER: i32 = std::mem::offset_of!(Ent, holder) as i32;
pub const ENT_SET: i32 = std::mem::offset_of!(Ent, set) as i32;
pub const PC_POLY: i32 = std::mem::offset_of!(PropCache, poly) as i32;
pub const ACC_GET: i32 = std::mem::offset_of!(crate::property::Accessor, get) as i32;
pub const ACC_SET: i32 = std::mem::offset_of!(crate::property::Accessor, set) as i32;
pub const SITE_MEGA: i32 = std::mem::offset_of!(Site, mega) as i32;
pub const SITE_MTAB: i32 = std::mem::offset_of!(Site, mtab) as i32;
pub const SITE_KID: i32 = std::mem::offset_of!(Site, kid) as i32;
pub const SITE_KHASH: i32 = std::mem::offset_of!(Site, khash) as i32;
pub const ME_SIZE: i32 = std::mem::size_of::<MegaEnt>() as i32;
pub const ME_OP: i32 = std::mem::offset_of!(MegaEnt, op) as i32;
pub const ME_KHASH: i32 = std::mem::offset_of!(MegaEnt, khash) as i32;
pub const ME_KID: i32 = std::mem::offset_of!(MegaEnt, kid) as i32;
pub const ME_E: i32 = std::mem::offset_of!(MegaEnt, e) as i32;
pub const MEGA_SHIFT: u32 = 64 - MEGA_BITS;
pub const MEGA_MUL: u64 = 0x9E37_79B9_7F4A_7C15;
pub const PK_ROT: u32 = 23;

pub struct Site {
    n: usize,
    ents: [Ent; POLY],
    hits: [u32; POLY],
    mega: bool,
    khash: u64,
    key: PropKey,
    miss: u32,
    k: u32,
    sampling: u32,
    saved: PropCache,
    inl: u32,
    want: usize,
    mtab: usize,
    kid: usize,
}

pub enum Out {
    Done(JsResult<Value>),
    Legacy,
    Generic,
}

#[inline(always)]
unsafe fn dat<'a>(o: &Obj) -> &'a mut ObjData {
    &mut *o.0.data.as_ptr()
}

#[inline(always)]
fn ok_class(c: &Class) -> bool {
    !matches!(c, Class::Proxy(_) | Class::Namespace(_))
}

#[inline(always)]
fn write_ok(c: &Class) -> bool {
    matches!(c, Class::Ordinary | Class::Array | Class::Function(_) | Class::RegExp(_))
}

pub fn numeric_key(key: &PropKey) -> bool {
    match key {
        PropKey::Index(_) => true,
        PropKey::Str(s) => crate::builtins::typedarray::exotic::canonical_numeric(s).is_some(),
        PropKey::Sym(_) => false,
    }
}

fn is_length(key: &PropKey) -> bool {
    matches!(key, PropKey::Str(s) if s.units().iter().copied().eq("length".encode_utf16()))
}

pub fn key_hash(key: &PropKey) -> u64 {
    let mut h = rustc_hash::FxHasher::default();
    match key {
        PropKey::Str(s) => return (s.hash32() as u64).wrapping_mul(MEGA_MUL).rotate_left(32) | 1,
        PropKey::Sym(s) => std::hash::Hash::hash(s, &mut h),
        PropKey::Index(i) => h.write_u32(*i),
    }
    h.finish() | 1
}

fn key_id(k: &PropKey) -> usize {
    match k {
        PropKey::Str(s) => s.ident(),
        _ => 0,
    }
}

fn key_eq(a: &PropKey, b: &PropKey) -> bool {
    match (a, b) {
        (PropKey::Str(x), PropKey::Str(y)) => x.ptr_eq(y) || x.units() == y.units(),
        (PropKey::Sym(x), PropKey::Sym(y)) => x == y,
        _ => false,
    }
}

#[inline(always)]
unsafe fn recv_pk(recv: &Value) -> usize {
    match recv.view() {
        View::Obj(o) => dat(o).proto.as_ref().map_or(0, crate::fast_ic::obj_raw),
        _ => 0,
    }
}

unsafe fn recv_shape(recv: &Value) -> usize {
    match recv.view() {
        View::Obj(o) => dat(o).props.shape_addr(),
        View::Str(_) => STR_RECV,
        _ => 0,
    }
}

#[inline(always)]
unsafe fn verify<'a>(vm: &'a Vm, recv: &'a Value, e: &Ent) -> Option<Option<&'a mut ObjData>> {
    if e.depth == 0 && matches!(e.kind, G_DATA | G_GETTER | S_DATA | S_SETTER | H_TRUE) {
        if let View::Obj(o) = recv.view() {
            let d = dat(o);
            if d.props.shape_addr() != e.shape || !ok_class(&d.class) {
                return None;
            }
            return Some(Some(d));
        }
    }
    if e.set != 0 {
        match recv.view() {
            View::Obj(o) => {
                let d = dat(o);
                if d.props.shape_addr() != e.shape || !ok_class(&d.class) || word_of(d.proto.as_ref()) != e.p1 {
                    return None;
                }
            }
            View::Str(_) if e.shape == STR_RECV => {
                if vm.intr.string_proto.0.word() as usize != e.p1 {
                    return None;
                }
            }
            _ => return None,
        }
        if e.holder == 0 {
            return Some(None);
        }
        return Some(Some(dat(&Obj(crate::objref::ObjRef::from_word(e.holder as u64)))));
    }
    verify_walk(vm, recv, e)
}

#[inline(always)]
unsafe fn verify_walk<'a>(vm: &'a Vm, recv: &'a Value, e: &Ent) -> Option<Option<&'a mut ObjData>> {
    let mut holder: Option<&'a mut ObjData>;
    let mut cur: Option<&'a Obj>;
    match recv.view() {
        View::Obj(o) => {
            let d = dat(o);
            if d.props.shape_addr() != e.shape || !ok_class(&d.class) {
                return None;
            }
            cur = dat(o).proto.as_ref();
            holder = Some(dat(o));
        }
        View::Str(_) if e.shape == STR_RECV => {
            holder = None;
            cur = Some(&vm.intr.string_proto);
        }
        _ => return None,
    }
    for i in 0..e.depth as usize {
        let p = cur?;
        let pd = dat(p);
        if pd.props.shape_addr() != e.chain[i] || !ok_class(&pd.class) {
            return None;
        }
        cur = dat(p).proto.as_ref();
        holder = Some(dat(p));
    }
    if matches!(e.kind, G_ABSENT | H_FALSE | S_ADD) {
        if cur.is_some() {
            return None;
        }
        return Some(None);
    }
    Some(holder)
}

pub unsafe fn classify(vm: &Vm, recv: &Value, key: &PropKey, op: Op) -> Option<Ent> {
    if numeric_key(key) {
        return None;
    }
    let mut e = EMPTY_ENT;
    let mut cur: Option<&Obj>;
    let mut level = 0usize;
    let recv_cls: Option<&Class>;
    match recv.view() {
        View::Obj(o) => {
            if let Ok(mut m) = o.0.data.try_borrow_mut() {
                if m.props.has_dict() && ok_class(&m.class) {
                    m.props.try_flatten();
                }
            }
            let d = dat(o);
            let sa = d.props.shape_addr();
            if sa == 0 || !ok_class(&d.class) || (op == Op::Set && d.props.watch != 0) {
                return None;
            }
            if op == Op::Get && is_length(key) && matches!(d.class, Class::TypedArray(_)) {
                return None;
            }
            e.shape = sa;
            recv_cls = Some(&d.class);
            if let Some(i) = d.props.find_named(key) {
                let p = d.props.val_at(i)?;
                e.idx = i as u32;
                e.kind = match op {
                    Op::Get => match p.val() {
                        Some(_) => G_DATA,
                        None => {
                            p.accessor_ref()?.get.as_ref()?;
                            G_GETTER
                        }
                    },
                    Op::Has => H_TRUE,
                    Op::Set => match p.val() {
                        Some(_) => {
                            if p.flags & WRITABLE == 0 || !write_ok(&d.class) || (matches!(d.class, Class::Array) && is_length(key)) || d.props.watch >= crate::watch::LEVEL_VALUE {
                                return None;
                            }
                            S_DATA
                        }
                        None => {
                            p.accessor_ref()?.set.as_ref()?;
                            S_SETTER
                        }
                    },
                };
                return Some(e);
            }
            cur = d.proto.as_ref();
            e.p1 = word_of(cur);
        }
        View::Str(_) if op == Op::Get && !is_length(key) => {
            e.shape = STR_RECV;
            recv_cls = None;
            cur = Some(&vm.intr.string_proto);
            e.p1 = word_of(cur);
        }
        _ => return None,
    }
    while let Some(p) = cur {
        if level >= MAXD {
            return None;
        }
        let p_obj = p;
        let d = dat(p);
        let sa = d.props.shape_addr();
        if sa == 0 || !ok_class(&d.class) {
            return None;
        }
        e.chain[level] = sa;
        level += 1;
        if let Some(i) = d.props.find_named(key) {
            let p = d.props.val_at(i)?;
            e.idx = i as u32;
            e.depth = level as u8;
            e.holder = word_of(Some(p_obj));
            e.kind = match op {
                Op::Get => match p.val() {
                    Some(_) => G_DATA,
                    None => {
                        p.accessor_ref()?.get.as_ref()?;
                        G_GETTER
                    }
                },
                Op::Has => H_TRUE,
                Op::Set => match p.val() {
                    Some(_) => return None,
                    None => {
                        p.accessor_ref()?.set.as_ref()?;
                        S_SETTER
                    }
                },
            };
            return Some(e);
        }
        cur = d.proto.as_ref();
    }
    e.depth = level as u8;
    e.kind = match op {
        Op::Get => G_ABSENT,
        Op::Has => H_FALSE,
        Op::Set => {
            if !matches!(recv_cls, Some(Class::Ordinary)) {
                return None;
            }
            let View::Obj(o) = recv.view() else { return None };
            if !dat(o).props.extensible || dat(o).props.watch != 0 {
                return None;
            }
            S_ADD
        }
    };
    Some(e)
}

#[derive(Clone, Copy, Debug)]
pub struct AccEnt {
    pub ent: usize,
    pub shape: usize,
    pub idx: u32,
    pub code: usize,
    pub fun: u64,
    pub env: usize,
    pub realm: u32,
}

pub unsafe fn own_cases(c: &PropCache) -> Option<Vec<(usize, u32)>> {
    if c.poly == 0 {
        return None;
    }
    let t = &*(c.poly as *const Site);
    if t.mega || t.n > POLY {
        return None;
    }
    let mut v: Vec<(usize, u32)> = Vec::with_capacity(t.n + 2);
    for m in [c, &t.saved] {
        match m.kind {
            0 => {}
            crate::fast_ic::KIND_OWN_READ if m.shape > STR_RECV => {
                if !v.iter().any(|&(s, _)| s == m.shape) {
                    v.push((m.shape, m.idx));
                }
            }
            _ => return None,
        }
    }
    for e in &t.ents[..t.n] {
        if e.kind != G_DATA || e.depth != 0 || e.shape <= STR_RECV {
            return None;
        }
        if !v.iter().any(|&(s, _)| s == e.shape) {
            v.push((e.shape, e.idx));
        }
    }
    if v.len() < 2 {
        return None;
    }
    v.sort_unstable();
    Some(v)
}

pub unsafe fn accessor_ents(c: &PropCache, set: bool, keep: bool) -> Vec<AccEnt> {
    let mut v = Vec::new();
    if c.poly == 0 {
        return v;
    }
    let t = &*(c.poly as *const Site);
    for i in 0..t.n.min(POLY) {
        if let Some(a) = ent_accessor(&t.ents[i] as *const Ent as usize, set, keep) {
            v.push(a);
        }
    }
    v
}

pub unsafe fn ent_accessor(addr: usize, set: bool, keep: bool) -> Option<AccEnt> {
    let e = &*(addr as *const Ent);
    let want = if set { S_SETTER } else { G_GETTER };
    if e.kind != want || e.depth == 0 || e.set == 0 || e.holder == 0 || e.shape == 0 || e.shape == STR_RECV {
        return None;
    }
    let h = dat(&Obj(crate::objref::ObjRef::from_word(e.holder as u64)));
    let p = h.props.val_at(e.idx as usize)?;
    let acc = p.accessor_ref()?;
    let f = (if set { acc.set.as_ref() } else { acc.get.as_ref() })?;
    let Class::Function(k) = &dat(f).class else { return None };
    let FuncKind::Closure(cl) = &**k else { return None };
    if keep {
        crate::gc::pin(Box::new(Value::from(f.clone())));
    }
    Some(AccEnt {
        ent: addr,
        shape: e.shape,
        idx: e.idx,
        code: &*cl.code as *const crate::bytecode::FuncCode as usize,
        fun: f.0.word(),
        env: &cl.env as *const _ as usize,
        realm: cl.realm,
    })
}

pub unsafe fn exec_get(vm: *mut Vm, recv: &Value, e: &Ent) -> Option<JsResult<Value>> {
    let h = verify(&*vm, recv, e)?;
    match e.kind {
        G_ABSENT => Some(Ok(Value::Undefined)),
        G_DATA => h?.props.val_at(e.idx as usize)?.val().filter(|v| !v.is_empty()).cloned().map(Ok),
        G_GETTER => {
            let g = getter_of(h?, e)?;
            Some((*vm).call_obj(&g, recv, &[]))
        }
        _ => None,
    }
}

unsafe fn getter_of(h: &ObjData, e: &Ent) -> Option<Obj> {
    h.props.val_at(e.idx as usize)?.accessor_ref()?.get.clone()
}

pub unsafe fn exec_set(vm: *mut Vm, recv: &Value, v: &Value, e: &Ent) -> Option<JsResult<()>> {
    let View::Obj(o) = recv.view() else { return None };
    let h = verify(&*vm, recv, e)?;
    match e.kind {
        S_DATA => {
            let d = h?;
            if !write_ok(&d.class) {
                return None;
            }
            let p = d.props.val_at(e.idx as usize)?;
            if p.flags & WRITABLE == 0 || p.val().is_none() {
                return None;
            }
            o.0.barrier();
            let d = dat(o);
            *d.props.val_at_mut(e.idx as usize)?.val_mut()? = v.clone();
            Some(Ok(()))
        }
        S_ADD => {
            let d = dat(o);
            if e.to == 0 || !d.props.extensible || !matches!(d.class, Class::Ordinary) {
                return None;
            }
            o.0.barrier();
            dat(o).props.push_with_shape(e.to, v.clone());
            Some(Ok(()))
        }
        S_SETTER => {
            let s = h?.props.val_at(e.idx as usize)?.accessor_ref()?.set.clone()?;
            Some((*vm).call(&Value::Obj(s), recv, &[v.clone()]).map(|_| ()))
        }
        _ => None,
    }
}

pub unsafe fn exec_has(vm: &Vm, recv: &Value, e: &Ent) -> Option<bool> {
    verify(vm, recv, e)?;
    match e.kind {
        H_TRUE => Some(true),
        H_FALSE => Some(false),
        _ => None,
    }
}

struct MegaEnt {
    op: u8,
    khash: u64,
    kid: usize,
    key: Option<PropKey>,
    e: Ent,
}

thread_local! {
    static MEGA: Cell<*mut MegaEnt> = const { Cell::new(std::ptr::null_mut()) };
}

fn mega_table() -> *mut MegaEnt {
    MEGA.with(|m| {
        let p = m.get();
        if !p.is_null() {
            return p;
        }
        let v: Vec<MegaEnt> = (0..1usize << MEGA_BITS).map(|_| MegaEnt { op: 0, khash: 0, kid: 0, key: None, e: EMPTY_ENT }).collect();
        let p = Box::into_raw(v.into_boxed_slice()) as *mut MegaEnt;
        m.set(p);
        p
    })
}

#[inline(always)]
fn mega_index(op: Op, shape: usize, pk: usize, khash: u64) -> usize {
    let x = (shape as u64 >> 3) ^ (pk as u64).rotate_left(PK_ROT) ^ khash.rotate_left(17) ^ ((op as u64) << 7);
    (x.wrapping_mul(MEGA_MUL) >> MEGA_SHIFT) as usize
}

pub unsafe fn mega_get<'a>(op: Op, shape: usize, pk: usize, khash: u64, key: &PropKey) -> Option<&'a Ent> {
    mega_get_at(mega_table(), op, shape, pk, khash, key)
}

#[inline(always)]
unsafe fn mega_get_at<'a>(t: *mut MegaEnt, op: Op, shape: usize, pk: usize, khash: u64, key: &PropKey) -> Option<&'a Ent> {
    let m = &*t.add(mega_index(op, shape, pk, khash));
    if m.op == op as u8 + 1 && m.e.shape == shape && m.khash == khash && m.key.as_ref().is_some_and(|k| key_eq(k, key)) {
        return Some(&m.e);
    }
    None
}

pub unsafe fn mega_put(op: Op, pk: usize, khash: u64, key: &PropKey, e: &Ent) {
    let t = mega_table();
    let m = &mut *t.add(mega_index(op, e.shape, pk, khash));
    m.op = op as u8 + 1;
    m.khash = khash;
    if !m.key.as_ref().is_some_and(|k| key_eq(k, key)) {
        m.key = Some(key.clone());
    }
    m.kid = m.key.as_ref().map_or(0, key_id);
    crate::watch::release(m.e.set);
    m.e = *e;
    arm(&mut m.e, key);
}

unsafe fn site<'a>(c: &mut PropCache, key: &PropKey) -> &'a mut Site {
    if c.poly == 0 {
        key.make_perm();
        let s = Box::new(Site {
            n: 0,
            ents: [EMPTY_ENT; POLY],
            hits: [0; POLY],
            mega: false,
            khash: key_hash(key),
            key: key.clone(),
            miss: 0,
            k: K0,
            sampling: 0,
            saved: *c,
            inl: 0,
            want: NONE,
            mtab: mega_table() as usize,
            kid: key_id(key),
        });
        c.poly = Box::into_raw(s) as usize;
    }
    &mut *(c.poly as *mut Site)
}

pub unsafe fn forget_saved(c: &PropCache, id: usize) {
    if c.poly != 0 {
        let t = &mut *(c.poly as *mut Site);
        if t.saved.wset == id {
            crate::watch::reset_cache(&mut t.saved);
        }
    }
}

pub unsafe fn site_ents(poly: usize) -> Option<(bool, Vec<(usize, Ent)>)> {
    if poly == 0 {
        return None;
    }
    let t = &*(poly as *const Site);
    let base = poly + SITE_ENTS as usize;
    let ents = (0..t.n.min(POLY)).map(|i| (base + i * ENT_SIZE as usize, t.ents[i])).collect();
    Some((t.mega, ents))
}

pub unsafe fn mono_view(c: &PropCache) -> PropCache {
    if c.kind == 0 && c.poly != 0 {
        let t = &*(c.poly as *const Site);
        if t.sampling > 0 {
            let mut s = t.saved;
            s.poly = c.poly;
            return s;
        }
    }
    *c
}

fn projectable(e: &Ent) -> bool {
    match e.kind {
        G_DATA => true,
        G_ABSENT | S_DATA | S_ADD => e.shape != STR_RECV,
        _ => false,
    }
}

impl Site {
    fn add(&mut self, op: Op, e: &Ent, pk: usize) {
        if self.n < POLY {
            self.ents[self.n] = *e;
            unsafe { arm(&mut self.ents[self.n], &self.key) };
            self.hits[self.n] = 0;
            self.n += 1;
        } else {
            self.mega = true;
            unsafe { mega_put(op, pk, self.khash, &self.key, e) };
        }
    }

    fn start_sampling(&mut self, c: &mut PropCache) {
        self.miss = 0;
        self.saved = *c;
        c.kind = 0;
        self.sampling = SAMPLE;
        self.inl = 0;
        self.hits = [0; POLY];
    }

    fn decide(&mut self, c: &mut PropCache) {
        let mut best = NONE;
        for i in 0..self.n {
            if projectable(&self.ents[i]) && (best == NONE || self.hits[i] > self.hits[best]) {
                best = i;
            }
        }
        if best != NONE && self.hits[best] > self.inl {
            self.want = best;
        } else {
            let p = c.poly;
            *c = self.saved;
            c.poly = p;
        }
        self.k = (self.k * 2).min(KMAX);
    }
}

pub unsafe fn get(vm: *mut Vm, c: &mut PropCache, key: impl FnOnce() -> PropKey, recv: &Value) -> Out {
    if c.poly == 0 {
        if c.kind == 0 {
            return Out::Legacy;
        }
        let key = key();
        let Some(e) = classify(&*vm, recv, &key, Op::Get) else { return Out::Legacy };
        let t = site(c, &key);
        t.add(Op::Get, &e, recv_pk(recv));
        return match exec_get(vm, recv, &e) {
            Some(r) => Out::Done(r),
            None => Out::Generic,
        };
    }
    let t = &mut *(c.poly as *mut Site);
    let sh = recv_shape(recv);
    if t.sampling > 0 {
        t.sampling -= 1;
        let saved = t.saved;
        let mut found = None;
        for i in 0..t.n {
            if t.ents[i].shape == sh && verify(&*vm, recv, &t.ents[i]).is_some() {
                found = Some(i);
                break;
            }
        }
        let inl = crate::fast_ic::inline_get(vm, &saved, recv);
        if inl.is_some() {
            t.inl += 1;
        } else if let Some(i) = found {
            t.hits[i] += 1;
        }
        if t.sampling == 0 {
            t.decide(c);
        }
        if let Some(v) = inl {
            return Out::Done(Ok(v));
        }
        if let Some(i) = found {
            let e = &*(&t.ents[i] as *const Ent);
            if let Some(r) = exec_get(vm, recv, &e) {
                return Out::Done(r);
            }
        }
        return slow_get(vm, t, recv, true);
    }
    if t.want != NONE && t.ents[t.want].shape == sh && verify(&*vm, recv, &t.ents[t.want]).is_some() {
        t.want = NONE;
        c.kind = 0;
        return Out::Legacy;
    }
    for i in 0..t.n {
        if t.ents[i].shape == sh {
            let e = &*(&t.ents[i] as *const Ent);
            if let Some(r) = exec_get_counted(vm, t, c, recv, &e) {
                return Out::Done(r);
            }
        }
    }
    if t.mega && sh != 0 {
        if let Some(e) = mega_get_at(t.mtab as *mut MegaEnt, Op::Get, sh, recv_pk(recv), t.khash, &t.key) {
            if let Some(r) = exec_get(vm, recv, &e) {
                return Out::Done(r);
            }
        }
    }
    slow_get(vm, t, recv, false)
}

pub unsafe fn register_get(vm: *mut Vm, c: &mut PropCache, key: &PropKey, recv: &Value) -> Option<JsResult<Value>> {
    let e = classify(&*vm, recv, key, Op::Get)?;
    site(c, key).add(Op::Get, &e, recv_pk(recv));
    exec_get(vm, recv, &e)
}

pub unsafe fn register_set(vm: *mut Vm, c: &mut PropCache, key: &PropKey, recv: &Value) {
    if let Some(e) = classify(&*vm, recv, key, Op::Set) {
        if e.kind == S_DATA || e.kind == S_SETTER {
            site(c, key).add(Op::Set, &e, recv_pk(recv));
        }
    }
}

unsafe fn exec_get_counted(vm: *mut Vm, t: &mut Site, c: &mut PropCache, recv: &Value, e: &Ent) -> Option<JsResult<Value>> {
    if e.kind == G_GETTER {
        let g = getter_of(verify(&*vm, recv, e)??, e)?;
        bump(t, c);
        return Some((*vm).call_obj(&g, recv, &[]));
    }
    let r = exec_get(vm, recv, e)?;
    bump(t, c);
    Some(r)
}

fn bump(t: &mut Site, c: &mut PropCache) {
    t.miss += 1;
    if t.miss >= t.k {
        t.want = NONE;
        t.start_sampling(c);
    }
}

unsafe fn slow_get(vm: *mut Vm, t: &mut Site, recv: &Value, sampling: bool) -> Out {
    let key = t.key.clone();
    let Some(e) = classify(&*vm, recv, &key, Op::Get) else { return if sampling { Out::Generic } else { Out::Legacy } };
    t.add(Op::Get, &e, recv_pk(recv));
    match exec_get(vm, recv, &e) {
        Some(r) => Out::Done(r),
        None => Out::Generic,
    }
}

pub unsafe fn set(vm: *mut Vm, c: &mut PropCache, key: impl FnOnce() -> PropKey, recv: &Value, v: &Value, strict: bool) -> Out {
    if c.poly == 0 {
        if c.kind == 0 {
            return Out::Legacy;
        }
        let key = key();
        if classify(&*vm, recv, &key, Op::Set).is_none() {
            return Out::Legacy;
        }
        let t = site(c, &key);
        return slow_set(vm, t, recv, v, strict, false);
    }
    let t = &mut *(c.poly as *mut Site);
    let sh = recv_shape(recv);
    if t.sampling > 0 {
        t.sampling -= 1;
        let saved = t.saved;
        let mut found = None;
        for i in 0..t.n {
            if t.ents[i].shape == sh && verify(&*vm, recv, &t.ents[i]).is_some() {
                found = Some(i);
                break;
            }
        }
        let View::Obj(o) = recv.view() else { return Out::Generic };
        let inl = crate::fast_ic::inline_set_probe(vm, &saved, o);
        if inl {
            t.inl += 1;
        } else if let Some(i) = found {
            t.hits[i] += 1;
        }
        if t.sampling == 0 {
            t.decide(c);
        }
        if let Some(i) = found {
            let e = &*(&t.ents[i] as *const Ent);
            if let Some(r) = exec_set(vm, recv, v, &e) {
                return Out::Done(r.map(|_| Value::Undefined));
            }
        }
        return slow_set(vm, t, recv, v, strict, true);
    }
    if t.want != NONE && t.ents[t.want].shape == sh && verify(&*vm, recv, &t.ents[t.want]).is_some() {
        t.want = NONE;
        c.kind = 0;
        return Out::Legacy;
    }
    for i in 0..t.n {
        if t.ents[i].shape == sh {
            let e = &*(&t.ents[i] as *const Ent);
            if verify(&*vm, recv, &e).is_some() {
                bump(t, c);
                if let Some(r) = exec_set(vm, recv, v, &e) {
                    return Out::Done(r.map(|_| Value::Undefined));
                }
            }
        }
    }
    if t.mega && sh != 0 {
        if let Some(e) = mega_get_at(t.mtab as *mut MegaEnt, Op::Set, sh, recv_pk(recv), t.khash, &t.key) {
            if let Some(r) = exec_set(vm, recv, v, &e) {
                return Out::Done(r.map(|_| Value::Undefined));
            }
        }
    }
    slow_set(vm, t, recv, v, strict, false)
}

unsafe fn slow_set(vm: *mut Vm, t: &mut Site, recv: &Value, v: &Value, strict: bool, sampling: bool) -> Out {
    let key = t.key.clone();
    let Some(mut e) = classify(&*vm, recv, &key, Op::Set) else { return if sampling { Out::Generic } else { Out::Legacy } };
    if e.kind == S_ADD {
        let View::Obj(o) = recv.view() else { return Out::Generic };
        let before = dat(o).props.shape_addr();
        let n0 = dat(o).props.named_count();
        let r = crate::exec::put_value(&mut *vm, recv, &key, v.clone(), strict);
        if r.is_ok() {
            let d = dat(o);
            let after = d.props.shape_addr();
            if after > 1 && after != before && !d.props.has_dict() && d.props.named_count() == n0 + 1 && d.props.find_named(&key) == Some(n0) {
                e.to = after;
                t.add(Op::Set, &e, recv_pk(recv));
            }
        }
        return Out::Done(r.map(|_| Value::Undefined));
    }
    t.add(Op::Set, &e, recv_pk(recv));
    match exec_set(vm, recv, v, &e) {
        Some(r) => Out::Done(r.map(|_| Value::Undefined)),
        None => Out::Generic,
    }
}

pub unsafe fn get_key(vm: *mut Vm, recv: &Value, key: &PropKey, word: Option<&JsStr>) -> Option<JsResult<Value>> {
    (*vm).words = word_table() as usize;
    let sh = recv_shape(recv);
    if sh == 0 {
        return None;
    }
    let kh = key_hash(key);
    let pk = recv_pk(recv);
    if let Some(e) = mega_get(Op::Get, sh, pk, kh, key) {
        if let Some(w) = word {
            word_put(Op::Get, w, &e);
        }
        if let Some(r) = exec_get(vm, recv, &e) {
            return Some(r);
        }
    }
    let e = classify(&*vm, recv, key, Op::Get)?;
    mega_put(Op::Get, pk, kh, key, &e);
    if let Some(w) = word {
        word_put(Op::Get, w, &e);
    }
    exec_get(vm, recv, &e)
}

pub unsafe fn set_key(vm: *mut Vm, recv: &Value, key: &PropKey, word: Option<&JsStr>, v: &Value, strict: bool) -> Option<JsResult<()>> {
    let sh = recv_shape(recv);
    if sh == 0 {
        return None;
    }
    let kh = key_hash(key);
    let pk = recv_pk(recv);
    if let Some(e) = mega_get(Op::Set, sh, pk, kh, key) {
        if let Some(w) = word {
            word_put(Op::Set, w, &e);
        }
        if let Some(r) = exec_set(vm, recv, v, &e) {
            return Some(r);
        }
    }
    let mut e = classify(&*vm, recv, key, Op::Set)?;
    if e.kind == S_ADD {
        let View::Obj(o) = recv.view() else { return None };
        let before = dat(o).props.shape_addr();
        let n0 = dat(o).props.named_count();
        let r = crate::exec::put_value(&mut *vm, recv, key, v.clone(), strict);
        if r.is_ok() {
            let d = dat(o);
            let after = d.props.shape_addr();
            if after > 1 && after != before && !d.props.has_dict() && d.props.named_count() == n0 + 1 && d.props.find_named(key) == Some(n0) {
                e.to = after;
                mega_put(Op::Set, pk, kh, key, &e);
                if let Some(w) = word {
                    word_put(Op::Set, w, &e);
                }
            }
        }
        return Some(r);
    }
    mega_put(Op::Set, pk, kh, key, &e);
    if let Some(w) = word {
        word_put(Op::Set, w, &e);
    }
    exec_set(vm, recv, v, &e)
}

#[repr(C)]
pub struct WordEnt {
    op: u8,
    kw: u64,
    key: Option<JsStr>,
    e: Ent,
}

pub const WORD_BITS: u32 = 10;
pub const WE_SIZE: i32 = std::mem::size_of::<WordEnt>() as i32;
pub const WE_OP: i32 = std::mem::offset_of!(WordEnt, op) as i32;
pub const WE_KW: i32 = std::mem::offset_of!(WordEnt, kw) as i32;
pub const WE_E: i32 = std::mem::offset_of!(WordEnt, e) as i32;
pub const WORD_MUL: u64 = 0x9E37_79B9_7F4A_7C15;

thread_local! {
    static WORDS: Cell<*mut WordEnt> = const { Cell::new(std::ptr::null_mut()) };
}

pub(crate) fn trace_caches(t: &mut dyn crate::gc::trace::Tracer) {
    use crate::gc::trace::Trace;
    let _ = WORDS.try_with(|m| {
        let p = m.get();
        if p.is_null() {
            return;
        }
        for i in 0..1usize << WORD_BITS {
            unsafe { (*p.add(i)).key.trace(t) };
        }
    });
    let _ = MEGA.try_with(|m| {
        let p = m.get();
        if p.is_null() {
            return;
        }
        for i in 0..1usize << MEGA_BITS {
            unsafe { (*p.add(i)).key.trace(t) };
        }
    });
}

fn word_table() -> *mut WordEnt {
    WORDS.with(|m| {
        let p = m.get();
        if !p.is_null() {
            return p;
        }
        let v: Vec<WordEnt> = (0..1usize << WORD_BITS).map(|_| WordEnt { op: 0, kw: 0, key: None, e: EMPTY_ENT }).collect();
        let p = Box::into_raw(v.into_boxed_slice()) as *mut WordEnt;
        m.set(p);
        p
    })
}

#[inline(always)]
fn word_index(op: Op, shape: usize, kw: u64) -> usize {
    let x = (shape as u64 >> 3) ^ (kw >> 3).rotate_left(23) ^ ((op as u64) << 9);
    (x.wrapping_mul(WORD_MUL) >> (64 - WORD_BITS)) as usize
}

unsafe fn word_put(op: Op, k: &JsStr, e: &Ent) {
    if e.shape <= STR_RECV || !matches!(e.kind, G_DATA | G_ABSENT | S_DATA | S_ADD) || (e.kind == S_ADD && e.to == 0) {
        return;
    }
    let m = &mut *word_table().add(word_index(op, e.shape, k.word()));
    m.op = op as u8 + 1;
    m.kw = k.word();
    if !m.key.as_ref().is_some_and(|x| x.same(k)) {
        m.key = Some(k.clone());
    }
    m.e = *e;
    m.e.set = 0;
}

#[inline]
unsafe fn word_get(op: Op, sh: usize, k: &JsStr) -> Option<Ent> {
    let m = &*word_table().add(word_index(op, sh, k.word()));
    if m.op == op as u8 + 1 && m.e.shape == sh && m.kw == k.word() {
        return Some(m.e);
    }
    None
}

pub unsafe fn word_desc(set: bool, recv: &Value, k: &JsStr) -> String {
    let sh = recv_shape(recv);
    match word_get(if set { Op::Set } else { Op::Get }, sh, k) {
        Some(e) => format!("kind={} depth={} sh={}", e.kind, e.depth, sh > STR_RECV),
        None => format!("none sh={}", sh > STR_RECV),
    }
}

pub unsafe fn get_word(vm: *mut Vm, recv: &Value, k: &JsStr) -> Option<JsResult<Value>> {
    let sh = recv_shape(recv);
    if sh <= STR_RECV {
        return None;
    }
    let e = word_get(Op::Get, sh, k)?;
    exec_get(vm, recv, &e)
}

pub unsafe fn set_word(vm: *mut Vm, recv: &Value, k: &JsStr, v: &Value) -> Option<JsResult<()>> {
    let sh = recv_shape(recv);
    if sh <= STR_RECV {
        return None;
    }
    let e = word_get(Op::Set, sh, k)?;
    exec_set(vm, recv, v, &e)
}

pub unsafe fn has_site(vm: &Vm, c: &mut PropCache, key: &PropKey, recv: &Value) -> Option<bool> {
    if c.poly == 0 {
        if c.kind == 0 {
            return None;
        }
        let e = classify(vm, recv, key, Op::Has)?;
        let t = site(c, key);
        t.add(Op::Has, &e, recv_pk(recv));
        return exec_has(vm, recv, &e);
    }
    let t = &mut *(c.poly as *mut Site);
    let sh = recv_shape(recv);
    if sh == 0 || sh == STR_RECV {
        return None;
    }
    for i in 0..t.n {
        if t.ents[i].shape == sh {
            if let Some(r) = exec_has(vm, recv, &*(&t.ents[i] as *const Ent)) {
                return Some(r);
            }
        }
    }
    if t.mega {
        if let Some(e) = mega_get(Op::Has, sh, recv_pk(recv), t.khash, &t.key) {
            if let Some(r) = exec_has(vm, recv, e) {
                return Some(r);
            }
        }
    }
    let key = t.key.clone();
    let e = classify(vm, recv, &key, Op::Has)?;
    t.add(Op::Has, &e, recv_pk(recv));
    exec_has(vm, recv, &e)
}

pub unsafe fn has_key(vm: &Vm, recv: &Value, key: &PropKey) -> Option<bool> {
    let sh = recv_shape(recv);
    if sh == 0 || sh == STR_RECV {
        return None;
    }
    let kh = key_hash(key);
    let pk = recv_pk(recv);
    if let Some(e) = mega_get(Op::Has, sh, pk, kh, key) {
        if let Some(r) = exec_has(vm, recv, &e) {
            return Some(r);
        }
    }
    let e = classify(vm, recv, key, Op::Has)?;
    mega_put(Op::Has, pk, kh, key, &e);
    exec_has(vm, recv, &e)
}

thread_local! {
    static HI: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    static KEYS: Cell<*const (PropKey, u64, PropKey, u64)> = const { Cell::new(std::ptr::null()) };
}

struct InstEnt {
    t: usize,
    tsh: usize,
    p1: usize,
    pidx: u32,
    set: usize,
}

const INST_N: usize = 64;

thread_local! {
    static INST: Cell<*mut InstEnt> = const { Cell::new(std::ptr::null_mut()) };
}

pub const INST_ENTS: usize = INST_N;
pub const INST_MUL: u64 = 0x9E37_79B9;
pub const IE_SIZE: i32 = std::mem::size_of::<InstEnt>() as i32;
pub const IE_T: i32 = std::mem::offset_of!(InstEnt, t) as i32;
pub const IE_TSH: i32 = std::mem::offset_of!(InstEnt, tsh) as i32;
pub const IE_P1: i32 = std::mem::offset_of!(InstEnt, p1) as i32;
pub const IE_PIDX: i32 = std::mem::offset_of!(InstEnt, pidx) as i32;
pub const IE_SET: i32 = std::mem::offset_of!(InstEnt, set) as i32;

fn inst_table() -> *mut InstEnt {
    INST.with(|m| {
        if m.get().is_null() {
            let v: Vec<InstEnt> = (0..INST_N).map(|_| InstEnt { t: 0, tsh: 0, p1: 0, pidx: 0, set: 0 }).collect();
            m.set(crate::gc::pin_slice(v.into_boxed_slice()) as *mut InstEnt);
        }
        m.get()
    })
}

#[inline(always)]
fn inst_slot(t: usize) -> usize {
    ((t >> 4) as u64).wrapping_mul(INST_MUL) as usize >> 7 & (INST_N - 1)
}

unsafe fn proto_walk(o: &Obj, want: usize) -> Option<bool> {
    let mut cur = dat(o);
    if matches!(cur.class, Class::Proxy(_)) {
        return None;
    }
    let mut n = 0;
    while let Some(p) = cur.proto.as_ref() {
        if crate::fast_ic::obj_raw(p) == want {
            return Some(true);
        }
        cur = dat(p);
        if matches!(cur.class, Class::Proxy(_)) {
            return None;
        }
        n += 1;
        if n > 10000 {
            return None;
        }
    }
    Some(false)
}

unsafe fn inst_fill(t: &Obj, hi: &PropKey, pk: &PropKey, orig: usize) {
    let d = dat(t);
    let tsh = d.props.shape_addr();
    if tsh <= 1 || d.props.get(hi).is_some() {
        return;
    }
    let Some(pidx) = d.props.find_named(pk) else { return };
    if d.props.val_at(pidx).and_then(|p| p.val()).is_none() {
        return;
    }
    let Some(ch) = crate::watch::chain(d.proto.as_ref(), hi) else { return };
    let crate::watch::Lookup::Hit(h, i) = ch.found else { return };
    match dat(&h).props.val_at(i as usize).and_then(|p| p.val()).map(|v| v.view()) {
        Some(View::Obj(f)) if crate::fast_ic::obj_raw(f) == orig => {}
        _ => return,
    }
    let tw = t.0.word() as usize;
    let ent = &mut *inst_table().add(inst_slot(tw));
    crate::watch::release(ent.set);
    ent.set = 0;
    ent.t = tw;
    ent.tsh = tsh;
    ent.p1 = word_of(d.proto.as_ref());
    ent.pidx = pidx as u32;
    if let Some(id) = crate::watch::install(ch.conds, crate::watch::Dep::Word(&mut ent.set as *mut usize)) {
        ent.set = id;
    }
}

pub unsafe fn instance_of(vm: *mut Vm, v: &Value, target: &Value) -> Option<bool> {
    (*vm).inst = inst_table() as usize;
    let View::Obj(t) = target.view() else { return None };
    {
        let td = dat(t);
        match &td.class {
            Class::Function(f) if !matches!(&**f, FuncKind::Bound(_)) => {}
            _ => return None,
        }
        let tw = t.0.word() as usize;
        let ent = &*inst_table().add(inst_slot(tw));
        if ent.set != 0 && ent.t == tw && td.props.shape_addr() == ent.tsh && word_of(td.proto.as_ref()) == ent.p1 {
            let View::Obj(o) = v.view() else { return Some(false) };
            let View::Obj(proto) = td.props.val_at(ent.pidx as usize)?.val()?.view() else { return None };
            return proto_walk(o, crate::fast_ic::obj_raw(proto));
        }
    }
    let keys = KEYS.with(|k| {
        if k.get().is_null() {
            let a = PropKey::Sym((*vm).sym.has_instance.clone());
            a.make_perm();
            let c = PropKey::name("prototype");
            let (b, d) = (key_hash(&a), key_hash(&c));
            k.set(Box::into_raw(Box::new((a, b, c, d))));
        }
        &*k.get()
    });
    let (hi, hik, pk, pkh) = (&keys.0, keys.1, &keys.2, keys.3);
    let fp = crate::fast_ic::obj_raw(&(*vm).intr.function_proto);
    let orig = HI.with(|h| {
        let (p, f) = h.get();
        if p == fp && f != 0 {
            return f;
        }
        let fpd = dat(&(*vm).intr.function_proto);
        let f = match fpd.props.find_named(hi).and_then(|i| fpd.props.val_at(i)).and_then(|p| p.val()).map(|v| v.view()) {
            Some(View::Obj(o)) => crate::fast_ic::obj_raw(o),
            _ => 0,
        };
        h.set((fp, f));
        f
    });
    if orig == 0 {
        return None;
    }
    let tsh = dat(t).props.shape_addr();
    if tsh == 0 {
        return None;
    }
    let tpk = recv_pk(target);
    let e = match mega_get(Op::Get, tsh, tpk, hik, hi) {
        Some(e) => *e,
        None => {
            let e = classify(&*vm, target, hi, Op::Get)?;
            mega_put(Op::Get, tpk, hik, hi, &e);
            e
        }
    };
    if e.kind != G_DATA {
        return None;
    }
    match exec_get(vm, target, &e)? {
        Ok(h) => match h.view() {
            View::Obj(o) if crate::fast_ic::obj_raw(o) == orig => {}
            _ => return None,
        },
        Err(_) => return None,
    }
    let View::Obj(o) = v.view() else { return Some(false) };
    let pe = match mega_get(Op::Get, tsh, tpk, pkh, pk) {
        Some(e) => *e,
        None => {
            let e = classify(&*vm, target, pk, Op::Get)?;
            mega_put(Op::Get, tpk, pkh, pk, &e);
            e
        }
    };
    if pe.kind != G_DATA {
        return None;
    }
    let proto = match exec_get(vm, target, &pe)? {
        Ok(p) => p,
        Err(_) => return None,
    };
    let View::Obj(proto) = proto.view() else { return None };
    let want = crate::fast_ic::obj_raw(proto);
    let r = proto_walk(o, want);
    inst_fill(t, hi, pk, orig);
    r
}
