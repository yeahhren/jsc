use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[repr(C, align(16))]
struct Context([u8; 1232]);

extern "system" {
    fn GetCurrentThread() -> *mut c_void;
    fn GetCurrentProcess() -> *mut c_void;
    fn DuplicateHandle(sp: *mut c_void, sh: *mut c_void, tp: *mut c_void, th: *mut *mut c_void, access: u32, inherit: i32, opts: u32) -> i32;
    fn SuspendThread(h: *mut c_void) -> u32;
    fn ResumeThread(h: *mut c_void) -> u32;
    fn GetThreadContext(h: *mut c_void, ctx: *mut Context) -> i32;
}

#[link(name = "dbghelp")]
extern "system" {
    fn SymInitialize(p: *mut c_void, path: *const u8, invade: i32) -> i32;
    fn SymSetOptions(o: u32) -> u32;
    fn SymFromAddr(p: *mut c_void, addr: u64, disp: *mut u64, sym: *mut u8) -> i32;
}

struct Handle(*mut c_void);
unsafe impl Send for Handle {}

pub struct Sampler {
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<HashMap<u64, u32>>>,
}

pub fn start() -> Option<Sampler> {
    std::env::var("JSC_PROF").ok()?;
    let mut target: *mut c_void = std::ptr::null_mut();
    unsafe {
        let me = GetCurrentProcess();
        if DuplicateHandle(me, GetCurrentThread(), me, &mut target, 0, 0, 2) == 0 {
            return None;
        }
    }
    let target = Handle(target);
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let join = std::thread::spawn(move || {
        let target = target;
        let mut counts: HashMap<u64, u32> = HashMap::new();
        let mut ctx = Context([0; 1232]);
        while !flag.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_micros(500));
            let mut rip = 0u64;
            unsafe {
                if SuspendThread(target.0) == u32::MAX {
                    continue;
                }
                ctx.0[0x30..0x34].copy_from_slice(&0x0010_0001u32.to_le_bytes());
                if GetThreadContext(target.0, &mut ctx) != 0 {
                    rip = u64::from_le_bytes(ctx.0[0xF8..0x100].try_into().unwrap());
                }
                ResumeThread(target.0);
            }
            if rip != 0 {
                *counts.entry(rip).or_insert(0) += 1;
            }
        }
        counts
    });
    Some(Sampler { stop, join: Some(join) })
}

impl Sampler {
    pub fn finish(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let Some(join) = self.join.take() else { return };
        let Ok(counts) = join.join() else { return };
        let total: u32 = counts.values().sum();
        let mut by_name: HashMap<String, u32> = HashMap::new();
        unsafe {
            let p = GetCurrentProcess();
            SymSetOptions(0x2 | 0x10);
            SymInitialize(p, std::ptr::null(), 1);
            for (addr, n) in &counts {
                let mut buf = vec![0u8; 88 + 512];
                buf[0..4].copy_from_slice(&88u32.to_le_bytes());
                buf[80..84].copy_from_slice(&512u32.to_le_bytes());
                let mut disp = 0u64;
                let name = if SymFromAddr(p, *addr, &mut disp, buf.as_mut_ptr()) != 0 {
                    let len = u32::from_le_bytes(buf[76..80].try_into().unwrap()) as usize;
                    String::from_utf8_lossy(&buf[84..84 + len.min(512)]).to_string()
                } else {
                    format!("<jit {:#x}>", addr >> 12 << 12)
                };
                *by_name.entry(name).or_insert(0) += n;
            }
        }
        let mut rows: Vec<_> = by_name.into_iter().collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1));
        eprintln!("--- profile: {total} samples");
        for (name, n) in rows.iter().take(45) {
            eprintln!("{:6.2}%  {}", *n as f64 * 100.0 / total as f64, name);
        }
    }
}
