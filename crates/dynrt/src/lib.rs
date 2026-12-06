use jsc_engine::builtins::inspect;
use jsc_engine::{image, Vm};

extern "C" {
    static jsc_image: u8;
    static jsc_image_len: u64;
}

const STACK_BYTES: usize = 256 * 1024 * 1024;

fn run() -> i32 {
    let bytes = unsafe { std::slice::from_raw_parts(&jsc_image as *const u8, jsc_image_len as usize) };
    let code = match image::decode(bytes) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 70;
        }
    };
    let mut vm = Vm::new();
    match vm.run_code(code).and_then(|_| vm.run_event_loop()) {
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
