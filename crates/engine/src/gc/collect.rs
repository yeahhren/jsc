use super::handle;
use super::handle::*;
use super::global::Global;
use super::space::{self, *};
use super::sys;
use super::trace::{trace_env_data, Trace, Tracer};
use crate::env::{Env, EnvData};
use crate::object::{Obj, ObjCell};
use crate::value::Value;
use crate::vm::Vm;
use std::cell::RefCell;
use std::time::Instant;

pub const P_IDLE: u8 = 0;
pub const P_MARK: u8 = 1;
pub const P_SWEEP: u8 = 2;

pub struct Collector {
    pub phase: u8,
    pub remset: Vec<usize>,
    pub gray: Vec<usize>,
    pub regray: Vec<usize>,
    pub partial: Option<(usize, usize)>,
    pub rounds: u32,
    pub ephem: Vec<(usize, Value)>,
    pub sweep: Vec<u32>,
    pub sweep_pos: usize,
    pub stack_hi: usize,
    pub ranges: Vec<(usize, usize)>,
    pub minors: usize,
    pub majors: usize,
    pub old_live: usize,
    pub old_limit: usize,
    pub trace: bool,
    pub verify: bool,
    pub enabled: bool,
    pub slice_us: u64,
    pub pause_total_us: u64,
    pub pause_max_us: u64,
    pub promoted: usize,
    pub malloc_mark: usize,
}

pub static COLL: Global<Collector> = Global::new(Collector {
    phase: P_IDLE,
    remset: Vec::new(),
    gray: Vec::new(),
    regray: Vec::new(),
    partial: None,
    rounds: 0,
    ephem: Vec::new(),
    sweep: Vec::new(),
    sweep_pos: 0,
    stack_hi: 0,
    ranges: Vec::new(),
    minors: 0,
    majors: 0,
    old_live: 0,
    old_limit: 64 << 20,
    trace: false,
    verify: false,
    enabled: true,
    slice_us: 100,
    pause_total_us: 0,
    pause_max_us: 0,
    promoted: 0,
    malloc_mark: 0,
});

pub static mut MARKING: bool = false;

#[inline(always)]
pub fn marking() -> bool {
    unsafe { MARKING }
}

#[inline(always)]
fn coll() -> &'static mut Collector {
    unsafe { &mut *COLL.get() }
}

pub fn init(young_mb: usize, min_old_mb: usize) {
    unsafe {
        let c = coll();
        space::init(young_mb);
        c.stack_hi = sys::stack_high();
        c.old_limit = min_old_mb << 20;
        c.trace = overture_base::log::enabled(overture_base::log::Level::Trace, "gc");
        c.verify = overture_base::options().gc_verify;
        c.enabled = overture_base::options().gc_enabled;
    }
}

#[inline(always)]
pub fn barrier(p: usize) {
    unsafe {
        let h = header(p);
        let f = (*h).flags();
        if f & F_OLD != 0 && (f & F_REMEMBERED == 0 || MARKING) {
            barrier_slow(p);
        }
    }
}

#[cold]
#[inline(never)]
pub fn barrier_slow(p: usize) {
    unsafe {
        let c = coll();
        let h = header(p);
        if !(*h).has(F_REMEMBERED) {
            (*h).set_flag(F_REMEMBERED);
            c.remset.push(p);
        }
        if MARKING && (*h).has(F_MARK) && !(*h).has(F_GRAY) {
            (*h).set_flag(F_GRAY);
            c.regray.push(p);
        }
    }
}

pub fn shade_weak(p: usize) {
    unsafe {
        if !MARKING {
            return;
        }
        let h = header(p);
        if (*h).has(F_OLD) && !(*h).has(F_MARK) {
            (*h).set_flag(F_MARK | F_GRAY);
            coll().gray.push(p);
        }
    }
}

pub fn pending_dead(p: usize) -> bool {
    unsafe {
        let c = coll();
        if c.phase != P_SWEEP {
            return false;
        }
        unswept_dead(header(p))
    }
}

#[inline]
unsafe fn unswept_dead(h: *const Header) -> bool {
    if (*h).has(F_MARK) || !(*h).has(F_OLD) {
        return false;
    }
    let sp = &*SPACE.get();
    let ri = region_index(h as usize);
    ri < sp.regions.len() && sp.regions[ri].flags & RF_UNSWEPT != 0
}

pub fn shade_value(v: &Value) {
    let w = v.to_bits();
    if (w >> crate::value::TAG_SHIFT).wrapping_sub(crate::value::T_STR) < 4 {
        let p = (w & crate::value::PTR_MASK) as usize;
        if space::contains(p) {
            shade_obj(p);
        }
    }
}

pub fn shade_env(w: usize) {
    shade_obj(w & PTR_MASK as usize);
}

#[inline]
pub fn shade_obj(p: usize) {
    unsafe {
        if !MARKING {
            return;
        }
        let h = header(p);
        if (*h).has(F_OLD) && !(*h).has(F_MARK) {
            (*h).set_flag(F_MARK | F_GRAY);
            coll().gray.push(p);
        }
    }
}

unsafe fn trace_cell_minor(p: usize, t: &mut dyn Tracer) {
    let h = header(p);
    match (*h).kind() {
        K_OBJ => {
            let cell = &*(p as *const ObjCell);
            (*cell.data.as_ptr()).trace_minor(t);
        }
        K_ENV => {
            let cell = &*(p as *const RefCell<EnvData>);
            trace_env_data(&*cell.as_ptr(), t);
        }
        K_SYM => crate::symbol::trace_cell(p, t),
        K_STR => crate::string::trace_cell(p, t),
        _ => {}
    }
}

unsafe fn trace_cell(p: usize, t: &mut dyn Tracer) {
    let h = header(p);
    match (*h).kind() {
        K_OBJ => {
            let cell = &*(p as *const ObjCell);
            (*cell.data.as_ptr()).trace(t);
        }
        K_ENV => {
            let cell = &*(p as *const RefCell<EnvData>);
            trace_env_data(&*cell.as_ptr(), t);
        }
        K_SYM => crate::symbol::trace_cell(p, t),
        K_STR => crate::string::trace_cell(p, t),
        _ => {}
    }
}

unsafe fn finalize(p: usize) {
    release_cell(p);
    (*header(p)).set_flag(F_DEAD);
    space::clear_start(p);
}

#[inline(always)]
unsafe fn release_cell(p: usize) {
    let h = header(p);
    match (*h).kind() {
        K_OBJ => {
            let d = (*(p as *mut ObjCell)).data.as_ptr();
            if !(matches!((*d).class, crate::object::Class::Ordinary | crate::object::Class::Array) && (*d).props.release_fast()) {
                std::ptr::drop_in_place(p as *mut ObjCell);
            }
        }
        K_ENV => std::ptr::drop_in_place(p as *mut RefCell<EnvData>),
        K_SYM => crate::symbol::finalize_cell(p),
        K_BIG => crate::bigint::finalize_cell(p),
        K_STR => crate::string::finalize_cell(p),
        _ => {}
    }
    handle::LIVE -= 1;
}

struct Minor<'a> {
    work: &'a mut Vec<usize>,
    surv: &'a mut Vec<usize>,
}

impl Minor<'_> {
    #[inline]
    unsafe fn visit(&mut self, p: usize) {
        let h = header(p);
        if (*h).has(F_OLD | F_MARK) {
            return;
        }
        (*h).set_flag(F_MARK);
        self.work.push(p);
        self.surv.push(p);
    }
}

impl Tracer for Minor<'_> {
    #[inline]
    fn obj(&mut self, o: &Obj) {
        unsafe { self.visit(o.0.addr()) }
    }

    #[inline]
    fn env(&mut self, e: &Env) {
        unsafe { self.visit(e.addr()) }
    }

    fn ephemeron(&mut self, key: &Obj, value: &Value) {
        unsafe { self.visit(key.0.addr()) };
        value.trace(self);
    }

    #[inline]
    fn leaf(&mut self, p: usize) {
        unsafe { self.visit(p) }
    }
}

struct Major {
    ephem_seen: usize,
}

impl Major {
    #[inline]
    unsafe fn visit(&mut self, p: usize) {
        let h = header(p);
        if (*h).has(F_OLD) && !(*h).has(F_MARK) {
            (*h).set_flag(F_MARK | F_GRAY);
            coll().gray.push(p);
        }
    }
}

impl Tracer for Major {
    #[inline]
    fn obj(&mut self, o: &Obj) {
        unsafe { self.visit(o.0.addr()) }
    }

    #[inline]
    fn env(&mut self, e: &Env) {
        unsafe { self.visit(e.addr()) }
    }

    fn ephemeron(&mut self, key: &Obj, value: &Value) {
        unsafe {
            let h = header(key.0.addr());
            if !(*h).has(F_OLD) || (*h).has(F_MARK) {
                value.trace(self);
            } else {
                coll().ephem.push((key.0.addr(), value.clone()));
                self.ephem_seen += 1;
            }
        }
    }

    #[inline]
    fn leaf(&mut self, p: usize) {
        unsafe { self.visit(p) }
    }
}

unsafe fn scan_words(lo: usize, hi: usize, f: &mut dyn FnMut(u64)) {
    let mut p = (lo + 7) & !7;
    while p + 8 <= hi {
        f(*(p as *const u64));
        p += 8;
    }
}

unsafe fn scan_stack(f: &mut dyn FnMut(u64)) {
    let c = coll();
    let mut ctx = sys::Context::new();
    sys::capture(&mut ctx);
    let ctx = std::hint::black_box(&mut ctx);
    let sp = ctx as *mut sys::Context as usize;
    scan_words(sp, c.stack_hi, f);
}

unsafe fn scan_ranges(f: &mut dyn FnMut(u64)) {
    let c = coll();
    for i in 0..c.ranges.len() {
        let (a, n) = c.ranges[i];
        scan_words(a, a + n, &mut |w| {
            if w >> TAG_SHIFT == 0 && space::is_cell_start(w as usize) {
                f(word_of(T_OBJ, w as usize));
            } else {
                f(w);
            }
        });
    }
}

pub fn add_range(addr: usize, len: usize) {
    coll().ranges.push((addr, len));
}

unsafe fn trace_vm_roots(vm: &Vm, t: &mut dyn Tracer, minor: bool) {
    super::roots::trace_vm(vm, t, minor);
    for f in vm.frames.iter() {
        (*f.0).trace(t);
    }
    for o in vm.temp_roots.iter() {
        o.trace(t);
    }
    crate::aot::trace_roots(t);
    super::root::trace(t);
    super::root::trace_perm(t, minor);
    super::roots::trace_caches(t);
}

unsafe fn handle_roots(w: u64, f: &mut dyn FnMut(usize)) {
    if let Some(p) = cell_word(w) {
        f(p);
    } else if w >> TAG_SHIFT == 0 {
        if let Some(p) = space::find_cell(w as usize) {
            f(p);
        }
    }
}

pub unsafe fn minor(vm: &mut Vm) {
    vm.await_callee = 0;
    vm.iter_pool.clear();
    vm.forin_pool.clear();
    let t0 = Instant::now();
    let c = coll();
    space::close_alloc();
    let mut work: Vec<usize> = Vec::new();
    let mut stack_idx: Vec<usize> = Vec::new();
    scan_stack(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    scan_ranges(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    let mut surv = std::mem::take(&mut *std::ptr::addr_of_mut!(SURV));
    surv.clear();
    let mut m = Minor { work: &mut work, surv: &mut surv };
    for i in stack_idx.iter() {
        m.visit(*i);
    }
    trace_vm_roots(vm, &mut m, true);
    crate::coro::trace_dirty(&mut m);
    super::root::trace_minor(&mut m);
    let t_roots = t0.elapsed().as_micros() as u64;
    let remset = std::mem::take(&mut c.remset);
    for &p in remset.iter() {
        if !space::is_cell_start(p) {
            continue;
        }
        let h = header(p);
        (*h).clear_flag(F_REMEMBERED);
        if (*h).has(F_OLD) {
            m.work.push(p);
        }
    }
    while let Some(p) = m.work.pop() {
        trace_cell_minor(p, &mut m);
    }
    let t_trace = t0.elapsed().as_micros() as u64;
    crate::string::purge_atoms(true);
    crate::fast::clear_dead_call_caches(&|p| {
        let h = header(p);
        !(*h).has(F_OLD | F_MARK)
    });
    crate::coro::clear_dirty();
    let promoted = finish_young(&surv, std::mem::replace(&mut *std::ptr::addr_of_mut!(EAGER), false));
    *std::ptr::addr_of_mut!(SURV) = surv;
    c.promoted += promoted;
    c.minors += 1;
    GC_REQUESTED = false;
    let us = t0.elapsed().as_micros() as u64;
    c.pause_total_us += us;
    c.pause_max_us = c.pause_max_us.max(us);
    if c.trace {
        overture_base::log::trace("gc", format_args!("  roots={}us trace={}us", t_roots, t_trace - t_roots));
        overture_base::log::trace("gc", format_args!("minor #{} {}us promoted={}KB old={}MB regions={} handles={}", c.minors, us, promoted >> 10, space::account().1 >> 20, space::used_regions(), space::handle_stats()));
    }
}

static mut SURV: Vec<usize> = Vec::new();
pub static mut EAGER: bool = false;

unsafe fn finish_young(surv: &[usize], eager: bool) -> usize {
    let sp = &mut *SPACE.get();
    for &(a, b) in sp.young.iter() {
        space::clear_starts(a, b);
        let ri = region_index(a);
        let base = region_start(ri);
        sp.lranges[ri].push(((a - base) as u32, (b - base) as u32));
    }
    sp.young.clear();
    let mut promoted = 0usize;
    for &p in surv {
        let h = header(p);
        let unswept = sp.regions[region_index(p)].flags & RF_UNSWEPT != 0;
        (*h).clear_flag(F_MARK | F_REMEMBERED);
        (*h).set_flag(F_OLD);
        if MARKING {
            (*h).set_flag(F_MARK | F_GRAY);
            coll().gray.push(p);
        } else if unswept {
            (*h).set_flag(F_MARK);
        }
        promoted += (*h).size as usize;
        space::set_start(p);
    }
    let old = std::mem::take(&mut sp.lazy);
    for ri in old {
        let r = sp.regions[ri as usize];
        if r.kind == R_FREE || r.flags & RF_LAZY == 0 || r.flags & RF_TOUCHED != 0 {
            continue;
        }
        complete_lazy(ri, true);
    }
    let touched = std::mem::take(&mut sp.touched);
    for &ri in touched.iter() {
        let r = &mut sp.regions[ri as usize];
        r.flags &= !RF_TOUCHED;
        if r.kind == R_FREE {
            continue;
        }
        if sp.lranges[ri as usize].is_empty() {
            r.flags &= !RF_LAZY;
            continue;
        }
        r.flags |= RF_LAZY;
        sp.lazy.push(ri);
    }
    sp.touched = touched;
    sp.touched.clear();
    if eager {
        let all = std::mem::take(&mut sp.lazy);
        for ri in all {
            if sp.regions[ri as usize].flags & RF_LAZY != 0 {
                complete_lazy(ri, true);
            }
        }
    }
    sp.young_bytes = 0;
    sp.old_bytes += promoted;
    promoted
}

pub(crate) unsafe fn complete_lazy(ri: u32, rebuild: bool) {
    let sp = &mut *SPACE.get();
    let start = region_start(ri as usize);
    let ranges = std::mem::take(&mut sp.lranges[ri as usize]);
    sp.regions[ri as usize].flags &= !RF_LAZY;
    let mut covered = 0usize;
    let mut any_live = false;
    let mut found: Vec<(u32, u32)> = Vec::new();
    for &(a, b) in ranges.iter() {
        let (mut off, end) = (a as usize, b as usize);
        covered += end - off;
        let mut run = usize::MAX;
        while off < end {
            let h = (start + off) as *mut Header;
            let size = (*h).size as usize;
            if (*h).has(F_DEAD) || !(*h).has(F_OLD) {
                if !(*h).has(F_DEAD) {
                    release_cell(start + off + HEADER);
                }
                if run == usize::MAX {
                    run = off;
                }
            } else {
                any_live = true;
                if run != usize::MAX {
                    filler(start + run, off - run);
                    if off - run >= MIN_HOLE {
                        found.push((run as u32, off as u32));
                    }
                    run = usize::MAX;
                }
            }
            off += size;
        }
        if run != usize::MAX {
            filler(start + run, end - run);
            if end - run >= MIN_HOLE {
                found.push((run as u32, end as u32));
            }
        }
    }
    if !rebuild {
        return;
    }
    let top = sp.regions[ri as usize].top as usize;
    if !any_live && covered > 0 && covered == top && sp.buf_region != ri {
        release_region(ri);
        return;
    }
    if REGION - top >= MIN_HOLE && !space::tail_owned(ri) {
        found.push((top as u32, REGION as u32));
    }
    if found.is_empty() {
        return;
    }
    sp.holes[ri as usize].extend(found);
    let r = &mut sp.regions[ri as usize];
    if r.flags & RF_QUEUED == 0 {
        r.flags |= RF_QUEUED;
        sp.recycle.push(ri);
    }
}

pub(crate) unsafe fn lazy_next(ri: u32, want: usize) -> Option<(usize, usize, bool)> {
    let sp = &mut *SPACE.get();
    let start = region_start(ri as usize);
    let need = want.max(LAZY_CHUNK);
    let small = want.max(MIN_HOLE);
    while let Some(&(a, b)) = sp.lranges[ri as usize].last() {
        let (mut off, end) = (a as usize, b as usize);
        let mut run = usize::MAX;
        while off < end {
            let h = (start + off) as *mut Header;
            let size = (*h).size as usize;
            if (*h).has(F_DEAD) || !(*h).has(F_OLD) {
                if !(*h).has(F_DEAD) {
                    release_cell(start + off + HEADER);
                }
                if run == usize::MAX {
                    run = off;
                }
                off += size;
                if off - run >= need {
                    *sp.lranges[ri as usize].last_mut().unwrap() = (off as u32, end as u32);
                    return Some((start + run, start + off, false));
                }
            } else {
                if run != usize::MAX {
                    if off - run >= small {
                        *sp.lranges[ri as usize].last_mut().unwrap() = (off as u32, end as u32);
                        return Some((start + run, start + off, false));
                    }
                    filler(start + run, off - run);
                    run = usize::MAX;
                }
                off += size;
            }
        }
        sp.lranges[ri as usize].pop();
        if run != usize::MAX {
            if end == sp.regions[ri as usize].top as usize && !space::tail_owned(ri) {
                sp.regions[ri as usize].top = run as u32;
                if REGION - run >= want {
                    return Some((start + run, start + REGION, true));
                }
                continue;
            }
            if end - run >= small {
                return Some((start + run, start + end, false));
            }
            filler(start + run, end - run);
        }
    }
    let r = &mut sp.regions[ri as usize];
    r.flags &= !RF_LAZY;
    let top = r.top as usize;
    if REGION - top >= want && !space::tail_owned(ri) {
        return Some((start + top, start + REGION, true));
    }
    None
}

pub unsafe fn start_major(vm: &mut Vm) {
    vm.await_callee = 0;
    vm.iter_pool.clear();
    vm.forin_pool.clear();
    let c = coll();
    c.gray.clear();
    c.regray.clear();
    c.partial = None;
    c.rounds = 0;
    c.ephem.clear();
    MARKING = true;
    c.phase = P_MARK;
    let mut stack_idx: Vec<usize> = Vec::new();
    scan_stack(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    scan_ranges(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    let mut m = Major { ephem_seen: 0 };
    for i in stack_idx.iter() {
        m.visit(*i);
    }
    trace_vm_roots(vm, &mut m, false);
    if c.trace {
        overture_base::log::trace("gc", format_args!("major start gray={}", c.gray.len()));
    }
}

const CHUNK: usize = 8192;

unsafe fn scan_elems_chunk(p: usize, from: usize, m: &mut Major) -> Option<usize> {
    let cell = &*(p as *const ObjCell);
    let d = &*cell.data.as_ptr();
    let Some(vs) = d.props.elems().vals() else {
        return None;
    };
    if from >= vs.len() {
        return None;
    }
    let end = (from + CHUNK).min(vs.len());
    for v in &vs[from..end] {
        super::trace::trace_word(m, v.to_bits());
    }
    if end < vs.len() {
        Some(end)
    } else {
        None
    }
}

unsafe fn drain(budget_us: u64, m: &mut Major) -> bool {
    let c = coll();
    let t0 = Instant::now();
    let mut n = 0u32;
    loop {
        if let Some((pidx, off)) = c.partial.take() {
            if let Some(next) = scan_elems_chunk(pidx, off, m) {
                c.partial = Some((pidx, next));
            }
            if budget_us != 0 && t0.elapsed().as_micros() as u64 >= budget_us {
                return false;
            }
            continue;
        }
        let Some(p) = c.gray.pop() else { break };
        let h = header(p);
        (*h).clear_flag(F_GRAY);
        let big = (*h).kind() == K_OBJ && {
            let cell = &*(p as *const ObjCell);
            (*cell.data.as_ptr()).props.elems().vals().map_or(false, |v| v.len() > CHUNK)
        };
        if big {
            let cell = &*(p as *const ObjCell);
            let d = &*cell.data.as_ptr();
            d.proto.trace(m);
            d.props.for_each_cell_props_pub(&mut |w| super::trace::trace_word(m, w));
            d.class.trace(m);
            if let Some(next) = scan_elems_chunk(p, 0, m) {
                c.partial = Some((p, next));
            }
        } else {
            trace_cell(p, m);
        }
        n += 1;
        if (n & 63 == 0 || big) && budget_us != 0 && t0.elapsed().as_micros() as u64 >= budget_us {
            return false;
        }
    }
    true
}

unsafe fn finish_marking(vm: &mut Vm) {
    let c = coll();
    EAGER = true;
    minor(vm);
    let mut stack_idx: Vec<usize> = Vec::new();
    scan_stack(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    scan_ranges(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    let mut m = Major { ephem_seen: 0 };
    for i in stack_idx.iter() {
        m.visit(*i);
    }
    trace_vm_roots(vm, &mut m, false);
    let rg = std::mem::take(&mut c.regray);
    for i in rg {
        c.gray.push(i);
    }
    drain(0, &mut m);
    loop {
        let pending = std::mem::take(&mut c.ephem);
        let mut progressed = false;
        for (k, v) in pending {
            let h = header(k);
            if !space::is_cell_start(k) || !(*h).has(F_OLD) || (*h).has(F_MARK) {
                v.trace(&mut m);
                progressed = true;
            } else {
                c.ephem.push((k, v));
            }
        }
        drain(0, &mut m);
        if !progressed {
            break;
        }
    }
    c.ephem.clear();
    crate::string::purge_atoms(false);
    crate::fast::clear_dead_call_caches(&|p| {
        let h = header(p);
        (*h).has(F_OLD) && !(*h).has(F_MARK)
    });
    MARKING = false;
    let sp = &mut *SPACE.get();
    c.sweep.clear();
    for i in 0..sp.regions.len().min(sp.committed_regions + 1) {
        if sp.regions[i].kind != R_FREE {
            sp.regions[i].flags |= RF_UNSWEPT;
            c.sweep.push(i as u32);
        }
    }
    c.sweep_pos = 0;
    c.old_live = 0;
    c.phase = P_SWEEP;
}

unsafe fn sweep_step(budget_us: u64) -> bool {
    let c = coll();
    let t0 = Instant::now();
    space::close_alloc();
    while c.sweep_pos < c.sweep.len() {
        let ri = c.sweep[c.sweep_pos];
        c.sweep_pos += 1;
        let sp = &mut *SPACE.get();
        if sp.regions[ri as usize].kind == R_FREE || sp.regions[ri as usize].flags & RF_UNSWEPT == 0 {
            continue;
        }
        if sp.regions[ri as usize].flags & RF_LAZY != 0 {
            complete_lazy(ri, false);
        }
        let mut live = 0usize;
        let mut freed = 0usize;
        for_each_cell(ri, |cp, h| {
            if h.has(F_DEAD) {
                return;
            }
            let size = h.size as usize;
            if !h.has(F_OLD) {
                live += size;
            } else if h.has(F_MARK) {
                h.clear_flag(F_MARK | F_GRAY);
                live += size;
            } else {
                freed += size;
                finalize(cp as usize);
            }
        });
        sp.regions[ri as usize].flags &= !RF_UNSWEPT;
        c.old_live += live;
        sp.old_bytes = sp.old_bytes.saturating_sub(freed);
        if rebuild_holes(ri) == 0 {
            release_region(ri);
        }
        if budget_us != 0 && t0.elapsed().as_micros() as u64 >= budget_us {
            return false;
        }
    }
    true
}

unsafe fn end_cycle() {
    let c = coll();
    c.phase = P_IDLE;
    if c.verify {
        verify_heap("post-major");
    }
    c.majors += 1;
    c.old_limit = ((c.old_live + super::malloc_bytes()) * 2).max(64 << 20);
    let sp = &mut *SPACE.get();
    sp.old_bytes = c.old_live;
    let keep = 64 + sp.used_regions / 8;
    let trimmed = space::trim(keep);
    super::trim_malloc();
    if c.trace && trimmed != 0 {
        overture_base::log::trace("gc", format_args!("trim decommitted={}MB", (trimmed << space::REGION_SHIFT) >> 20));
    }
    if c.trace {
        overture_base::log::trace("gc", format_args!("major end live={}MB limit={}MB regions={}", c.old_live >> 20, c.old_limit >> 20, sp.used_regions));
    }
}

pub unsafe fn step(vm: &mut Vm) {
    vm.await_callee = 0;
    vm.iter_pool.clear();
    vm.forin_pool.clear();
    let c = coll();
    let t0 = Instant::now();
    match c.phase {
        P_MARK => {
            let mut m = Major { ephem_seen: 0 };
            let done = drain(c.slice_us, &mut m);
            if done {
                if c.rounds < 4 && c.regray.len() > 16 {
                    c.rounds += 1;
                    let rg = std::mem::take(&mut c.regray);
                    c.gray.extend(rg);
                } else {
                    finish_marking(vm);
                }
            }
        }
        P_SWEEP => {
            if sweep_step(c.slice_us) {
                end_cycle();
            }
        }
        _ => {}
    }
    let us = t0.elapsed().as_micros() as u64;
    c.pause_total_us += us;
    c.pause_max_us = c.pause_max_us.max(us);
    if c.trace && us > 1500 {
        overture_base::log::trace("gc", format_args!("slow slice phase={} {}us", c.phase, us));
    }
}

struct Verify {
    holder: usize,
    old: bool,
    remembered: bool,
    errors: usize,
    label: &'static str,
    extra: rustc_hash::FxHashSet<usize>,
}

struct Collect(rustc_hash::FxHashSet<usize>);

impl Tracer for Collect {
    fn obj(&mut self, o: &Obj) {
        self.0.insert(o.0.addr());
    }

    fn env(&mut self, e: &Env) {
        self.0.insert(e.addr());
    }

    fn ephemeron(&mut self, key: &Obj, value: &Value) {
        self.0.insert(key.0.addr());
        value.trace(self);
    }

    fn leaf(&mut self, p: usize) {
        self.0.insert(p);
    }
}

impl Verify {
    unsafe fn check(&mut self, p: usize) {
        let bad = |s: &mut Verify, why: &str| {
            s.errors += 1;
            if s.errors <= 10 {
                let hp = s.holder;
                let desc = if (*header(hp)).kind() == K_OBJ {
                    let cell = &*(hp as *const ObjCell);
                    let d = &*cell.data.as_ptr();
                    let cn = match &d.class {
                        crate::object::Class::Ordinary => "ordinary",
                        crate::object::Class::Array => "array",
                        crate::object::Class::Function(_) => "function",
                        _ => "other",
                    };
                    let isproto = d.proto.as_ref().map(|q| q.0.addr() == p).unwrap_or(false);
                    format!("{} proto={} props={} elems={}", cn, isproto, d.props.len(), d.props.elems().len())
                } else {
                    "env".to_string()
                };
                overture_base::log::error("gc", format_args!("verify:{}] holder {:#x} ({}) -> child {:#x}: {}", s.label, s.holder, desc, p, why));
            }
        };
        if kind_of(p) == space::R_FREE {
            bad(self, "child payload in free region");
            return;
        }
        if !space::is_cell_start(p) {
            bad(self, "child is not a live cell start");
            return;
        }
        let h = header(p);
        if (*h).has(F_DEAD) {
            bad(self, "child flagged dead");
            return;
        }
        if self.old && !self.remembered && !(*h).has(F_OLD) && !self.extra.contains(&p) {
            let why = format!("old holder not remembered points to young child (child flags={:#x} holder_flags={:#x} child_ck={} region_kind={} holder_region_kind={} holder_region={})", (*h).flags(), (*header(self.holder)).flags(), (*h).kind(), kind_of(p), kind_of(self.holder), super::space::region_index(self.holder));
            bad(self, &why);
        }
    }
}

impl Tracer for Verify {
    fn obj(&mut self, o: &Obj) {
        unsafe { self.check(o.0.addr()) }
    }

    fn env(&mut self, e: &Env) {
        unsafe { self.check(e.addr()) }
    }

    fn ephemeron(&mut self, key: &Obj, value: &Value) {
        unsafe { self.check(key.0.addr()) };
        value.trace(self);
    }

    fn leaf(&mut self, p: usize) {
        unsafe { self.check(p) }
    }
}

pub unsafe fn verify_heap(label: &'static str) {
    let c = coll();
    space::close_alloc();
    let sp = &*SPACE.get();
    let mut x = Collect(Default::default());
    crate::coro::trace_dirty(&mut x);
    super::root::trace_shared(&mut x);
    let mut v = Verify { holder: 0, old: false, remembered: false, errors: 0, label, extra: x.0 };
    let n = sp.regions.len().min(sp.committed_regions + 1);
    let mut cells = 0usize;
    let mut stale = 0usize;
    for ri in 0..n {
        if sp.regions[ri].kind == space::R_FREE {
            continue;
        }
        for_each_cell(ri as u32, |_p, h| {
            if h.has(F_DEAD) {
                return;
            }
            let idx = _p as usize;
            if !space::is_cell_start(idx) {
                if !space::lazy_dead(idx, h) {
                    stale += 1;
                }
                return;
            }
            if c.phase == P_SWEEP && unswept_dead(h) {
                return;
            }
            v.holder = idx;
            v.old = h.has(F_OLD);
            v.remembered = h.has(F_REMEMBERED);
            cells += 1;
            trace_cell(idx, &mut v);
            if v.old && (*header_of(_p)).kind() == K_OBJ {
                let d = &*(*(_p as *const ObjCell)).data.as_ptr();
                let e = d.props.elems();
                if let Some(vs) = e.vals() {
                    let lim = e.lo().min(vs.len());
                    for x in &vs[..lim] {
                        let xw = x.to_bits();
                        let xp = (xw & crate::value::PTR_MASK) as usize;
                        if (xw >> crate::value::TAG_SHIFT).wrapping_sub(crate::value::T_STR) < 4 && space::contains(xp) {
                            let ch = header(xp);
                            if !(*ch).has(F_OLD) {
                                v.errors += 1;
                                if v.errors <= 10 {
                                    overture_base::log::error("gc", format_args!("verify:{}] holder {:#x} elems below lo={} has young child {:#x}", label, idx, e.lo(), xp));
                                }
                            }
                        }
                    }
                }
            }
        });
    }
    if v.errors != 0 || stale != 0 {
        overture_base::log::error("gc", format_args!("verify:{}] {} errors in {} cells ({} stale)", label, v.errors, cells, stale));
        std::process::abort();
    }
}

pub fn poll(vm: &mut Vm) {
    unsafe {
        let c = coll();
        if !c.enabled {
            return;
        }
        if c.stack_hi == 0 {
            c.stack_hi = sys::stack_high();
        }
        if c.verify && overture_base::options().gc_verify_tick {
            verify_heap("tick");
        }
        let mut want = space::requested();
        if !want {
            let m = super::malloc_bytes();
            let budget = (*SPACE.get()).young_budget;
            if m > c.malloc_mark + 4 * budget {
                want = true;
            }
        }
        if want {
            if !space::requested() {
                EAGER = true;
            }
            if c.verify {
                verify_heap("pre-minor");
            }
            minor(vm);
            c.malloc_mark = super::malloc_bytes();
            if c.verify {
                verify_heap("post-minor");
            }
            if c.phase == P_IDLE && heap_size() >= c.old_limit {
                start_major(vm);
            } else {
                let mut n = 0;
                while c.phase != P_IDLE && n < 8 {
                    step_paced(vm);
                    n += 1;
                }
            }
            return;
        }
        if c.phase != P_IDLE {
            step_paced(vm);
        }
    }
}

fn heap_size() -> usize {
    space::old_footprint() + super::malloc_bytes()
}

unsafe fn step_paced(vm: &mut Vm) {
    let c = coll();
    let over = heap_size().saturating_sub(c.old_limit);
    if over == 0 {
        step(vm);
        return;
    }
    let base = c.slice_us;
    let scale = 1 + (over * 8 / c.old_limit.max(1)).min(40) as u64;
    c.slice_us = base * scale;
    step(vm);
    c.slice_us = base;
}

pub fn heap_stats() -> (usize, usize, usize) {
    let (young, old) = space::account();
    let total = space::used_regions() << space::REGION_SHIFT;
    (young + old, total, super::malloc_bytes())
}

pub fn collect_full(vm: &mut Vm) {
    vm.await_callee = 0;
    vm.iter_pool.clear();
    vm.forin_pool.clear();
    unsafe {
        let c = coll();
        if c.phase == P_IDLE {
            start_major(vm);
        }
        let mut guard = 0;
        while c.phase != P_IDLE && guard < 1_000_000 {
            step(vm);
            guard += 1;
        }
    }
}

pub fn stats() -> (usize, usize, u64, u64) {
    let c = coll();
    (c.minors, c.majors, c.pause_total_us, c.pause_max_us)
}
