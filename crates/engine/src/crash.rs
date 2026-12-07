#![cfg(windows)]

#[repr(C)]
struct ExcRecord {
    code: u32,
    flags: u32,
    next: *mut ExcRecord,
    address: *mut u8,
    nparams: u32,
    info: [usize; 15],
}

#[repr(C)]
struct ExcPointers {
    record: *mut ExcRecord,
    context: *mut u8,
}

extern "system" {
    fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*mut ExcPointers) -> i32) -> *mut u8;
    fn GetModuleHandleA(name: *const u8) -> *mut u8;
}

unsafe extern "system" fn crash_trace(p: *mut ExcPointers) -> i32 {
    let r = &*(*p).record;
    if r.code == 0xC0000005 {
        let base = GetModuleHandleA(std::ptr::null());
        eprintln!("access violation at {:p} (image base {:p}, rva {:#x}) fault addr {:#x} kind {}", r.address, base, (r.address as usize).wrapping_sub(base as usize), r.info[1], r.info[0]);
        eprintln!("{}", std::backtrace::Backtrace::force_capture());
        std::process::exit(139);
    }
    0
}

pub fn install() {
    unsafe {
        AddVectoredExceptionHandler(1, crash_trace);
    }
}
