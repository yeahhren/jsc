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
    fn VirtualQuery(addr: *const c_void, info: *mut u8, len: usize) -> usize;
}

#[link(name = "dbghelp")]
extern "system" {
    fn SymInitialize(p: *mut c_void, path: *const u8, invade: i32) -> i32;
    fn SymSetOptions(o: u32) -> u32;
    fn SymFromAddr(p: *mut c_void, addr: u64, disp: *mut u64, sym: *mut u8) -> i32;
    fn SymFunctionTableAccess64(p: *mut c_void, addr: u64) -> *mut c_void;
    fn SymGetModuleBase64(p: *mut c_void, addr: u64) -> u64;
    fn StackWalk64(machine: u32, p: *mut c_void, t: *mut c_void, frame: *mut u8, ctx: *mut c_void, read: *const c_void, ft: unsafe extern "system" fn(*mut c_void, u64) -> *mut c_void, mb: unsafe extern "system" fn(*mut c_void, u64) -> u64, tr: *const c_void) -> i32;
}

struct Handle(*mut c_void);
unsafe impl Send for Handle {}

static THREADS: std::sync::Mutex<Vec<Handle>> = std::sync::Mutex::new(Vec::new());

fn register_current() {
    let mut h: *mut c_void = std::ptr::null_mut();
    unsafe {
        let me = GetCurrentProcess();
        if DuplicateHandle(me, GetCurrentThread(), me, &mut h, 0, 0, 2) == 0 {
            return;
        }
    }
    THREADS.lock().unwrap_or_else(|e| e.into_inner()).push(Handle(h));
}

pub struct Sampler {
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<(HashMap<u64, u32>, HashMap<u64, u32>, HashMap<[u64; 40], u32>)>>,
}

pub fn start() -> Option<Sampler> {
    if !overture_base::options().debug_profile {
        return None;
    }
    let tier = overture_base::options().debug_profile_tier;
    if tier {
        overture_engine::tier::set_thread_hook(register_current);
    } else {
        register_current();
    }
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let join = std::thread::spawn(move || {
        let mut counts: HashMap<u64, u32> = HashMap::new();
        let mut callers: HashMap<u64, u32> = HashMap::new();
        let mut chains: HashMap<[u64; 40], u32> = HashMap::new();
        unsafe {
            SymSetOptions(0x2 | 0x10);
            SymInitialize(GetCurrentProcess(), std::ptr::null(), 1);
        }
        let mut ctx = Context([0; 1232]);
        let mut turn = 0usize;
        while !flag.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_micros(500));
            let target = {
                let g = THREADS.lock().unwrap_or_else(|e| e.into_inner());
                if g.is_empty() {
                    continue;
                }
                turn = turn.wrapping_add(1);
                Handle(g[turn % g.len()].0)
            };
            let mut rip = 0u64;
            let mut caller = 0u64;
            let mut chain = [0u64; 40];
            unsafe {
                if SuspendThread(target.0) == u32::MAX {
                    continue;
                }
                ctx.0[0x30..0x34].copy_from_slice(&0x0010_0001u32.to_le_bytes());
                if GetThreadContext(target.0, &mut ctx) != 0 {
                    rip = u64::from_le_bytes(ctx.0[0xF8..0x100].try_into().unwrap());
                    let rsp = u64::from_le_bytes(ctx.0[0x98..0xA0].try_into().unwrap());
                    let mut mbi = [0u8; 48];
                    let in_jit = |a: u64, mbi: &mut [u8; 48]| VirtualQuery(a as *const c_void, mbi.as_mut_ptr(), 48) != 0 && u32::from_le_bytes(mbi[40..44].try_into().unwrap()) == 0x20000;
                    let _ = &in_jit;
                    if rsp != 0 && overture_base::options().debug_profile_callers && !in_jit(rip, &mut mbi) {
                        for k in 0..256u64 {
                            let wa = rsp + k * 8;
                            if k % 512 == 0 || wa % 4096 == 0 {
                                if VirtualQuery(wa as *const c_void, mbi.as_mut_ptr(), 48) == 0 || u32::from_le_bytes(mbi[32..36].try_into().unwrap()) != 0x1000 || u32::from_le_bytes(mbi[36..40].try_into().unwrap()) & 0x101 != 0 {
                                    break;
                                }
                            }
                            let w = *(wa as *const u64);
                            if w > 0x10000 && w < 0x7fff_ffff_0000 && VirtualQuery(w as *const c_void, mbi.as_mut_ptr(), 48) != 0 && matches!(u32::from_le_bytes(mbi[36..40].try_into().unwrap()) & 0xff, 0x10 | 0x20 | 0x40 | 0x80) {
                                caller = w;
                                break;
                            }
                        }
                    }
                }
                if overture_base::options().debug_profile_callers && rip != 0 {
                    let mut fr = [0u8; 512];
                    let rsp = u64::from_le_bytes(ctx.0[0x98..0xA0].try_into().unwrap());
                    let rbp = u64::from_le_bytes(ctx.0[0xA0..0xA8].try_into().unwrap());
                    fr[0..8].copy_from_slice(&rip.to_le_bytes());
                    fr[12..16].copy_from_slice(&3u32.to_le_bytes());
                    fr[32..40].copy_from_slice(&rbp.to_le_bytes());
                    fr[44..48].copy_from_slice(&3u32.to_le_bytes());
                    fr[48..56].copy_from_slice(&rsp.to_le_bytes());
                    fr[60..64].copy_from_slice(&3u32.to_le_bytes());
                    chain[0] = rip;
                    for k in 1..40 {
                        let ok = StackWalk64(0x8664, GetCurrentProcess(), target.0, fr.as_mut_ptr(), ctx.0.as_mut_ptr() as *mut c_void, std::ptr::null(), SymFunctionTableAccess64, SymGetModuleBase64, std::ptr::null());
                        if ok == 0 {
                            break;
                        }
                        let pc = u64::from_le_bytes(fr[0..8].try_into().unwrap());
                        if pc == 0 {
                            break;
                        }
                        chain[k] = pc;
                    }
                }
                ResumeThread(target.0);
            }
            if rip != 0 {
                *counts.entry(rip).or_insert(0) += 1;
            }
            if caller != 0 {
                *callers.entry(caller).or_insert(0) += 1;
            }
            if chain[0] != 0 {
                *chains.entry(chain).or_insert(0) += 1;
            }
        }
        (counts, callers, chains)
    });
    Some(Sampler { stop, join: Some(join) })
}

impl Sampler {
    pub fn finish(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let Some(join) = self.join.take() else { return };
        let Ok((counts, callers, chains)) = join.join() else { return };
        let total: u32 = counts.values().sum();
        if let Some(path) = overture_base::options().debug_profile_dump.clone() {
            let mut t = String::new();
            for (a, n) in &callers {
                t.push_str(&format!("{:x} {}
", a, n));
            }
            let _ = std::fs::write(format!("{path}.callers"), t);
        }
        if let Some(path) = overture_base::options().debug_profile_dump.clone() {
            dump_jit(&counts, &path);
        }
        let mut by_name: HashMap<String, u32> = HashMap::new();
        let mut by_pc: HashMap<String, u32> = HashMap::new();
        let mut sym_rows: Vec<String> = Vec::new();
        unsafe {
            let p = GetCurrentProcess();
            SymSetOptions(0x2 | 0x10);
            SymInitialize(p, std::ptr::null(), 1);
            for (addr, n) in &counts {
                let mut buf = vec![0u8; 88 + 512];
                buf[0..4].copy_from_slice(&88u32.to_le_bytes());
                buf[80..84].copy_from_slice(&512u32.to_le_bytes());
                let mut disp = 0u64;
                let mut mbi = [0u8; 48];
                let private = VirtualQuery(*addr as *const c_void, mbi.as_mut_ptr(), 48) != 0 && u32::from_le_bytes(mbi[40..44].try_into().unwrap()) == 0x20000;
                let name = if private {
                    overture_engine::stackmap::code_name(*addr as usize).unwrap_or_else(|| format!("<jit {:#x}>", addr >> 12 << 12))
                } else if SymFromAddr(p, *addr, &mut disp, buf.as_mut_ptr()) != 0 {
                    let len = u32::from_le_bytes(buf[76..80].try_into().unwrap()) as usize;
                    String::from_utf8_lossy(&buf[84..84 + len.min(512)]).to_string()
                } else {
                    format!("<jit {:#x}>", addr >> 12 << 12)
                };
                if let Some(d) = (std::env::var_os("OV_PROF_PC").is_some()).then(|| overture_engine::stackmap::describe_pc(*addr as usize)).flatten() {
                    *by_pc.entry(d).or_insert(0) += n;
                }
                if overture_base::options().debug_profile_dump.is_some() && *n > 2 {
                    sym_rows.push(format!("{:x} {} {}+{:#x}", addr, n, name, disp));
                }
                *by_name.entry(name).or_insert(0) += n;
            }
        }
        if let Some(path) = overture_base::options().debug_profile_dump.clone() {
            let _ = std::fs::write(format!("{path}.sym"), sym_rows.join("\n"));
        }
        let mut crow: HashMap<String, u32> = HashMap::new();
        unsafe {
            let p = GetCurrentProcess();
            for (addr, n) in &callers {
                let mut buf = vec![0u8; 88 + 512];
                buf[0..4].copy_from_slice(&88u32.to_le_bytes());
                buf[80..84].copy_from_slice(&512u32.to_le_bytes());
                let mut disp = 0u64;
                let name = if SymFromAddr(p, *addr, &mut disp, buf.as_mut_ptr()) != 0 {
                    let len = u32::from_le_bytes(buf[76..80].try_into().unwrap()) as usize;
                    String::from_utf8_lossy(&buf[84..84 + len.min(512)]).to_string()
                } else {
                    format!("{:#x}", addr >> 12 << 12)
                };
                *crow.entry(name).or_insert(0) += n;
            }
        }
        unsafe {
            let p = GetCurrentProcess();
            let name_of = |addr: u64| -> String {
                if addr == 0 {
                    return String::new();
                }
                let mut buf = vec![0u8; 88 + 512];
                buf[0..4].copy_from_slice(&88u32.to_le_bytes());
                buf[80..84].copy_from_slice(&512u32.to_le_bytes());
                let mut disp = 0u64;
                if SymFromAddr(p, addr, &mut disp, buf.as_mut_ptr()) != 0 {
                    let len = u32::from_le_bytes(buf[76..80].try_into().unwrap()) as usize;
                    let n = String::from_utf8_lossy(&buf[84..84 + len.min(512)]).to_string();
                    n.chars().take(90).collect()
                } else {
                    format!("{:#x}", addr >> 12 << 12)
                }
            };
            let mut agg: HashMap<String, u32> = HashMap::new();
            let mut incl: HashMap<String, u32> = HashMap::new();
            let mut busy = 0u32;
            let mut cache: HashMap<u64, String> = HashMap::new();
            for (ch, n) in &chains {
                let names: Vec<String> = ch.iter().take_while(|a| **a != 0).map(|a| cache.entry(*a).or_insert_with(|| name_of(*a)).clone()).collect();
                if names[0].contains("WaitForAlert") {
                    continue;
                }
                busy += n;
                let mut seen: std::collections::HashSet<&String> = std::collections::HashSet::new();
                for nm in &names {
                    if seen.insert(nm) {
                        *incl.entry(nm.clone()).or_insert(0) += n;
                    }
                }
                if overture_base::options().debug_profile_chain.as_deref().is_some_and(|c| names[0].contains(c)) {
                    *agg.entry(names.iter().take(10).cloned().collect::<Vec<_>>().join(" < ")).or_insert(0) += n;
                }
            }
            let mut iv: Vec<_> = incl.into_iter().collect();
            iv.sort_by(|a, b| b.1.cmp(&a.1));
            eprintln!("--- inclusive (busy samples {busy})");
            for (k, n) in iv.iter().take(70) {
                eprintln!("  incl {:5.1}%  {}", *n as f64 * 100.0 / busy.max(1) as f64, k);
            }
            let mut av: Vec<_> = agg.into_iter().collect();
            av.sort_by(|a, b| b.1.cmp(&a.1));
            for (k, n) in av.iter().take(12) {
                eprintln!("  chain {:5}  {}", n, k);
            }
        }
        let mut cr: Vec<_> = crow.into_iter().collect();
        cr.sort_by(|a, b| b.1.cmp(&a.1));
        for (name, n) in cr.iter().take(12) {
            eprintln!("  caller {:5}  {}", n, name);
        }
        let mut pv: Vec<_> = by_pc.into_iter().collect();
        pv.sort_by(|a, b| b.1.cmp(&a.1));
        for (k, n) in pv.iter().take(80) {
            eprintln!("  pc {:6.2}%  {}", *n as f64 * 100.0 / total as f64, k);
        }
        let mut rows: Vec<_> = by_name.into_iter().collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1));
        eprintln!("--- profile: {total} samples");
        for (name, n) in rows.iter().take(45) {
            eprintln!("{:6.2}%  {}", *n as f64 * 100.0 / total as f64, name);
        }
    }
}

fn dump_jit(counts: &HashMap<u64, u32>, path: &str) {
    use std::io::Write;
    let mut hist = String::new();
    let mut pages: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
    for (addr, n) in counts {
        hist.push_str(&format!("{:x} {}
", addr, n));
        pages.insert(addr >> 12);
        pages.insert((addr >> 12) + 1);
        if (addr >> 12) > 0 {
            pages.insert((addr >> 12) - 1);
        }
    }
    let _ = std::fs::write(format!("{path}.hist"), hist);
    let mut bin: Vec<u8> = Vec::new();
    for pg in pages {
        let base = pg << 12;
        let mut mbi = [0u8; 48];
        let ok = unsafe { VirtualQuery(base as *const c_void, mbi.as_mut_ptr(), 48) } != 0 && u32::from_le_bytes(mbi[32..36].try_into().unwrap()) == 0x1000;
        if !ok {
            continue;
        }
        bin.extend_from_slice(&base.to_le_bytes());
        bin.extend_from_slice(unsafe { std::slice::from_raw_parts(base as *const u8, 4096) });
    }
    if let Ok(mut f) = std::fs::File::create(format!("{path}.pages")) {
        let _ = f.write_all(&bin);
    }
}
