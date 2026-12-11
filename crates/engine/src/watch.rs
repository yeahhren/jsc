use crate::bytecode::FuncCode;
use crate::fast_ic::PropCache;
use crate::gc::trace::{Trace, Tracer};
use crate::object::{Class, Obj, ObjData};
use crate::property::{PropKey, PropMap, PropRef};
use crate::shape::Shape;
use rustc_hash::FxHashMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const MAX_DEPTH: usize = 8;

pub const LEVEL_PROTO: u8 = 1;
pub const LEVEL_VALUE: u8 = 2;

pub const P_REGEXP: u32 = 0;
pub const P_THEN: u32 = 1;
pub const P_PROMISE_CTOR: u32 = 2;
pub const P_ARRAY_CTOR: u32 = 3;
pub const P_ARRAY_ITER: u32 = 4;
pub const P_ARRAY_NEXT: u32 = 5;
pub const P_STR_ITER: u32 = 6;
pub const P_PAIR: u32 = 7;
pub const P_HOF: u32 = 8;
pub const P_MAP_SET: u32 = 16;
pub const P_SET_ADD: u32 = 17;

#[derive(Clone, PartialEq)]
pub enum Cond {
    Present(PropKey, u32),
    Absent(PropKey),
    Equals(PropKey, u64),
    Proto(u64),
}

#[derive(Clone, Copy)]
pub enum Dep {
    Cache(*mut PropCache),
    Word(*mut usize),
    Code(*mut u8, *const FuncCode),
    Protector(u32),
}

#[derive(Clone, Copy)]
pub enum Ev<'a> {
    Add(&'a PropKey),
    Slot(&'a PropKey),
    SlotAt(usize),
    Layout,
    All,
    Reshape,
    Attr(&'a PropKey),
}

pub enum Lookup {
    Hit(Obj, u32),
    Accessor(Obj, u32),
    Miss,
}

pub struct Chain {
    pub conds: Vec<(Obj, Cond)>,
    pub first: u64,
    pub found: Lookup,
}

struct Set {
    conds: Vec<(Obj, Cond)>,
    dep: Dep,
    gen: u32,
    live: bool,
}

#[derive(Clone, Copy)]
struct Link {
    set: u32,
    gen: u32,
    cond: u32,
}

#[derive(Default)]
struct Reg {
    sets: Vec<Set>,
    free: Vec<u32>,
    by: FxHashMap<usize, Vec<Link>>,
    shapes: Vec<&'static Shape>,
}

thread_local! {
    static REG: RefCell<Reg> = RefCell::new(Reg::default());
    static PROTECT: Cell<u64> = const { Cell::new(0) };
    static FIRED: Cell<u64> = const { Cell::new(0) };
    static INTACT: Cell<u64> = const { Cell::new(0) };
    static SLOTS: RefCell<[(u64, u64); 64]> = const { RefCell::new([(0, 0); 64]) };
    static INVALIDATE: Cell<Option<fn(*const FuncCode)>> = const { Cell::new(None) };
}

#[inline(always)]
fn data<'a>(o: &Obj) -> &'a mut ObjData {
    unsafe { &mut *o.0.data.as_ptr() }
}

#[inline(always)]
pub fn props_addr(o: &Obj) -> usize {
    unsafe { std::ptr::addr_of!((*o.0.data.as_ptr()).props) as usize }
}

#[inline(always)]
pub fn proto_word(d: &ObjData) -> u64 {
    d.proto.as_ref().map_or(0, |p| p.0.word())
}

fn id_of(idx: u32, gen: u32) -> usize {
    ((gen as usize) << 32) | (idx as usize + 1)
}

fn split(id: usize) -> (u32, u32) {
    (((id & 0xffff_ffff) - 1) as u32, (id >> 32) as u32)
}

pub fn holder_class_ok(c: &Class) -> bool {
    matches!(c, Class::Ordinary | Class::Array | Class::Function(_) | Class::Error(_) | Class::String(_))
}

fn key_ok(c: &Class, key: &PropKey) -> bool {
    holder_class_ok(c) && !(matches!(c, Class::String(_) | Class::Array | Class::Function(_)) && is_length(key))
}

fn is_length(key: &PropKey) -> bool {
    matches!(key, PropKey::Str(s) if s.eq_str("length"))
}

pub fn set_invalidate(f: fn(*const FuncCode)) {
    INVALIDATE.with(|c| c.set(Some(f)));
}

pub fn ensure(o: &Obj, level: u8) -> bool {
    let d = data(o);
    if d.props.has_dict() || !holder_class_ok(&d.class) {
        return false;
    }
    if d.props.watch >= level {
        return true;
    }
    let fresh = d.props.reshape_unique();
    d.props.watch = level;
    REG.with(|r| r.borrow_mut().shapes.push(fresh));
    on_props(&d.props, Ev::Reshape);
    true
}

pub fn prime(vm: &crate::vm::Vm) {
    let i = &vm.intr;
    let mut v = vec![i.object_proto, i.function_proto, i.array_proto, i.string_proto, i.number_proto, i.boolean_proto, i.symbol_proto];
    v.extend(i.regexp_proto);
    v.extend(i.protos.get("Promise.prototype").copied());
    for o in v {
        ensure(&o, LEVEL_VALUE);
    }
}

fn holds_props(pm: &PropMap, c: &Cond) -> bool {
    match c {
        Cond::Present(k, i) => !pm.has_dict() && pm.find_named(k) == Some(*i as usize),
        Cond::Absent(k) => pm.get(k).is_none(),
        Cond::Equals(k, bits) => matches!(pm.get(k), Some(PropRef::Stored(p)) if p.bits() == *bits),
        Cond::Proto(_) => true,
    }
}

pub fn holds(o: &Obj, c: &Cond) -> bool {
    let d = data(o);
    match c {
        Cond::Proto(w) => proto_word(d) == *w,
        _ => holds_props(&d.props, c),
    }
}

fn survives(ev: Ev, pm: &PropMap, c: &Cond) -> bool {
    match (ev, c) {
        (_, Cond::Proto(_)) => true,
        (Ev::Add(k), Cond::Absent(a)) => a != k,
        (Ev::Add(_), _) => true,
        (Ev::Attr(k), Cond::Present(a, _) | Cond::Equals(a, _)) => a != k,
        (Ev::Attr(_), _) => true,
        (Ev::Slot(k), Cond::Equals(a, _)) => a != k,
        (Ev::SlotAt(i), Cond::Equals(a, _)) => pm.shaped_key_at(i).is_some_and(|k| k != a) && !pm.has_dict(),
        (Ev::Slot(_) | Ev::SlotAt(_), _) => true,
        (Ev::All, Cond::Equals(..)) => false,
        (Ev::Layout | Ev::All | Ev::Reshape, _) => holds_props(pm, c),
    }
}

fn kill(r: &mut Reg, idx: u32, deps: &mut Vec<(Dep, usize)>) {
    let s = &mut r.sets[idx as usize];
    if !s.live {
        return;
    }
    s.live = false;
    let gen = s.gen;
    deps.push((s.dep, id_of(idx, gen)));
    let holders: Vec<usize> = s.conds.iter().map(|(o, _)| props_addr(o)).collect();
    s.conds = Vec::new();
    s.gen = s.gen.wrapping_add(1);
    for h in holders {
        if let Some(l) = r.by.get_mut(&h) {
            l.retain(|k| k.set != idx);
            if l.is_empty() {
                r.by.remove(&h);
            }
        }
    }
    r.free.push(idx);
}

unsafe fn run(dep: Dep, id: usize) {
    match dep {
        Dep::Cache(c) => {
            let c = &mut *c;
            if c.wset == id {
                reset_cache(c);
            }
            crate::poly_ic::forget_saved(c, id);
        }
        Dep::Word(w) => {
            if *w == id {
                *w = 0;
            }
        }
        Dep::Code(flag, code) => {
            if !flag.is_null() {
                *flag = 1;
            }
            if !code.is_null() {
                if let Some(f) = INVALIDATE.with(|c| c.get()) {
                    f(code);
                }
            }
        }
        Dep::Protector(bit) => trip(bit),
    }
}

pub fn reset_cache(c: &mut PropCache) {
    c.kind = 0;
    c.shape = 0;
    c.holder = 0;
    c.hshape = 0;
    c.h2 = 0;
    c.idx = 0;
    c.wset = 0;
}

fn refresh(dep: Dep, id: usize, holder: &Obj, pm: &PropMap) {
    if let Dep::Cache(c) = dep {
        let c = unsafe { &mut *c };
        if c.wset == id && c.holder == holder.0.word() as usize && c.hshape != 0 {
            c.hshape = pm.shape_addr();
        }
    }
}

pub fn on_props(pm: &PropMap, ev: Ev) {
    let addr = pm as *const PropMap as usize;
    let mut deps = Vec::new();
    REG.with(|r| {
        let mut doomed: Vec<u32> = Vec::new();
        {
            let r = r.borrow();
            let Some(list) = r.by.get(&addr) else { return };
            for l in list {
                let s = &r.sets[l.set as usize];
                if !s.live || s.gen != l.gen {
                    continue;
                }
                let (holder, cond) = &s.conds[l.cond as usize];
                if !survives(ev, pm, cond) {
                    doomed.push(l.set);
                } else if matches!(ev, Ev::Reshape | Ev::Add(_) | Ev::Attr(_)) {
                    refresh(s.dep, id_of(l.set, l.gen), holder, pm);
                }
            }
        }
        if !doomed.is_empty() {
            let mut r = r.borrow_mut();
            for idx in doomed {
                kill(&mut r, idx, &mut deps);
            }
        }
    });
    for (d, id) in deps {
        unsafe { run(d, id) };
    }
}

pub fn on_proto(o: &Obj) {
    let d = data(o);
    if d.props.watch == 0 {
        return;
    }
    let addr = props_addr(o);
    let now = proto_word(d);
    let mut deps = Vec::new();
    REG.with(|r| {
        let doomed: Vec<u32> = {
            let r = r.borrow();
            let Some(list) = r.by.get(&addr) else { return };
            list.iter()
                .filter(|l| {
                    let s = &r.sets[l.set as usize];
                    s.live && s.gen == l.gen && matches!(&s.conds[l.cond as usize].1, Cond::Proto(w) if *w != now)
                })
                .map(|l| l.set)
                .collect()
        };
        let mut r = r.borrow_mut();
        for idx in doomed {
            kill(&mut r, idx, &mut deps);
        }
    });
    for (d, id) in deps {
        unsafe { run(d, id) };
    }
}

pub fn install(conds: Vec<(Obj, Cond)>, dep: Dep) -> Option<usize> {
    for (o, c) in &conds {
        let level = if matches!(c, Cond::Equals(..)) { LEVEL_VALUE } else { LEVEL_PROTO };
        if !ensure(o, level) {
            return None;
        }
    }
    if !conds.iter().all(|(o, c)| holds(o, c)) {
        return None;
    }
    for (o, _) in &conds {
        crate::gc::collect::shade_obj(o.0.addr());
    }
    let id = REG.with(|r| {
        let mut r = r.borrow_mut();
        let idx = match r.free.pop() {
            Some(i) => i,
            None => {
                r.sets.push(Set { conds: Vec::new(), dep, gen: 1, live: false });
                (r.sets.len() - 1) as u32
            }
        };
        let gen = r.sets[idx as usize].gen;
        for (k, (o, _)) in conds.iter().enumerate() {
            r.by.entry(props_addr(o)).or_default().push(Link { set: idx, gen, cond: k as u32 });
        }
        let s = &mut r.sets[idx as usize];
        s.conds = conds;
        s.dep = dep;
        s.live = true;
        id_of(idx, gen)
    });
    Some(id)
}

pub fn release(id: usize) {
    if id == 0 {
        return;
    }
    let (idx, gen) = split(id);
    REG.with(|r| {
        let mut r = r.borrow_mut();
        let ok = r.sets.get(idx as usize).is_some_and(|s| s.live && s.gen == gen);
        if ok {
            let mut deps = Vec::new();
            kill(&mut r, idx, &mut deps);
        }
    });
}

pub fn alive(id: usize) -> bool {
    if id == 0 {
        return false;
    }
    let (idx, gen) = split(id);
    REG.with(|r| r.borrow().sets.get(idx as usize).is_some_and(|s| s.live && s.gen == gen))
}

pub fn retarget(id: usize, dep: Dep) {
    if id == 0 {
        return;
    }
    let (idx, gen) = split(id);
    REG.with(|r| {
        if let Some(s) = r.borrow_mut().sets.get_mut(idx as usize) {
            if s.live && s.gen == gen {
                s.dep = dep;
            }
        }
    });
}

pub fn chain(start: Option<&Obj>, key: &PropKey) -> Option<Chain> {
    let first = start.map_or(0, |p| p.0.word());
    let mut conds = Vec::new();
    let mut cur = start.copied();
    let mut depth = 0usize;
    while let Some(p) = cur {
        if depth >= MAX_DEPTH {
            return None;
        }
        depth += 1;
        let d = data(&p);
        if d.props.has_dict() || !key_ok(&d.class, key) || crate::poly_ic::numeric_key(key) {
            return None;
        }
        if let Some(i) = d.props.find_named(key) {
            let pr = d.props.val_at(i)?;
            conds.push((p, Cond::Present(key.clone(), i as u32)));
            let found = if pr.val().is_some() { Lookup::Hit(p, i as u32) } else { Lookup::Accessor(p, i as u32) };
            return Some(Chain { conds, first, found });
        }
        if d.props.get(key).is_some() {
            return None;
        }
        conds.push((p, Cond::Absent(key.clone())));
        let next = d.proto;
        conds.push((p, Cond::Proto(next.map_or(0, |n| n.0.word()))));
        cur = next;
    }
    Some(Chain { conds, first, found: Lookup::Miss })
}

pub fn shape_conds(holder: &Obj) -> Option<Vec<(Obj, Cond)>> {
    let d = data(holder);
    if d.props.has_dict() || !holder_class_ok(&d.class) {
        return None;
    }
    let mut v: Vec<(Obj, Cond)> = d.props.named_keys().enumerate().map(|(i, k)| (*holder, Cond::Present(k.clone(), i as u32))).collect();
    v.push((*holder, Cond::Proto(proto_word(d))));
    Some(v)
}

pub fn assume(conds: Vec<(Obj, Cond)>, flag: *mut u8, code: *const FuncCode) -> Option<usize> {
    install(conds, Dep::Code(flag, code))
}

#[inline]
pub fn protected(bit: u32) -> bool {
    PROTECT.with(|p| p.get() >> bit & 1 != 0)
}

fn trip(bit: u32) {
    PROTECT.with(|p| p.set(p.get() & !(1u64 << bit)));
    INTACT.with(|p| p.set(p.get() & !(1u64 << bit)));
    FIRED.with(|p| p.set(p.get() | 1u64 << bit));
}

pub fn arm(bit: u32, conds: Vec<(Obj, Cond)>) -> bool {
    if FIRED.with(|p| p.get() >> bit & 1 != 0) {
        return false;
    }
    if install(conds, Dep::Protector(bit)).is_some() {
        PROTECT.with(|p| p.set(p.get() | 1u64 << bit));
        true
    } else {
        trip(bit);
        false
    }
}

pub fn guard_obj(bit: u32, holder: &Obj, key: impl FnOnce() -> PropKey) -> Option<Obj> {
    let hw = holder.0.word();
    if protected(bit) {
        let (h, v) = SLOTS.with(|s| s.borrow()[bit as usize]);
        return (h == hw && v != 0).then(|| Obj(crate::objref::ObjRef::from_word(v)));
    }
    if FIRED.with(|p| p.get() >> bit & 1 != 0) {
        return None;
    }
    let key = key();
    let (cond, o) = match data(holder).props.get(&key)? {
        PropRef::Stored(p) => match p.val()?.view() {
            crate::value::View::Obj(o) => (Cond::Equals(key.clone(), p.bits()), *o),
            _ => return None,
        },
        PropRef::Elem(_) => return None,
    };
    if !arm(bit, vec![(*holder, cond)]) {
        return None;
    }
    SLOTS.with(|s| s.borrow_mut()[bit as usize] = (hw, o.0.word()));
    Some(o)
}

#[inline]
pub fn intact(bit: u32, holder: impl FnOnce() -> Option<Obj>, key: impl FnOnce() -> PropKey, want: impl FnOnce() -> Option<Obj>) -> bool {
    if INTACT.with(|p| p.get() >> bit & 1 != 0) {
        return true;
    }
    intact_slow(bit, holder, key, want)
}

#[cold]
fn intact_slow(bit: u32, holder: impl FnOnce() -> Option<Obj>, key: impl FnOnce() -> PropKey, want: impl FnOnce() -> Option<Obj>) -> bool {
    let (Some(h), Some(w)) = (holder(), want()) else { return false };
    match guard_obj(bit, &h, key) {
        Some(o) if o.0.word() == w.0.word() && protected(bit) => {
            INTACT.with(|p| p.set(p.get() | 1u64 << bit));
            true
        }
        _ => false,
    }
}

#[inline]
pub fn intact_with(bit: u32, conds: impl FnOnce() -> Option<Vec<(Obj, Cond)>>) -> bool {
    if INTACT.with(|p| p.get() >> bit & 1 != 0) {
        return true;
    }
    intact_with_slow(bit, conds)
}

#[cold]
fn intact_with_slow(bit: u32, conds: impl FnOnce() -> Option<Vec<(Obj, Cond)>>) -> bool {
    if FIRED.with(|p| p.get() >> bit & 1 != 0) || protected(bit) {
        return false;
    }
    let Some(c) = conds() else { return false };
    if !arm(bit, c) {
        return false;
    }
    INTACT.with(|p| p.set(p.get() | 1u64 << bit));
    true
}

pub unsafe fn pin_value(holder: &Obj, key: &PropKey, slot: *mut usize) -> Option<Obj> {
    if *slot != 0 && alive(*slot) {
        release(*slot);
    }
    *slot = 0;
    let (cond, o) = match data(holder).props.get(key)? {
        PropRef::Stored(p) => match p.val()?.view() {
            crate::value::View::Obj(o) => (Cond::Equals(key.clone(), p.bits()), *o),
            _ => return None,
        },
        PropRef::Elem(_) => return None,
    };
    let id = install(vec![(*holder, cond)], Dep::Word(slot))?;
    *slot = id;
    Some(o)
}

pub unsafe fn pin_identity(holder: &Obj, key: &PropKey, want: &Obj, slot: *mut usize) -> bool {
    match pin_value(holder, key, slot) {
        Some(o) if o.0.word() == want.0.word() => true,
        _ => {
            release(*slot);
            *slot = 0;
            false
        }
    }
}

pub fn equals_now(o: &Obj, key: &PropKey) -> Option<Cond> {
    match data(o).props.get(key)? {
        PropRef::Stored(p) => Some(Cond::Equals(key.clone(), p.bits())),
        PropRef::Elem(_) => None,
    }
}

pub fn trace(t: &mut dyn Tracer) {
    REG.with(|r| {
        let r = r.borrow();
        for s in r.sets.iter().filter(|s| s.live) {
            for (o, c) in &s.conds {
                o.trace(t);
                match c {
                    Cond::Present(k, _) | Cond::Absent(k) | Cond::Equals(k, _) => k.trace(t),
                    Cond::Proto(_) => {}
                }
            }
        }
    });
}

pub fn stats() -> (usize, usize) {
    REG.with(|r| {
        let r = r.borrow();
        (r.sets.iter().filter(|s| s.live).count(), r.by.len())
    })
}
