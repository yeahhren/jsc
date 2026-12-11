use crate::property::PropKey;
use crate::string::JsStr;
use rustc_hash::FxHashMap;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

const LINEAR_LIMIT: usize = 8;
const MAX_CHILDREN: u32 = 256;
const MAX_ROOT_CHILDREN: u32 = 16384;
const LIT_CACHE: usize = 512;

pub const MAX_SHAPED: usize = 128;

struct Table {
    ptr: *mut PropKey,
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
        let cap = v.capacity() as u32;
        std::mem::forget(v);
        Box::leak(Box::new(Table { ptr, cap, len: Cell::new(0), index: RefCell::new(FxHashMap::default()), words: Default::default() }))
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

    fn push(&self, k: PropKey) {
        let n = self.len.get();
        assert!(n < self.cap);
        unsafe { self.ptr.add(n as usize).write(k) };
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

pub struct Shape {
    table: &'static Table,
    len: u32,
    kids: Cell<u32>,
    last: PropKey,
    parent: Option<&'static Shape>,
    kid: Cell<Option<&'static Shape>>,
    more: OnceCell<RefCell<FxHashMap<PropKey, &'static Shape>>>,
    strs: OnceCell<Rc<[JsStr]>>,
    kv: OnceCell<Rc<[crate::value::Value]>>,
    asked: Cell<bool>,
}

pub type ShapeRef = &'static Shape;

fn leak(s: Shape) -> &'static Shape {
    Box::leak(Box::new(s))
}

thread_local! {
    static ROOT: &'static Shape = leak(Shape {
        table: Table::new(8),
        len: 0,
        kids: Cell::new(0),
        last: PropKey::Index(u32::MAX),
        parent: None,
        kid: Cell::new(None),
        more: OnceCell::new(),
        strs: OnceCell::new(),
        kv: OnceCell::new(),
        asked: Cell::new(false),
    });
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

    pub fn unique(&self) -> &'static Shape {
        let n = self.len as usize;
        let table = Table::new(n.max(1).next_power_of_two().max(8));
        for k in self.keys() {
            table.push(k.clone());
        }
        leak(Shape {
            table,
            len: self.len,
            kids: Cell::new(0),
            last: self.last.clone(),
            parent: None,
            kid: Cell::new(None),
            more: OnceCell::new(),
            strs: OnceCell::new(),
            kv: OnceCell::new(),
            asked: Cell::new(false),
        })
    }

    pub fn cacheable(&self) -> bool {
        true
    }

    #[inline(always)]
    pub fn keys(&self) -> &'static [PropKey] {
        self.table.keys(self.len as usize)
    }

    pub fn parent(&self) -> Option<&'static Shape> {
        self.parent
    }

    pub fn string_keys(&self) -> Rc<[JsStr]> {
        self.strs
            .get_or_init(|| {
                self.keys()
                    .iter()
                    .filter_map(|k| match k {
                        PropKey::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .clone()
    }

    pub fn key_values(&self) -> Option<Rc<[crate::value::Value]>> {
        if let Some(v) = self.kv.get() {
            return Some(v.clone());
        }
        if !self.asked.replace(true) {
            return None;
        }
        Some(self.kv.get_or_init(|| self.string_keys().iter().map(|k| crate::value::Value::Str(k.clone())).collect()).clone())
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
    pub fn next(&self, key: &PropKey) -> Option<&'static Shape> {
        let k = self.kid.get()?;
        if k.last == *key {
            return Some(k);
        }
        let m = self.more.get()?;
        let r = m.borrow().get(key).copied();
        r
    }

    #[inline]
    pub fn add(&'static self, key: &PropKey) -> Option<&'static Shape> {
        if let Some(s) = self.next(key) {
            return Some(s);
        }
        self.add_slow(key, false)
    }

    pub fn add_always(&'static self, key: &PropKey) -> &'static Shape {
        match self.next(key) {
            Some(s) => s,
            None => self.add_slow(key, true).unwrap(),
        }
    }

    #[cold]
    fn add_slow(&'static self, key: &PropKey, force: bool) -> Option<&'static Shape> {
        let n = self.len as usize;
        let cap = if n == 0 { MAX_ROOT_CHILDREN } else { MAX_CHILDREN };
        if !force && (n >= MAX_SHAPED || self.kids.get() >= cap) {
            return None;
        }
        let table = if self.table.len.get() as usize == n && n < self.table.cap as usize {
            self.table
        } else {
            let t = Table::new((n + 1).next_power_of_two().max(8));
            for k in self.keys() {
                t.push(k.clone());
            }
            t
        };
        let key = match key {
            PropKey::Str(x) if !x.is_atom() => PropKey::Str(x.clone().atomize()),
            _ => key.clone(),
        };
        table.push(key.clone());
        let child = leak(Shape {
            table,
            len: n as u32 + 1,
            kids: Cell::new(0),
            last: key.clone(),
            parent: Some(self),
            kid: Cell::new(None),
            more: OnceCell::new(),
            strs: OnceCell::new(),
            kv: OnceCell::new(),
            asked: Cell::new(false),
        });
        if self.kid.get().is_none() {
            self.kid.set(Some(child));
        } else {
            self.more.get_or_init(|| RefCell::new(FxHashMap::default())).borrow_mut().insert(key, child);
        }
        self.kids.set(self.kids.get() + 1);
        Some(child)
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
            if s.len() == n && s.keys().iter().zip(keys.clone()).all(|(a, b)| a == b) {
                return Some(s);
            }
        }
        let s = Shape::from_keys(keys)?;
        LITS.with(|c| c.borrow_mut()[slot] = Some(s));
        Some(s)
    }
}
