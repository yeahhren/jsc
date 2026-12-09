use super::Kind;
use crate::convert::{to_int32_f64, to_uint32_f64};
use crate::object::{Class, Obj};

pub static TA_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn bump_epoch() {
    TA_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Release);
}

pub fn epoch_ptr() -> *const u64 {
    TA_EPOCH.as_ptr()
}

struct Span {
    ptr: *mut u8,
    len: usize,
    kind: Kind,
}

fn span(o: &Obj, index: f64, writing: bool) -> Option<Span> {
    if !(index >= 0.0) || index.fract() != 0.0 || index > 4294967295.0 {
        return None;
    }
    let d = unsafe { &*o.0.data.as_ptr() };
    let Class::TypedArray(v) = &d.class else { return None };
    let kind = v.kind;
    if matches!(kind, Kind::BigInt64 | Kind::BigUint64 | Kind::Float16) {
        return None;
    }
    let bd = unsafe { &mut *v.buffer.0.data.as_ptr() };
    let Class::ArrayBuffer(b) = &mut bd.class else { return None };
    if b.detached || (writing && b.immutable) {
        return None;
    }
    let size = kind.size();
    let buf_len = b.bytes.len();
    let n = match v.length {
        None if v.offset > buf_len => return None,
        None => (buf_len - v.offset) / size,
        Some(n) if v.offset + n * size > buf_len => return None,
        Some(n) => n,
    };
    let i = index as usize;
    if i >= n {
        return None;
    }
    let vp = &**v as *const crate::builtins::arraybuffer::ViewData as *mut crate::builtins::arraybuffer::ViewData;
    unsafe {
        (*vp).fast_ptr = b.bytes.as_mut_ptr().add(v.offset) as usize;
        (*vp).fast_len = n;
        (*vp).fast_w = !b.immutable;
        (*vp).fast_epoch = TA_EPOCH.load(std::sync::atomic::Ordering::Acquire);
    }
    Some(Span { ptr: unsafe { b.bytes.as_mut_ptr().add(v.offset + i * size) }, len: size, kind })
}

pub fn prime(o: &Obj) {
    let _ = span(o, 0.0, false);
}

pub fn get(o: &Obj, index: f64) -> Option<f64> {
    let s = span(o, index, false)?;
    debug_assert!(s.len == s.kind.size());
    unsafe {
        Some(match s.kind {
            Kind::Int8 => *(s.ptr as *const i8) as f64,
            Kind::Uint8 | Kind::Uint8C => *s.ptr as f64,
            Kind::Int16 => (s.ptr as *const i16).read_unaligned() as f64,
            Kind::Uint16 => (s.ptr as *const u16).read_unaligned() as f64,
            Kind::Int32 => (s.ptr as *const i32).read_unaligned() as f64,
            Kind::Uint32 => (s.ptr as *const u32).read_unaligned() as f64,
            Kind::Float32 => (s.ptr as *const f32).read_unaligned() as f64,
            Kind::Float64 => (s.ptr as *const f64).read_unaligned(),
            _ => return None,
        })
    }
}

pub fn set(o: &Obj, index: f64, x: f64) -> bool {
    let Some(s) = span(o, index, true) else { return false };
    unsafe {
        match s.kind {
            Kind::Int8 => *(s.ptr as *mut i8) = to_int32_f64(x) as i8,
            Kind::Uint8 => *s.ptr = to_int32_f64(x) as u8,
            Kind::Uint8C => {
                *s.ptr = if x.is_nan() { 0 } else { x.clamp(0.0, 255.0).round_ties_even() as u8 };
            }
            Kind::Int16 => (s.ptr as *mut i16).write_unaligned(to_int32_f64(x) as i16),
            Kind::Uint16 => (s.ptr as *mut u16).write_unaligned(to_int32_f64(x) as u16),
            Kind::Int32 => (s.ptr as *mut i32).write_unaligned(to_int32_f64(x)),
            Kind::Uint32 => (s.ptr as *mut u32).write_unaligned(to_uint32_f64(x)),
            Kind::Float32 => (s.ptr as *mut f32).write_unaligned(x as f32),
            Kind::Float64 => (s.ptr as *mut f64).write_unaligned(x),
            _ => return false,
        }
    }
    true
}

pub fn length(o: &Obj) -> Option<usize> {
    let d = unsafe { &*o.0.data.as_ptr() };
    let Class::TypedArray(v) = &d.class else { return None };
    let bd = unsafe { &*v.buffer.0.data.as_ptr() };
    let Class::ArrayBuffer(b) = &bd.class else { return None };
    if b.detached {
        return None;
    }
    let size = v.kind.size();
    let buf_len = b.bytes.len();
    match v.length {
        None if v.offset > buf_len => None,
        None => Some((buf_len - v.offset) / size),
        Some(n) if v.offset + n * size > buf_len => None,
        Some(n) => Some(n),
    }
}
