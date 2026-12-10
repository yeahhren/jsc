use crate::property::{Prop, PropKey};
use crate::value::Value;
use rustc_hash::FxHashMap;

const DEAD: u8 = 0x80;

pub struct Dict {
    ents: Vec<(PropKey, Prop)>,
    map: FxHashMap<PropKey, u32>,
    dead: usize,
}

impl Dict {
    pub fn with_capacity(n: usize) -> Dict {
        Dict { ents: Vec::with_capacity(n), map: FxHashMap::with_capacity_and_hasher(n, Default::default()), dead: 0 }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.ents.len() - self.dead
    }

    #[inline]
    pub fn get(&self, key: &PropKey) -> Option<&Prop> {
        let i = *self.map.get(key)?;
        Some(&self.ents[i as usize].1)
    }

    #[inline]
    pub fn get_mut(&mut self, key: &PropKey) -> Option<&mut Prop> {
        let i = *self.map.get(key)?;
        Some(&mut self.ents[i as usize].1)
    }

    pub fn insert(&mut self, key: PropKey, prop: Prop) -> Option<Prop> {
        if let Some(&i) = self.map.get(&key) {
            return Some(std::mem::replace(&mut self.ents[i as usize].1, prop));
        }
        self.map.insert(key.clone(), self.ents.len() as u32);
        self.ents.push((key, prop));
        None
    }

    pub fn remove(&mut self, key: &PropKey) -> Option<Prop> {
        let i = self.map.remove(key)? as usize;
        if i + 1 == self.ents.len() {
            let (_, p) = self.ents.pop()?;
            while self.ents.last().is_some_and(|(_, p)| p.flags & DEAD != 0) {
                self.ents.pop();
                self.dead -= 1;
            }
            return Some(p);
        }
        let old = std::mem::replace(&mut self.ents[i].1, Prop::data(Value::Undefined, DEAD));
        self.dead += 1;
        if self.dead >= 8 && self.dead * 2 >= self.ents.len() {
            self.compact();
        }
        Some(old)
    }

    fn compact(&mut self) {
        self.ents.retain(|(_, p)| p.flags & DEAD == 0);
        self.dead = 0;
        for (i, (k, _)) in self.ents.iter().enumerate() {
            if let Some(x) = self.map.get_mut(k) {
                *x = i as u32;
            }
        }
    }

    pub fn get_index_of(&self, key: &PropKey) -> Option<usize> {
        let i = *self.map.get(key)? as usize;
        if self.dead == 0 {
            return Some(i);
        }
        Some(self.ents[..i].iter().filter(|(_, p)| p.flags & DEAD == 0).count())
    }

    pub fn get_index(&self, i: usize) -> Option<(&PropKey, &Prop)> {
        if self.dead == 0 {
            return self.ents.get(i).map(|(k, p)| (k, p));
        }
        self.iter().nth(i)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&PropKey, &Prop)> + '_ {
        self.ents.iter().filter(|(_, p)| p.flags & DEAD == 0).map(|(k, p)| (k, p))
    }

    pub fn keys(&self) -> impl Iterator<Item = &PropKey> + '_ {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl Iterator<Item = &Prop> + '_ {
        self.iter().map(|(_, p)| p)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Prop> + '_ {
        self.ents.iter_mut().filter(|(_, p)| p.flags & DEAD == 0).map(|(_, p)| p)
    }

    pub fn into_entries(self) -> impl Iterator<Item = (PropKey, Prop)> {
        self.ents.into_iter().filter(|(_, p)| p.flags & DEAD == 0)
    }
}
