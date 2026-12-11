use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
mod private;
mod public;

use crate::object::{Class, FuncKind, Obj};
use crate::property::{PropKey, Slot};
use crate::value::{JsResult, Value, View};
use crate::vm::Vm;

pub use private::{source as selfhost_source, SELFHOST_ORIGIN};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    Void,
    F64,
    I32,
    Bool,
    Str,
    Obj,
    Any,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Eff(pub u8);

impl Eff {
    pub const PURE: Eff = Eff(0);
    pub const READS: Eff = Eff(1);
    pub const WRITES: Eff = Eff(2);
    pub const ALLOCS: Eff = Eff(4);
    pub const THROWS: Eff = Eff(8);
    pub const GC: Eff = Eff(16);
    pub const CALLS_JS: Eff = Eff(1 | 2 | 8 | 16 | 32);
    pub const SIDE: Eff = Eff(64);

    pub const fn with(self, o: Eff) -> Eff {
        Eff(self.0 | o.0)
    }
    pub const fn is_pure(self) -> bool {
        self.0 == 0
    }
    pub const fn reads(self) -> bool {
        self.0 & 1 != 0
    }
    pub const fn writes(self) -> bool {
        self.0 & 2 != 0
    }
    pub const fn allocs(self) -> bool {
        self.0 & 4 != 0
    }
    pub const fn throws(self) -> bool {
        self.0 & 8 != 0
    }
    pub const fn may_gc(self) -> bool {
        self.0 & 16 != 0
    }
    pub const fn calls_js(self) -> bool {
        self.0 & 32 != 0
    }
    pub const fn cse_ok(self) -> bool {
        self.0 & (2 | 4 | 8 | 32 | 64) == 0
    }
    pub const fn side(self) -> bool {
        self.0 & 64 != 0
    }
    pub const fn kills_memos(self) -> bool {
        self.0 & (2 | 32) != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Holder {
    Private,
    Global,
    Math,
    Number,
    StringProto,
    ArrayProto,
    MapProto,
    SetProto,
    Json,
    BufferProto,
    BufferCtor,
    ObjectCtor,
}

#[derive(Clone, Copy)]
pub struct Entry(pub *const ());
unsafe impl Sync for Entry {}
unsafe impl Send for Entry {}

pub type Generic = fn(&mut Vm, &[Value]) -> JsResult<Value>;

pub struct Decl {
    pub sym: &'static str,
    pub holder: Holder,
    pub name: &'static str,
    pub recv: Ty,
    pub params: &'static [Ty],
    pub ret: Ty,
    pub eff: Eff,
    pub lower: u16,
    pub entry: Entry,
    pub generic: Option<Generic>,
}

impl Decl {
    pub fn arity(&self) -> usize {
        self.params.len()
    }

    pub fn is_private(&self) -> bool {
        self.holder == Holder::Private
    }
}

pub mod lower {
    pub const NONE: u16 = 0;
    pub const SQRT: u16 = 1;
    pub const FLOOR: u16 = 2;
    pub const CEIL: u16 = 3;
    pub const TRUNC: u16 = 4;
    pub const ABS: u16 = 5;
    pub const MIN: u16 = 6;
    pub const MAX: u16 = 7;
    pub const FROUND: u16 = 8;
    pub const IMUL: u16 = 9;
    pub const CLZ32: u16 = 10;
    pub const SIGN: u16 = 11;
    pub const IS_NAN: u16 = 20;
    pub const IS_FINITE: u16 = 21;
    pub const IS_INTEGER: u16 = 22;
    pub const IS_SAFE_INTEGER: u16 = 23;
    pub const CHAR_CODE_AT: u16 = 30;
    pub const STR_LEN: u16 = 31;
    pub const STR_UNIT: u16 = 32;
    pub const ARRAY_PUSH: u16 = 33;
    pub const HAS_DENSE: u16 = 40;
    pub const DENSE_GET: u16 = 41;
    pub const IS_CALLABLE: u16 = 42;
    pub const SAME_VALUE_ZERO: u16 = 43;
    pub const CREATE_DATA_PROP: u16 = 44;
    pub const DENSE_READ: u16 = 45;
    pub const IS_EMPTY: u16 = 46;
    pub const MAP_GET: u16 = 47;
    pub const MAP_HAS: u16 = 48;
    pub const SET_HAS: u16 = 49;
    pub const MAP_SET: u16 = 56;
}

pub const VT_MAP: usize = 254;
pub const VT_SET: usize = 255;

pub fn decl(id: u32) -> &'static Decl {
    &TABLE[id as usize]
}

pub fn private_id(name: &str) -> Option<u32> {
    TABLE.iter().position(|d| d.holder == Holder::Private && d.name == name).map(|i| i as u32)
}

pub fn candidates(name: &[u16], argc: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for (i, d) in TABLE.iter().enumerate() {
        if d.holder == Holder::Private || d.params.len() != argc as usize {
            continue;
        }
        if d.name.len() == name.len() && d.name.bytes().zip(name.iter()).all(|(a, b)| a as u16 == *b) {
            out.push(i as u32);
        }
    }
    out
}

pub fn symbols() -> Vec<(&'static str, usize)> {
    TABLE.iter().map(|d| (d.sym, d.entry.0 as usize)).collect()
}

pub fn exec(vm: &mut Vm, id: u32, args: &[Value]) -> JsResult<Value> {
    match TABLE.get(id as usize).and_then(|d| d.generic) {
        Some(g) => g(vm, args),
        None => vm.type_error("internal: unknown intrinsic"),
    }
}

pub const NO_ENTRY: u64 = u64::MAX;

static EMPTY: [u64; 256] = [NO_ENTRY; 256];

pub fn empty_table() -> *const u64 {
    EMPTY.as_ptr()
}

fn holder_obj(vm: &mut Vm, h: Holder) -> Option<Obj> {
    let global = vm.global.clone();
    let own = |o: &Obj, name: &str| -> Option<Obj> {
        match o.get_own(&PropKey::from(name))?.into_slot() {
            Slot::Data(v) => v.as_object().cloned(),
            _ => None,
        }
    };
    match h {
        Holder::Private => None,
        Holder::Global => Some(global),
        Holder::Math => own(&global, "Math"),
        Holder::Json => own(&global, "JSON"),
        Holder::Number => vm.intr.ctors.get("Number").cloned(),
        Holder::StringProto => Some(vm.intr.string_proto.clone()),
        Holder::ArrayProto => Some(vm.intr.array_proto.clone()),
        Holder::MapProto => vm.intr.protos.get("Map.prototype").cloned(),
        Holder::SetProto => vm.intr.protos.get("Set.prototype").cloned(),
        Holder::BufferProto | Holder::BufferCtor => None,
        Holder::ObjectCtor => vm.intr.ctors.get("Object").cloned(),
    }
}

fn native_fn(o: &Obj, name: &str) -> Option<Obj> {
    let Slot::Data(v) = o.get_own(&PropKey::from(name))?.into_slot() else { return None };
    let f = v.as_object()?.clone();
    let native = matches!(&f.borrow().class, Class::Function(k) if matches!(&**k, FuncKind::Native(_)));
    native.then_some(f)
}

pub fn install(vm: &mut Vm) {
    if vm.tni != empty_table() || vm.realm != 0 {
        return;
    }
    assert!(TABLE.len() <= VT_MAP);
    let words = vec![NO_ENTRY; EMPTY.len()];
    let table = Box::leak(words.into_boxed_slice());
    let mut found = Vec::new();
    for (i, d) in TABLE.iter().enumerate() {
        let Some(h) = holder_obj(vm, d.holder) else { continue };
        let Some(f) = native_fn(&h, d.name) else { continue };
        found.push((i, f));
    }
    vm.tni = table.as_ptr();
    for (i, f) in found {
        set_entry(vm, i, f);
    }
}

fn set_entry(vm: &mut Vm, i: usize, f: Obj) {
    let w = Value::Obj(f.clone()).to_bits();
    unsafe { *(vm.tni as *mut u64).add(i) = w };
    if let Class::Function(k) = &f.borrow().class {
        if let FuncKind::Native(n) = &**k {
            INTR_K[i].store(n.intr.get(), Ordering::Relaxed);
            INTR_W[i].store(w, Ordering::Relaxed);
        }
    }
    vm.intr.protos.insert(TABLE[i].sym, f);
}

pub fn bind(vm: &mut Vm, sym: &str, f: Obj) {
    if vm.tni == empty_table() {
        return;
    }
    if let Some(i) = TABLE.iter().position(|d| d.sym == sym) {
        set_entry(vm, i, f);
    }
}

static INTR_K: [AtomicU8; 256] = [const { AtomicU8::new(0) }; 256];
static INTR_W: [AtomicU64; 256] = [const { AtomicU64::new(NO_ENTRY) }; 256];

pub fn intrinsic(id: u32) -> Option<(u8, u64)> {
    let i = id as usize;
    if i >= TABLE.len() {
        return None;
    }
    let (k, w) = (INTR_K[i].load(Ordering::Relaxed), INTR_W[i].load(Ordering::Relaxed));
    (k != 0 && w != NO_ENTRY).then_some((k, w))
}

pub(crate) fn original(vm: &Vm, id: usize) -> Option<Obj> {
    if id >= TABLE.len() || vm.tni == empty_table() {
        return None;
    }
    let w = unsafe { *vm.tni.add(id) };
    if w == NO_ENTRY {
        return None;
    }
    unsafe { val(&w) }.as_object().cloned()
}

pub(crate) fn call_original(vm: &mut Vm, id: usize, this: &Value, args: &[Value]) -> JsResult<Value> {
    let Some(f) = original(vm, id) else { return vm.type_error("internal: missing built-in") };
    vm.call(&Value::Obj(f), this, args)
}

#[inline(always)]
pub(crate) unsafe fn finish(vm: *mut Vm, r: JsResult<Value>) -> u64 {
    match r {
        Ok(v) => out(v),
        Err(e) => {
            fail(vm, e);
            crate::value::UNDEFINED_BITS
        }
    }
}

#[inline(always)]
pub fn number(x: f64) -> Value {
    let i = x as i32;
    if i as f64 == x && (i != 0 || x.to_bits() == 0) {
        Value::int(i)
    } else {
        Value::Num(x)
    }
}

#[inline(always)]
pub(crate) fn out(v: Value) -> u64 {
    let b = v.to_bits();
    std::mem::forget(v);
    b
}

#[cold]
pub(crate) unsafe fn fail(vm: *mut Vm, e: Value) {
    (*vm).nret = e;
    (*vm).nflag = 1;
}

#[inline(always)]
pub(crate) unsafe fn val<'a>(w: &'a u64) -> &'a Value {
    &*(w as *const u64 as *const Value)
}

#[inline(always)]
pub(crate) unsafe fn view(w: &u64) -> View<'_> {
    val(w).view()
}

macro_rules! mkdecl {
    ($sym:ident, $holder:ident, $name:literal, $recv:ident, [$($p:ident),*], $ret:ident, $eff:expr, $lower:expr, $entry:path, $generic:expr) => {
        Decl {
            sym: stringify!($sym),
            holder: Holder::$holder,
            name: $name,
            recv: Ty::$recv,
            params: &[$(Ty::$p),*],
            ret: Ty::$ret,
            eff: $eff,
            lower: $lower,
            entry: Entry($entry as *const ()),
            generic: $generic,
        }
    };
}
pub(crate) use mkdecl;

pub struct Table;

impl std::ops::Index<usize> for Table {
    type Output = Decl;
    fn index(&self, i: usize) -> &Decl {
        if i < public::TABLE.len() {
            &public::TABLE[i]
        } else {
            &private::TABLE[i - public::TABLE.len()]
        }
    }
}

impl Table {
    pub fn len(&self) -> usize {
        public::TABLE.len() + private::TABLE.len()
    }
    pub fn get(&self, i: usize) -> Option<&'static Decl> {
        if i < self.len() {
            Some(&TABLE[i])
        } else {
            None
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = &'static Decl> {
        public::TABLE.iter().chain(private::TABLE.iter())
    }
}

pub static TABLE: Table = Table;
