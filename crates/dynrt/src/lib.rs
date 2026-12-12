#[cfg(all(windows, target_arch = "x86_64"))]
extern crate overture_ui as _;

use overture_engine::builtins::inspect;
#[cfg(windows)]
mod prof;

use overture_engine::bytecode::NativeFn;
use overture_engine::fast::FastFn;
use overture_engine::{aot, fast, image, Vm};

#[global_allocator]
static ALLOC: overture_engine::gc::GcAlloc = overture_engine::gc::GcAlloc;

extern "C" {
    static ov_image: u8;
    static ov_image_len: u64;
    static ov_layout: u8;
    static ov_layout_len: u64;
    static ov_native_table: usize;
    static ov_native_count: u64;
    static ov_site_table: usize;
    static ov_target_table: u8;
    static ov_target_table_len: u64;
    static mut ov_shape_table: u64;
    static ov_shape_keys: u8;
    static ov_shape_keys_len: u64;
    static ov_prime: u8;
    static ov_prime_len: u64;
    static ov_facts: u8;
    static ov_facts_len: u64;
    static ov_prelude: u8;
    static ov_prelude_len: u64;
    static ov_options: u8;
    static ov_options_len: u64;
    static ov_stackmap: u8;
    static ov_stackmap_tab: u8;
    static ov_stackmap_count: u64;
    static ov_feature_table: usize;
    static ov_feature_count: u64;
    static ov_bi_table: overture_engine::strip::Entry;
    static ov_bi_count: u64;
    static ov_bi_removed: u8;
    static ov_bi_removed_len: u64;
}

fn install_builtins() {
    unsafe {
        overture_engine::strip::install(std::slice::from_raw_parts(&ov_bi_table as *const overture_engine::strip::Entry, ov_bi_count as usize));
        overture_engine::strip::install_removed(std::slice::from_raw_parts(&ov_bi_removed as *const u8, ov_bi_removed_len as usize));
    }
}

fn activate_features() {
    let n = unsafe { ov_feature_count } as usize;
    let table = unsafe { std::slice::from_raw_parts(&ov_feature_table as *const usize, n) };
    for entry in table {
        let f: extern "C" fn() = unsafe { std::mem::transmute::<usize, extern "C" fn()>(*entry) };
        f();
    }
}

const STACK_BYTES: usize = 256 * 1024 * 1024;

fn attach_native(code: &std::rc::Rc<overture_engine::bytecode::FuncCode>) {
    let n = unsafe { ov_native_count } as usize;
    let table = unsafe { std::slice::from_raw_parts(&ov_native_table as *const usize, n * 3) };
    let natives: Vec<Option<NativeFn>> = (0..n).map(|i| unsafe { std::mem::transmute::<usize, Option<NativeFn>>(table[i * 3]) }).collect();
    let fasts: Vec<Option<FastFn>> = (0..n).map(|i| unsafe { std::mem::transmute::<usize, Option<FastFn>>(table[i * 3 + 1]) }).collect();
    let nums: Vec<usize> = (0..n).map(|i| table[i * 3 + 2]).collect();
    aot::attach(code, &natives);
    fast::attach_fast(code, &fasts);
    fast::attach_num(code, &nums);
    unsafe {
        let targets = std::slice::from_raw_parts(&ov_target_table as *const u8, ov_target_table_len as usize);
        overture_engine::features::start_tier(code, &ov_site_table as *const usize, targets);
    }
}

fn register_stackmap(code: &std::rc::Rc<overture_engine::bytecode::FuncCode>) {
    let all = aot::flatten(code);
    overture_engine::stackmap::set_flat(&all);
    let n = unsafe { ov_stackmap_count } as usize;
    if n == 0 {
        return;
    }
    let base = unsafe { &ov_stackmap as *const u8 };
    let rows = unsafe { &ov_stackmap_tab as *const u8 };
    for k in 0..n {
        unsafe {
            let e = base.add(k * 24);
            let addr = *(e as *const usize);
            let size = *(e.add(8) as *const u32) as usize;
            let fidx = *(e.add(12) as *const u32) as usize;
            let off = *(e.add(16) as *const u32) as usize;
            let len = *(e.add(20) as *const u32) as usize;
            if let Some(c) = all.get(fidx) {
                let table = overture_engine::stackmap::Table::Packed(std::slice::from_raw_parts(rows.add(off), len));
                overture_engine::stackmap::register(addr, size, std::rc::Rc::as_ptr(c), false, table);
            }
        }
    }
}

fn layout_matches() -> bool {
    let n = unsafe { ov_layout_len } as usize;
    if n == 0 {
        return true;
    }
    let baked = unsafe { std::slice::from_raw_parts(&ov_layout as *const u8, n) };
    matches!(overture_engine::layout::measure(), Some(l) if l.to_bytes() == baked)
}

fn init_options() {
    let mut o = overture_base::Options::default();
    let baked = unsafe { std::slice::from_raw_parts(&ov_options as *const u8, ov_options_len as usize) };
    if let Ok(s) = std::str::from_utf8(baked) {
        let _ = o.apply(s);
    }
    if let Ok(v) = std::env::var("OVERTURE_OPTIONS") {
        if let Err(e) = o.apply(&v) {
            eprintln!("overture: ignoring OVERTURE_OPTIONS: {e}");
        }
    }
    overture_base::options::init(o);
    overture_base::crash::install("overture", env!("CARGO_PKG_VERSION"));
}

fn install_prelude() {
    let bytes: &'static [u8] = unsafe { std::slice::from_raw_parts(&ov_prelude as *const u8, ov_prelude_len as usize) };
    if bytes.len() < 8 {
        return;
    }
    let n = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let srcs = overture_engine::builtins::prelude::sources();
    if n != srcs.len() {
        return;
    }
    let mut at = 8;
    let mut out = Vec::with_capacity(n);
    for s in srcs {
        let Some(len) = bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize) else { return };
        at += 4;
        let Some(img) = bytes.get(at..at + len) else { return };
        at += len;
        out.push((s, img));
    }
    overture_engine::features::install_precompiled(out);
}

fn run() -> i32 {
    init_options();
    #[cfg(windows)]
    let sampler = prof::start();
    activate_features();
    install_builtins();
    overture_engine::gc::init_engine_thread();
    if !layout_matches() {
        eprintln!("runtime layout does not match the compiled image");
        return 70;
    }
    let bytes = unsafe { std::slice::from_raw_parts(&ov_image as *const u8, ov_image_len as usize) };
    let code = match image::decode(bytes) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 70;
        }
    };
    attach_native(&code);
    unsafe {
        let fb = std::slice::from_raw_parts(&ov_facts as *const u8, ov_facts_len as usize);
        if let Some(f) = overture_fast::facts::Facts::decode(fb) {
            overture_fast::facts::install(f);
        }
    }
    register_stackmap(&code);
    install_prelude();
    let mut vm = Vm::new();
    vm.set_stack_budget(64 << 20);
    unsafe {
        let keys = std::slice::from_raw_parts(&ov_shape_keys as *const u8, ov_shape_keys_len as usize);
        let table = std::ptr::addr_of_mut!(ov_shape_table);
        overture_fast::predict::init_shapes(keys, table);
        let prime = std::slice::from_raw_parts(&ov_prime as *const u8, ov_prime_len as usize);
        overture_fast::predict::prime(prime, &ov_site_table as *const usize, table as *const u64);
    }
    let outcome = vm.run_main(|vm| vm.run_code(code).map(|_| ()));
    #[cfg(windows)]
    if let Some(s) = sampler {
        s.finish();
    }
    let rc = match outcome {
        Ok(_) => vm.run_exit_hook().unwrap_or(0),
        Err(e) => {
            eprintln!("Uncaught {}", inspect(&mut vm, &e));
            1
        }
    };
    overture_engine::tier::shutdown();
    overture_engine::host::ops::flush_stdio();
    std::mem::forget(vm);
    std::process::exit(rc)
}

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    match std::thread::Builder::new().stack_size(STACK_BYTES).spawn(run) {
        Ok(h) => h.join().unwrap_or(70),
        Err(_) => 71,
    }
}
