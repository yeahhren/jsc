use jsc_engine::builtins::inspect;
#[cfg(windows)]
mod prof;

use jsc_engine::bytecode::NativeFn;
use jsc_engine::fast::FastFn;
use jsc_engine::{aot, fast, image, Vm};

#[global_allocator]
static ALLOC: jsc_engine::gc::GcAlloc = jsc_engine::gc::GcAlloc;

extern "C" {
    static jsc_image: u8;
    static jsc_image_len: u64;
    static jsc_layout: u8;
    static jsc_layout_len: u64;
    static jsc_native_table: usize;
    static jsc_native_count: u64;
    static jsc_site_table: usize;
    static jsc_target_table: u8;
    static jsc_target_table_len: u64;
    static mut jsc_shape_table: u64;
    static jsc_shape_keys: u8;
    static jsc_shape_keys_len: u64;
    static jsc_prime: u8;
    static jsc_prime_len: u64;
}

const STACK_BYTES: usize = 256 * 1024 * 1024;

fn attach_native(code: &std::rc::Rc<jsc_engine::bytecode::FuncCode>) {
    let n = unsafe { jsc_native_count } as usize;
    let table = unsafe { std::slice::from_raw_parts(&jsc_native_table as *const usize, n * 3) };
    let natives: Vec<Option<NativeFn>> = (0..n).map(|i| unsafe { std::mem::transmute::<usize, Option<NativeFn>>(table[i * 3]) }).collect();
    let fasts: Vec<Option<FastFn>> = (0..n).map(|i| unsafe { std::mem::transmute::<usize, Option<FastFn>>(table[i * 3 + 1]) }).collect();
    let nums: Vec<usize> = (0..n).map(|i| table[i * 3 + 2]).collect();
    aot::attach(code, &natives);
    fast::attach_fast(code, &fasts);
    fast::attach_num(code, &nums);
    unsafe {
        let targets = std::slice::from_raw_parts(&jsc_target_table as *const u8, jsc_target_table_len as usize);
        jsc_fast::tier::init(code, &jsc_site_table as *const usize, targets);
    }
}

fn layout_matches() -> bool {
    let n = unsafe { jsc_layout_len } as usize;
    if n == 0 {
        return true;
    }
    let baked = unsafe { std::slice::from_raw_parts(&jsc_layout as *const u8, n) };
    matches!(jsc_engine::layout::measure(), Some(l) if l.to_bytes() == baked)
}

fn run() -> i32 {
    jsc_engine::gc::init_engine_thread();
    if !layout_matches() {
        eprintln!("runtime layout does not match the compiled image");
        return 70;
    }
    let bytes = unsafe { std::slice::from_raw_parts(&jsc_image as *const u8, jsc_image_len as usize) };
    let code = match image::decode(bytes) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 70;
        }
    };
    attach_native(&code);
    #[cfg(windows)]
    let sampler = prof::start();
    let mut vm = Vm::new();
    vm.set_stack_budget(64 << 20);
    unsafe {
        let keys = std::slice::from_raw_parts(&jsc_shape_keys as *const u8, jsc_shape_keys_len as usize);
        let table = std::ptr::addr_of_mut!(jsc_shape_table);
        jsc_fast::predict::init_shapes(keys, table);
        let prime = std::slice::from_raw_parts(&jsc_prime as *const u8, jsc_prime_len as usize);
        jsc_fast::predict::prime(prime, &jsc_site_table as *const usize, table as *const u64);
    }
    let outcome = vm.run_code(code).and_then(|_| vm.run_event_loop());
    #[cfg(windows)]
    if let Some(s) = sampler {
        s.finish();
    }
    match outcome {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("Uncaught {}", inspect(&mut vm, &e));
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    match std::thread::Builder::new().stack_size(STACK_BYTES).spawn(run) {
        Ok(h) => h.join().unwrap_or(70),
        Err(_) => 71,
    }
}
