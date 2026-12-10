use crate::elems::{as_i32, Elems, HOLE_BITS, HOLE_BOOL, HOLE_INT};
use crate::object::{Class, Obj};
use crate::value::{Value, View};

pub fn clean_chain(o: &Obj) -> bool {
    let mut p = o.borrow().proto.clone();
    let mut depth = 0;
    while let Some(q) = p {
        depth += 1;
        if depth > 16 {
            return false;
        }
        let b = q.borrow();
        if !matches!(b.class, Class::Ordinary | Class::Array) || !b.props.no_indexed() {
            return false;
        }
        p = b.proto.clone();
    }
    true
}

pub fn dense_array(o: &Obj) -> bool {
    let ok = {
        let d = o.borrow();
        matches!(d.class, Class::Array) && !d.props.is_sparse()
    };
    ok && clean_chain(o)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Eq {
    Strict,
    Zero,
}

fn int_of(n: f64) -> Option<i32> {
    if n == 0.0 {
        Some(0)
    } else {
        as_i32(n)
    }
}

fn pos<T>(xs: &[T], rev: bool, f: impl Fn(&T) -> bool) -> Option<usize> {
    if rev {
        xs.iter().rposition(f)
    } else {
        xs.iter().position(f)
    }
}

pub fn scan(e: &Elems, needle: &Value, from: usize, to: usize, eq: Eq, rev: bool) -> Option<usize> {
    let to = to.min(e.len());
    if from >= to {
        return None;
    }
    let zero = eq == Eq::Zero;
    let undef_hole = zero && needle.is_undefined();
    let hit = if let Some(xs) = e.i32s() {
        let xs = &xs[from..to];
        match needle.view() {
            View::Num(n) => match int_of(n) {
                Some(k) => pos(xs, rev, |&x| x == k),
                None => None,
            },
            _ if undef_hole => pos(xs, rev, |&x| x == HOLE_INT),
            _ => None,
        }
    } else if let Some(xs) = e.f64s() {
        let xs = &xs[from..to];
        match needle.view() {
            View::Num(n) if n.is_nan() => {
                if zero {
                    pos(xs, rev, |x| x.is_nan() && x.to_bits() != HOLE_BITS)
                } else {
                    None
                }
            }
            View::Num(n) => {
                pos(xs, rev, |&x| x == n)
            }
            _ if undef_hole => pos(xs, rev, |x| x.to_bits() == HOLE_BITS),
            _ => None,
        }
    } else if let Some(xs) = e.bools() {
        let xs = &xs[from..to];
        match needle.view() {
            View::Bool(b) => {
                let b = *b as u8;
                pos(xs, rev, |&x| x == b)
            }
            _ if undef_hole => pos(xs, rev, |&x| x == HOLE_BOOL),
            _ => None,
        }
    } else if let Some(xs) = e.vals() {
        let xs = &xs[from..to];
        match needle.view() {
            View::Num(n) if n.is_nan() => {
                if zero {
                    pos(xs, rev, |x| x.as_num().is_some_and(|y| y.is_nan()))
                } else {
                    None
                }
            }
            View::Num(n) => {
                pos(xs, rev, |x| x.as_num() == Some(n))
            }
            View::Str(s) => {
                let bits = needle.to_bits();
                let (len, units) = (s.len(), s.units());
                pos(xs, rev, |x| x.to_bits() == bits || x.as_str().is_some_and(|t| t.len() == len && t.units() == units))
            }
            View::BigInt(b) => pos(xs, rev, |x| x.as_bigint().is_some_and(|y| y == b)),
            View::Undefined if zero => {
                let (u, h) = (needle.to_bits(), Value::Empty.to_bits());
                pos(xs, rev, |x| x.to_bits() == u || x.to_bits() == h)
            }
            _ => {
                let bits = needle.to_bits();
                pos(xs, rev, |x| x.to_bits() == bits)
            }
        }
    } else {
        None
    };
    hit.map(|i| i + from)
}

pub fn search(o: &Obj, needle: &Value, from: f64, len: f64, eq: Eq, rev: bool) -> Option<f64> {
    if !(0.0..4294967296.0).contains(&len) || !dense_array(o) {
        return None;
    }
    let d = o.borrow();
    let e = d.props.elems();
    let n = e.len();
    if rev {
        if from < 0.0 {
            return Some(-1.0);
        }
        let top = (from as usize).saturating_add(1).min(n);
        return Some(scan(e, needle, 0, top, eq, true).map_or(-1.0, |i| i as f64));
    }
    if from >= len {
        return Some(-1.0);
    }
    let start = from as usize;
    let end = (len as usize).min(n);
    if let Some(i) = scan(e, needle, start, end, eq, false) {
        return Some(i as f64);
    }
    if eq == Eq::Zero && needle.is_undefined() && (len as usize) > n.max(start) {
        return Some(n.max(start) as f64);
    }
    Some(-1.0)
}
