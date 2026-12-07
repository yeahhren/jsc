use crate::object::Obj;
use crate::string::JsStr;
use crate::symbol::Symbol;
use crate::value::Value;
use crate::shape::{Shape, MAX_SHAPED};
use indexmap::IndexMap;
use std::rc::Rc;
use rustc_hash::FxBuildHasher;

pub const WRITABLE: u8 = 1;
pub const ENUMERABLE: u8 = 2;
pub const CONFIGURABLE: u8 = 4;
pub const ALL: u8 = WRITABLE | ENUMERABLE | CONFIGURABLE;
pub const HIDDEN: u8 = WRITABLE | CONFIGURABLE;

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum PropKey {
    Index(u32),
    Str(JsStr),
    Sym(Symbol),
}

impl PropKey {
    pub fn from_jsstr(s: JsStr) -> PropKey {
        match s.array_index() {
            Some(i) => PropKey::Index(i),
            None => PropKey::Str(s),
        }
    }

    pub fn name(s: &str) -> PropKey {
        PropKey::from_jsstr(JsStr::from(s))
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
pub enum Slot {
    Data(Value),
    Accessor { get: Option<Obj>, set: Option<Obj> },
}

#[derive(Clone)]
pub struct Prop {
    pub slot: Slot,
    pub flags: u8,
}

impl Prop {
    pub fn data(value: Value, flags: u8) -> Prop {
        Prop { slot: Slot::Data(value), flags }
    }

    pub fn accessor(get: Option<Obj>, set: Option<Obj>, flags: u8) -> Prop {
        Prop { slot: Slot::Accessor { get, set }, flags: flags & !WRITABLE }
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
        matches!(self.slot, Slot::Accessor { .. })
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
        match &p.slot {
            Slot::Data(v) => Desc::data(v.clone(), p.flags),
            Slot::Accessor { get, set } => Desc {
                get: Some(get.clone().map_or(Value::Undefined, Value::Obj)),
                set: Some(set.clone().map_or(Value::Undefined, Value::Obj)),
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

type Dict = IndexMap<PropKey, Prop, FxBuildHasher>;

#[derive(Default)]
pub struct PropMap {
    shape: Option<Rc<Shape>>,
    vals: Vec<Prop>,
    dict: Option<Box<Dict>>,
}

impl PropMap {
    pub fn len(&self) -> usize {
        match &self.dict {
            Some(d) => d.len(),
            None => self.vals.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, key: &PropKey) -> Option<&Prop> {
        if let Some(d) = &self.dict {
            return d.get(key);
        }
        let i = self.shape.as_ref()?.find(key)?;
        self.vals.get(i)
    }

    pub fn get_mut(&mut self, key: &PropKey) -> Option<&mut Prop> {
        if let Some(d) = &mut self.dict {
            return d.get_mut(key);
        }
        let i = self.shape.as_ref()?.find(key)?;
        self.vals.get_mut(i)
    }

    pub fn contains_key(&self, key: &PropKey) -> bool {
        self.get(key).is_some()
    }

    pub fn get_index_of(&self, key: &PropKey) -> Option<usize> {
        if let Some(d) = &self.dict {
            return d.get_index_of(key);
        }
        self.shape.as_ref()?.find(key)
    }

    pub fn get_index(&self, i: usize) -> Option<(&PropKey, &Prop)> {
        if let Some(d) = &self.dict {
            return d.get_index(i);
        }
        Some((self.shape.as_ref()?.keys().get(i)?, self.vals.get(i)?))
    }

    pub fn insert(&mut self, key: PropKey, prop: Prop) -> Option<Prop> {
        if let Some(d) = &mut self.dict {
            return d.insert(key, prop);
        }
        let shape = self.shape.get_or_insert_with(Shape::root);
        if let Some(i) = shape.find(&key) {
            return Some(std::mem::replace(&mut self.vals[i], prop));
        }
        if self.vals.len() >= MAX_SHAPED {
            self.to_dict();
            return self.dict.as_mut().and_then(|d| d.insert(key, prop));
        }
        let next = shape.add(&key);
        self.shape = Some(next);
        self.vals.push(prop);
        None
    }

    pub fn shift_remove(&mut self, key: &PropKey) -> Option<Prop> {
        if self.dict.is_none() {
            self.shape.as_ref()?.find(key)?;
            self.to_dict();
        }
        self.dict.as_mut()?.shift_remove(key)
    }

    fn to_dict(&mut self) {
        let mut d = Dict::with_capacity_and_hasher(self.vals.len() + 1, FxBuildHasher);
        if let Some(shape) = self.shape.take() {
            for (k, v) in shape.keys().iter().zip(std::mem::take(&mut self.vals)) {
                d.insert(k.clone(), v);
            }
        }
        self.dict = Some(Box::new(d));
    }

    pub fn keys(&self) -> Box<dyn Iterator<Item = &PropKey> + '_> {
        match (&self.dict, &self.shape) {
            (Some(d), _) => Box::new(d.keys()),
            (None, Some(s)) => Box::new(s.keys().iter()),
            (None, None) => Box::new(std::iter::empty()),
        }
    }

    pub fn values(&self) -> Box<dyn Iterator<Item = &Prop> + '_> {
        match &self.dict {
            Some(d) => Box::new(d.values()),
            None => Box::new(self.vals.iter()),
        }
    }

    pub fn values_mut(&mut self) -> Box<dyn Iterator<Item = &mut Prop> + '_> {
        match &mut self.dict {
            Some(d) => Box::new(d.values_mut()),
            None => Box::new(self.vals.iter_mut()),
        }
    }

    pub fn iter(&self) -> Box<dyn Iterator<Item = (&PropKey, &Prop)> + '_> {
        match (&self.dict, &self.shape) {
            (Some(d), _) => Box::new(d.iter()),
            (None, Some(s)) => Box::new(s.keys().iter().zip(self.vals.iter())),
            (None, None) => Box::new(std::iter::empty()),
        }
    }
}

impl IntoIterator for PropMap {
    type Item = (PropKey, Prop);
    type IntoIter = std::vec::IntoIter<(PropKey, Prop)>;

    fn into_iter(self) -> Self::IntoIter {
        let items: Vec<(PropKey, Prop)> = match (self.dict, self.shape) {
            (Some(d), _) => d.into_iter().collect(),
            (None, Some(s)) => s.keys().iter().cloned().zip(self.vals).collect(),
            (None, None) => Vec::new(),
        };
        items.into_iter()
    }
}
