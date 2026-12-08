use crate::value::View;
use crate::string::JsStr;
use crate::symbol::Symbol;
use crate::gc::trace::{Trace, Tracer};
use crate::value::Value;
use rustc_hash::FxHashMap;

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum HashKey {
    Undefined,
    Null,
    Bool(bool),
    Num(u64),
    Str(JsStr),
    BigInt(num_bigint::BigInt),
    Sym(Symbol),
    Obj(usize),
}

impl HashKey {
    pub fn of(v: &Value) -> HashKey {
        match v.view() {
            View::Undefined | View::Empty => HashKey::Undefined,
            View::Null => HashKey::Null,
            View::Bool(b) => HashKey::Bool(*b),
            View::Num(n) => HashKey::Num(canonical_bits(*n)),
            View::Str(s) => HashKey::Str(s.clone()),
            View::BigInt(b) => HashKey::BigInt(b.clone()),
            View::Sym(s) => HashKey::Sym(s.clone()),
            View::Obj(o) => HashKey::Obj(o.id()),
        }
    }
}

fn canonical_bits(n: f64) -> u64 {
    if n.is_nan() {
        f64::NAN.to_bits()
    } else if n == 0.0 {
        0f64.to_bits()
    } else {
        n.to_bits()
    }
}

pub fn normalize_key(v: &Value) -> Value {
    match v.view() {
        View::Num(n) if *n == 0.0 => Value::Num(0.0),
        other => other.to_value(),
    }
}

#[derive(Default)]
pub struct Table {
    entries: Vec<Option<(Value, Value)>>,
    index: FxHashMap<HashKey, usize>,
}

impl Table {
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn get(&self, k: &Value) -> Option<&Value> {
        let i = *self.index.get(&HashKey::of(k))?;
        self.entries[i].as_ref().map(|(_, v)| v)
    }

    pub fn has(&self, k: &Value) -> bool {
        self.index.contains_key(&HashKey::of(k))
    }

    pub fn set(&mut self, k: Value, v: Value) {
        let hk = HashKey::of(&k);
        match self.index.get(&hk) {
            Some(&i) => {
                if let Some(e) = self.entries[i].as_mut() {
                    e.1 = v;
                }
            }
            None => {
                self.entries.push(Some((normalize_key(&k), v)));
                self.index.insert(hk, self.entries.len() - 1);
            }
        }
    }

    pub fn delete(&mut self, k: &Value) -> bool {
        match self.index.remove(&HashKey::of(k)) {
            Some(i) => {
                self.entries[i] = None;
                true
            }
            None => false,
        }
    }

    pub fn clear(&mut self) {
        for e in self.entries.iter_mut() {
            *e = None;
        }
        self.index.clear();
    }

    pub fn entry_at(&self, i: usize) -> Option<Option<(Value, Value)>> {
        self.entries.get(i).cloned()
    }
}

impl Trace for Table {
    fn trace(&self, t: &mut dyn Tracer) {
        for e in self.entries.iter().flatten() {
            e.0.trace(t);
            e.1.trace(t);
        }
    }
}
