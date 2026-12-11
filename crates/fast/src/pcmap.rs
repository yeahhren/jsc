use cranelift_codegen::ir::{Function, SourceLoc};
use cranelift_codegen::CompiledCode;
use cranelift_module::FuncId;
use overture_engine::stackmap::Row;
use std::cell::RefCell;
use overture_air::fx::HashMap;

pub struct Unit {
    pub size: usize,
    pub rows: Vec<Row>,
}

thread_local! {
    static UNITS: RefCell<HashMap<u32, Unit>> = RefCell::new(HashMap::default());
}

pub fn enabled() -> bool {
    overture_base::options().stack_frames
}

pub fn unit_of(func: &Function, code: &CompiledCode) -> Unit {
    let base = func.params.base_srcloc();
    let mut rows: Vec<Row> = Vec::new();
    for s in code.buffer.get_srclocs_sorted() {
        let loc = if s.loc.is_rel() { s.loc.as_rel().expand(base) } else { s.loc.as_abs() };
        if loc == SourceLoc::default() {
            continue;
        }
        if rows.last().map_or(true, |r| r.pc != loc.bits()) {
            rows.push(Row { off: s.start, pc: loc.bits() });
        }
    }
    let mut rets: Vec<u32> = code.buffer.call_sites().map(|c| c.ret_addr.saturating_sub(1)).collect();
    if !rets.is_empty() && rows.len() > 1 {
        rets.sort_unstable();
        let mut keep: Vec<Row> = Vec::with_capacity(rets.len().min(rows.len()));
        let mut k = 0;
        for at in rets {
            while k + 1 < rows.len() && rows[k + 1].off <= at {
                k += 1;
            }
            if rows[k].off <= at && keep.last().map_or(true, |r: &Row| r.off != rows[k].off) {
                keep.push(Row { off: rows[k].off, pc: rows[k].pc });
            }
        }
        rows = keep;
    }
    Unit { size: code.code_buffer().len(), rows }
}

pub fn record(id: FuncId, unit: Unit) {
    UNITS.with(|u| {
        u.borrow_mut().insert(id.as_u32(), unit);
    });
}

pub fn take(id: FuncId) -> Option<Unit> {
    UNITS.with(|u| u.borrow_mut().remove(&id.as_u32()))
}

pub fn start(ctx: &mut cranelift_codegen::Context) {
    ctx.func.params.ensure_base_srcloc(SourceLoc::new(0));
}
