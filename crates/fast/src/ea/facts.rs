use super::prog::{Callee, Name};
use overture_engine::string::JsStr;
use std::collections::{HashMap, HashSet};

pub type Key = Vec<u32>;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Site(pub Key, pub u32);

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum LKey {
    Plan(Key, u32),
    Arg(Key, u32),
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum GKey {
    Temp(Site),
    Local(LKey),
}

#[derive(Clone, PartialEq, Debug)]
pub enum E {
    Real,
    Mk(GKey, bool),
    Dead(GKey),
    Callee(Callee),
    Undef,
}

impl E {
    pub fn is_real(&self) -> bool {
        matches!(self, E::Real)
    }
}

#[derive(Default)]
pub struct Facts {
    pub bans: HashSet<Site>,
    pub virt: HashSet<LKey>,
    pub real_def: HashSet<LKey>,
    pub unvirt: HashSet<LKey>,
    pub alias: HashMap<LKey, GKey>,
    pub names: HashMap<GKey, Vec<Name>>,
    pub strs: HashMap<Name, JsStr>,
    pub class: HashMap<GKey, usize>,
    pub origins: HashMap<GKey, HashSet<Site>>,
    pub multi: HashSet<GKey>,
    pub reads: HashSet<(GKey, Name)>,
    pub needs_init: HashSet<(GKey, Name)>,
    pub changed: bool,
}

impl Facts {
    pub fn add_name(&mut self, g: &GKey, n: &JsStr) {
        let key = super::prog::name_of(n);
        let v = self.names.entry(g.clone()).or_default();
        if !v.contains(&key) {
            v.push(key.clone());
            self.changed = true;
        }
        self.strs.entry(key).or_insert_with(|| n.clone());
    }

    pub fn has_name(&self, g: &GKey, n: &JsStr) -> bool {
        self.names.get(g).is_some_and(|v| v.contains(&super::prog::name_of(n)))
    }

    pub fn ban(&mut self, s: Site) {
        if self.bans.insert(s) {
            self.changed = true;
        }
    }

    pub fn origins_of(&self, g: &GKey) -> Vec<Site> {
        match g {
            GKey::Temp(s) => vec![s.clone()],
            GKey::Local(_) => self.origins.get(g).map(|s| s.iter().cloned().collect()).unwrap_or_default(),
        }
    }

    pub fn add_origins(&mut self, dst: &GKey, src: &GKey) {
        let o = self.origins_of(src);
        let e = self.origins.entry(dst.clone()).or_default();
        for s in o {
            if e.insert(s) {
                self.changed = true;
            }
        }
    }

    pub fn escape(&mut self, e: &E) {
        if let E::Mk(g, _) | E::Dead(g) = e {
            let o = self.origins_of(g);
            if o.is_empty() {
                self.changed = true;
            }
            for s in o {
                self.ban(s);
            }
        }
    }

    pub fn set_class(&mut self, g: &GKey, c: usize) {
        if self.class.insert(g.clone(), c) != Some(c) {
            self.changed = true;
        }
    }
}
