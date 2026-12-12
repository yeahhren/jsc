use crate::SiteAddrs;
use overture_air::fx::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub fc: usize,
    pub num: Vec<bool>,
    pub env: bool,
}

#[repr(C)]
pub struct Cell {
    pub addr: AtomicUsize,
    pub owner: usize,
    pub fc: usize,
    pub sites: SiteAddrs,
    pub pcs: Vec<usize>,
    pub key: Key,
}

struct Shared {
    pcs: Vec<usize>,
    addr: usize,
    entries: HashMap<u32, (usize, usize)>,
    requested: overture_air::fx::HashSet<u32>,
}

static CACHE: Mutex<Option<HashMap<Key, Shared>>> = Mutex::new(None);

fn covers(have: &[usize], want: &[usize]) -> bool {
    want.iter().all(|p| have.binary_search(p).is_ok())
}

pub fn cell(owner: usize, fc: usize, sites: SiteAddrs, mut pcs: Vec<usize>, key: Key) -> *mut Cell {
    pcs.sort_unstable();
    pcs.dedup();
    let addr = {
        let g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref().and_then(|m| m.get(&key)).filter(|s| covers(&s.pcs, &pcs)).map(|s| s.addr).unwrap_or(0)
    };
    Box::into_raw(Box::new(Cell { addr: AtomicUsize::new(addr), owner, fc, sites, pcs, key }))
}

pub fn wanted_pcs(c: &Cell) -> Vec<usize> {
    let g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_some_and(|m| m.contains_key(&c.key)) {
        let n = unsafe { (*(c.fc as *const overture_engine::bytecode::FuncCode)).ops.len() };
        return (0..n).collect();
    }
    c.pcs.clone()
}

pub fn publish(c: &Cell, pcs: Vec<usize>, addr: usize) {
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::default);
    let keep = m.get(&c.key).is_some_and(|s| covers(&s.pcs, &pcs) && s.addr != 0);
    if !keep {
        let (entries, requested) = m.remove(&c.key).map(|s| (s.entries, s.requested)).unwrap_or_default();
        m.insert(c.key.clone(), Shared { pcs, addr, entries, requested });
    }
    c.addr.store(addr, Ordering::Release);
}

pub unsafe extern "C" fn ov_ssa_land(cell: *mut Cell) -> usize {
    let c = &*cell;
    let a = c.addr.load(Ordering::Acquire);
    if a != 0 {
        return a;
    }
    match crate::tier::compile_landing(c) {
        Some(a) => a,
        None => {
            eprintln!("overture: ssa landing for {} could not be compiled", (*(c.owner as *const overture_engine::bytecode::FuncCode)).name.to_string());
            std::process::abort();
        }
    }
}

pub fn install_entry(cell: usize, pc: u32, f: usize, ocb: usize) {
    let c = unsafe { &*(cell as *const Cell) };
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = g.as_mut().and_then(|m| m.get_mut(&c.key)) {
        s.entries.insert(pc, (f, ocb));
    }
}

pub fn clear_entry(cell: usize, pc: u32) {
    let c = unsafe { &*(cell as *const Cell) };
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = g.as_mut().and_then(|m| m.get_mut(&c.key)) {
        s.entries.remove(&pc);
        s.requested.remove(&pc);
    }
}

pub unsafe extern "C" fn ov_ssa_land_tick(cell: *mut Cell, pc: u32) -> usize {
    let c = &*cell;
    let entry_ocb = {
        let g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref().and_then(|m| m.get(&c.key)).and_then(|s| s.entries.get(&pc).copied())
    };
    crate::ssa::reopt::baseline_loop_tick(c.owner, entry_ocb.map(|e| e.1).unwrap_or(0));
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = g.as_mut().and_then(|m| m.get_mut(&c.key)) else { return 0 };
    if let Some(&(f, _)) = s.entries.get(&pc) {
        return f;
    }
    if !s.requested.insert(pc) {
        return 0;
    }
    drop(g);
    if !crate::tier::request_land_entry(cell as usize, c.owner, pc) {
        clear_entry(cell as usize, pc);
    }
    0
}
