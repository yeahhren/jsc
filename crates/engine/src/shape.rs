// Ported from WebKit JavaScriptCore runtime/Structure.cpp (BSD-2-Clause, Apple Inc.)
use crate::property::{PropKey, ACCESSOR, ALL, CONFIGURABLE, ENUMERABLE, WRITABLE};
use rustc_hash::FxHashMap;
use std::cell::{Cell, OnceCell, RefCell};

const LINEAR_LIMIT: usize = 8;
const MAX_CHILDREN: u32 = 256;
const MAX_ROOT_CHILDREN: u32 = 16384;
const LIT_CACHE: usize = 512;

pub const MAX_SHAPED: usize = 128;

pub const T_ADD: u8 = 1;
pub const T_ATTR: u8 = 2;
pub const T_SEAL: u8 = 3;
pub const T_FREEZE: u8 = 4;
pub const T_UNIQUE: u8 = 5;

struct Table {
    ptr: *mut PropKey,
    attrs: *mut u8,
    cap: u32,
    len: Cell<u32>,
    index: RefCell<FxHashMap<PropKey, u32>>,
    words: std::cell::UnsafeCell<Words>,
}

#[derive(Default)]
struct Words {
    have: u32,
    shift: u32,
    slots: Vec<(u64, u32)>,
}

#[inline(always)]
fn word_slot(w: u64, shift: u32) -> usize {
    ((w >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> shift) as usize
}

impl Words {
    fn grow(&mut self, keys: &[PropKey]) {
        let need = (keys.len() * 2).next_power_of_two().max(16);
        if self.slots.len() < need {
            self.slots = vec![(0, 0); need];
            self.shift = 64 - need.trailing_zeros();
            self.have = 0;
        }
        let mask = self.slots.len() - 1;
        for (i, k) in keys.iter().enumerate().skip(self.have as usize) {
            if let PropKey::Str(s) = k {
                if s.is_atom() {
                    let w = s.word();
                    let mut h = word_slot(w, self.shift);
                    while self.slots[h].0 != 0 {
                        h = (h + 1) & mask;
                    }
                    self.slots[h] = (w, i as u32);
                }
            }
        }
        self.have = keys.len() as u32;
    }

    #[inline(always)]
    fn get(&self, w: u64) -> Option<u32> {
        let mask = self.slots.len().wrapping_sub(1);
        let mut h = word_slot(w, self.shift);
        loop {
            let (k, i) = *self.slots.get(h)?;
            if k == w {
                return Some(i);
            }
            if k == 0 {
                return None;
            }
            h = (h + 1) & mask;
        }
    }
}

impl Table {
    fn new(cap: usize) -> &'static Table {
        let mut v: Vec<PropKey> = Vec::with_capacity(cap);
        let ptr = v.as_mut_ptr();
        let cap = v.capacity();
        std::mem::forget(v);
        let mut a: Vec<u8> = vec![0; cap];
        let attrs = a.as_mut_ptr();
        std::mem::forget(a);
        Box::leak(Box::new(Table { ptr, attrs, cap: cap as u32, len: Cell::new(0), index: RefCell::new(FxHashMap::default()), words: Default::default() }))
    }

    fn copy_of(keys: &[PropKey], attrs: &[u8], extra: usize) -> &'static Table {
        let t = Table::new((keys.len() + extra).next_power_of_two().max(8));
        for (k, a) in keys.iter().zip(attrs) {
            t.push(k.clone(), *a);
        }
        t
    }

    #[inline]
    fn find_atom(&self, w: u64, n: usize) -> Option<usize> {
        let words = unsafe { &mut *self.words.get() };
        let len = self.len.get();
        if words.have < len {
            words.grow(self.keys(len as usize));
        }
        words.get(w).map(|i| i as usize).filter(|&i| i < n)
    }

    #[inline(always)]
    fn keys(&self, n: usize) -> &'static [PropKey] {
        unsafe { std::slice::from_raw_parts(self.ptr, n) }
    }

    #[inline(always)]
    fn attrs(&self, n: usize) -> &'static [u8] {
        unsafe { std::slice::from_raw_parts(self.attrs, n) }
    }

    fn push(&self, k: PropKey, a: u8) {
        k.make_perm();
        let n = self.len.get();
        assert!(n < self.cap);
        unsafe {
            self.ptr.add(n as usize).write(k);
            self.attrs.add(n as usize).write(a);
        }
        self.len.set(n + 1);
    }

    fn find(&self, key: &PropKey, n: usize) -> Option<usize> {
        let mut ix = self.index.borrow_mut();
        let have = ix.len();
        let len = self.len.get() as usize;
        if have < len {
            ix.reserve(len - have);
            for (i, k) in self.keys(len).iter().enumerate().skip(have) {
                ix.insert(k.clone(), i as u32);
            }
        }
        ix.get(key).map(|&i| i as usize).filter(|&i| i < n)
    }
}

type TKey = (PropKey, u8, u8);

pub struct Shape {
    table: &'static Table,
    len: u32,
    kids: Cell<u32>,
    last: PropKey,
    tkey: PropKey,
    tattr: u8,
    kind: u8,
    ro: bool,
    acc: bool,
    hidden: bool,
    parent: Option<&'static Shape>,
    kid: Cell<Option<&'static Shape>>,
    more: OnceCell<RefCell<FxHashMap<TKey, &'static Shape>>>,
    enumc: Cell<usize>,
    enum_str: Cell<u8>,
}

pub type ShapeRef = &'static Shape;

fn leak(s: Shape) -> &'static Shape {
    Box::leak(Box::new(s))
}

fn summary(attrs: &[u8], keys: &[PropKey]) -> (bool, bool, bool) {
    let ro = attrs.iter().any(|a| a & WRITABLE == 0 || a & ACCESSOR != 0);
    let acc = attrs.iter().any(|a| a & ACCESSOR != 0);
    let hidden = attrs.iter().zip(keys).any(|(a, k)| a & ENUMERABLE == 0 && !k.is_symbol());
    (ro, acc, hidden)
}

fn make(table: &'static Table, len: usize, kind: u8, parent: Option<&'static Shape>, tkey: PropKey, tattr: u8) -> &'static Shape {
    let keys = table.keys(len);
    let attrs = table.attrs(len);
    let (ro, acc, hidden) = summary(attrs, keys);
    leak(Shape {
        table,
        len: len as u32,
        kids: Cell::new(0),
        last: keys.last().cloned().unwrap_or(PropKey::Index(u32::MAX)),
        tkey,
        tattr,
        kind,
        ro,
        acc,
        hidden,
        parent,
        kid: Cell::new(None),
        more: OnceCell::new(),
        enumc: Cell::new(0),
        enum_str: Cell::new(0),
    })
}

thread_local! {
    static ROOT: &'static Shape = make(Table::new(8), 0, T_ADD, None, PropKey::Index(u32::MAX), 0);
    static LITS: RefCell<Vec<Option<&'static Shape>>> = RefCell::new(vec![None; LIT_CACHE]);
}

#[inline]
fn key_word(k: &PropKey) -> u64 {
    match k {
        PropKey::Str(s) => s.word(),
        PropKey::Index(i) => (*i as u64) << 1 | 1,
        PropKey::Sym(s) => s.word() ^ 2,
    }
}

fn sentinel() -> PropKey {
    PropKey::Index(u32::MAX)
}

impl Shape {
    #[inline]
    pub fn root() -> &'static Shape {
        ROOT.with(|r| *r)
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.len as usize
    }

    #[inline(always)]
    pub fn addr(&self) -> usize {
        self as *const Shape as usize
    }

    #[inline(always)]
    pub fn has_ro(&self) -> bool {
        self.ro
    }

    #[inline(always)]
    pub fn has_accessor(&self) -> bool {
        self.acc
    }

    #[inline(always)]
    pub fn all_enumerable(&self) -> bool {
        !self.hidden
    }

    pub fn transition_kind(&self) -> u8 {
        self.kind
    }

    pub fn enumerator(&'static self) -> Option<&'static crate::enumerator::Enumerator> {
        match self.enumc.get() {
            0 => {
                let e = crate::enumerator::Enumerator::build(self).map(|e| &*Box::leak(Box::new(e)));
                self.enumc.set(e.map_or(1, |e| e as *const crate::enumerator::Enumerator as usize));
                e
            }
            1 => None,
            p => Some(unsafe { &*(p as *const crate::enumerator::Enumerator) }),
        }
    }

    pub fn has_enum_string_keys(&'static self) -> bool {
        match self.enum_str.get() {
            1 => false,
            2 => true,
            _ => {
                let r = match self.enumerator() {
                    Some(e) => !e.is_empty(),
                    None => self.keys().iter().zip(self.attrs()).any(|(k, a)| !k.is_symbol() && a & crate::property::ENUMERABLE != 0),
                };
                self.enum_str.set(if r { 2 } else { 1 });
                r
            }
        }
    }

    pub fn unique(&self) -> &'static Shape {
        let table = Table::copy_of(self.keys(), self.attrs(), 0);
        make(table, self.len(), T_UNIQUE, None, sentinel(), 0)
    }

    pub fn cacheable(&self) -> bool {
        true
    }

    #[inline(always)]
    pub fn keys(&self) -> &'static [PropKey] {
        self.table.keys(self.len as usize)
    }

    #[inline(always)]
    pub fn attrs(&self) -> &'static [u8] {
        self.table.attrs(self.len as usize)
    }

    #[inline(always)]
    pub fn attr(&self, i: usize) -> u8 {
        self.attrs()[i]
    }

    #[inline(always)]
    pub fn flags(&self, i: usize) -> u8 {
        self.attrs()[i] & ALL
    }

    #[inline(always)]
    pub fn is_data_writable(&self, i: usize) -> bool {
        self.attrs().get(i).is_some_and(|a| a & (WRITABLE | ACCESSOR) == WRITABLE)
    }

    pub fn parent(&self) -> Option<&'static Shape> {
        self.parent
    }

    #[inline]
    pub fn find(&self, key: &PropKey) -> Option<usize> {
        let n = self.len as usize;
        if n <= LINEAR_LIMIT {
            if let PropKey::Str(s) = key {
                if s.is_atom() {
                    return self.keys().iter().position(|k| matches!(k, PropKey::Str(x) if x.same(s)));
                }
            }
            return self.keys().iter().position(|k| k == key);
        }
        if let PropKey::Str(s) = key {
            if s.is_atom() {
                return self.table.find_atom(s.word(), n);
            }
        }
        if self.last == *key {
            return Some(n - 1);
        }
        self.table.find(key, n)
    }

    #[inline]
    fn lookup(&self, key: &PropKey, attr: u8, kind: u8) -> Option<&'static Shape> {
        let k = self.kid.get()?;
        if k.kind == kind && k.tattr == attr && k.tkey == *key {
            return Some(k);
        }
        let m = self.more.get()?;
        let r = m.borrow().get(&(key.clone(), attr, kind)).copied();
        r
    }

    fn remember(&'static self, key: PropKey, attr: u8, kind: u8, child: &'static Shape) {
        if self.kid.get().is_none() {
            self.kid.set(Some(child));
        } else {
            self.more.get_or_init(|| RefCell::new(FxHashMap::default())).borrow_mut().insert((key, attr, kind), child);
        }
        self.kids.set(self.kids.get() + 1);
    }

    #[inline]
    pub fn next(&self, key: &PropKey) -> Option<&'static Shape> {
        self.lookup(key, ALL, T_ADD)
    }

    #[inline]
    pub fn add(&'static self, key: &PropKey) -> Option<&'static Shape> {
        self.add_attr(key, ALL)
    }

    #[inline]
    #[inline]
    pub fn cached_add(&'static self, key: &PropKey, attr: u8) -> Option<&'static Shape> {
        self.lookup(key, attr, T_ADD)
    }

    pub fn add_attr(&'static self, key: &PropKey, attr: u8) -> Option<&'static Shape> {
        if let Some(s) = self.lookup(key, attr, T_ADD) {
            return Some(s);
        }
        self.add_slow(key, attr, false)
    }

    pub fn add_always(&'static self, key: &PropKey) -> &'static Shape {
        self.add_always_attr(key, ALL)
    }

    pub fn add_always_attr(&'static self, key: &PropKey, attr: u8) -> &'static Shape {
        match self.lookup(key, attr, T_ADD) {
            Some(s) => s,
            None => self.add_slow(key, attr, true).unwrap(),
        }
    }

    #[cold]
    fn add_slow(&'static self, key: &PropKey, attr: u8, force: bool) -> Option<&'static Shape> {
        let n = self.len as usize;
        let cap = if n == 0 { MAX_ROOT_CHILDREN } else { MAX_CHILDREN };
        if !force && (n >= MAX_SHAPED || self.kids.get() >= cap) {
            return None;
        }
        let key = match key {
            PropKey::Str(x) if !x.is_atom() => PropKey::Str(x.clone().atomize()),
            _ => key.clone(),
        };
        let table = if self.table.len.get() as usize == n && n < self.table.cap as usize {
            self.table
        } else {
            Table::copy_of(self.keys(), self.attrs(), 1)
        };
        table.push(key.clone(), attr);
        let child = make(table, n + 1, T_ADD, Some(self), key.clone(), attr);
        self.remember(key, attr, T_ADD, child);
        Some(child)
    }

    pub fn reattr(&'static self, i: usize, attr: u8) -> &'static Shape {
        if self.attr(i) == attr {
            return self;
        }
        let key = self.keys()[i].clone();
        if self.kind != T_UNIQUE {
            if let Some(s) = self.lookup(&key, attr, T_ATTR) {
                return s;
            }
        }
        let table = Table::copy_of(self.keys(), self.attrs(), 0);
        unsafe { table.attrs.add(i).write(attr) };
        let child = make(table, self.len(), if self.kind == T_UNIQUE { T_UNIQUE } else { T_ATTR }, None, key.clone(), attr);
        if self.kind != T_UNIQUE {
            self.remember(key, attr, T_ATTR, child);
        }
        child
    }

    pub fn integrity(&'static self, freeze: bool) -> &'static Shape {
        let kind = if freeze { T_FREEZE } else { T_SEAL };
        let fix = |a: u8| -> u8 {
            let mut a = a & !CONFIGURABLE;
            if freeze && a & ACCESSOR == 0 {
                a &= !WRITABLE;
            }
            a
        };
        if self.attrs().iter().all(|a| fix(*a) == *a) {
            return self;
        }
        if self.kind != T_UNIQUE {
            if let Some(s) = self.lookup(&sentinel(), 0, kind) {
                return s;
            }
        }
        let attrs: Vec<u8> = self.attrs().iter().map(|a| fix(*a)).collect();
        let table = Table::copy_of(self.keys(), &attrs, 0);
        let child = make(table, self.len(), if self.kind == T_UNIQUE { T_UNIQUE } else { kind }, None, sentinel(), 0);
        if self.kind != T_UNIQUE {
            self.remember(sentinel(), 0, kind, child);
        }
        child
    }

    pub fn from_keys<'a>(keys: impl IntoIterator<Item = &'a PropKey>) -> Option<&'static Shape> {
        let mut s = Shape::root();
        for k in keys {
            if s.find(k).is_some() {
                return None;
            }
            s = s.add(k)?;
        }
        Some(s)
    }

    pub fn from_entries<'a>(ents: impl IntoIterator<Item = (&'a PropKey, u8)>) -> Option<&'static Shape> {
        let mut s = Shape::root();
        for (k, a) in ents {
            if s.find(k).is_some() {
                return None;
            }
            s = s.add_attr(k, a)?;
        }
        Some(s)
    }

    pub fn literal<'a>(keys: impl Iterator<Item = &'a PropKey> + Clone) -> Option<&'static Shape> {
        let mut h: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut n = 0usize;
        for k in keys.clone() {
            h = (h.rotate_left(5) ^ key_word(k)).wrapping_mul(0x5851_f42d_4c95_7f2d);
            n += 1;
        }
        let slot = (h >> 40) as usize & (LIT_CACHE - 1);
        let hit = LITS.with(|c| c.borrow()[slot]);
        if let Some(s) = hit {
            if s.len() == n && !s.ro && !s.hidden && s.keys().iter().zip(keys.clone()).all(|(a, b)| a == b) {
                return Some(s);
            }
        }
        let s = Shape::from_keys(keys)?;
        LITS.with(|c| c.borrow_mut()[slot] = Some(s));
        Some(s)
    }
}
