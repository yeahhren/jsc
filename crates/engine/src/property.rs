use crate::object::Obj;
use crate::string::JsStr;
use crate::symbol::Symbol;
use crate::value::Value;
use indexmap::IndexMap;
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

pub type PropMap = IndexMap<PropKey, Prop, FxBuildHasher>;
