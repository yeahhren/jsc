use crate::bytecode::FuncCode;
use crate::vm::Vm;
use std::rc::Rc;
use std::sync::Mutex;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Row {
    pub off: u32,
    pub pc: u32,
}

pub enum Table {
    Static(&'static [Row]),
    Owned(Vec<Row>),
    Packed(&'static [u8]),
}

fn uleb(b: &[u8], p: &mut usize) -> u32 {
    let mut x = 0u32;
    let mut sh = 0u32;
    while let Some(&c) = b.get(*p) {
        *p += 1;
        x |= ((c & 0x7f) as u32).wrapping_shl(sh);
        if c & 0x80 == 0 {
            break;
        }
        sh += 7;
    }
    x
}

impl Table {
    fn pc_at(&self, at: u32) -> u32 {
        let rows: &[Row] = match self {
            Table::Static(s) => s,
            Table::Owned(v) => v,
            Table::Packed(b) => {
                let (mut p, mut off, mut pc) = (0usize, 0u32, 0u32);
                let mut hit = None;
                while p < b.len() {
                    off = off.wrapping_add(uleb(b, &mut p));
                    let d = uleb(b, &mut p);
                    pc = pc.wrapping_add(((d >> 1) as i32 ^ -((d & 1) as i32)) as u32);
                    if off > at && hit.is_some() {
                        break;
                    }
                    hit = Some(pc);
                }
                return hit.unwrap_or(0);
            }
        };
        let k = rows.partition_point(|e| e.off <= at).saturating_sub(1);
        rows.get(k).map_or(0, |e| e.pc)
    }
}

pub fn pack(rows: &[Row], out: &mut Vec<u8>) {
    let put = |out: &mut Vec<u8>, mut x: u32| loop {
        let b = (x & 0x7f) as u8;
        x >>= 7;
        if x == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    };
    let (mut off, mut pc) = (0u32, 0u32);
    for r in rows {
        put(out, r.off.wrapping_sub(off));
        let d = r.pc.wrapping_sub(pc) as i32;
        put(out, ((d << 1) ^ (d >> 31)) as u32);
        off = r.off;
        pc = r.pc;
    }
}

struct Unit {
    start: usize,
    end: usize,
    code: usize,
    pos: usize,
    osr: bool,
    table: Table,
}

struct Registry {
    units: Vec<Unit>,
    sorted: bool,
    flat: Vec<usize>,
}

unsafe impl Send for Registry {}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { units: Vec::new(), sorted: true, flat: Vec::new() });

pub fn register(start: usize, len: usize, code: *const FuncCode, osr: bool, table: Table) {
    register_at(start, len, code, code, osr, table);
}

pub fn register_at(start: usize, len: usize, code: *const FuncCode, pos: *const FuncCode, osr: bool, table: Table) {
    if let Ok(mut r) = REGISTRY.lock() {
        r.units.push(Unit { start, end: start + len, code: code as usize, pos: pos as usize, osr, table });
        r.sorted = false;
    }
}

pub fn set_flat(all: &[Rc<FuncCode>]) {
    if let Ok(mut r) = REGISTRY.lock() {
        if r.flat.is_empty() {
            r.flat = all.iter().map(|c| Rc::as_ptr(c) as usize).collect();
        }
    }
}

fn flat_at(fi: u32) -> Option<*const FuncCode> {
    let r = REGISTRY.lock().ok()?;
    r.flat.get(fi as usize).map(|p| *p as *const FuncCode)
}

pub struct Hit {
    pub code: *const FuncCode,
    pub pos: *const FuncCode,
    pub pc: usize,
    pub osr: bool,
}

fn lookup(r: &Registry, addr: usize) -> Option<Hit> {
    let i = r.units.partition_point(|u| u.start <= addr).checked_sub(1)?;
    let u = &r.units[i];
    if addr >= u.end {
        return None;
    }
    let off = (addr - u.start) as u32;
    let at = off.saturating_sub(1);
    let pc = u.table.pc_at(at) as usize;
    Some(Hit { code: u.code as *const FuncCode, pos: u.pos as *const FuncCode, pc, osr: u.osr })
}

pub struct Site {
    pub code: Rc<FuncCode>,
    pub line: u32,
    pub col: u32,
}

pub struct Trace {
    pub sites: Vec<Site>,
}

struct Raw {
    key: usize,
    code: *const FuncCode,
    pos: *const FuncCode,
    pc: usize,
    osr: bool,
}

#[cfg(windows)]
mod native {
    use super::{lookup, Raw, REGISTRY};
    use crate::gc::sys::{capture, stack_high, Context};
    use std::ffi::c_void;

    extern "system" {
        fn RtlLookupFunctionEntry(pc: u64, base: *mut u64, history: *mut c_void) -> *mut c_void;
        fn RtlVirtualUnwind(
            kind: u32,
            base: u64,
            pc: u64,
            entry: *mut c_void,
            ctx: *mut c_void,
            data: *mut *mut c_void,
            frame: *mut u64,
            pointers: *mut c_void,
        ) -> *mut c_void;
    }

    const RSP: usize = 0x98;
    const RBP: usize = 0xA0;
    const RIP: usize = 0xF8;
    const MAX_STEPS: usize = 4096;

    unsafe fn reg(ctx: &mut Context, off: usize) -> &mut u64 {
        &mut *((ctx as *mut Context as *mut u8).add(off) as *mut u64)
    }

    #[inline(never)]
    pub fn walk(want: usize, out: &mut Vec<Raw>) {
        unsafe {
            let high = stack_high() as u64;
            if high == 0 {
                return;
            }
            let Ok(mut units) = REGISTRY.lock() else { return };
            if units.units.is_empty() {
                return;
            }
            if !units.sorted {
                units.units.sort_by_key(|u| u.start);
                units.sorted = true;
            }
            let mut ctx = Context::new();
            capture(&mut ctx);
            let mut steps = 0;
            while out.len() < want && steps < MAX_STEPS {
                steps += 1;
                let (rip, rsp) = (*reg(&mut ctx, RIP), *reg(&mut ctx, RSP));
                if rip == 0 || rsp >= high {
                    return;
                }
                let mut base = 0u64;
                let entry = if lookup(&units, rip as usize).is_some() { std::ptr::null_mut() } else { RtlLookupFunctionEntry(rip, &mut base, std::ptr::null_mut()) };
                if entry.is_null() {
                    let rbp = *reg(&mut ctx, RBP);
                    if rbp & 7 != 0 || rbp < rsp || rbp + 16 > high {
                        return;
                    }
                    *reg(&mut ctx, RIP) = *((rbp + 8) as *const u64);
                    *reg(&mut ctx, RBP) = *(rbp as *const u64);
                    *reg(&mut ctx, RSP) = rbp + 16;
                } else {
                    let mut data: *mut c_void = std::ptr::null_mut();
                    let mut frame = 0u64;
                    RtlVirtualUnwind(0, base, rip, entry, &mut ctx as *mut Context as *mut c_void, &mut data, &mut frame, std::ptr::null_mut());
                }
                let (nrip, nrsp) = (*reg(&mut ctx, RIP), *reg(&mut ctx, RSP));
                if nrsp <= rsp {
                    return;
                }
                if let Some(h) = lookup(&units, nrip as usize) {
                    out.push(Raw { key: nrsp as usize, code: h.code, pos: h.pos, pc: h.pc, osr: h.osr });
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod native {
    use super::Raw;

    pub fn walk(_want: usize, _out: &mut Vec<Raw>) {}
}

fn rc_of(code: *const FuncCode) -> Rc<FuncCode> {
    unsafe {
        Rc::increment_strong_count(code);
        Rc::from_raw(code)
    }
}

fn push_sites(sites: &mut Vec<Site>, code: *const FuncCode, pos: *const FuncCode, pc: usize, limit: usize) {
    let p = unsafe { &*pos };
    let mut pc = pc;
    let mut guard = 0;
    while sites.len() < limit && guard < 256 {
        guard += 1;
        let Some(r) = p.inl_at(pc) else { break };
        if let Some(callee) = flat_at(r.fi) {
            sites.push(Site { code: rc_of(callee), line: r.line, col: r.col });
        }
        if r.site as usize == pc {
            break;
        }
        pc = r.site as usize;
    }
    if sites.len() < limit {
        let (line, col) = p.pos_at(pc);
        sites.push(Site { code: rc_of(code), line, col });
    }
}

pub fn capture(vm: &Vm, limit: usize) -> Vec<Site> {
    if limit == 0 {
        return Vec::new();
    }
    let mut raw: Vec<Raw> = Vec::new();
    if overture_base::options().stack_frames {
        native::walk(limit + 2, &mut raw);
    }
    for (f, key) in vm.frames.iter().rev().take(limit + 2) {
        let frame = unsafe { &**f };
        raw.push(Raw { key: *key, code: Rc::as_ptr(&frame.code), pos: Rc::as_ptr(&frame.code), pc: frame.pc.saturating_sub(1), osr: false });
    }
    raw.sort_by_key(|r| r.key);
    let mut sites: Vec<Site> = Vec::with_capacity(limit.min(raw.len()));
    let mut prev_osr: Option<*const FuncCode> = None;
    for r in raw.iter() {
        if !r.osr && prev_osr == Some(r.code) {
            prev_osr = None;
            continue;
        }
        prev_osr = if r.osr { Some(r.code) } else { None };
        push_sites(&mut sites, r.code, r.pos, r.pc, limit);
        if sites.len() >= limit {
            break;
        }
    }
    sites
}

pub fn trace_limit(vm: &Vm) -> Option<usize> {
    let ctor = vm.intr.ctors.get("Error")?;
    let p = ctor.get_own(&crate::property::PropKey::name("stackTraceLimit"))?;
    let v = p.val()?;
    let n = v.as_num()?;
    if n.is_nan() || n < 0.0 {
        return Some(0);
    }
    Some(n.min(10_000.0) as usize)
}

pub fn capture_for_error(vm: &Vm) -> Option<Box<Trace>> {
    let limit = trace_limit(vm)?;
    Some(Box::new(Trace { sites: capture(vm, limit) }))
}

fn describe(site: &Site) -> String {
    let code = &site.code;
    let origin: String = if code.origin.is_empty() { "<anonymous>".into() } else { code.origin.to_string() };
    let loc = if site.line == 0 { origin } else { format!("{origin}:{}:{}", site.line, site.col) };
    let name = code.name.to_rust();
    let constructor = code.is_class_constructor && !name.is_empty();
    match (name.is_empty(), constructor) {
        (true, _) => loc,
        (false, true) => format!("new {name} ({loc})"),
        (false, false) => format!("{name} ({loc})"),
    }
}

pub fn format(sites: &[Site]) -> String {
    let mut out = String::new();
    for s in sites {
        out.push_str("\n    at ");
        out.push_str(&describe(s));
    }
    out
}

fn closure_code(f: &crate::object::Obj) -> Option<Rc<FuncCode>> {
    match &f.borrow().class {
        crate::object::Class::Function(k) => match &**k {
            crate::object::FuncKind::Closure(c) => Some(c.code.clone()),
            _ => None,
        },
        _ => None,
    }
}

pub fn capture_skipping(vm: &Vm, limit: usize, skip: Option<&crate::object::Obj>) -> Vec<Site> {
    let Some(code) = skip.and_then(closure_code) else { return capture(vm, limit) };
    let mut sites = capture(vm, limit + 64);
    if let Some(i) = sites.iter().position(|s| Rc::ptr_eq(&s.code, &code)) {
        sites = sites.split_off(i + 1);
    }
    sites.truncate(limit);
    sites
}

pub fn capture_for_construct(vm: &Vm, new_target: Option<&crate::object::Obj>) -> Option<Box<Trace>> {
    let limit = trace_limit(vm)?;
    Some(Box::new(Trace { sites: capture_skipping(vm, limit, new_target) }))
}

static NAMES: std::sync::Mutex<Vec<(usize, usize, String)>> = std::sync::Mutex::new(Vec::new());

pub fn name_code(start: usize, len: usize, name: String) {
    if let Ok(mut v) = NAMES.lock() {
        v.push((start, start + len, name));
    }
}

pub fn code_name(addr: usize) -> Option<String> {
    let v = NAMES.lock().ok()?;
    v.iter().rev().find(|(a, b, _)| addr >= *a && addr < *b).map(|(_, _, n)| n.clone())
}

pub fn describe_pc(addr: usize) -> Option<String> {
    let mut r = REGISTRY.lock().ok()?;
    if !r.sorted {
        r.units.sort_by_key(|u| u.start);
        r.sorted = true;
    }
    let h = lookup(&r, addr)?;
    let pos = unsafe { &*h.pos };
    let op = pos.ops.get(h.pc).map(|o| format!("{o:?}")).unwrap_or_default();
    Some(format!("{}@{} {}", pos.name.to_string(), h.pc, op))
}
