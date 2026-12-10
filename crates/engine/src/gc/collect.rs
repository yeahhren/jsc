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
pub const P_EVAC: u8 = 3;

pub struct Collector {
    pub phase: u8,
    pub remset: Vec<u32>,
    pub gray: Vec<u32>,
    pub regray: Vec<u32>,
    pub partial: Option<(u32, usize)>,
    pub rounds: u32,
    pub retained: Vec<u32>,
    pub ephem: Vec<(u32, Value)>,
    pub sweep: Vec<u32>,
    pub sweep_pos: usize,
    pub evac: Vec<u32>,
    pub evac_pos: usize,
    pub evac_cell: usize,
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
}

pub static COLL: Global<Collector> = Global::new(Collector {
    phase: P_IDLE,
    remset: Vec::new(),
    gray: Vec::new(),
    regray: Vec::new(),
    partial: None,
    rounds: 0,
    retained: Vec::new(),
    ephem: Vec::new(),
    sweep: Vec::new(),
    sweep_pos: 0,
    evac: Vec::new(),
    evac_pos: 0,
    evac_cell: 0,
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
pub fn barrier(idx: u32) {
    unsafe {
        let h = header(idx);
        let f = (*h).flags();
        if f & F_OLD != 0 && (f & F_REMEMBERED == 0 || MARKING) {
            barrier_slow(idx);
        }
    }
}

#[cold]
#[inline(never)]
pub fn barrier_slow(idx: u32) {
    unsafe {
        let c = coll();
        let h = header(idx);
        if !(*h).has(F_REMEMBERED) {
            (*h).set_flag(F_REMEMBERED);
            c.remset.push(idx);
        }
        if MARKING && (*h).has(F_MARK) && !(*h).has(F_GRAY) {
            (*h).set_flag(F_GRAY);
            c.regray.push(idx);
        }
    }
}

pub fn shade_weak(idx: u32) {
    unsafe {
        if !MARKING {
            return;
        }
        let h = header(idx);
        if (*h).has(F_OLD) && !(*h).has(F_MARK) {
            (*h).set_flag(F_MARK | F_GRAY);
            coll().gray.push(idx);
        }
    }
}

pub fn pending_dead(idx: u32) -> bool {
    unsafe {
        let c = coll();
        if c.phase != P_SWEEP {
            return false;
        }
        unswept_dead(header(idx))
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
    if let Some(o) = v.as_object() {
        shade_obj(o.0.idx());
    }
}

#[inline]
pub fn shade_obj(idx: u32) {
    unsafe {
        if !MARKING {
            return;
        }
        let h = header(idx);
        if (*h).has(F_OLD) && !(*h).has(F_MARK) {
            (*h).set_flag(F_MARK | F_GRAY);
            coll().gray.push(idx);
        }
    }
}

unsafe fn trace_cell_minor(idx: u32, t: &mut dyn Tracer) {
    let p = payload(idx);
    let h = header_of(p);
    match (*h).kind() {
        K_OBJ => {
            let cell = &*(p as *const ObjCell);
            (*cell.data.as_ptr()).trace_minor(t);
        }
        K_ENV => {
            let cell = &*(p as *const RefCell<EnvData>);
            trace_env_data(&*cell.as_ptr(), t);
        }
        _ => {}
    }
}

unsafe fn trace_cell(idx: u32, t: &mut dyn Tracer) {
    let p = payload(idx);
    let h = header_of(p);
    match (*h).kind() {
        K_OBJ => {
            let cell = &*(p as *const ObjCell);
            (*cell.data.as_ptr()).trace(t);
        }
        K_ENV => {
            let cell = &*(p as *const RefCell<EnvData>);
            trace_env_data(&*cell.as_ptr(), t);
        }
        _ => {}
    }
}

unsafe fn finalize(idx: u32) {
    let p = payload(idx);
    let h = header_of(p);
    match (*h).kind() {
        K_OBJ => std::ptr::drop_in_place(p as *mut ObjCell),
        K_ENV => std::ptr::drop_in_place(p as *mut RefCell<EnvData>),
        _ => {}
    }
    (*h).set_flag(F_DEAD);
    handle::free(idx);
}

unsafe fn relocate(kind: u8, np: *mut u8) {
    if kind == K_OBJ {
        crate::objref::relocate_cell(np);
    }
}

struct Minor<'a> {
    work: &'a mut Vec<u32>,
}

impl Minor<'_> {
    #[inline]
    unsafe fn visit(&mut self, idx: u32) {
        let p = payload(idx);
        let a = p as usize;
        let sp = &mut *SPACE.get();
        let ri = a.wrapping_sub(sp.base) >> REGION_SHIFT;
        if ri >= sp.regions.len() {
            return;
        }
        let r = sp.regions.get_unchecked_mut(ri);
        if r.kind != R_YOUNG {
            return;
        }
        let h = header_of(p);
        if (*h).has(F_MARK) {
            return;
        }
        (*h).set_flag(F_MARK);
        r.live += (*h).size as u32;
        self.work.push(idx);
    }
}

impl Tracer for Minor<'_> {
    #[inline]
    fn obj(&mut self, o: &Obj) {
        unsafe { self.visit(o.0.idx()) }
    }

    #[inline]
    fn env(&mut self, e: &Env) {
        unsafe { self.visit(e.idx()) }
    }

    fn ephemeron(&mut self, key: &Obj, value: &Value) {
        unsafe { self.visit(key.0.idx()) };
        value.trace(self);
    }
}

struct Major {
    ephem_seen: usize,
}

static mut MARKBITS: Vec<u64> = Vec::new();

#[inline(always)]
unsafe fn mark_bits() -> &'static mut Vec<u64> {
    &mut *std::ptr::addr_of_mut!(MARKBITS)
}

impl Major {
    #[inline]
    unsafe fn visit(&mut self, idx: u32) {
        let bits = mark_bits();
        let w = (idx >> 6) as usize;
        let bit = 1u64 << (idx & 63);
        if w < bits.len() {
            let slot = bits.get_unchecked_mut(w);
            if *slot & bit != 0 {
                return;
            }
            *slot |= bit;
        }
        let h = header(idx);
        if (*h).has(F_OLD) && !(*h).has(F_MARK) {
            (*h).set_flag(F_MARK | F_GRAY);
            coll().gray.push(idx);
        }
    }
}

impl Tracer for Major {
    #[inline]
    fn obj(&mut self, o: &Obj) {
        unsafe { self.visit(o.0.idx()) }
    }

    #[inline]
    fn env(&mut self, e: &Env) {
        unsafe { self.visit(e.idx()) }
    }

    fn ephemeron(&mut self, key: &Obj, value: &Value) {
        unsafe {
            let h = header(key.0.idx());
            if !(*h).has(F_OLD) || (*h).has(F_MARK) {
                value.trace(self);
            } else {
                coll().ephem.push((key.0.idx(), value.clone()));
                self.ephem_seen += 1;
            }
        }
    }
}

trait Roots {
    fn word(&mut self, w: u64);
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
            if let Some((_, idx)) = is_handle_word(w) {
                f(((T_OBJ << TAG_SHIFT) | idx as u64) as u64);
                return;
            }
            let a = w as usize;
            if a & 15 == 0 && space::contains(a) && a >= space::region_start(space::region_index(a)) + HEADER {
                let h = header_of(a as *mut u8);
                let idx = (*h).idx();
                if is_live_index(idx) && payload(idx) as usize == a {
                    f(((T_OBJ << TAG_SHIFT) | idx as u64) as u64);
                }
            }
        });
    }
}

unsafe fn pin_raw(w: u64) {
    let a = w as usize;
    if a < 0x1_0000 {
        return;
    }
    let sp = &mut *SPACE.get();
    let i = a.wrapping_sub(sp.base) >> REGION_SHIFT;
    if i < sp.regions.len() && sp.regions[i].kind != R_FREE {
        sp.regions[i].flags |= RF_PINNED;
    }
}

unsafe fn clear_pins() {
    let sp = &mut *SPACE.get();
    let n = sp.committed_regions.min(sp.regions.len());
    for r in sp.regions[..n].iter_mut() {
        r.flags &= !RF_PINNED;
    }
}

pub fn add_range(addr: usize, len: usize) {
    coll().ranges.push((addr, len));
}

unsafe fn trace_vm_roots(vm: &Vm, t: &mut dyn Tracer) {
    super::roots::trace_vm(vm, t);
    for f in vm.frames.iter() {
        (*f.0).trace(t);
    }
    for o in vm.temp_roots.iter() {
        o.trace(t);
    }
    crate::aot::trace_roots(t);
}

unsafe fn handle_roots(w: u64, f: &mut dyn FnMut(u32)) {
    if let Some((_, idx)) = is_handle_word(w) {
        f(idx);
    } else {
        pin_raw(w);
    }
}

pub unsafe fn minor(vm: &mut Vm) {
    let t0 = Instant::now();
    let c = coll();
    clear_pins();
    let mut work: Vec<u32> = Vec::new();
    let mut stack_idx: Vec<u32> = Vec::new();
    scan_stack(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    scan_ranges(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    if c.phase == P_IDLE || c.phase == P_MARK {
        reclaim_retained();
    }
    let mut m = Minor { work: &mut work };
    for i in stack_idx.iter() {
        m.visit(*i);
    }
    trace_vm_roots(vm, &mut m);
    let t_roots = t0.elapsed().as_micros() as u64;
    let remset = std::mem::take(&mut c.remset);
    for idx in remset.iter() {
        if !is_live_index(*idx) {
            continue;
        }
        let h = header(*idx);
        (*h).clear_flag(F_REMEMBERED);
        if (*h).has(F_OLD) {
            m.work.push(*idx);
        }
    }
    while let Some(idx) = m.work.pop() {
        trace_cell_minor(idx, &mut m);
    }
    let t_trace = t0.elapsed().as_micros() as u64;
    let promoted = finish_young();
    c.promoted += promoted;
    c.minors += 1;
    GC_REQUESTED = false;
    let us = t0.elapsed().as_micros() as u64;
    c.pause_total_us += us;
    c.pause_max_us = c.pause_max_us.max(us);
    if c.trace {
        overture_base::log::trace("gc", format_args!("  roots={}us trace={}us", t_roots, t_trace - t_roots));
        overture_base::log::trace("gc", format_args!("minor #{} {}us promoted={}KB old={}MB handles={}", c.minors, us, promoted >> 10, space::account().1 >> 20, space::handle_stats()));
    }
}

unsafe fn reclaim_retained() {
    let c = coll();
    if c.retained.is_empty() {
        return;
    }
    let sp = &mut *SPACE.get();
    let list = std::mem::take(&mut c.retained);
    for ri in list {
        let r = &sp.regions[ri as usize];
        if r.kind != R_OLD {
            continue;
        }
        if r.flags & RF_PINNED != 0 {
            c.retained.push(ri);
            continue;
        }
        let mut all_moved = true;
        for_each_cell(ri, |p, h| {
            if h.has(F_DEAD) {
                return;
            }
            let idx = h.idx();
            if *base().add(idx as usize) != p as u64 {
                return;
            }
            let busy = if h.kind() == K_OBJ {
                (*(p as *const ObjCell)).data.try_borrow_mut().is_err()
            } else {
                (*(p as *const RefCell<EnvData>)).try_borrow_mut().is_err()
            };
            if busy {
                all_moved = false;
                return;
            }
            let size = h.size as usize;
            let np = alloc_old(size);
            std::ptr::copy_nonoverlapping(h as *const Header as *const u8, np, size);
            let npayload = np.add(HEADER);
            set_payload(idx, npayload);
            relocate((*(np as *mut Header)).kind(), npayload);
            h.set_flag(F_DEAD);
        });
        if all_moved {
            release_region(ri);
        } else {
            c.retained.push(ri);
        }
    }
}

unsafe fn finish_young() -> usize {
    let sp = &mut *SPACE.get();
    let n = sp.regions.len().min(sp.committed_regions + 1);
    let mut todo: Vec<u32> = Vec::new();
    for i in 0..n {
        if sp.regions[i].kind == R_YOUNG {
            todo.push(i as u32);
        }
    }
    sp.young_cur = u32::MAX;
    let mut promoted = 0usize;
    for ri in todo {
        let reg = sp.regions[ri as usize];
        let pinned = reg.flags & RF_PINNED != 0;
        if !pinned && (reg.live as usize) * 2 < reg.top as usize {
            for_each_cell(ri, |p, h| {
                if h.has(F_DEAD) {
                    return;
                }
                let idx = h.idx();
                if *base().add(idx as usize) != p as u64 {
                    return;
                }
                if h.has(F_MARK) {
                    let size = h.size as usize;
                    let np = alloc_old(size);
                    std::ptr::copy_nonoverlapping(h as *const Header as *const u8, np, size);
                    let nh = np as *mut Header;
                    (*nh).clear_flag(F_REMEMBERED | F_MARK | F_GRAY);
                    (*nh).set_flag(F_OLD);
                    if MARKING {
                        (*nh).set_flag(F_MARK | F_GRAY);
                        coll().gray.push(idx);
                    }
                    let npayload = np.add(HEADER);
                    set_payload(idx, npayload);
                    relocate((*nh).kind(), npayload);
                    promoted += size;
                } else {
                    finalize(idx);
                }
            });
            release_region(ri);
            continue;
        }
        let mut live = 0u32;
        for_each_cell(ri, |p, h| {
            if h.has(F_DEAD) {
                return;
            }
            let idx = h.idx();
            let cur = *base().add(idx as usize);
            if cur != p as u64 {
                return;
            }
            if h.has(F_MARK) {
                h.clear_flag(F_MARK);
                h.clear_flag(F_REMEMBERED);
                h.set_flag(F_OLD);
                if MARKING {
                    h.set_flag(F_MARK | F_GRAY);
                    coll().gray.push(idx);
                }
                live += h.size as u32;
            } else {
                finalize(idx);
            }
        });
        promoted += live as usize;
        if live == 0 {
            release_region(ri);
        } else {
            if pinned {
                coll().retained.push(ri);
            }
            let r = &mut sp.regions[ri as usize];
            r.kind = R_OLD;
            r.flags = 0;
            r.live = live;
            sp.young_regions -= 1;
            sp.old_regions += 1;
        }
    }
    promoted
}

pub unsafe fn start_major(vm: &mut Vm) {
    let c = coll();
    clear_pins();
    c.gray.clear();
    c.regray.clear();
    c.partial = None;
    c.rounds = 0;
    c.ephem.clear();
    {
        let bits = mark_bits();
        bits.clear();
        bits.resize(((*handle::HANDLES.get()).next as usize >> 6) + 1, 0);
    }
    MARKING = true;
    c.phase = P_MARK;
    let mut stack_idx: Vec<u32> = Vec::new();
    scan_stack(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    scan_ranges(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    let mut m = Major { ephem_seen: 0 };
    for i in stack_idx.iter() {
        m.visit(*i);
    }
    trace_vm_roots(vm, &mut m);
    if c.trace {
        overture_base::log::trace("gc", format_args!("major start gray={}", c.gray.len()));
    }
}

const CHUNK: usize = 8192;

unsafe fn scan_elems_chunk(idx: u32, from: usize, m: &mut Major) -> Option<usize> {
    let p = payload(idx);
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
        if let Some(o) = v.as_object() {
            m.visit(o.0.idx());
        }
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
        let Some(idx) = c.gray.pop() else { break };
        let h = header(idx);
        (*h).clear_flag(F_GRAY);
        let big = (*h).kind() == K_OBJ && {
            let cell = &*(payload(idx) as *const ObjCell);
            (*cell.data.as_ptr()).props.elems().vals().map_or(false, |v| v.len() > CHUNK)
        };
        if big {
            let cell = &*(payload(idx) as *const ObjCell);
            let d = &*cell.data.as_ptr();
            d.proto.trace(m);
            d.props.for_each_obj_props_pub(&mut |o| m.visit(o.0.idx()));
            d.class.trace(m);
            if let Some(next) = scan_elems_chunk(idx, 0, m) {
                c.partial = Some((idx, next));
            }
        } else {
            trace_cell(idx, m);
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
    minor(vm);
    let mut stack_idx: Vec<u32> = Vec::new();
    clear_pins();
    scan_stack(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    scan_ranges(&mut |w| handle_roots(w, &mut |i| stack_idx.push(i)));
    let mut m = Major { ephem_seen: 0 };
    for i in stack_idx.iter() {
        m.visit(*i);
    }
    trace_vm_roots(vm, &mut m);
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
            if !(*h).has(F_OLD) || (*h).has(F_MARK) || !handle::is_live_index(k) {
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
    MARKING = false;
    let sp = &mut *SPACE.get();
    sp.old_cur = u32::MAX;
    c.sweep.clear();
    for i in 0..sp.regions.len().min(sp.committed_regions + 1) {
        if sp.regions[i].kind == R_OLD {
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
    while c.sweep_pos < c.sweep.len() {
        let ri = c.sweep[c.sweep_pos];
        c.sweep_pos += 1;
        let mut live = 0u32;
        for_each_cell(ri, |_p, h| {
            if h.has(F_DEAD) {
                return;
            }
            if h.has(F_MARK) {
                h.clear_flag(F_MARK | F_GRAY);
                live += h.size as u32;
            } else {
                finalize(h.idx());
            }
        });
        let sp = &mut *SPACE.get();
        sp.regions[ri as usize].live = live;
        sp.regions[ri as usize].flags &= !RF_UNSWEPT;
        c.old_live += live as usize;
        if live == 0 {
            release_region(ri);
        }
        if budget_us != 0 && t0.elapsed().as_micros() as u64 >= budget_us {
            return false;
        }
    }
    true
}

unsafe fn start_evac() {
    let c = coll();
    let sp = &mut *SPACE.get();
    c.evac.clear();
    for ri in c.sweep.iter() {
        let r = &sp.regions[*ri as usize];
        if r.kind == R_OLD && (r.live as usize) < REGION / 2 && (*ri != sp.old_cur) {
            c.evac.push(*ri);
        }
    }
    c.evac_pos = 0;
    c.evac_cell = 0;
    if c.evac.is_empty() {
        end_cycle();
    } else {
        c.phase = P_EVAC;
    }
}

unsafe fn end_cycle() {
    let c = coll();
    c.phase = P_IDLE;
    if c.verify {
        verify_heap("post-major");
    }
    c.majors += 1;
    c.old_limit = (c.old_live * 2).max(64 << 20);
    let sp = &mut *SPACE.get();
    c.old_live = sp.old_regions << REGION_SHIFT;
    if c.trace {
        overture_base::log::trace("gc", format_args!("major end live={}MB limit={}MB regions={}", c.old_live >> 20, c.old_limit >> 20, sp.old_regions));
    }
}

unsafe fn evac_step(vm: &mut Vm, budget_us: u64) -> bool {
    let c = coll();
    clear_pins();
    scan_stack(&mut |w| pin_raw(w));
    let _ = vm;
    let t0 = Instant::now();
    let sp = &mut *SPACE.get();
    while c.evac_pos < c.evac.len() {
        let ri = c.evac[c.evac_pos];
        if sp.regions[ri as usize].flags & RF_PINNED != 0 || sp.regions[ri as usize].kind != R_OLD {
            c.evac_pos += 1;
            continue;
        }
        let mut all_moved = true;
        let mut n = 0u32;
        for_each_cell(ri, |p, h| {
            if h.has(F_DEAD) {
                return;
            }
            let idx = h.idx();
            if *base().add(idx as usize) != p as u64 {
                return;
            }
            let busy = if h.kind() == K_OBJ {
                (*(p as *const ObjCell)).data.try_borrow_mut().is_err()
            } else {
                (*(p as *const RefCell<EnvData>)).try_borrow_mut().is_err()
            };
            if busy {
                all_moved = false;
                return;
            }
            let size = h.size as usize;
            let np = alloc_old(size);
            std::ptr::copy_nonoverlapping(h as *const Header as *const u8, np, size);
            let nh = np as *mut Header;
            let npayload = np.add(HEADER);
            set_payload(idx, npayload);
            relocate((*nh).kind(), npayload);
            h.set_flag(F_DEAD);
            n += 1;
        });
        c.evac_pos += 1;
        if all_moved {
            release_region(ri);
        }
        if budget_us != 0 && t0.elapsed().as_micros() as u64 >= budget_us {
            return c.evac_pos >= c.evac.len();
        }
    }
    true
}

pub unsafe fn step(vm: &mut Vm) {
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
                start_evac();
            }
        }
        P_EVAC => {
            if evac_step(vm, c.slice_us) {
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
    holder: u32,
    old: bool,
    remembered: bool,
    errors: usize,
    label: &'static str,
}

impl Verify {
    unsafe fn check(&mut self, idx: u32) {
        let bad = |s: &mut Verify, why: &str| {
            s.errors += 1;
            if s.errors <= 10 {
                let hp = payload(s.holder);
                let desc = if (*header_of(hp)).kind() == K_OBJ {
                    let cell = &*(hp as *const ObjCell);
                    let d = &*cell.data.as_ptr();
                    let cn = match &d.class {
                        crate::object::Class::Ordinary => "ordinary",
                        crate::object::Class::Array => "array",
                        crate::object::Class::Function(_) => "function",
                        _ => "other",
                    };
                    let isproto = d.proto.as_ref().map(|p| p.0.idx() == idx).unwrap_or(false);
                    format!("{} proto={} props={} elems={}", cn, isproto, d.props.len(), d.props.elems().len())
                } else {
                    "env".to_string()
                };
                overture_base::log::error("gc", format_args!("verify:{}] holder {} ({}) -> child {}: {}", s.label, s.holder, desc, idx, why));
            }
        };
        if !is_live_index(idx) {
            bad(self, "child handle not live");
            return;
        }
        let p = payload(idx);
        if kind_of(p as usize) == space::R_FREE {
            bad(self, "child payload in free region");
            return;
        }
        let h = header_of(p);
        if (*h).idx() != idx {
            bad(self, "child header idx mismatch");
            return;
        }
        if (*h).has(F_DEAD) {
            bad(self, "child flagged dead");
            return;
        }
        if self.old && !self.remembered && !(*h).has(F_OLD) {
            let why = format!("old holder not remembered points to young child (child flags={:#x} holder_flags={:#x} child_ck={} region_kind={} holder_region_kind={} holder_region={})", (*h).flags(), (*header_of(payload(self.holder))).flags(), (*h).kind(), kind_of(p as usize), kind_of(payload(self.holder) as usize), super::space::region_index(payload(self.holder) as usize));
            bad(self, &why);
        }
    }
}

impl Tracer for Verify {
    fn obj(&mut self, o: &Obj) {
        unsafe { self.check(o.0.idx()) }
    }

    fn env(&mut self, e: &Env) {
        unsafe { self.check(e.idx()) }
    }

    fn ephemeron(&mut self, key: &Obj, value: &Value) {
        unsafe { self.check(key.0.idx()) };
        value.trace(self);
    }
}

pub unsafe fn verify_heap(label: &'static str) {
    let c = coll();
    let sp = &*SPACE.get();
    let mut v = Verify { holder: 0, old: false, remembered: false, errors: 0, label };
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
            let idx = h.idx();
            if !is_live_index(idx) || payload(idx) as usize != _p as usize {
                stale += 1;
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
                        if let Some(o) = x.as_object() {
                            let ch = header(o.0.idx());
                            if !(*ch).has(F_OLD) {
                                v.errors += 1;
                                if v.errors <= 10 {
                                    overture_base::log::error("gc", format_args!("verify:{}] holder {} elems below lo={} has young child {}", label, idx, e.lo(), o.0.idx()));
                                }
                            }
                        }
                    }
                }
            }
        });
    }
    if v.errors != 0 {
        overture_base::log::error("gc", format_args!("verify:{}] {} errors in {} cells ({} stale)", label, v.errors, cells, stale));
        std::process::abort();
    }
}

pub fn poll(vm: &mut Vm) {
    unsafe {
        let c = coll();
        if !c.enabled || vm.native_depth != 0 {
            return;
        }
        if c.stack_hi == 0 {
            c.stack_hi = sys::stack_high();
        }
        if c.verify && overture_base::options().gc_verify_tick {
            verify_heap("tick");
        }
        if space::requested() {
            if c.verify {
                verify_heap("pre-minor");
            }
            minor(vm);
            if c.verify {
                verify_heap("post-minor");
            }
            if c.phase == P_IDLE && (space::account().1 >= c.old_limit) {
                start_major(vm);
            } else if c.phase != P_IDLE {
                step(vm);
            }
            return;
        }
        if c.phase != P_IDLE {
            step(vm);
        }
    }
}

pub fn collect_full(vm: &mut Vm) {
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
