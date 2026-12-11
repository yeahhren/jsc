use crate::gc::trace::{Trace, Tracer};
use crate::value::{Value, View, CANON_NAN, EMPTY_BITS, T_BIG, T_STR, TAG_SHIFT};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

const NONE: u32 = u32::MAX;

pub struct Ent {
    pub key: Value,
    pub val: Value,
    next: u32,
}

pub struct Table {
    ents: Vec<Ent>,
    buckets: Vec<u32>,
    live: usize,
    pins: OnceCell<Rc<()>>,
    lo: Cell<u32>,
}

impl Default for Table {
    fn default() -> Self {
        Table { ents: Vec::new(), buckets: Vec::new(), live: 0, pins: OnceCell::new(), lo: Cell::new(0) }
    }
}

pub type Pin = Rc<()>;

#[derive(Clone, Copy, Debug)]
pub struct ProbeLayout {
    pub ents: usize,
    pub buckets: usize,
    pub live: usize,
    pub lo: usize,
    pub ent_size: usize,
    pub ent_key: usize,
    pub ent_val: usize,
    pub ent_next: usize,
}

pub fn probe_layout() -> ProbeLayout {
    use std::mem::{offset_of, size_of};
    ProbeLayout {
        ents: offset_of!(Table, ents),
        buckets: offset_of!(Table, buckets),
        live: offset_of!(Table, live),
        lo: offset_of!(Table, lo),
        ent_size: size_of::<Ent>(),
        ent_key: offset_of!(Ent, key),
        ent_val: offset_of!(Ent, val),
        ent_next: offset_of!(Ent, next),
    }
}

#[inline(always)]
fn mix(x: u64) -> u32 {
    let h = (x ^ (x >> 29)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (h ^ (h >> 32)) as u32
}

#[inline(always)]
pub fn norm_bits(k: &Value) -> u64 {
    let b = k.to_bits();
    if b == EMPTY_BITS {
        return Value::Undefined.to_bits();
    }
    if let Some(i) = k.as_i32() {
        return if i == 0 { 0 } else { (i as f64).to_bits() };
    }
    if k.is_num() {
        let n = f64::from_bits(b);
        if n == 0.0 {
            return 0;
        }
        if n.is_nan() {
            return CANON_NAN;
        }
    }
    b
}

pub fn normalize_key(v: &Value) -> Value {
    match v.view() {
        View::Num(n) if n == 0.0 => Value::Num(0.0),
        View::Num(n) if n.is_nan() => Value::Num(f64::NAN),
        View::Num(n) => Value::Num(n),
        View::Empty => Value::Undefined,
        other => other.to_value(),
    }
}

#[inline(always)]
fn hash_key(k: &Value, bits: u64) -> u32 {
    match bits >> TAG_SHIFT {
        T_STR => k.as_str().map_or(0, |s| s.hash32()),
        T_BIG => match k.view() {
            View::BigInt(b) => {
                let (sign, digits) = b.to_u64_digits();
                let mut h = sign as u64;
                for d in digits {
                    h = (h.rotate_left(7) ^ d).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                }
                mix(h)
            }
            _ => 0,
        },
        _ => mix(bits),
    }
}

#[inline(always)]
fn same(stored: &Value, k: &Value, bits: u64) -> bool {
    let sb = stored.to_bits();
    if sb == bits {
        return true;
    }
    match bits >> TAG_SHIFT {
        T_STR => match (stored.as_str(), k.as_str()) {
            (Some(a), Some(b)) => {
                if a.len() != b.len() || (a.is_atom() && b.is_atom()) {
                    return false;
                }
                a.units() == b.units()
            }
            _ => false,
        },
        T_BIG => match (stored.view(), k.view()) {
            (View::BigInt(a), View::BigInt(b)) => a == b,
            _ => false,
        },
        _ => false,
    }
}

impl Table {
    #[inline]
    pub fn len(&self) -> usize {
        self.live
    }

    pub fn pin(&self) -> Pin {
        self.pins.get_or_init(|| Rc::new(())).clone()
    }

    #[inline(always)]
    fn unpinned(&self) -> bool {
        self.pins.get().is_none_or(|p| Rc::strong_count(p) == 1)
    }

    #[inline(always)]
    fn touch(&self, i: usize) {
        if (i as u64) < self.lo.get() as u64 {
            self.lo.set(i as u32);
        }
    }

    #[inline]
    fn find(&self, k: &Value) -> Option<usize> {
        if self.live == 0 {
            return None;
        }
        let bits = norm_bits(k);
        self.find_at(k, bits, hash_key(k, bits))
    }

    #[inline(always)]
    fn find_at(&self, k: &Value, bits: u64, h: u32) -> Option<usize> {
        let mut i = *unsafe { self.buckets.get_unchecked(h as usize & (self.buckets.len() - 1)) };
        while i != NONE {
            let e = unsafe { self.ents.get_unchecked(i as usize) };
            if same(&e.key, k, bits) {
                return Some(i as usize);
            }
            i = e.next;
        }
        None
    }

    #[inline]
    pub fn get(&self, k: &Value) -> Option<&Value> {
        self.find(k).map(|i| &self.ents[i].val)
    }

    #[inline]
    pub fn has(&self, k: &Value) -> bool {
        self.find(k).is_some()
    }

    #[inline]
    pub fn set(&mut self, k: Value, v: Value) {
        let bits = norm_bits(&k);
        let h = hash_key(&k, bits);
        if self.live != 0 {
            if let Some(i) = self.find_at(&k, bits, h) {
                self.touch(i);
                unsafe { self.ents.get_unchecked_mut(i) }.val = v;
                return;
            }
        }
        if self.ents.len() >= self.buckets.len() {
            self.grow();
        }
        let key = if bits == k.to_bits() { k } else { unsafe { Value::from_bits(bits) } };
        let b = h as usize & (self.buckets.len() - 1);
        let idx = self.ents.len();
        self.touch(idx);
        let slot = unsafe { self.buckets.get_unchecked_mut(b) };
        self.ents.push(Ent { key, val: v, next: *slot });
        *slot = idx as u32;
        self.live += 1;
    }

    pub fn copy_live(&self) -> Table {
        let mut t = Table::default();
        if self.live == 0 {
            return t;
        }
        t.ents.reserve_exact(self.live);
        for e in self.ents.iter() {
            if e.key.to_bits() != EMPTY_BITS {
                t.ents.push(Ent { key: e.key.clone(), val: e.val.clone(), next: NONE });
            }
        }
        t.live = t.ents.len();
        t.rehash(t.live.next_power_of_two().max(8));
        t
    }

    fn grow(&mut self) {
        let dead = self.ents.len() - self.live;
        if self.unpinned() && dead * 2 >= self.ents.len() && !self.ents.is_empty() {
            self.compact();
            if self.ents.len() < self.buckets.len() {
                return;
            }
        }
        let n = (self.buckets.len() * 2).max(8);
        self.rehash(n);
    }

    fn rehash(&mut self, n: usize) {
        self.buckets.clear();
        self.buckets.resize(n, NONE);
        let mask = n - 1;
        for (i, e) in self.ents.iter_mut().enumerate() {
            if e.key.to_bits() == EMPTY_BITS {
                e.next = NONE;
                continue;
            }
            let h = hash_key(&e.key, e.key.to_bits()) as usize & mask;
            e.next = self.buckets[h];
            self.buckets[h] = i as u32;
        }
    }

    fn compact(&mut self) {
        self.ents.retain(|e| e.key.to_bits() != EMPTY_BITS);
        self.lo.set(0);
        let mut n = self.buckets.len().max(8);
        while n > 8 && self.ents.len() * 4 < n {
            n /= 2;
        }
        if self.ents.capacity() > n * 2 {
            self.ents.shrink_to(n);
        }
        self.rehash(n);
    }

    pub fn delete(&mut self, k: &Value) -> bool {
        let Some(i) = self.find(k) else { return false };
        let bits = self.ents[i].key.to_bits();
        let h = hash_key(&self.ents[i].key, bits) as usize & (self.buckets.len() - 1);
        let next = self.ents[i].next;
        if self.buckets[h] == i as u32 {
            self.buckets[h] = next;
        } else {
            let mut p = self.buckets[h];
            while p != NONE {
                let pn = self.ents[p as usize].next;
                if pn == i as u32 {
                    self.ents[p as usize].next = next;
                    break;
                }
                p = pn;
            }
        }
        let e = &mut self.ents[i];
        e.key = Value::Empty;
        e.val = Value::Undefined;
        e.next = NONE;
        self.live -= 1;
        if self.unpinned() && self.ents.len() >= 16 && self.live * 4 < self.ents.len() {
            self.compact();
        }
        true
    }

    pub fn clear(&mut self) {
        if self.unpinned() {
            self.ents.clear();
            self.buckets.clear();
            self.live = 0;
            return;
        }
        for e in self.ents.iter_mut() {
            e.key = Value::Empty;
            e.val = Value::Undefined;
            e.next = NONE;
        }
        for b in self.buckets.iter_mut() {
            *b = NONE;
        }
        self.live = 0;
    }

    #[inline]
    pub fn next_live(&self, mut pos: usize) -> Option<(usize, &Ent)> {
        while let Some(e) = self.ents.get(pos) {
            if e.key.to_bits() != EMPTY_BITS {
                return Some((pos, e));
            }
            pos += 1;
        }
        None
    }

    pub fn entry_at(&self, i: usize) -> Option<Option<(Value, Value)>> {
        let e = self.ents.get(i)?;
        if e.key.to_bits() == EMPTY_BITS {
            Some(None)
        } else {
            Some(Some((e.key.clone(), e.val.clone())))
        }
    }
}

impl Table {
    fn trace_from(&self, from: usize, t: &mut dyn Tracer) {
        for e in self.ents.get(from..).unwrap_or(&[]) {
            if e.key.to_bits() != EMPTY_BITS {
                e.key.trace(t);
                e.val.trace(t);
            }
        }
    }

    pub fn trace_minor(&self, t: &mut dyn Tracer) {
        let lo = self.lo.get() as usize;
        self.lo.set(u32::MAX);
        self.trace_from(lo, t);
    }
}

impl Trace for Table {
    fn trace(&self, t: &mut dyn Tracer) {
        self.trace_from(0, t);
    }
}
