use crate::property::PropKey;
use crate::string::JsStr;
use rustc_hash::FxHashMap;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

const LINEAR_LIMIT: usize = 8;
const MAX_CHILDREN: usize = 256;
const MAX_ROOT_CHILDREN: usize = 16384;

pub const MAX_SHAPED: usize = 128;

pub struct Shape {
    cacheable: bool,
    keys: Vec<PropKey>,
    table: OnceCell<FxHashMap<PropKey, u32>>,
    next: RefCell<FxHashMap<PropKey, Rc<Shape>>>,
    strs: OnceCell<Rc<[JsStr]>>,
    kv: OnceCell<Rc<[crate::value::Value]>>,
    asked: Cell<bool>,
}

thread_local! {
    static ROOT: Rc<Shape> = Rc::new(Shape { cacheable: true, keys: Vec::new(), table: OnceCell::new(), next: RefCell::new(FxHashMap::default()), strs: OnceCell::new(), kv: OnceCell::new(), asked: Cell::new(false) });
}

impl Shape {
    pub fn root() -> Rc<Shape> {
        ROOT.with(|r| r.clone())
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn unique(&self) -> Rc<Shape> {
        Rc::new(Shape { cacheable: true, keys: self.keys.clone(), table: OnceCell::new(), next: RefCell::new(FxHashMap::default()), strs: OnceCell::new(), kv: OnceCell::new(), asked: Cell::new(false) })
    }

    pub fn cacheable(&self) -> bool {
        self.cacheable
    }

    pub fn keys(&self) -> &[PropKey] {
        &self.keys
    }

    pub fn string_keys(&self) -> Rc<[JsStr]> {
        self.strs
            .get_or_init(|| {
                self.keys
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

    pub fn find(&self, key: &PropKey) -> Option<usize> {
        if self.keys.len() <= LINEAR_LIMIT {
            return self.keys.iter().position(|k| k == key);
        }
        let table = self.table.get_or_init(|| self.keys.iter().enumerate().map(|(i, k)| (k.clone(), i as u32)).collect());
        table.get(key).map(|i| *i as usize)
    }

    pub fn add(self: &Rc<Shape>, key: &PropKey) -> Rc<Shape> {
        if let Some(existing) = self.next.borrow().get(key) {
            return existing.clone();
        }
        let mut keys = Vec::with_capacity(self.keys.len() + 1);
        keys.extend(self.keys.iter().cloned());
        keys.push(key.clone());
        let mut next = self.next.borrow_mut();
        let cap = if self.keys.is_empty() { MAX_ROOT_CHILDREN } else { MAX_CHILDREN };
        let linked = next.len() < cap && self.cacheable;
        let child = Rc::new(Shape { cacheable: linked, keys, table: OnceCell::new(), next: RefCell::new(FxHashMap::default()), strs: OnceCell::new(), kv: OnceCell::new(), asked: Cell::new(false) });
        if linked {
            next.insert(key.clone(), child.clone());
        }
        child
    }
}
