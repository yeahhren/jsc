use overture_engine::bytecode::FuncCode;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

#[derive(Default)]
struct Entry {
    pcs: HashSet<u32>,
    jettisons: u32,
}

static DENY: Mutex<Option<HashMap<usize, Entry>>> = Mutex::new(None);

pub fn denied(owner: usize) -> HashSet<u32> {
    let g = DENY.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref().and_then(|m| m.get(&owner)).map(|e| e.pcs.clone()).unwrap_or_default()
}

pub fn banned(owner: usize) -> bool {
    let g = DENY.lock().unwrap_or_else(|e| e.into_inner());
    let limit = overture_base::options().ssa_max_jettisons;
    g.as_ref().and_then(|m| m.get(&owner)).is_some_and(|e| e.jettisons as usize > limit)
}

pub extern "C" fn ov_ssa_deny(owner: u64, pc: u32, osr: u32) {
    {
        let mut g = DENY.lock().unwrap_or_else(|e| e.into_inner());
        let e = g.get_or_insert_with(HashMap::new).entry(owner as usize).or_default();
        let poly = pc & crate::ssa::build::POLY_MISS != 0;
        if !e.pcs.insert(pc) && !poly {
            return;
        }
        if pc & crate::ssa::build::REACHED == 0 {
            e.jettisons += 1;
        }
    }
    if overture_base::log::enabled(overture_base::log::Level::Debug, "ssa") {
        let name = unsafe { (*(owner as *const FuncCode)).name.to_string() };
        overture_base::log::debug("ssa", format_args!("jettison {name} at pc {pc} osr={osr}"));
    }
    let code = owner as *const FuncCode;
    unsafe {
        let Some(h) = overture_engine::tier::hot_of(code) else { return };
        if osr != 0 {
            h.osr_fn = 0;
            h.osr_tried = 0;
        } else {
            h.state = overture_engine::tier::STATE_COUNTING;
            overture_engine::tier::fire(code, -1);
        }
    }
}
