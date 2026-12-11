use crate::elems::Elems;
use crate::object::Obj;
use crate::string::JsStr;
use crate::symbol::Symbol;
use crate::value::Value;
use crate::dict::Dict;
use crate::shape::Shape;
use std::rc::Rc;

pub const WRITABLE: u8 = 1;
pub const ENUMERABLE: u8 = 2;
pub const CONFIGURABLE: u8 = 4;
pub const ALL: u8 = WRITABLE | ENUMERABLE | CONFIGURABLE;
pub const HIDDEN: u8 = WRITABLE | CONFIGURABLE;

const MEMO: usize = 128;
const NAME_SLOTS: usize = 256;

thread_local! {
    static ATOM_MEMO: std::mem::ManuallyDrop<std::cell::UnsafeCell<Vec<Option<(JsStr, JsStr)>>>> = std::mem::ManuallyDrop::new(std::cell::UnsafeCell::new(vec![None; MEMO]));
    static NAMES: std::cell::UnsafeCell<[(usize, usize, std::mem::ManuallyDrop<Option<PropKey>>); NAME_SLOTS]> = const { std::cell::UnsafeCell::new([const { (0, 0, std::mem::ManuallyDrop::new(None)) }; NAME_SLOTS]) };
}

#[derive(Clone)]
pub enum PropKey {
    Index(u32),
    Str(JsStr),
    Sym(Symbol),
}

impl PartialEq for PropKey {
    #[inline]
    fn eq(&self, other: &PropKey) -> bool {
        match (self, other) {
            (PropKey::Str(a), PropKey::Str(b)) => a.same(b) || (!(a.is_atom() && b.is_atom()) && a == b),
            (PropKey::Index(a), PropKey::Index(b)) => a == b,
            (PropKey::Sym(a), PropKey::Sym(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for PropKey {}

impl std::hash::Hash for PropKey {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            PropKey::Index(i) => {
                state.write_u8(0);
                state.write_u32(*i);
            }
            PropKey::Str(s) => {
                state.write_u8(1);
                state.write_u32(s.hash32());
            }
            PropKey::Sym(s) => {
                state.write_u8(2);
                s.hash(state);
            }
        }
    }
}

impl PropKey {
    #[inline]
    pub fn from_jsstr(s: JsStr) -> PropKey {
        if s.is_atom() {
            return PropKey::Str(s);
        }
        let slot = (s.word() >> 4) as usize & (MEMO - 1);
        if let Some(a) = ATOM_MEMO.with(|m| unsafe { (&*m.get())[slot].as_ref().filter(|(k, _)| k.same(&s)).map(|(_, a)| a.clone()) }) {
            return PropKey::Str(a);
        }
        match s.array_index() {
            Some(i) => PropKey::Index(i),
            None => {
                let a = s.clone().atomize();
                if !a.same(&s) {
                    ATOM_MEMO.with(|m| unsafe { (&mut *m.get())[slot] = Some((s, a.clone())) });
                }
                PropKey::Str(a)
            }
        }
    }

    pub fn from_repr(r: crate::string::Repr<'_>) -> PropKey {
        if let Some(c) = r.get(0) {
            if (b'0' as u16..=b'9' as u16).contains(&c) {
                return PropKey::from_jsstr(JsStr::from_repr(r));
            }
        }
        PropKey::Str(JsStr::intern_repr(r))
    }

    pub fn from_units(units: &[u16]) -> PropKey {
        if let Some(&c) = units.first() {
            if (b'0' as u16..=b'9' as u16).contains(&c) {
                return PropKey::from_jsstr(JsStr::from_slice(units));
            }
        }
        PropKey::Str(JsStr::intern(units))
    }

    pub fn name(s: &str) -> PropKey {
        if s.is_empty() || s.len() > 64 || !s.is_ascii() {
            return PropKey::from_jsstr(JsStr::from(s));
        }
        let p = s.as_ptr() as usize;
        let h = ((p >> 3) ^ (p >> 11) ^ s.len()) & (NAME_SLOTS - 1);
        NAMES.with(|t| unsafe {
            let e = &mut (*t.get())[h];
            if e.0 == p && e.1 == s.len() {
                if let Some(PropKey::Str(k)) = &*e.2 {
                    if k.len() == s.len() && k.repr().eq_str(s) {
                        return PropKey::Str(k.clone());
                    }
                }
            }
            let k = PropKey::from_jsstr(JsStr::from(s));
            if let PropKey::Str(_) = &k {
                std::mem::ManuallyDrop::drop(&mut e.2);
                e.2 = std::mem::ManuallyDrop::new(Some(k.clone()));
                e.0 = p;
                e.1 = s.len();
            }
            k
        })
    }

    pub fn to_value(&self) -> Value {
        match self {
            PropKey::Index(i) => Value::Str(JsStr::from(i.to_string())),
            PropKey::Str(s) => Value::Str(s.clone()),
            PropKey::Sym(s) => Value::Sym(s.clone()),
        }
    }

    pub fn is_symbol(&self) -> bool {
        matches!(self, PropKey::Sym(_))
    }

    pub fn as_jsstr(&self) -> Option<JsStr> {
        match self {
            PropKey::Index(i) => Some(JsStr::from(i.to_string())),
            PropKey::Str(s) => Some(s.clone()),
            PropKey::Sym(_) => None,
        }
    }
}

impl From<&str> for PropKey {
    fn from(s: &str) -> Self {
        PropKey::name(s)
    }
}

impl From<u32> for PropKey {
    fn from(i: u32) -> Self {
        PropKey::Index(i)
    }
}

impl From<Symbol> for PropKey {
    fn from(s: Symbol) -> Self {
        PropKey::Sym(s)
    }
}

#[derive(Clone)]
pub struct Accessor {
    pub get: Option<Obj>,
    pub set: Option<Obj>,
}

#[derive(Clone)]
pub enum Slot {
    Data(Value),
    Accessor(Box<Accessor>),
}

pub enum SlotRef<'a> {
    Data(&'a Value),
    Accessor(&'a Accessor),
}

pub const T_ACC: u64 = 0xFFFF;

#[repr(C)]
pub struct Prop {
    value: Value,
    pub flags: u8,
}

impl Clone for Prop {
    fn clone(&self) -> Prop {
        match self.slot() {
            SlotRef::Data(v) => Prop::data(v.clone(), self.flags),
            SlotRef::Accessor(a) => Prop::from_box(Box::new(a.clone()), self.flags),
        }
    }
}

impl Drop for Prop {
    fn drop(&mut self) {
        if let Some(p) = self.acc_ptr() {
            drop(unsafe { Box::from_raw(p) });
        }
    }
}

impl Prop {
    pub fn data(value: Value, flags: u8) -> Prop {
        Prop { value, flags }
    }

    pub fn accessor(get: Option<Obj>, set: Option<Obj>, flags: u8) -> Prop {
        Prop::from_box(Box::new(Accessor { get, set }), flags & !WRITABLE)
    }

    fn from_box(b: Box<Accessor>, flags: u8) -> Prop {
        let w = Box::into_raw(b) as u64 | (T_ACC << crate::value::TAG_SHIFT);
        Prop { value: unsafe { Value::from_bits(w) }, flags }
    }

    #[inline(always)]
    fn acc_ptr(&self) -> Option<*mut Accessor> {
        if self.value.tag() == T_ACC {
            Some((self.value.to_bits() & crate::value::PTR_MASK) as *mut Accessor)
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn slot(&self) -> SlotRef<'_> {
        match self.acc_ptr() {
            Some(p) => SlotRef::Accessor(unsafe { &*p }),
            None => SlotRef::Data(&self.value),
        }
    }

    #[inline(always)]
    pub fn val(&self) -> Option<&Value> {
        if self.value.tag() == T_ACC {
            None
        } else {
            Some(&self.value)
        }
    }

    #[inline(always)]
    pub fn val_mut(&mut self) -> Option<&mut Value> {
        if self.value.tag() == T_ACC {
            None
        } else {
            Some(&mut self.value)
        }
    }

    #[inline(always)]
    pub fn num(&self) -> Option<f64> {
        self.value.as_num()
    }

    #[inline(always)]
    pub fn num_mut(&mut self) -> Option<&mut f64> {
        if self.value.is_num() {
            if self.value.is_int() {
                self.value = Value::Num(self.value.num_unchecked());
            }
            Some(unsafe { &mut *(&mut self.value as *mut Value as *mut f64) })
        } else {
            None
        }
    }

    pub fn accessor_ref(&self) -> Option<&Accessor> {
        self.acc_ptr().map(|p| unsafe { &*p })
    }

    pub fn into_slot(self) -> Slot {
        let me = std::mem::ManuallyDrop::new(self);
        unsafe {
            match me.acc_ptr() {
                Some(p) => Slot::Accessor(Box::from_raw(p)),
                None => Slot::Data(std::ptr::read(&me.value)),
            }
        }
    }

    pub fn set_slot(&mut self, s: Slot) {
        let flags = self.flags;
        *self = match s {
            Slot::Data(v) => Prop::data(v, flags),
            Slot::Accessor(a) => Prop::from_box(a, flags),
        };
    }

    pub fn writable(&self) -> bool {
        self.flags & WRITABLE != 0
    }

    pub fn enumerable(&self) -> bool {
        self.flags & ENUMERABLE != 0
    }

    pub fn configurable(&self) -> bool {
        self.flags & CONFIGURABLE != 0
    }

    pub fn is_accessor(&self) -> bool {
        self.value.tag() == T_ACC
    }

    pub fn bits(&self) -> u64 {
        self.value.to_bits()
    }
}

#[derive(Clone, Default)]
pub struct Desc {
    pub value: Option<Value>,
    pub writable: Option<bool>,
    pub get: Option<Value>,
    pub set: Option<Value>,
    pub enumerable: Option<bool>,
    pub configurable: Option<bool>,
}

impl Desc {
    pub fn data(value: Value, flags: u8) -> Desc {
        Desc {
            value: Some(value),
            writable: Some(flags & WRITABLE != 0),
            enumerable: Some(flags & ENUMERABLE != 0),
            configurable: Some(flags & CONFIGURABLE != 0),
            ..Desc::default()
        }
    }

    pub fn from_prop(p: &Prop) -> Desc {
        match p.slot() {
            SlotRef::Data(v) => Desc::data(v.clone(), p.flags),
            SlotRef::Accessor(a) => Desc {
                get: Some(a.get.clone().map_or(Value::Undefined, Value::Obj)),
                set: Some(a.set.clone().map_or(Value::Undefined, Value::Obj)),
                enumerable: Some(p.enumerable()),
                configurable: Some(p.configurable()),
                ..Desc::default()
            },
        }
    }

    pub fn is_accessor(&self) -> bool {
        self.get.is_some() || self.set.is_some()
    }

    pub fn is_data(&self) -> bool {
        self.value.is_some() || self.writable.is_some()
    }

    pub fn is_generic(&self) -> bool {
        !self.is_accessor() && !self.is_data()
    }
}

const DENSE_GAP: usize = 64;
const FLATTEN_MAX: usize = 64;

pub enum PropRef<'a> {
    Stored(&'a Prop),
    Elem(Value),
}

impl PropRef<'_> {
    pub fn to_prop(&self) -> Prop {
        match self {
            PropRef::Stored(p) => (*p).clone(),
            PropRef::Elem(v) => Prop::data(v.clone(), ALL),
        }
    }

    pub fn flags(&self) -> u8 {
        match self {
            PropRef::Stored(p) => p.flags,
            PropRef::Elem(_) => ALL,
        }
    }

    pub fn configurable(&self) -> bool {
        self.flags() & CONFIGURABLE != 0
    }

    pub fn is_accessor(&self) -> bool {
        matches!(self, PropRef::Stored(p) if p.is_accessor())
    }
}

#[derive(Default)]
#[repr(C)]
pub struct PropMap {
    shape: Option<&'static Shape>,
    vals: crate::propvec::PVec,
    dict: Option<Box<Dict>>,
    elems: Elems,
    sparse: bool,
    has_ro: bool,
    pub extensible: bool,
    pub plain: bool,
    pub named: bool,
    pub array: bool,
    pub watch: u8,
    pub wbits: u8,
    pin: bool,
    flat: u8,
    gen: u32,
}

thread_local! {
    static GEN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn next_gen() -> u32 {
    GEN.with(|g| {
        let n = g.get().wrapping_add(1).max(1);
        g.set(n);
        n
    })
}

pub const WATCH_PROMISE: u8 = 2;

#[cold]
#[inline(never)]
pub fn touch_watch(bits: u8) {
    if bits & WATCH_PROMISE != 0 {
        crate::promise::touch();
    }
}

pub const RC_HDR: usize = 0;

#[inline(always)]
pub fn shape_raw(s: &Shape) -> usize {
    s.addr()
}

thread_local! {
    static ARRAY_SHAPE: &'static Shape = Shape::root().add_always(&PropKey::name("length"));
    static MATCH_SHAPE: &'static Shape = ARRAY_SHAPE.with(|s| *s)
        .add_always(&PropKey::name("index"))
        .add_always(&PropKey::name("input"))
        .add_always(&PropKey::name("groups"));
    static ITER_SHAPE: &'static Shape = Shape::root().add_always(&PropKey::name("value")).add_always(&PropKey::name("done"));
}

impl PropMap {
    pub fn init_iter_result(&mut self, value: Value, done: bool) {
        let props = [Prop::data(value, ALL), Prop::data(Value::Bool(done), ALL)];
        ITER_SHAPE.with(|s| self.init_shaped(s, props));
    }

    pub fn init_array(&mut self, elems: Vec<Value>, len: f64) {
        self.shape = Some(ARRAY_SHAPE.with(|s| *s));
        self.vals.push(Prop::data(Value::Num(len), WRITABLE));
        self.elems = Elems::from_values(elems);
    }

    #[inline]
    pub unsafe fn release_fast(&mut self) -> bool {
        if self.dict.is_some() {
            return false;
        }
        self.vals.release();
        self.elems.release();
        true
    }

    pub fn init_array_keep(&mut self, len: f64) {
        self.shape = Some(ARRAY_SHAPE.with(|s| *s));
        self.vals.push(Prop::data(Value::Num(len), WRITABLE));
    }

    pub fn init_match_keep(&mut self, len: usize, index: Value, input: Value, groups: Value) {
        self.shape = Some(MATCH_SHAPE.with(|s| *s));
        self.vals.push(Prop::data(Value::Num(len as f64), WRITABLE));
        self.vals.push(Prop::data(index, ALL));
        self.vals.push(Prop::data(input, ALL));
        self.vals.push(Prop::data(groups, ALL));
    }

    pub fn init_match(&mut self, elems: Vec<Value>, index: Value, input: Value, groups: Value) {
        self.shape = Some(MATCH_SHAPE.with(|s| *s));
        self.vals.push(Prop::data(Value::Num(elems.len() as f64), WRITABLE));
        self.vals.push(Prop::data(index, ALL));
        self.vals.push(Prop::data(input, ALL));
        self.vals.push(Prop::data(groups, ALL));
        self.elems = Elems::from_values(elems);
    }

    pub fn array_len(&self) -> Option<u32> {
        match (self.dict.as_ref(), self.vals.first()) {
            (None, Some(p)) => p.num().map(|n| n as u32),
            _ => None,
        }
    }

    pub fn array_push(&mut self, v: Value) -> bool {
        self.array_push_or(v).is_none()
    }

    #[inline]
    pub fn array_push_or(&mut self, v: Value) -> Option<Value> {
        if self.sparse || self.dict.is_some() {
            return Some(v);
        }
        let len = self.elems.len();
        match self.vals.first_mut() {
            Some(p) if p.flags & WRITABLE != 0 && p.num().is_some_and(|n| n as usize == len) => {
                *p.num_mut().unwrap() += 1.0;
                self.elems.push(v);
                None
            }
            _ => Some(v),
        }
    }

    pub fn array_empty_plain(&self) -> bool {
        !self.sparse && self.dict.is_none() && self.elems.is_empty() && matches!(self.vals.first(), Some(p) if p.flags & WRITABLE != 0 && p.num() == Some(0.0))
    }

    pub fn array_install_packed(&mut self, v: crate::elems::Packed) -> bool {
        if !self.array_empty_plain() {
            return false;
        }
        let n = match &v {
            crate::elems::Packed::I(x) => x.len(),
            crate::elems::Packed::D(x) => x.len(),
        } as f64;
        self.elems.install_packed(v);
        *self.vals[0].num_mut().unwrap() = n;
        true
    }

    pub fn array_push_hole(&mut self) -> bool {
        if self.sparse || self.dict.is_some() {
            return false;
        }
        let len = self.elems.len();
        match self.vals.first_mut() {
            Some(p) if p.flags & WRITABLE != 0 && p.num().is_some_and(|n| n as usize == len) => {
                *p.num_mut().unwrap() += 1.0;
                self.elems.resize_holes(len + 1);
                true
            }
            _ => false,
        }
    }

    pub fn array_store_hole(&mut self, i: usize, v: Value) -> Result<(), Value> {
        if self.sparse || self.dict.is_some() || i >= self.elems.len() + DENSE_GAP {
            return Err(v);
        }
        match self.vals.first().and_then(|p| p.num()) {
            Some(n) if n > i as f64 => {}
            _ => return Err(v),
        }
        if i < self.elems.len() {
            if self.elems.present(i) {
                return Err(v);
            }
            self.elems.set(i, v);
        } else {
            self.elems.resize_holes(i);
            self.elems.push(v);
        }
        Ok(())
    }

    pub fn array_pristine(&self) -> bool {
        if self.sparse || self.dict.is_some() || !self.elems.is_empty() || self.vals.len() != 1 {
            return false;
        }
        matches!(self.vals.first(), Some(p) if p.num().is_some() && p.flags & WRITABLE != 0)
    }

    pub fn array_install(&mut self, elems: Vec<Value>) -> Result<(), Vec<Value>> {
        if !self.array_pristine() {
            return Err(elems);
        }
        if let Some(n) = self.vals.first_mut().and_then(|p| p.num_mut()) {
            *n = elems.len() as f64;
        }
        self.elems.install(elems);
        Ok(())
    }

    pub fn array_install_elems(&mut self, e: Elems, len: f64) -> Result<(), Elems> {
        if !self.array_pristine() {
            return Err(e);
        }
        if let Some(n) = self.vals.first_mut().and_then(|p| p.num_mut()) {
            *n = len;
        }
        self.elems = e;
        Ok(())
    }

    pub fn array_extend(&mut self, src: &Elems, s: usize, e: usize) -> bool {
        if !self.array || self.sparse || self.dict.is_some() {
            return false;
        }
        let len = self.elems.len();
        match self.vals.first_mut() {
            Some(p) if p.flags & WRITABLE != 0 && p.num().is_some_and(|n| n as usize == len) => {
                self.elems.append_range(src, s, e);
                *p.num_mut().unwrap() = self.elems.len() as f64;
                true
            }
            _ => false,
        }
    }

    pub fn array_plain(&self) -> bool {
        !self.sparse && self.dict.is_none() && self.vals.len() == 1 && self.array_len().is_some_and(|n| n as usize == self.elems.len())
    }

    pub fn array_shift(&mut self) -> Option<Value> {
        if !self.array_plain() || self.elems.is_empty() || !self.elems.present(0) {
            return None;
        }
        match self.vals.first_mut() {
            Some(p) if p.flags & WRITABLE != 0 => {
                *p.num_mut().unwrap() -= 1.0;
                self.elems.remove_first()
            }
            _ => None,
        }
    }

    pub fn array_pop(&mut self) -> Option<Value> {
        if self.sparse || self.dict.is_some() || !self.elems.last_present() {
            return None;
        }
        let len = self.elems.len();
        match self.vals.first_mut() {
            Some(p) if p.flags & WRITABLE != 0 && p.num().is_some_and(|n| n as usize == len) => {
                *p.num_mut().unwrap() -= 1.0;
                self.elems.pop()
            }
            _ => None,
        }
    }

    pub fn shape_addr(&self) -> usize {
        if self.dict.is_some() {
            return 0;
        }
        match self.shape {
            Some(s) => s.addr(),
            None => 1,
        }
    }

    pub fn named_count(&self) -> usize {
        self.named_len()
    }

    pub fn reserve_named(&mut self, n: usize) {
        self.vals.reserve_exact(n);
    }

    pub fn no_indexed(&self) -> bool {
        !self.sparse && self.elems.is_empty()
    }

    pub fn dense_fill(&mut self, start: usize, end: usize, v: &Value) -> bool {
        if self.sparse || self.dict.is_some() || end > (1 << 27) || start > end {
            return false;
        }
        match self.vals.first().and_then(|p| p.num()) {
            Some(n) if n >= end as f64 => {}
            _ => return false,
        }
        self.elems.fill(start, end, v);
        true
    }

    #[inline]
    pub fn array_set_len(&mut self, n: u32) -> bool {
        if self.sparse || self.dict.is_some() || self.watch != 0 || self.wbits != 0 {
            return false;
        }
        let Some(p) = self.vals.first_mut() else { return false };
        if p.flags & WRITABLE == 0 || !p.value.is_num() {
            return false;
        }
        if let Some(slot) = p.num_mut() {
            *slot = n as f64;
        }
        self.elems.truncate(n as usize);
        true
    }

    pub fn dense_splice(&mut self, len: usize, start: usize, del: usize, items: Vec<Value>) -> Result<(), Vec<Value>> {
        if self.sparse || self.dict.is_some() || !self.extensible || start + del > len {
            return Err(items);
        }
        let new_len = len - del + items.len();
        if new_len >= u32::MAX as usize || self.elems.len() > len || self.elems.len() + DENSE_GAP < len {
            return Err(items);
        }
        match self.vals.first() {
            Some(p) if p.flags & WRITABLE != 0 && p.num() == Some(len as f64) => {}
            _ => return Err(items),
        }
        self.elems.resize_holes(len);
        self.elems.splice(start, del, items);
        if let Some(n) = self.vals.first_mut().and_then(|p| p.num_mut()) {
            *n = new_len as f64;
        }
        Ok(())
    }

    pub fn probe_vecs(&self) -> (&crate::propvec::PVec, &Elems) {
        (&self.vals, &self.elems)
    }

    #[inline(always)]
    pub unsafe fn attach_inline(&mut self, buf: *mut Prop, cap: usize) {
        self.vals.attach_inline(buf, cap);
    }

    #[inline]
    pub unsafe fn relocate_inline(&mut self, buf: *mut Prop) {
        self.vals.relocate_inline(buf);
    }

    pub fn gen_now(&self) -> u32 {
        self.gen
    }

    pub fn stable_gen(&mut self) -> u32 {
        if self.gen == 0 {
            self.gen = next_gen();
        }
        self.gen
    }

    #[inline]
    pub fn dict_get_data(&self, key: &PropKey) -> Option<Option<&Value>> {
        let d = self.dict.as_ref()?;
        Some(d.get(key).and_then(|p| p.val()))
    }

    pub fn dict_set_data(&mut self, key: &PropKey, v: Value) -> Result<bool, Value> {
        if self.watch != 0 || self.wbits != 0 {
            return Err(v);
        }
        let Some(d) = self.dict.as_mut() else { return Err(v) };
        match d.get_mut(key) {
            Some(p) if p.flags & WRITABLE != 0 && p.val().is_some() => {
                *p.val_mut().unwrap() = v;
                Ok(true)
            }
            Some(_) => Err(v),
            None if self.extensible => Ok(false),
            None => Err(v),
        }
    }

    pub fn dict_add(&mut self, key: PropKey, v: Value) {
        if let Some(d) = self.dict.as_mut() {
            self.gen = next_gen();
            d.insert(key, Prop::data(v, ALL));
        }
    }

    pub fn dict_value_ptr(&self, key: &PropKey) -> Option<usize> {
        self.dict.as_ref()?.get(key).map(|p| p as *const Prop as usize)
    }

    pub fn probe(&self) -> (usize, usize, usize, usize, usize) {
        let base = self as *const PropMap as usize;
        (
            std::ptr::addr_of!(self.shape) as usize - base,
            std::ptr::addr_of!(self.vals) as usize - base,
            std::ptr::addr_of!(self.elems) as usize - base,
            std::ptr::addr_of!(self.dict) as usize - base,
            std::ptr::addr_of!(self.gen) as usize - base,
        )
    }

    pub fn shape_word(&self) -> usize {
        self.shape.map_or(0, |s| s.addr())
    }

    pub fn enum_string_keys(&self, data_only: bool) -> Option<Rc<[JsStr]>> {
        if self.dict.is_some() || self.sparse || !self.elems.is_empty() {
            return None;
        }
        let Some(shape) = self.shape else { return Some(Rc::from([])) };
        for (k, p) in shape.keys().iter().zip(self.vals.iter()) {
            if let PropKey::Str(_) = k {
                if p.flags & ENUMERABLE == 0 || (data_only && p.is_accessor()) {
                    return None;
                }
            }
        }
        Some(shape.string_keys())
    }

    pub fn shape_key_values(&self) -> Option<Rc<[Value]>> {
        if self.dict.is_some() {
            return None;
        }
        self.shape.as_ref()?.key_values()
    }

    pub fn has_enum_string_keys(&self) -> bool {
        if self.dict.is_some() || self.sparse || !self.elems.is_empty() {
            return true;
        }
        let Some(shape) = self.shape else { return false };
        shape.keys().iter().zip(self.vals.iter()).any(|(k, p)| !k.is_symbol() && p.flags & ENUMERABLE != 0)
    }

    pub fn string_vals(&self) -> impl Iterator<Item = &Prop> + '_ {
        let keys: &[PropKey] = self.shape.map_or(&[], |s| s.keys());
        keys.iter().zip(self.vals.iter()).filter(|(k, _)| matches!(k, PropKey::Str(_))).map(|(_, p)| p)
    }

    pub fn shape_linear(&self) -> bool {
        self.shape.is_some_and(|s| s.keys().iter().all(|k| matches!(k, PropKey::Str(_))))
    }

    pub fn str_key_at(&self, i: usize, k: &JsStr) -> bool {
        self.shape.is_some_and(|s| matches!(s.keys().get(i), Some(PropKey::Str(x)) if x.ptr_eq(k)))
    }

    pub fn has_dict(&self) -> bool {
        self.dict.is_some()
    }

    pub fn val_at(&self, i: usize) -> Option<&Prop> {
        self.vals.get(i)
    }

    pub fn val_at_mut(&mut self, i: usize) -> Option<&mut Prop> {
        if self.watch != 0 {
            crate::watch::on_props(self, crate::watch::Ev::SlotAt(i));
        }
        if self.wbits != 0 {
            touch_watch(self.wbits);
        }
        self.vals.get_mut(i)
    }

    pub fn find_named(&self, key: &PropKey) -> Option<usize> {
        if self.dict.is_some() {
            return None;
        }
        self.shape?.find(key)
    }

    pub unsafe fn push_with_shape(&mut self, to: usize, prop: Prop) {
        if self.wbits != 0 {
            touch_watch(self.wbits);
        }
        self.shape = Some(&*((to + RC_HDR) as *const Shape));
        if prop.flags & WRITABLE == 0 {
            self.has_ro = true;
        }
        self.vals.push(prop);
        if self.watch != 0 {
            self.fire_last_add();
        }
    }

    fn fire_last_add(&self) {
        let n = self.vals.len();
        if let Some(k) = n.checked_sub(1).and_then(|i| self.shaped_key_at(i)) {
            crate::watch::on_props(self, crate::watch::Ev::Add(k));
        } else {
            crate::watch::on_props(self, crate::watch::Ev::Layout);
        }
    }

    pub fn reshape_unique(&mut self) -> &'static Shape {
        let fresh = match &self.shape {
            Some(s) => s.unique(),
            None => Shape::root().unique(),
        };
        self.shape = Some(fresh.clone());
        fresh
    }

    pub fn shape_after_add(&self) -> usize {
        self.shape_addr()
    }

    pub fn len(&self) -> usize {
        self.elems.present_count() + self.named_len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn named_len(&self) -> usize {
        match &self.dict {
            Some(d) => d.len(),
            None => self.vals.len(),
        }
    }

    pub fn elems(&self) -> &Elems {
        &self.elems
    }

    pub fn elems_mut(&mut self) -> &mut Elems {
        &mut self.elems
    }

    pub fn is_sparse(&self) -> bool {
        self.sparse
    }

    pub fn sparse_ptr(&self) -> *const bool {
        std::ptr::addr_of!(self.sparse)
    }

    pub fn has_ro_ptr(&self) -> *const bool {
        std::ptr::addr_of!(self.has_ro)
    }

    pub fn has_ro(&self) -> bool {
        self.has_ro
    }

    pub fn get(&self, key: &PropKey) -> Option<PropRef<'_>> {
        if let PropKey::Index(i) = key {
            if !self.sparse {
                return self.elems.get(*i as usize).map(PropRef::Elem);
            }
        }
        self.stored(key).map(PropRef::Stored)
    }

    fn stored(&self, key: &PropKey) -> Option<&Prop> {
        if let Some(d) = &self.dict {
            return d.get(key);
        }
        let i = self.shape?.find(key)?;
        self.vals.get(i)
    }

    pub fn get_mut(&mut self, key: &PropKey) -> Option<&mut Prop> {
        if self.watch != 0 {
            crate::watch::on_props(self, crate::watch::Ev::Slot(key));
        }
        if self.wbits != 0 {
            touch_watch(self.wbits);
        }
        if matches!(key, PropKey::Index(_)) {
            self.spill();
        }
        if let Some(d) = &mut self.dict {
            return d.get_mut(key);
        }
        let i = self.shape?.find(key)?;
        self.vals.get_mut(i)
    }

    pub fn set_data(&mut self, key: &PropKey, v: Value) -> bool {
        if let PropKey::Index(i) = key {
            if !self.sparse {
                if self.elems.present(*i as usize) {
                    self.elems.set(*i as usize, v);
                    return true;
                }
                return false;
            }
        }
        match self.get_mut(key) {
            Some(p) if p.flags & WRITABLE != 0 && p.val().is_some() => {
                *p.val_mut().unwrap() = v;
                true
            }
            _ => false,
        }
    }

    pub fn contains_key(&self, key: &PropKey) -> bool {
        self.get(key).is_some()
    }

    pub fn get_index_of(&self, key: &PropKey) -> Option<usize> {
        if let Some(d) = &self.dict {
            return d.get_index_of(key);
        }
        self.shape?.find(key)
    }

    pub fn get_index(&self, i: usize) -> Option<(&PropKey, &Prop)> {
        if let Some(d) = &self.dict {
            return d.get_index(i);
        }
        Some((self.shape?.keys().get(i)?, self.vals.get(i)?))
    }

    pub fn insert(&mut self, key: PropKey, prop: Prop) -> Option<Prop> {
        if let PropKey::Index(i) = &key {
            if !self.sparse {
                return self.insert_index(*i as usize, key, prop);
            }
        }
        self.insert_stored(key, prop)
    }

    fn insert_index(&mut self, i: usize, key: PropKey, prop: Prop) -> Option<Prop> {
        let dense_ok = prop.flags == ALL && prop.val().is_some() && i < self.elems.len() + DENSE_GAP;
        if !dense_ok {
            self.spill();
            return self.insert_stored(key, prop);
        }
        let Slot::Data(v) = prop.into_slot() else { unreachable!() };
        if i < self.elems.len() {
            let old = self.elems.replace(i, v);
            return if old.is_empty() { None } else { Some(Prop::data(old, ALL)) };
        }
        self.elems.resize_holes(i);
        self.elems.push(v);
        None
    }

    pub fn init_shaped(&mut self, shape: &'static Shape, props: impl IntoIterator<Item = Prop>) {
        if self.shape.is_some() || self.dict.is_some() || self.vals.len() != 0 {
            for (i, p) in props.into_iter().enumerate() {
                self.insert_stored(shape.keys()[i].clone(), p);
            }
            return;
        }
        for p in props {
            if p.flags & WRITABLE == 0 {
                self.has_ro = true;
            }
            self.vals.push(p);
        }
        self.shape = Some(shape);
    }

    pub fn adopt_shape(&mut self, shape: &'static Shape, vals: impl Iterator<Item = Prop>) -> bool {
        if self.shape.is_some() || self.dict.is_some() || self.vals.len() != 0 || self.watch != 0 || self.wbits != 0 || shape.len() == 0 {
            return false;
        }
        self.vals.reserve_exact(shape.len());
        for p in vals {
            self.vals.push(p);
        }
        self.shape = Some(shape);
        true
    }

    fn insert_stored(&mut self, key: PropKey, prop: Prop) -> Option<Prop> {
        if self.wbits != 0 {
            touch_watch(self.wbits);
        }
        if self.watch != 0 {
            let was_dict = self.dict.is_some();
            let k = key.clone();
            let old = self.insert_stored_raw(key, prop);
            let ev = match (&old, was_dict == self.dict.is_some()) {
                (Some(_), _) => crate::watch::Ev::Slot(&k),
                (None, true) => crate::watch::Ev::Add(&k),
                (None, false) => crate::watch::Ev::Layout,
            };
            crate::watch::on_props(self, ev);
            return old;
        }
        self.insert_stored_raw(key, prop)
    }

    fn insert_stored_raw(&mut self, key: PropKey, prop: Prop) -> Option<Prop> {
        if prop.flags & WRITABLE == 0 {
            self.has_ro = true;
        }
        if let Some(d) = &mut self.dict {
            self.gen = next_gen();
            return d.insert(key, prop);
        }
        let shape = match self.shape {
            Some(s) => s,
            None => Shape::root(),
        };
        if let Some(i) = shape.find(&key) {
            return Some(std::mem::replace(&mut self.vals[i], prop));
        }
        match shape.add(&key) {
            Some(next) => {
                self.shape = Some(next);
                self.vals.push(prop);
                None
            }
            None => {
                self.shape = Some(shape);
                self.to_dict();
                self.dict.as_mut().and_then(|d| d.insert(key, prop))
            }
        }
    }

    pub fn spill(&mut self) {
        if self.sparse {
            return;
        }
        self.sparse = true;
        for (i, v) in self.elems.take_values().into_iter().enumerate() {
            if !v.is_empty() {
                self.insert_stored(PropKey::Index(i as u32), Prop::data(v, ALL));
            }
        }
    }

    pub fn shift_remove(&mut self, key: &PropKey) -> Option<Prop> {
        if self.wbits != 0 {
            touch_watch(self.wbits);
        }
        let r = self.shift_remove_raw(key);
        if self.watch != 0 && r.is_some() {
            crate::watch::on_props(self, crate::watch::Ev::Layout);
        }
        r
    }

    fn shift_remove_raw(&mut self, key: &PropKey) -> Option<Prop> {
        if let PropKey::Index(i) = key {
            if !self.sparse {
                let i = *i as usize;
                if i >= self.elems.len() {
                    return None;
                }
                let old = self.elems.replace(i, Value::Empty);
                if i + 1 == self.elems.len() {
                    while self.elems.len() > 0 && !self.elems.last_present() {
                        self.elems.pop();
                    }
                }
                return if old.is_empty() { None } else { Some(Prop::data(old, ALL)) };
            }
        }
        if self.dict.is_none() {
            let shape = self.shape?;
            let i = shape.find(key)?;
            if i + 1 == shape.len() {
                if let Some(parent) = shape.parent() {
                    self.shape = if parent.len() == 0 { None } else { Some(parent) };
                    return self.vals.pop();
                }
            }
            self.to_dict();
            if self.flat == 0 {
                self.flat = 1;
            }
        }
        self.gen = next_gen();
        self.dict.as_mut()?.remove(key)
    }

    pub fn try_flatten(&mut self) -> bool {
        if self.flat != 1 || self.pin || self.watch != 0 || self.wbits != 0 {
            return false;
        }
        self.flat = 2;
        let Some(d) = self.dict.as_ref() else { return false };
        if d.len() > FLATTEN_MAX || d.len() == 0 {
            return false;
        }
        let Some(shape) = Shape::from_keys(d.keys()) else { return false };
        let d = self.dict.take().unwrap();
        self.vals.reserve_exact(shape.len());
        for (_, p) in d.into_entries() {
            self.vals.push(p);
        }
        self.shape = Some(shape);
        self.gen = next_gen();
        true
    }

    pub fn watch_unique(&mut self, bit: u8) {
        if let Some(s) = self.shape {
            self.shape = Some(s.unique());
        }
        self.wbits |= bit;
    }

    pub fn force_dict(&mut self) {
        self.pin = true;
        if self.dict.is_none() {
            self.to_dict();
            if self.watch != 0 {
                crate::watch::on_props(self, crate::watch::Ev::Layout);
            }
        }
    }

    fn to_dict(&mut self) {
        let mut d = Dict::with_capacity(self.vals.len() + 1);
        if let Some(shape) = self.shape.take() {
            for (k, v) in shape.keys().iter().zip(std::mem::take(&mut self.vals).into_vec()) {
                d.insert(k.clone(), v);
            }
        }
        self.dict = Some(Box::new(d));
        self.gen = next_gen();
    }

    pub fn index_keys(&self) -> Vec<u32> {
        let mut out: Vec<u32> = self.elems.present_indices();
        out.extend(self.named_iter().filter_map(|(k, _)| if let PropKey::Index(i) = k { Some(*i) } else { None }));
        out
    }

    pub fn named_iter(&self) -> Box<dyn Iterator<Item = (&PropKey, &Prop)> + '_> {
        match (&self.dict, &self.shape) {
            (Some(d), _) => Box::new(d.iter()),
            (None, Some(s)) => Box::new(s.keys().iter().zip(self.vals.iter())),
            (None, None) => Box::new(std::iter::empty()),
        }
    }

    pub fn shaped(&self) -> Option<&'static Shape> {
        match (&self.dict, self.shape) {
            (None, Some(s)) => Some(s),
            _ => None,
        }
    }

    pub fn shaped_prop_at(&self, i: usize) -> Option<&Prop> {
        self.vals.get(i)
    }

    pub fn shaped_key_at(&self, i: usize) -> Option<&PropKey> {
        match (&self.dict, &self.shape) {
            (None, Some(s)) => s.keys().get(i),
            _ => None,
        }
    }

    pub fn named_keys(&self) -> Box<dyn Iterator<Item = &PropKey> + '_> {
        match (&self.dict, &self.shape) {
            (Some(d), _) => Box::new(d.keys()),
            (None, Some(s)) => Box::new(s.keys().iter()),
            (None, None) => Box::new(std::iter::empty()),
        }
    }

    pub fn values_mut(&mut self) -> Box<dyn Iterator<Item = &mut Prop> + '_> {
        if self.watch != 0 {
            crate::watch::on_props(self, crate::watch::Ev::All);
        }
        if self.wbits != 0 {
            touch_watch(self.wbits);
        }
        self.spill();
        self.has_ro = true;
        match &mut self.dict {
            Some(d) => Box::new(d.values_mut()),
            None => Box::new(self.vals.iter_mut()),
        }
    }

    pub fn for_each_obj(&self, f: &mut dyn FnMut(&Obj)) {
        self.elems.for_each_obj(f);
        self.for_each_obj_props(f);
    }

    pub fn for_each_obj_minor(&self, f: &mut dyn FnMut(&Obj)) {
        let lo = self.elems.lo();
        self.elems.for_each_obj_from(lo, f);
        self.elems.clear_lo();
        self.for_each_obj_props(f);
    }

    pub fn for_each_obj_props_pub(&self, f: &mut dyn FnMut(&Obj)) {
        self.for_each_obj_props(f)
    }

    fn for_each_obj_props(&self, f: &mut dyn FnMut(&Obj)) {
        let mut each = |p: &Prop| match p.slot() {
            SlotRef::Data(v) => {
                if let Some(o) = v.as_object() {
                    f(o)
                }
            }
            SlotRef::Accessor(a) => a.get.iter().chain(a.set.iter()).for_each(&mut *f),
        };
        match &self.dict {
            Some(d) => d.values().for_each(&mut each),
            None => self.vals.iter().for_each(&mut each),
        }
    }
}

impl IntoIterator for PropMap {
    type Item = (PropKey, Prop);
    type IntoIter = std::vec::IntoIter<(PropKey, Prop)>;

    fn into_iter(mut self) -> Self::IntoIter {
        let mut items: Vec<(PropKey, Prop)> = self
            .elems
            .take_values()
            .into_iter()
            .enumerate()
            .filter(|(_, v)| !v.is_empty())
            .map(|(i, v)| (PropKey::Index(i as u32), Prop::data(v, ALL)))
            .collect();
        match (self.dict, self.shape) {
            (Some(d), _) => items.extend((*d).into_entries()),
            (None, Some(s)) => items.extend(s.keys().iter().cloned().zip(self.vals)),
            (None, None) => {}
        }
        items.into_iter()
    }
}
