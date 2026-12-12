use super::handle::{self, Header, F_OLD, F_REMEMBERED, HEADER};
use super::trace::{Trace, Tracer};
use crate::env::Env;
use crate::object::Obj;
use crate::value::Value;
use crate::vm::Vm;
use mmtk::scheduler::GCWorker;
use mmtk::util::alloc::{AllocationError, AllocatorInfo};
use mmtk::util::copy::{CopySemantics, GCWorkerCopyContext};
use mmtk::util::heap::{GCTriggerPolicy, SpaceStats};
use mmtk::util::opaque_pointer::{OpaquePointer, VMMutatorThread, VMThread, VMWorkerThread};
use mmtk::util::{Address, ObjectReference};
use mmtk::vm::slot::{SimpleSlot, UnimplementedMemorySlice};
use mmtk::vm::*;
use mmtk::{memory_manager as mm, AllocationSemantics, MMTKBuilder, Mutator, Plan, MMTK};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering::*};
use std::sync::{Condvar, Mutex};

pub const F_OWN: u8 = handle::F_GRAY;
const MUT_TLS: usize = 0x10;
const WORKER_TLS: usize = 0x20;
const LOS_MIN: usize = 8192;

#[derive(Default)]
pub struct Ov;

impl VMBinding for Ov {
    type VMObjectModel = Om;
    type VMScanning = Sc;
    type VMCollection = Co;
    type VMActivePlan = Ap;
    type VMReferenceGlue = Rg;
    type VMSlot = SimpleSlot;
    type VMMemorySlice = UnimplementedMemorySlice;
    const MIN_ALIGNMENT: usize = 16;
    const MAX_ALIGNMENT: usize = 16;
}

static mut MMTK_PTR: *const MMTK<Ov> = std::ptr::null();
static mut MUT: *mut Mutator<Ov> = std::ptr::null_mut();
static mut VM_PTR: *mut Vm = std::ptr::null_mut();
static mut NO_BUF: [usize; 2] = [0, 0];
pub static mut BP: usize = 0;
pub static mut VO_BASE: usize = 0;
static mut HEAP_LO: usize = usize::MAX;
static mut HEAP_HI: usize = 0;
static mut ROOTS: Vec<ObjectReference> = Vec::new();
static mut YOUNG_OWN: Vec<usize> = Vec::new();
static mut OLD_OWN: Vec<usize> = Vec::new();
static mut OWNERS_DONE: bool = false;
static mut MINORS: usize = 0;
static mut MAJORS: usize = 0;
static mut PAUSE_TOTAL: u64 = 0;
static mut PAUSE_MAX: u64 = 0;
static mut MALLOC_MARK: usize = 0;
static mut MALLOC_BUDGET: usize = 32 << 20;
static EPHEM: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());
static SAFE: AtomicBool = AtomicBool::new(false);
static FORCE: AtomicBool = AtomicBool::new(false);
static REQUESTED: AtomicBool = AtomicBool::new(false);
static LAST_FULL: AtomicBool = AtomicBool::new(false);
static TARGET: AtomicUsize = AtomicUsize::new(0);
static NURSERY: AtomicUsize = AtomicUsize::new(0);
static mut NURSERY_MIN: usize = 0;
static mut NURSERY_MAX: usize = 0;
static mut LAST_END: Option<std::time::Instant> = None;
static MIN_PAGES: AtomicUsize = AtomicUsize::new(0);
static MALLOC_DELTA: AtomicIsize = AtomicIsize::new(0);

struct Sync {
    parked: bool,
    go: bool,
}

static SYNC: Mutex<Sync> = Mutex::new(Sync { parked: false, go: false });
static CV: Condvar = Condvar::new();

#[inline(always)]
fn mmtk() -> &'static MMTK<Ov> {
    unsafe { &*MMTK_PTR }
}

fn tls_of(v: usize) -> VMThread {
    VMThread(OpaquePointer::from_address(unsafe { Address::from_usize(v) }))
}

#[inline(always)]
fn oref(p: usize) -> ObjectReference {
    unsafe { ObjectReference::from_raw_address_unchecked(Address::from_usize(p)) }
}

pub fn ready() -> bool {
    unsafe { !MMTK_PTR.is_null() }
}

pub fn init(young_mb: usize, min_mb: usize) {
    unsafe {
        if ready() {
            return;
        }
        let page = 4096usize;
        MIN_PAGES.store((min_mb.max(8) << 20) / page, Relaxed);
        TARGET.store((min_mb.max(8) << 20) / page, Relaxed);
        MALLOC_BUDGET = (young_mb.max(1) << 20) * 4;
        let mut b = MMTKBuilder::new_no_env_vars();
        b.set_vm_layout(mmtk::util::heap::vm_layout::VMLayout {
            log_address_space: 47,
            heap_start: Address::from_usize(0x0000_2000_0000_0000),
            heap_end: Address::from_usize(0x0000_4000_0000_0000),
            log_space_extent: 42,
            force_use_contiguous_spaces: true,
        });
        b.set_option("plan", "StickyImmix");
        b.set_option("gc_trigger", "Delegated");
        b.set_option("full_heap_system_gc", "true");
        let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 8);
        let n = match overture_base::options().gc_threads {
            0 => n,
            t => t,
        };
        b.set_option("threads", &n.to_string());
        let young = young_mb.max(1) << 20;
        let low = (overture_base::options().gc_nursery_min_mb.max(1) << 20).min(young);
        NURSERY_MIN = low;
        NURSERY_MAX = young;
        NURSERY.store(low, Relaxed);
        LAST_END = Some(std::time::Instant::now());
        b.set_option("nursery", &format!("Bounded:{low},{young}"));
        let m: &'static MMTK<Ov> = Box::leak(mm::mmtk_init::<Ov>(&b));
        MMTK_PTR = m;
        let l = mmtk::util::heap::vm_layout::vm_layout();
        HEAP_LO = l.heap_start.as_usize();
        HEAP_HI = l.heap_end.as_usize();
        MUT = Box::into_raw(mm::bind_mutator(m, VMMutatorThread(tls_of(MUT_TLS))));
        let sel = mm::get_allocator_mapping(m, AllocationSemantics::Default);
        if let AllocatorInfo::BumpPointer { bump_pointer_offset } = AllocatorInfo::new::<Ov>(sel) {
            BP = MUT as usize + bump_pointer_offset;
        }
        VO_BASE = mmtk::util::metadata::vo_bit::vo_bit_side_metadata_addr().as_usize();
        mm::initialize_collection(m, tls_of(MUT_TLS));
    }
}

#[inline(always)]
pub fn in_heap(p: usize) -> bool {
    unsafe { p >= HEAP_LO && p < HEAP_HI }
}

#[inline(always)]
unsafe fn set_vo(p: usize) {
    let o = p >> 3;
    let w = (VO_BASE + ((o >> 6) << 3)) as *mut u64;
    *w |= 1u64 << (o & 63);
}

#[inline(always)]
pub unsafe fn alloc(kind: u8, total: usize) -> *mut u8 {
    if BP == 0 {
        BP = std::ptr::addr_of_mut!(NO_BUF) as usize;
    }
    let bp = BP as *mut usize;
    let cur = *bp;
    let end = cur + total;
    if total < LOS_MIN && end <= *bp.add(1) {
        *bp = end;
        (cur as *mut Header).write(Header::new(handle::next_serial(), kind, 0, total));
        set_vo(cur + HEADER);
        return (cur + HEADER) as *mut u8;
    }
    alloc_slow(kind, total)
}

#[cold]
#[inline(never)]
unsafe fn alloc_slow(kind: u8, total: usize) -> *mut u8 {
    if !ready() {
        let o = overture_base::options();
        init(o.gc_nursery_mb.max(1), o.gc_min_mb.max(1));
    }
    let sem = if total >= LOS_MIN { AllocationSemantics::Los } else { AllocationSemantics::Default };
    let a = mm::alloc(&mut *MUT, total, 16, 0, sem).as_usize();
    if sem == AllocationSemantics::Default {
        prefault_ahead(a + total);
    }
    (a as *mut Header).write(Header::new(handle::next_serial(), kind, 0, total));
    mm::post_alloc(&mut *MUT, oref(a + HEADER), total, sem);
    (a + HEADER) as *mut u8
}

const PF_STEP: usize = 1 << 20;
const PF_AFTER: usize = 4 << 20;
static mut PF_FIRST: usize = 0;
static PF_WANT: AtomicUsize = AtomicUsize::new(0);
static PF_LOCK: Mutex<bool> = Mutex::new(false);
static PF_CV: Condvar = Condvar::new();
static mut PF_ASKED: usize = 0;
static mut PF_AHEAD: usize = usize::MAX;

#[inline]
unsafe fn prefault_ahead(top: usize) {
    if !cfg!(windows) {
        return;
    }
    if PF_AHEAD == usize::MAX {
        PF_AHEAD = overture_base::options().gc_prefault_mb << 20;
    }
    if PF_AHEAD == 0 || top + PF_AHEAD <= PF_ASKED {
        return;
    }
    if PF_FIRST == 0 {
        PF_FIRST = top;
    }
    if top < PF_FIRST + PF_AFTER {
        return;
    }
    let want = ((top + PF_STEP - 1) & !(PF_STEP - 1)) + PF_AHEAD;
    if PF_ASKED == 0 {
        PF_ASKED = (top + PF_STEP - 1) & !(PF_STEP - 1);
        PF_WANT.store(PF_ASKED, Relaxed);
        let from = PF_ASKED;
        let _ = std::thread::Builder::new().name("overture-gc-prefault".into()).stack_size(64 << 10).spawn(move || prefault_loop(from));
    }
    PF_ASKED = want;
    PF_WANT.store(want, Release);
    let _g = PF_LOCK.lock().unwrap();
    PF_CV.notify_one();
}

fn prefault_loop(mut done: usize) {
    loop {
        let want = {
            let mut g = PF_LOCK.lock().unwrap();
            loop {
                let w = PF_WANT.load(Acquire);
                if w > done {
                    break w;
                }
                g = PF_CV.wait(g).unwrap();
            }
        };
        #[cfg(windows)]
        let _ = mmtk::util::os::prefault(done, want - done);
        done = want;
    }
}

pub fn is_start(p: usize) -> bool {
    p & 15 == 0 && in_heap(p) && mm::is_mmtk_object(unsafe { Address::from_usize(p) }).is_some()
}

pub fn find(a: usize) -> Option<usize> {
    if !in_heap(a) {
        return None;
    }
    let hit = |x: usize| -> Option<usize> {
        let o = mm::find_object_from_internal_pointer(unsafe { Address::from_usize(x) }, 1 << 20)?;
        let p = o.to_raw_address().as_usize();
        let size = unsafe { (*handle::header(p)).size as usize };
        (a + HEADER >= p && a < p - HEADER + size).then_some(p)
    };
    hit(a).or_else(|| hit(a + HEADER))
}

#[inline]
pub unsafe fn own(p: usize) {
    let h = handle::header(p);
    if (*h).has(F_OWN) {
        return;
    }
    (*h).set_flag(F_OWN);
    (*std::ptr::addr_of_mut!(YOUNG_OWN)).push(p);
}

pub unsafe fn own_checked(p: usize, kind: u8) {
    if in_heap(p) && is_start(p) && (*handle::header(p)).kind() == kind {
        own(p);
    }
}

pub static mut DATA_OFF: usize = 0;
pub static mut ENV_VARS_OFF: usize = 0;

#[inline]
pub unsafe fn props_owner(props: usize) -> Option<usize> {
    if DATA_OFF == 0 {
        return None;
    }
    let p = props.wrapping_sub(DATA_OFF + std::mem::offset_of!(crate::object::ObjData, props));
    (in_heap(p) && is_start(p) && (*handle::header(p)).kind() == handle::K_OBJ).then_some(p)
}

pub unsafe fn note_props(props: usize) {
    if let Some(p) = props_owner(props) {
        own(p);
    }
}

#[inline]
pub unsafe fn alloc_buf(bytes: usize) -> *mut u8 {
    alloc(handle::K_BUF, (bytes + HEADER + 15) & !15)
}

pub unsafe fn note_env_vars(vars: usize) {
    if ENV_VARS_OFF != 0 {
        own_checked(vars - ENV_VARS_OFF, handle::K_ENV);
    }
}

static LATE: Mutex<Vec<usize>> = Mutex::new(Vec::new());

unsafe fn cell_owns(p: usize) -> bool {
    match (*handle::header(p)).kind() {
        handle::K_OBJ => {
            let d = &*(*(p as *const crate::object::ObjCell)).data.as_ptr();
            crate::object::class_owns(&d.class) || d.props.owns_heap()
        }
        handle::K_ENV => (*(*(p as *const std::cell::RefCell<crate::env::EnvData>)).as_ptr()).vars.is_spilled(),
        handle::K_STR => crate::string::cell_owns(p),
        handle::K_SYM | handle::K_BIG => true,
        _ => false,
    }
}

pub fn requested() -> bool {
    REQUESTED.load(Relaxed)
}

pub fn poll(vm: &mut Vm) {
    unsafe {
        if !ready() || !overture_base::options().gc_enabled {
            return;
        }
        let m = super::malloc_bytes();
        let pressure = m > MALLOC_MARK + MALLOC_BUDGET;
        if !REQUESTED.load(Relaxed) && !pressure {
            return;
        }
        if pressure {
            FORCE.store(true, Relaxed);
        }
        collect(vm, false);
    }
}

pub fn collect_full(vm: &mut Vm) {
    unsafe {
        if !ready() {
            return;
        }
        collect(vm, true);
    }
}

unsafe fn collect(vm: &mut Vm, full: bool) {
    VM_PTR = vm;
    SAFE.store(true, SeqCst);
    let tls = VMMutatorThread(tls_of(MUT_TLS));
    if full {
        mm::handle_user_collection_request(mmtk(), tls);
    } else {
        FORCE.store(true, Relaxed);
        mm::gc_poll(mmtk(), tls);
    }
    SAFE.store(false, SeqCst);
    FORCE.store(false, Relaxed);
    REQUESTED.store(false, Relaxed);
    VM_PTR = std::ptr::null_mut();
}

struct Roots(Vec<usize>);

impl Roots {
    #[inline]
    fn add(&mut self, p: usize) {
        if in_heap(p) {
            self.0.push(p);
        }
    }
}

impl Tracer for Roots {
    fn obj(&mut self, o: &Obj) {
        self.add(o.0.addr())
    }

    fn env(&mut self, e: &Env) {
        self.add(e.addr())
    }

    fn ephemeron(&mut self, key: &Obj, value: &Value) {
        self.add(key.0.addr());
        value.trace(self);
    }

    fn leaf(&mut self, p: usize) {
        self.add(p)
    }
}

unsafe fn gather_roots() {
    let vm = &mut *VM_PTR;
    vm.await_callee = 0;
    vm.iter_pool.clear();
    vm.forin_pool.clear();
    let mut r = Roots(Vec::with_capacity(4096));
    super::collect::scan_stack(&mut |w| super::collect::handle_roots(w, &mut |p| r.0.push(p)));
    super::collect::scan_ranges(&mut |w| super::collect::handle_roots(w, &mut |p| r.0.push(p)));
    super::collect::trace_vm_roots(vm, &mut r, false);
    crate::coro::trace_dirty(&mut r);
    super::root::trace_minor(&mut r);
    r.0.sort_unstable();
    r.0.dedup();
    let out = &mut *std::ptr::addr_of_mut!(ROOTS);
    out.clear();
    out.extend(r.0.into_iter().map(oref));
    OWNERS_DONE = false;
}

unsafe fn after_gc(us: u64) {
    super::malloc_adjust(MALLOC_DELTA.swap(0, SeqCst));
    let full = LAST_FULL.load(SeqCst);
    crate::string::purge_atoms(!full);
    crate::fast::clear_dead_call_caches(&|p| !is_start(p));
    crate::coro::clear_dirty();
    if full {
        MAJORS += 1;
    } else {
        MINORS += 1;
    }
    resize_nursery(full, us);
    PAUSE_TOTAL += us;
    PAUSE_MAX = PAUSE_MAX.max(us);
    MALLOC_MARK = super::malloc_bytes();
    if overture_base::log::enabled(overture_base::log::Level::Trace, "gc") {
        overture_base::log::trace("gc", format_args!("{} #{} {}us used={}KB nursery={}KB owners={}", if full { "major" } else { "minor" }, MINORS + MAJORS, us, mm::used_bytes(mmtk()) >> 10, NURSERY.load(Relaxed) >> 10, (*std::ptr::addr_of!(OLD_OWN)).len()));
    }
}

unsafe fn resize_nursery(full: bool, us: u64) {
    let now = std::time::Instant::now();
    let Some(prev) = LAST_END.replace(now) else { return };
    if full {
        return;
    }
    let run = now.duration_since(prev).as_micros() as u64;
    let n = NURSERY.load(Relaxed);
    let next = if us * 25 > run {
        (n * 2).min(NURSERY_MAX)
    } else if us * 100 < run {
        (n * 3 / 4).max(NURSERY_MIN)
    } else {
        n
    };
    NURSERY.store(next & !4095, Relaxed);
}

pub fn stats() -> (usize, usize, u64, u64) {
    unsafe { (MINORS, MAJORS, PAUSE_TOTAL, PAUSE_MAX) }
}

pub fn heap_stats() -> (usize, usize, usize) {
    if !ready() {
        return (0, 0, super::malloc_bytes());
    }
    (mm::used_bytes(mmtk()), mm::total_bytes(mmtk()), super::malloc_bytes())
}

#[inline(always)]
fn trace_ref<OT: ObjectTracer>(t: &mut OT, p: usize) {
    if in_heap(p) {
        t.trace_object(oref(p));
    }
}

struct Scan<'a, OT: ObjectTracer>(&'a mut OT);

impl<OT: ObjectTracer> Tracer for Scan<'_, OT> {
    #[inline]
    fn obj(&mut self, o: &Obj) {
        trace_ref(self.0, o.0.addr())
    }

    #[inline]
    fn env(&mut self, e: &Env) {
        trace_ref(self.0, e.addr())
    }

    fn ephemeron(&mut self, key: &Obj, value: &Value) {
        let k = key.0.addr();
        if in_heap(k) && !oref(k).is_reachable() {
            EPHEM.lock().unwrap().push((k, value.to_bits()));
        } else {
            value.trace(self);
        }
    }

    #[inline]
    fn leaf(&mut self, p: usize) {
        trace_ref(self.0, p)
    }
}

unsafe fn finalize_owners(nursery: bool) {
    let before = super::malloc_bytes_signed();
    let young = std::mem::take(&mut *std::ptr::addr_of_mut!(YOUNG_OWN));
    let old = &mut *std::ptr::addr_of_mut!(OLD_OWN);
    if !nursery {
        old.retain(|&p| {
            if oref(p).is_reachable() {
                true
            } else {
                super::collect::release_dead(p);
                false
            }
        });
    }
    for p in young {
        if oref(p).is_reachable() {
            old.push(p);
        } else {
            super::collect::release_dead(p);
        }
    }
    old.extend(LATE.lock().unwrap().drain(..));
    MALLOC_DELTA.fetch_add(super::malloc_bytes_signed() - before, SeqCst);
}

pub struct Om;

impl ObjectModel<Ov> for Om {
    const GLOBAL_LOG_BIT_SPEC: VMGlobalLogBitSpec = VMGlobalLogBitSpec::side_first();
    const LOCAL_FORWARDING_POINTER_SPEC: VMLocalForwardingPointerSpec = VMLocalForwardingPointerSpec::in_header(0);
    const LOCAL_FORWARDING_BITS_SPEC: VMLocalForwardingBitsSpec = VMLocalForwardingBitsSpec::side_first();
    const LOCAL_MARK_BIT_SPEC: VMLocalMarkBitSpec = VMLocalMarkBitSpec::side_after(Self::LOCAL_FORWARDING_BITS_SPEC.as_spec());
    const LOCAL_LOS_MARK_NURSERY_SPEC: VMLocalLOSMarkNurserySpec = VMLocalLOSMarkNurserySpec::side_after(Self::LOCAL_MARK_BIT_SPEC.as_spec());
    const OBJECT_REF_OFFSET_LOWER_BOUND: isize = HEADER as isize;

    fn copy(_from: ObjectReference, _semantics: CopySemantics, _copy_context: &mut GCWorkerCopyContext<Ov>) -> ObjectReference {
        unreachable!()
    }

    fn copy_to(_from: ObjectReference, _to: ObjectReference, _region: Address) -> Address {
        unreachable!()
    }

    fn get_reference_when_copied_to(_from: ObjectReference, _to: Address) -> ObjectReference {
        unreachable!()
    }

    fn get_current_size(o: ObjectReference) -> usize {
        unsafe { (*handle::header(o.to_raw_address().as_usize())).size as usize }
    }

    fn get_size_when_copied(o: ObjectReference) -> usize {
        Self::get_current_size(o)
    }

    fn get_align_when_copied(_o: ObjectReference) -> usize {
        16
    }

    fn get_align_offset_when_copied(_o: ObjectReference) -> usize {
        0
    }

    fn get_type_descriptor(_r: ObjectReference) -> &'static [i8] {
        &[]
    }

    fn ref_to_object_start(o: ObjectReference) -> Address {
        o.to_raw_address() - HEADER
    }

    fn ref_to_header(o: ObjectReference) -> Address {
        o.to_raw_address() - HEADER
    }

    fn dump_object(_o: ObjectReference) {}
}

pub struct Sc;

impl Scanning<Ov> for Sc {
    fn support_slot_enqueuing(_tls: VMWorkerThread, _o: ObjectReference) -> bool {
        false
    }

    fn scan_object<SV: SlotVisitor<SimpleSlot>>(_tls: VMWorkerThread, _o: ObjectReference, _v: &mut SV) {
        unreachable!()
    }

    fn scan_object_and_trace_edges<OT: ObjectTracer>(_tls: VMWorkerThread, o: ObjectReference, t: &mut OT) {
        let p = o.to_raw_address().as_usize();
        unsafe {
            let h = handle::header(p);
            (*h).set_flag(F_OLD);
            if !(*h).has(F_OWN) && cell_owns(p) {
                (*h).set_flag(F_OWN);
                LATE.lock().unwrap().push(p);
            }
            super::collect::trace_cell(p, &mut Scan(t));
        }
    }

    fn notify_initial_thread_scan_complete(_partial: bool, _tls: VMWorkerThread) {}

    fn scan_roots_in_mutator_thread(_tls: VMWorkerThread, _m: &'static mut Mutator<Ov>, mut f: impl RootsWorkFactory<SimpleSlot>) {
        let r = unsafe { std::mem::take(&mut *std::ptr::addr_of_mut!(ROOTS)) };
        for c in r.chunks(4096) {
            f.create_process_pinning_roots_work(c.to_vec());
        }
    }

    fn scan_vm_specific_roots(_tls: VMWorkerThread, mut f: impl RootsWorkFactory<SimpleSlot>) {
        let nursery = mmtk().get_plan().generational().is_some_and(|g| g.is_current_gc_nursery());
        let mut kids = Roots(Vec::new());
        unsafe {
            for p in super::collect::take_remset() {
                let h = handle::header(p);
                (*h).clear_flag(F_REMEMBERED);
                if nursery && (*h).has(F_OLD) {
                    super::collect::trace_cell(p, &mut kids);
                }
            }
        }
        for c in kids.0.chunks(4096) {
            f.create_process_pinning_roots_work(c.iter().map(|&p| oref(p)).collect());
        }
    }

    fn supports_return_barrier() -> bool {
        false
    }

    fn prepare_for_roots_re_scanning() {}

    fn process_weak_refs(worker: &mut GCWorker<Ov>, ctx: impl ObjectTracerContext<Ov>) -> bool {
        let pending = std::mem::take(&mut *EPHEM.lock().unwrap());
        let mut keep = Vec::new();
        let mut more = false;
        if !pending.is_empty() {
            ctx.with_tracer(worker, |t| {
                for (k, v) in pending {
                    if oref(k).is_reachable() {
                        super::trace::trace_word(&mut Scan(t), v);
                        more = true;
                    } else {
                        keep.push((k, v));
                    }
                }
            });
        }
        EPHEM.lock().unwrap().extend(keep);
        if more {
            return true;
        }
        EPHEM.lock().unwrap().clear();
        unsafe {
            if !OWNERS_DONE {
                OWNERS_DONE = true;
                let nursery = mmtk().get_plan().generational().is_some_and(|g| g.is_current_gc_nursery());
                LAST_FULL.store(!nursery, SeqCst);
                finalize_owners(nursery);
            }
        }
        false
    }
}

pub struct Co;

static mut GC_T0: Option<std::time::Instant> = None;


impl Collection<Ov> for Co {
    fn stop_all_mutators<F: FnMut(&'static mut Mutator<Ov>)>(_tls: VMWorkerThread, mut visit: F) {
        let mut g = SYNC.lock().unwrap();
        while !g.parked {
            g = CV.wait(g).unwrap();
        }
        drop(g);
        visit(unsafe { &mut *MUT });
    }

    fn resume_mutators(_tls: VMWorkerThread) {
        let mut g = SYNC.lock().unwrap();
        g.go = true;
        CV.notify_all();
    }

    fn block_for_gc(_tls: VMMutatorThread) {
        let t0 = std::time::Instant::now();
        unsafe {
            GC_T0 = Some(t0);
            gather_roots();
        }
        {
            let mut g = SYNC.lock().unwrap();
            g.go = false;
            g.parked = true;
            CV.notify_all();
            while !g.go {
                g = CV.wait(g).unwrap();
            }
            g.parked = false;
            g.go = false;
        }
        unsafe { after_gc(t0.elapsed().as_micros() as u64) };
    }

    fn spawn_gc_thread(_tls: VMThread, ctx: GCThreadContext<Ov>) {
        let GCThreadContext::Worker(w) = ctx;
        std::thread::Builder::new()
            .name("overture-gc".into())
            .stack_size(16 << 20)
            .spawn(move || mm::start_worker(mmtk(), VMWorkerThread(tls_of(WORKER_TLS)), w))
            .expect("cannot start gc worker");
    }

    fn out_of_memory(_tls: VMThread, err: AllocationError) {
        eprintln!("overture: out of memory ({err:?})");
        std::process::abort();
    }

    fn create_gc_trigger() -> Box<dyn GCTriggerPolicy<Ov>> {
        Box::new(Trig)
    }
}

pub struct Ap;

impl ActivePlan<Ov> for Ap {
    fn is_mutator(tls: VMThread) -> bool {
        tls.0.to_address().as_usize() == MUT_TLS
    }

    fn mutator(_tls: VMMutatorThread) -> &'static mut Mutator<Ov> {
        unsafe { &mut *MUT }
    }

    fn mutators<'a>() -> Box<dyn Iterator<Item = &'a mut Mutator<Ov>> + 'a> {
        Box::new(std::iter::once(unsafe { &mut *MUT }))
    }

    fn number_of_mutators() -> usize {
        1
    }
}

pub struct Rg;

impl ReferenceGlue<Ov> for Rg {
    type FinalizableType = ObjectReference;

    fn clear_referent(_r: ObjectReference) {}

    fn get_referent(_r: ObjectReference) -> Option<ObjectReference> {
        None
    }

    fn set_referent(_r: ObjectReference, _t: ObjectReference) {}

    fn enqueue_references(_r: &[ObjectReference], _tls: VMWorkerThread) {}
}

struct Trig;

impl GCTriggerPolicy<Ov> for Trig {
    fn is_gc_required(&self, space_full: bool, space: Option<SpaceStats<Ov>>, plan: &dyn Plan<VM = Ov>) -> bool {
        let want = FORCE.load(Relaxed) || plan.collection_required(space_full, space);
        if want {
            REQUESTED.store(true, Relaxed);
        }
        want && SAFE.load(SeqCst)
    }

    fn on_gc_end(&self, m: &'static MMTK<Ov>) {
        let plan = m.get_plan();
        let used = plan.get_used_pages();
        let min = MIN_PAGES.load(Relaxed);
        let full = plan.generational().is_none_or(|g| g.last_collection_full_heap());
        if full {
            TARGET.store(min.max(used * 2), Relaxed);
        } else if used > TARGET.load(Relaxed) {
            if let Some(g) = plan.generational() {
                g.force_full_heap_collection();
            }
        }
    }

    fn max_nursery_bytes(&self) -> Option<usize> {
        Some(NURSERY.load(Relaxed))
    }

    fn is_heap_full(&self, plan: &dyn Plan<VM = Ov>) -> bool {
        plan.get_reserved_pages() > TARGET.load(Relaxed)
    }

    fn get_current_heap_size_in_pages(&self) -> usize {
        TARGET.load(Relaxed)
    }

    fn get_max_heap_size_in_pages(&self) -> usize {
        (64usize << 30) / 4096
    }

    fn can_heap_size_grow(&self) -> bool {
        true
    }
}
