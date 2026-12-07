use super::heap::{Global, Heap};
use super::raw::RawVec;

#[derive(Clone, Copy)]
struct Entry {
    hidden: usize,
    refs: u32,
}

struct Table {
    entries: RawVec<Entry>,
    free: RawVec<u32>,
    ready: bool,
}

static TABLE: Global<Table> = Global::new(Table { entries: RawVec::empty(), free: RawVec::empty(), ready: false });

unsafe fn table() -> &'static mut Table {
    let t = &mut *TABLE.get();
    if !t.ready {
        t.ready = t.entries.init(1 << 26) && t.free.init(1 << 26);
    }
    t
}

pub fn new(addr: usize) -> u32 {
    unsafe {
        let t = table();
        let e = Entry { hidden: !addr, refs: 1 };
        if let Some(s) = t.free.pop() {
            t.entries.set(s as usize, e);
            return s;
        }
        let s = t.entries.len();
        t.entries.push(e);
        s as u32
    }
}

pub fn retain(slot: u32) {
    unsafe {
        let t = table();
        let mut e = t.entries.get(slot as usize);
        e.refs += 1;
        t.entries.set(slot as usize, e);
    }
}

pub fn release(slot: u32) {
    unsafe {
        let t = table();
        let mut e = t.entries.get(slot as usize);
        e.refs -= 1;
        if e.refs == 0 {
            e.hidden = 0;
            t.free.push(slot);
        }
        t.entries.set(slot as usize, e);
    }
}

pub fn get(slot: u32) -> usize {
    unsafe {
        let t = table();
        let e = t.entries.get(slot as usize);
        if e.hidden == 0 {
            0
        } else {
            !e.hidden
        }
    }
}

pub unsafe fn process(h: &mut Heap) {
    let t = table();
    for i in 0..t.entries.len() {
        let mut e = t.entries.get(i);
        if e.hidden != 0 && !super::mark::is_marked(h, !e.hidden) {
            e.hidden = 0;
            t.entries.set(i, e);
        }
    }
}
