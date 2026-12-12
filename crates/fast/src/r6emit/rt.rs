use overture_r6::relocatable::RuntimeFunction;

#[no_mangle]
pub extern "C" fn ov_b3_f2i(x: f64) -> i64 {
    x as i64
}

#[no_mangle]
pub extern "C" fn ov_b3_f2i32(x: f64) -> i64 {
    x as i32 as i64
}

extern "C" fn fmod_d(a: f64, b: f64) -> f64 {
    a % b
}

extern "C" fn ceil_d(a: f64) -> f64 {
    a.ceil()
}

extern "C" fn ceil_f(a: f32) -> f32 {
    a.ceil()
}

extern "C" fn floor_d(a: f64) -> f64 {
    a.floor()
}

extern "C" fn floor_f(a: f32) -> f32 {
    a.floor()
}

extern "C" fn trunc_d(a: f64) -> f64 {
    a.trunc()
}

extern "C" fn trunc_f(a: f32) -> f32 {
    a.trunc()
}

unsafe extern "C" fn memory_move(dst: *mut u8, src: *const u8, n: usize) {
    std::ptr::copy(src, dst, n)
}

pub fn symbols() -> Vec<(&'static str, usize)> {
    vec![("ov_b3_f2i", ov_b3_f2i as *const () as usize), ("ov_b3_f2i32", ov_b3_f2i32 as *const () as usize)]
}

pub fn runtime_address(f: RuntimeFunction) -> Option<usize> {
    Some(match f {
        RuntimeFunction::FmodDouble => fmod_d as *const () as usize,
        RuntimeFunction::CeilDouble => ceil_d as *const () as usize,
        RuntimeFunction::CeilFloat => ceil_f as *const () as usize,
        RuntimeFunction::FloorDouble => floor_d as *const () as usize,
        RuntimeFunction::FloorFloat => floor_f as *const () as usize,
        RuntimeFunction::TruncDouble => trunc_d as *const () as usize,
        RuntimeFunction::TruncFloat => trunc_f as *const () as usize,
        RuntimeFunction::MemoryMove | RuntimeFunction::GCSafeMemoryMove => memory_move as *const () as usize,
        _ => return None,
    })
}

pub fn runtime_symbol(f: RuntimeFunction) -> Option<&'static str> {
    Some(match f {
        RuntimeFunction::FmodDouble => "fmod",
        RuntimeFunction::CeilDouble => "ceil",
        RuntimeFunction::CeilFloat => "ceilf",
        RuntimeFunction::FloorDouble => "floor",
        RuntimeFunction::FloorFloat => "floorf",
        RuntimeFunction::TruncDouble => "trunc",
        RuntimeFunction::TruncFloat => "truncf",
        RuntimeFunction::MemoryMove | RuntimeFunction::GCSafeMemoryMove => "memmove",
        _ => return None,
    })
}
