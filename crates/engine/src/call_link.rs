use crate::bytecode::FuncCode;
use crate::fast::CallCache;
use crate::object::{Class, FuncKind};
use crate::value::{Value, View};
use std::rc::Rc;

pub const LINK_SLOTS: usize = 8;
pub const LINK_VIRTUAL: u32 = 1;

#[repr(C)]
pub struct LinkSlot {
    pub code: usize,
    pub hits: u32,
    pub pad: u32,
}

#[repr(C)]
pub struct LinkTable {
    pub mode: u32,
    pub n: u32,
    pub slots: [LinkSlot; LINK_SLOTS],
    keep: Vec<Rc<FuncCode>>,
}

pub const LT_MODE: i32 = std::mem::offset_of!(LinkTable, mode) as i32;
pub const LT_SLOTS: i32 = std::mem::offset_of!(LinkTable, slots) as i32;
pub const LS_SIZE: i32 = std::mem::size_of::<LinkSlot>() as i32;
pub const LS_HITS: i32 = std::mem::offset_of!(LinkSlot, hits) as i32;

#[no_mangle]
pub unsafe extern "C" fn ov_f_link_note(cache: *mut CallCache, callee: *const Value) {
    let c = &mut *cache;
    let View::Obj(o) = (&*callee).view() else { return };
    let b = o.borrow();
    let Class::Function(k) = &b.class else { return };
    let FuncKind::Closure(cl) = &**k else { return };
    let code = &*cl.code as *const FuncCode as usize;
    if c.link == 0 {
        let t = LinkTable { mode: 0, n: 0, slots: std::array::from_fn(|_| LinkSlot { code: 0, hits: 0, pad: 0 }), keep: Vec::new() };
        c.link = Box::into_raw(Box::new(t)) as usize;
    }
    let t = &mut *(c.link as *mut LinkTable);
    if t.mode == LINK_VIRTUAL {
        return;
    }
    let n = t.n as usize;
    if let Some(s) = t.slots[..n].iter_mut().find(|s| s.code == code) {
        s.hits = s.hits.wrapping_add(1);
        return;
    }
    if n < LINK_SLOTS {
        t.slots[n] = LinkSlot { code, hits: 1, pad: 0 };
        t.keep.push(cl.code.clone());
        t.n += 1;
    } else {
        t.mode = LINK_VIRTUAL;
    }
}

pub struct Edges {
    pub virtual_: bool,
    pub mono: (usize, u32),
    pub slots: Vec<(usize, u32)>,
}

pub fn edges(c: &CallCache) -> Edges {
    let mut e = Edges { virtual_: false, mono: (c.code, c.mono), slots: Vec::new() };
    if c.link != 0 {
        let t = unsafe { &*(c.link as *const LinkTable) };
        e.virtual_ = t.mode == LINK_VIRTUAL;
        e.slots = t.slots[..t.n as usize].iter().map(|s| (s.code, s.hits)).collect();
    }
    e
}

pub fn hottest(c: &CallCache) -> Option<usize> {
    let e = edges(c);
    let mut by: Vec<(usize, u64)> = Vec::new();
    let mut add = |code: usize, h: u64| {
        if code == 0 {
            return;
        }
        match by.iter_mut().find(|x| x.0 == code) {
            Some(x) => x.1 += h,
            None => by.push((code, h)),
        }
    };
    add(e.mono.0, e.mono.1 as u64);
    for (code, h) in &e.slots {
        add(*code, *h as u64);
    }
    let total: u64 = by.iter().map(|x| x.1).sum();
    let (code, best) = by.iter().copied().max_by_key(|x| x.1)?;
    if total == 0 {
        return if e.virtual_ { None } else { Some(code) };
    }
    let need = if e.virtual_ { 0.9 } else { 0.51 };
    (best >= 2 && best as f64 >= need * total as f64).then_some(code)
}

pub fn symbols() -> Vec<(&'static str, usize)> {
    vec![("ov_f_link_note", ov_f_link_note as *const () as usize)]
}
