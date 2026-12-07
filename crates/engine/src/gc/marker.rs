use super::heap::HEAP;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::thread::Thread;

static WORK: AtomicU32 = AtomicU32::new(0);
static ACC: AtomicUsize = AtomicUsize::new(0);
static FAILED: AtomicBool = AtomicBool::new(false);
static THREAD: OnceLock<Thread> = OnceLock::new();

pub fn reset_acc() {
    ACC.store(0, Ordering::Relaxed);
}

pub fn take_acc() -> usize {
    ACC.swap(0, Ordering::Relaxed)
}

pub fn busy() -> bool {
    WORK.load(Ordering::Acquire) != 0
}

pub fn available() -> bool {
    if THREAD.get().is_none() && !FAILED.load(Ordering::Relaxed) {
        spawn();
    }
    THREAD.get().is_some()
}

fn spawn() {
    let was = super::galloc::on_engine();
    super::galloc::set_engine(false);
    let r = std::thread::Builder::new().name("gc-marker".into()).stack_size(1 << 20).spawn(run);
    match r {
        Ok(h) => {
            let _ = THREAD.set(h.thread().clone());
            std::mem::forget(h);
        }
        Err(_) => FAILED.store(true, Ordering::Relaxed),
    }
    super::galloc::set_engine(was);
}

pub fn kick() {
    WORK.store(1, Ordering::Release);
    if let Some(t) = THREAD.get() {
        t.unpark();
    }
}

fn run() {
    loop {
        while WORK.load(Ordering::Acquire) == 0 {
            std::thread::park();
        }
        let mut acc = 0usize;
        unsafe { super::mark::drain(HEAP.get(), &mut acc) };
        ACC.fetch_add(acc, Ordering::Relaxed);
        WORK.store(0, Ordering::Release);
    }
}
