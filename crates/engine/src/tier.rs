use crate::bytecode::FuncCode;
use crate::fast::{CallCache, FastCtx, FastFn};
use crate::vm::Vm;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[repr(C)]
pub struct Hot {
    pub count: i32,
    pub state: u32,
    pub tier2: usize,
    pub osr_fn: usize,
    pub osr_pc: u32,
    pub osr_tried: u32,
    pub gen: u32,
    pub pad: u32,
}

pub const HOT_COUNT: i32 = 0;
pub const HOT_TIER2: i32 = 8;
pub const HOT_OSR: i32 = 16;
pub const NO_OSR: u32 = u32::MAX;
pub const HOT_SIZE: usize = std::mem::size_of::<Hot>();
const _: () = assert!(std::mem::offset_of!(Hot, tier2) == HOT_TIER2 as usize);

pub const STATE_COUNTING: u32 = 0;
pub const STATE_QUEUED: u32 = 1;
pub const STATE_DONE: u32 = 2;
pub const STATE_FAILED: u32 = 3;

pub type Hook = fn(*const FuncCode, i32, bool);
pub type Drain = fn();
pub type Heat = fn(*const FuncCode, u32);
pub type Shutdown = fn();

const POLL_EVERY: i32 = 512;

static HOOK: AtomicUsize = AtomicUsize::new(0);
static DRAIN: AtomicUsize = AtomicUsize::new(0);
static HEAT: AtomicUsize = AtomicUsize::new(0);
static SHUTDOWN: AtomicUsize = AtomicUsize::new(0);
static THREAD_HOOK: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicBool = AtomicBool::new(false);
static LIMIT: AtomicUsize = AtomicUsize::new(0);

pub fn set_drain(f: Drain) {
    DRAIN.store(f as usize, Ordering::Release);
}

pub fn set_heat(f: Heat) {
    HEAT.store(f as usize, Ordering::Release);
}

pub fn set_shutdown(f: Shutdown) {
    SHUTDOWN.store(f as usize, Ordering::Release);
}

pub fn set_thread_hook(f: fn()) {
    THREAD_HOOK.store(f as usize, Ordering::Release);
}

pub fn worker_started() {
    let f = THREAD_HOOK.load(Ordering::Acquire);
    if f != 0 {
        let f: fn() = unsafe { std::mem::transmute::<usize, fn()>(f) };
        f();
    }
}

pub fn shutdown() {
    let f = SHUTDOWN.swap(0, Ordering::AcqRel);
    if f != 0 {
        let f: Shutdown = unsafe { std::mem::transmute::<usize, Shutdown>(f) };
        f();
    }
}

fn heat(code: *const FuncCode, n: u32) {
    let f = HEAT.load(Ordering::Acquire);
    if f != 0 {
        let f: Heat = unsafe { std::mem::transmute::<usize, Heat>(f) };
        f(code, n);
    }
}

pub unsafe fn gen_of(code: *const FuncCode) -> u32 {
    hot_of(code).map(|h| h.gen).unwrap_or(0)
}

pub unsafe fn bump_gen(code: *const FuncCode) -> u32 {
    match hot_of(code) {
        Some(h) => {
            h.gen = h.gen.wrapping_add(1);
            h.gen
        }
        None => 0,
    }
}

pub unsafe fn requeue(code: *const FuncCode, count: i32) {
    let Some(h) = hot_of(code) else { return };
    h.gen = h.gen.wrapping_add(1);
    if h.state == STATE_QUEUED {
        h.state = STATE_COUNTING;
        h.count = count.max(1);
        if h.osr_fn == 0 {
            h.osr_tried = 0;
        }
    }
}

pub unsafe fn retry_osr(code: *const FuncCode) {
    if let Some(h) = hot_of(code) {
        if h.osr_fn == 0 {
            h.osr_tried = 0;
        }
    }
}

pub fn signal_ready() {
    READY.store(true, Ordering::Release);
}

#[inline]
pub fn poll() {
    if READY.load(Ordering::Relaxed) && READY.swap(false, Ordering::AcqRel) {
        let d = DRAIN.load(Ordering::Acquire);
        if d != 0 {
            let f: Drain = unsafe { std::mem::transmute::<usize, Drain>(d) };
            f();
        }
    }
}

pub fn set_hook(f: Hook) {
    HOOK.store(f as usize, Ordering::Release);
}

pub fn threshold() -> i32 {
    let cached = LIMIT.load(Ordering::Relaxed);
    if cached != 0 {
        return cached as i32;
    }
    let v = overture_base::options().tier_hot.max(1);
    LIMIT.store(v, Ordering::Relaxed);
    v as i32
}

pub fn enabled() -> bool {
    overture_base::options().tier_enabled && HOOK.load(Ordering::Acquire) != 0
}

pub fn attach_hot(root: &Rc<FuncCode>, hots: &[usize]) {
    let t = if enabled() { threshold() } else { i32::MAX };
    for (code, h) in crate::aot::flatten(root).iter().zip(hots) {
        if *h != 0 {
            unsafe { (*(*h as *mut Hot)).count = t };
            code.hot.set(*h);
        }
    }
}

pub unsafe fn hot_of(code: *const FuncCode) -> Option<&'static mut Hot> {
    let h = (*code).hot.get();
    if h == 0 {
        None
    } else {
        Some(&mut *(h as *mut Hot))
    }
}

pub unsafe fn fire(code: *const FuncCode, pc: i32) {
    let Some(h) = hot_of(code) else { return };
    if h.state != STATE_COUNTING {
        return;
    }
    if crate::coro::resumable(&*code) && pc >= 0 {
        h.state = STATE_FAILED;
        return;
    }
    h.state = STATE_QUEUED;
    h.count = POLL_EVERY;
    if pc >= 0 {
        h.osr_tried = 1;
    }
    let hook = HOOK.load(Ordering::Acquire);
    if hook == 0 {
        h.state = STATE_FAILED;
        return;
    }
    let f: Hook = std::mem::transmute::<usize, Hook>(hook);
    f(code, pc, true);
}

pub unsafe fn tick(code: *const FuncCode, pc: u32) -> bool {
    poll();
    let Some(h) = hot_of(code) else { return false };
    match h.state {
        STATE_COUNTING => {
            h.count = h.count.saturating_sub(100);
            if h.count <= 0 {
                fire(code, if pc == NO_OSR { -1 } else { pc as i32 });
            }
        }
        STATE_DONE | STATE_QUEUED => {
            heat(code, 100);
            if pc != NO_OSR && h.osr_fn == 0 && h.osr_tried == 0 {
                h.osr_tried = 1;
                let hook = HOOK.load(Ordering::Acquire);
                if hook != 0 {
                    let f: Hook = std::mem::transmute::<usize, Hook>(hook);
                    f(code, pc as i32, false);
                }
            }
        }
        _ => {}
    }
    let h = hot_of(code).unwrap();
    pc != NO_OSR && h.osr_fn != 0 && h.osr_pc == pc
}

pub unsafe fn install_osr(code: *const FuncCode, f: usize, pc: u32) {
    if let Some(h) = hot_of(code) {
        h.osr_pc = pc;
        h.osr_fn = f;
    }
}

pub unsafe fn install(code: *const FuncCode, f: FastFn, calls: &[*mut CallCache]) {
    let Some(h) = hot_of(code) else { return };
    if crate::coro::resumable(&*code) {
        h.state = STATE_DONE;
        (*code).resume.set(Some(f));
        return;
    }
    let old = (*code).fast.get().map(|p| p as usize).unwrap_or(0);
    h.tier2 = f as usize;
    h.state = STATE_DONE;
    (*code).fast.set(Some(f));
    if old != 0 {
        for c in calls {
            if (**c).ff == old {
                (**c).ff = f as usize;
            }
        }
    }
}

pub unsafe fn uninstall(code: *const FuncCode, from: usize, llint: usize, quick: usize, count: i32, calls: &[*mut CallCache]) -> bool {
    let Some(h) = hot_of(code) else { return false };
    if crate::coro::resumable(&*code) || llint == 0 {
        return false;
    }
    if (*code).fast.get().map(|p| p as usize) != Some(from) {
        return false;
    }
    h.gen = h.gen.wrapping_add(1);
    h.tier2 = quick;
    h.state = STATE_COUNTING;
    h.count = count.max(1);
    (*code).fast.set(Some(std::mem::transmute::<usize, FastFn>(llint)));
    for c in calls {
        if (**c).ff == from {
            (**c).ff = llint;
        }
    }
    true
}

pub fn mark_failed(code: *const FuncCode) {
    unsafe {
        if let Some(h) = hot_of(code) {
            h.state = STATE_FAILED;
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_hot(_vm: *mut Vm, ctx: *const FastCtx) -> usize {
    let code = (*ctx).code;
    poll();
    match hot_of(code) {
        Some(h) if h.state == STATE_QUEUED => {
            h.count = POLL_EVERY;
            heat(code, POLL_EVERY as u32);
        }
        _ => fire(code, -1),
    }
    match hot_of(code) {
        Some(h) => h.tier2,
        None => 0,
    }
}
