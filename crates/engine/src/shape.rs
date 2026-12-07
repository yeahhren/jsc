use crate::property::PropKey;
use rustc_hash::FxHashMap;
use std::cell::{OnceCell, RefCell};
use std::rc::{Rc, Weak};

const LINEAR_LIMIT: usize = 8;
const PRUNE_AT: usize = 64;

pub const MAX_SHAPED: usize = 64;

pub struct Shape {
    keys: Vec<PropKey>,
    table: OnceCell<FxHashMap<PropKey, u32>>,
    next: RefCell<FxHashMap<PropKey, Weak<Shape>>>,
}

thread_local! {
    static ROOT: Rc<Shape> = Rc::new(Shape { keys: Vec::new(), table: OnceCell::new(), next: RefCell::new(FxHashMap::default()) });
}

impl Shape {
    pub fn root() -> Rc<Shape> {
        ROOT.with(|r| r.clone())
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn keys(&self) -> &[PropKey] {
        &self.keys
    }

    pub fn find(&self, key: &PropKey) -> Option<usize> {
        if self.keys.len() <= LINEAR_LIMIT {
            return self.keys.iter().position(|k| k == key);
        }
        let table = self.table.get_or_init(|| self.keys.iter().enumerate().map(|(i, k)| (k.clone(), i as u32)).collect());
        table.get(key).map(|i| *i as usize)
    }

    pub fn add(self: &Rc<Shape>, key: &PropKey) -> Rc<Shape> {
        if let Some(existing) = self.next.borrow().get(key).and_then(Weak::upgrade) {
            return existing;
        }
        let mut keys = Vec::with_capacity(self.keys.len() + 1);
        keys.extend(self.keys.iter().cloned());
        keys.push(key.clone());
        let child = Rc::new(Shape { keys, table: OnceCell::new(), next: RefCell::new(FxHashMap::default()) });
        let mut next = self.next.borrow_mut();
        if next.len() >= PRUNE_AT {
            next.retain(|_, w| w.strong_count() > 0);
        }
        next.insert(key.clone(), Rc::downgrade(&child));
        child
    }
}
