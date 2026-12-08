#![allow(clippy::missing_safety_doc)]
#![allow(static_mut_refs)]

use std::alloc::{alloc as sys_alloc, dealloc as sys_dealloc, Layout};
use std::cell::UnsafeCell;
use std::io::Write;

pub const STATIC_RC: u32 = 1 << 30;

pub const KIND_STRUCT: u8 = 0;
pub const KIND_STR: u8 = 1;
pub const KIND_ARR_SCALAR: u8 = 2;
pub const KIND_ARR_PTR: u8 = 3;
pub const KIND_ARR_BYTE: u8 = 4;

pub const FLAG_ASCII: u8 = 1;

#[repr(C)]
pub struct Hdr {
    pub rc: u32,
    pub kind: u8,
    pub flags: u8,

    pub nslots: u16,

    pub mask: u64,
}

pub const HDR_SIZE: usize = 16;

pub const STR_LEN_OFF: usize = 16;
pub const STR_DATA_OFF: usize = 24;

pub const ARR_LEN_OFF: usize = 16;
pub const ARR_CAP_OFF: usize = 24;
pub const ARR_DATA_OFF: usize = 32;
pub const ARR_SIZE: usize = 40;

#[repr(C)]
struct StrObj {
    hdr: Hdr,
    len: u64,
}
#[repr(C)]
struct ArrObj {
    hdr: Hdr,
    len: u64,
    cap: u64,
    data: *mut u64,
}

const MAX_CLASS: usize = 32;
const CHUNK: usize = 256 * 1024;

struct Heap {
    free: [*mut u8; MAX_CLASS + 1],
    bump: *mut u8,
    end: *mut u8,
    live: i64,

    stack: *mut *mut Hdr,
    stack_len: usize,
    stack_cap: usize,
    draining: bool,
}

struct HeapCell(UnsafeCell<Heap>);
unsafe impl Sync for HeapCell {}
static HEAP: HeapCell = HeapCell(UnsafeCell::new(Heap {
    free: [std::ptr::null_mut(); MAX_CLASS + 1],
    bump: std::ptr::null_mut(),
    end: std::ptr::null_mut(),
    live: 0,
    stack: std::ptr::null_mut(),
    stack_len: 0,
    stack_cap: 0,
    draining: false,
}));

#[inline(always)]
fn heap() -> &'static mut Heap {
    unsafe { &mut *HEAP.0.get() }
}

#[inline]
unsafe fn raw_alloc(size: usize) -> *mut u8 {
    let cls = (size + 15) >> 4;
    if cls <= MAX_CLASS {
        let h = heap();
        let p = h.free[cls];
        if !p.is_null() {
            h.free[cls] = *(p as *mut *mut u8);
            return p;
        }
        let bytes = cls << 4;
        if (h.end as usize) - (h.bump as usize) < bytes || h.bump.is_null() {
            let c = sys_alloc(Layout::from_size_align_unchecked(CHUNK, 16));
            if c.is_null() {
                oom();
            }
            h.bump = c;
            h.end = c.add(CHUNK);
        }
        let p = h.bump;
        h.bump = h.bump.add(bytes);
        p
    } else {
        let p = sys_alloc(Layout::from_size_align_unchecked(size, 16));
        if p.is_null() {
            oom();
        }
        p
    }
}

#[inline]
unsafe fn raw_free(p: *mut u8, size: usize) {
    let cls = (size + 15) >> 4;
    if cls <= MAX_CLASS {
        let h = heap();
        *(p as *mut *mut u8) = h.free[cls];
        h.free[cls] = p;
    } else {
        sys_dealloc(p, Layout::from_size_align_unchecked(size, 16));
    }
}

#[cold]
fn oom() -> ! {
    rt_panic_str("out of memory");
}

#[inline]
unsafe fn new_obj(size: usize, kind: u8, flags: u8, nslots: u16, mask: u64) -> *mut Hdr {
    let p = raw_alloc(size) as *mut Hdr;
    heap().live += 1;
    p.write(Hdr { rc: 1, kind, flags, nslots, mask });
    p
}

#[inline]
unsafe fn push_pending(o: *mut Hdr) {
    let h = heap();
    if h.stack_len == h.stack_cap {
        let ncap = if h.stack_cap == 0 { 256 } else { h.stack_cap * 2 };
        let n = sys_alloc(Layout::array::<*mut Hdr>(ncap).unwrap()) as *mut *mut Hdr;
        if n.is_null() {
            oom();
        }
        if h.stack_cap != 0 {
            std::ptr::copy_nonoverlapping(h.stack, n, h.stack_len);
            sys_dealloc(h.stack as *mut u8, Layout::array::<*mut Hdr>(h.stack_cap).unwrap());
        }
        h.stack = n;
        h.stack_cap = ncap;
    }
    *h.stack.add(h.stack_len) = o;
    h.stack_len += 1;
}

#[inline]
unsafe fn dec_child(c: *mut Hdr) {
    if !c.is_null() {
        (*c).rc -= 1;
        if (*c).rc == 0 {
            push_pending(c);
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_free(o: *mut Hdr) {
    match (*o).kind {
        KIND_STRUCT if (*o).mask == 0 => {
            heap().live -= 1;
            raw_free(o as *mut u8, HDR_SIZE + 8 * (*o).nslots as usize);
            return;
        }
        KIND_STR => {
            heap().live -= 1;
            let len = (*(o as *mut StrObj)).len as usize;
            raw_free(o as *mut u8, STR_DATA_OFF + len);
            return;
        }
        _ => {}
    }
    push_pending(o);
    let h = heap();
    if h.draining {
        return;
    }
    h.draining = true;
    while h.stack_len > 0 {
        h.stack_len -= 1;
        let o = *h.stack.add(h.stack_len);
        h.live -= 1;
        match (*o).kind {
            KIND_STRUCT => {
                let n = (*o).nslots as usize;
                let mask = (*o).mask;
                let slots = (o as *mut u8).add(HDR_SIZE) as *mut u64;
                let mut m = mask;
                while m != 0 {
                    let i = m.trailing_zeros() as usize;
                    m &= m - 1;
                    dec_child(*slots.add(i) as *mut Hdr);
                }
                raw_free(o as *mut u8, HDR_SIZE + 8 * n);
            }
            KIND_STR => {
                let len = (*(o as *mut StrObj)).len as usize;
                raw_free(o as *mut u8, STR_DATA_OFF + len);
            }
            _ => {
                let a = o as *mut ArrObj;
                if (*o).kind == KIND_ARR_PTR {
                    for i in 0..(*a).len as usize {
                        dec_child(*(*a).data.add(i) as *mut Hdr);
                    }
                }
                if (*a).cap != 0 {
                    raw_free((*a).data as *mut u8, (*a).cap as usize * esize((*o).kind));
                }
                raw_free(o as *mut u8, ARR_SIZE);
            }
        }
    }
    h.draining = false;
}

#[no_mangle]
pub unsafe extern "C" fn rt_retain(p: *mut Hdr) {
    if !p.is_null() {
        (*p).rc += 1;
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_release(p: *mut Hdr) {
    if !p.is_null() {
        (*p).rc -= 1;
        if (*p).rc == 0 {
            rt_free(p);
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_alloc_struct(nslots: u32, mask: u64) -> *mut Hdr {
    let size = HDR_SIZE + 8 * nslots as usize;
    let o = new_obj(size, KIND_STRUCT, 0, nslots as u16, mask);
    std::ptr::write_bytes((o as *mut u8).add(HDR_SIZE), 0, 8 * nslots as usize);
    o
}

#[inline]
unsafe fn str_bytes<'a>(s: *const Hdr) -> &'a [u8] {
    let len = (*(s as *const StrObj)).len as usize;
    std::slice::from_raw_parts((s as *const u8).add(STR_DATA_OFF), len)
}
#[inline]
unsafe fn str_ref<'a>(s: *const Hdr) -> &'a str {
    std::str::from_utf8_unchecked(str_bytes(s))
}

unsafe fn new_str_uninit(len: usize, ascii: bool) -> (*mut Hdr, *mut u8) {
    let o = new_obj(STR_DATA_OFF + len, KIND_STR, if ascii { FLAG_ASCII } else { 0 }, 0, 0);
    (*(o as *mut StrObj)).len = len as u64;
    (o, (o as *mut u8).add(STR_DATA_OFF))
}

unsafe fn new_str(s: &str) -> *mut Hdr {
    let (o, d) = new_str_uninit(s.len(), s.is_ascii());
    std::ptr::copy_nonoverlapping(s.as_ptr(), d, s.len());
    o
}

#[no_mangle]
pub unsafe extern "C" fn rt_str_concat(a: *const Hdr, b: *const Hdr) -> *mut Hdr {
    let la = (*(a as *const StrObj)).len as usize;
    let lb = (*(b as *const StrObj)).len as usize;
    let ascii = (*a).flags & (*b).flags & FLAG_ASCII != 0;
    let (o, d) = new_str_uninit(la + lb, ascii);
    std::ptr::copy_nonoverlapping((a as *const u8).add(STR_DATA_OFF), d, la);
    std::ptr::copy_nonoverlapping((b as *const u8).add(STR_DATA_OFF), d.add(la), lb);
    o
}

#[no_mangle]
pub unsafe extern "C" fn rt_str_eq(a: *const Hdr, b: *const Hdr) -> u8 {
    (a == b || str_bytes(a) == str_bytes(b)) as u8
}

#[no_mangle]
pub unsafe extern "C" fn rt_str_cmp(a: *const Hdr, b: *const Hdr) -> i64 {
    match str_bytes(a).cmp(str_bytes(b)) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_str_len(s: *const Hdr) -> f64 {
    if (*s).flags & FLAG_ASCII != 0 {
        (*(s as *const StrObj)).len as f64
    } else {
        str_ref(s).encode_utf16().count() as f64
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_str_char_at(s: *const Hdr, idx: f64) -> *mut Hdr {
    let i = idx as i64;
    if (*s).flags & FLAG_ASCII != 0 {
        let b = str_bytes(s);
        if i >= 0 && (i as usize) < b.len() {
            return new_str(std::str::from_utf8_unchecked(&b[i as usize..i as usize + 1]));
        }
        return new_str("");
    }
    match str_ref(s).encode_utf16().nth(i.max(0) as usize) {
        Some(u) => new_str(&String::from_utf16_lossy(&[u])),
        None => new_str(""),
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_str_char_code_at(s: *const Hdr, idx: f64) -> f64 {
    let i = idx as i64;
    if i < 0 {
        return f64::NAN;
    }
    if (*s).flags & FLAG_ASCII != 0 {
        let b = str_bytes(s);
        return b.get(i as usize).map(|&c| c as f64).unwrap_or(f64::NAN);
    }
    str_ref(s).encode_utf16().nth(i as usize).map(|u| u as f64).unwrap_or(f64::NAN)
}

fn utf16_slice(s: &str, a: i64, b: i64) -> String {
    let u: Vec<u16> = s.encode_utf16().collect();
    let n = u.len() as i64;
    let norm = |x: i64| if x < 0 { (n + x).max(0) } else { x.min(n) };
    let (a, b) = (norm(a), norm(b));
    if a >= b {
        String::new()
    } else {
        String::from_utf16_lossy(&u[a as usize..b as usize])
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_str_slice(s: *const Hdr, a: f64, b: f64) -> *mut Hdr {
    let (a, b) = (sat(a), sat(b));
    if (*s).flags & FLAG_ASCII != 0 {
        let bytes = str_bytes(s);
        let n = bytes.len() as i64;
        let norm = |x: i64| if x < 0 { (n + x).max(0) } else { x.min(n) };
        let (a, b) = (norm(a), norm(b));
        if a >= b {
            return new_str("");
        }
        return new_str(std::str::from_utf8_unchecked(&bytes[a as usize..b as usize]));
    }
    new_str(&utf16_slice(str_ref(s), a, b))
}

fn sat(x: f64) -> i64 {
    if x.is_nan() {
        0
    } else {
        x as i64
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_str_index_of(s: *const Hdr, needle: *const Hdr) -> f64 {
    match str_ref(s).find(str_ref(needle)) {
        Some(b) => str_ref(s)[..b].encode_utf16().count() as f64,
        None => -1.0,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_includes(s: *const Hdr, needle: *const Hdr) -> u8 {
    str_ref(s).contains(str_ref(needle)) as u8
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_starts_with(s: *const Hdr, p: *const Hdr) -> u8 {
    str_ref(s).starts_with(str_ref(p)) as u8
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_ends_with(s: *const Hdr, p: *const Hdr) -> u8 {
    str_ref(s).ends_with(str_ref(p)) as u8
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_to_upper(s: *const Hdr) -> *mut Hdr {
    new_str(&str_ref(s).to_uppercase())
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_to_lower(s: *const Hdr) -> *mut Hdr {
    new_str(&str_ref(s).to_lowercase())
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_trim(s: *const Hdr) -> *mut Hdr {
    new_str(str_ref(s).trim())
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_repeat(s: *const Hdr, n: f64) -> *mut Hdr {
    if n < 0.0 || n.is_infinite() || n.is_nan() {
        rt_panic_str("RangeError: Invalid count value");
    }
    new_str(&str_ref(s).repeat(n as usize))
}

#[no_mangle]
pub unsafe extern "C" fn rt_str_split(s: *const Hdr, sep: *const Hdr) -> *mut Hdr {
    let arr = rt_array_new(KIND_ARR_PTR as u32, 0);
    let sp = str_ref(sep);
    let text = str_ref(s);
    if sp.is_empty() {
        for ch in text.chars() {
            let mut b = [0u8; 4];
            rt_array_push(arr, new_str(ch.encode_utf8(&mut b)) as u64);
        }
    } else {
        for part in text.split(sp) {
            rt_array_push(arr, new_str(part) as u64);
        }
    }
    arr
}

#[no_mangle]
pub unsafe extern "C" fn rt_str_from_utf8(p: *const u8, len: u64) -> *mut Hdr {
    new_str(std::str::from_utf8_unchecked(std::slice::from_raw_parts(p, len as usize)))
}

pub fn js_num_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let neg = x < 0.0;
    let sci = format!("{:e}", x.abs());
    let (mant, exp) = sci.split_once('e').unwrap();
    let e10: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = e10 + 1;
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if k <= n && n <= 21 {
        out.push_str(&digits);
        for _ in 0..(n - k) {
            out.push('0');
        }
    } else if 0 < n && n <= 21 {
        out.push_str(&digits[..n as usize]);
        out.push('.');
        out.push_str(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        for _ in 0..(-n) {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        let e = n - 1;
        out.push_str(&digits[..1]);
        if k > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if e < 0 { '-' } else { '+' });
        out.push_str(&e.abs().to_string());
    }
    out
}

#[no_mangle]
pub unsafe extern "C" fn rt_num_to_str(x: f64) -> *mut Hdr {
    if x == x.trunc() && x.abs() < 1e15 {
        let mut buf = [0u8; 24];
        let mut i = buf.len();
        let neg = x < 0.0;
        let mut n = x.abs() as u64;
        if n == 0 {
            i -= 1;
            buf[i] = b'0';
        }
        while n > 0 {
            i -= 1;
            buf[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
        if neg {
            i -= 1;
            buf[i] = b'-';
        }
        let len = buf.len() - i;
        let (o, d) = new_str_uninit(len, true);
        std::ptr::copy_nonoverlapping(buf.as_ptr().add(i), d, len);
        return o;
    }
    new_str(&js_num_to_string(x))
}

unsafe fn concat_n(parts: &[*const Hdr]) -> *mut Hdr {
    let mut total = 0usize;
    let mut ascii = true;
    for p in parts {
        total += (*(*p as *const StrObj)).len as usize;
        ascii &= (**p).flags & FLAG_ASCII != 0;
    }
    let (o, d) = new_str_uninit(total, ascii);
    let mut off = 0;
    for p in parts {
        let l = (*(*p as *const StrObj)).len as usize;
        std::ptr::copy_nonoverlapping((*p as *const u8).add(STR_DATA_OFF), d.add(off), l);
        off += l;
    }
    o
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_concat3(a: *const Hdr, b: *const Hdr, c: *const Hdr) -> *mut Hdr {
    concat_n(&[a, b, c])
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_concat4(a: *const Hdr, b: *const Hdr, c: *const Hdr, d: *const Hdr) -> *mut Hdr {
    concat_n(&[a, b, c, d])
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_concat5(
    a: *const Hdr,
    b: *const Hdr,
    c: *const Hdr,
    d: *const Hdr,
    e: *const Hdr,
) -> *mut Hdr {
    concat_n(&[a, b, c, d, e])
}
#[no_mangle]
pub unsafe extern "C" fn rt_str_concat6(
    a: *const Hdr,
    b: *const Hdr,
    c: *const Hdr,
    d: *const Hdr,
    e: *const Hdr,
    f: *const Hdr,
) -> *mut Hdr {
    concat_n(&[a, b, c, d, e, f])
}
#[no_mangle]
pub unsafe extern "C" fn rt_bool_to_str(b: u8) -> *mut Hdr {
    new_str(if b != 0 { "true" } else { "false" })
}

#[no_mangle]
pub unsafe extern "C" fn rt_num_to_fixed(x: f64, digits: f64) -> *mut Hdr {
    if !x.is_finite() {
        return new_str(&js_num_to_string(x));
    }
    let d = (digits as i64).clamp(0, 100) as usize;
    new_str(&format!("{:.*}", d, x))
}
#[no_mangle]
pub unsafe extern "C" fn rt_parse_float(s: *const Hdr) -> f64 {
    let t = str_ref(s).trim();

    let mut end = 0;
    for i in (1..=t.len()).rev() {
        if t.is_char_boundary(i) && t[..i].parse::<f64>().is_ok() {
            end = i;
            break;
        }
    }
    if end == 0 {
        f64::NAN
    } else {
        t[..end].parse().unwrap_or(f64::NAN)
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_parse_int(s: *const Hdr) -> f64 {
    let t = str_ref(s).trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return f64::NAN;
    }
    let v: f64 = digits.parse().unwrap_or(f64::NAN);
    if neg {
        -v
    } else {
        v
    }
}

macro_rules! math1 {
    ($($name:ident => $f:ident),*) => {$(
        #[no_mangle] pub extern "C" fn $name(x: f64) -> f64 { x.$f() }
    )*};
}
math1!(rt_sin => sin, rt_cos => cos, rt_tan => tan, rt_asin => asin, rt_acos => acos, rt_atan => atan,
       rt_exp => exp, rt_log => ln, rt_log2 => log2, rt_log10 => log10, rt_cbrt => cbrt);
#[no_mangle]
pub extern "C" fn rt_pow(a: f64, b: f64) -> f64 {
    if b.is_nan() || (a.abs() == 1.0 && b.is_infinite()) {
        f64::NAN
    } else {
        a.powf(b)
    }
}
#[no_mangle]
pub extern "C" fn rt_atan2(a: f64, b: f64) -> f64 {
    a.atan2(b)
}
#[no_mangle]
pub extern "C" fn rt_fmod(a: f64, b: f64) -> f64 {
    a % b
}
#[no_mangle]
pub extern "C" fn rt_round(x: f64) -> f64 {
    if !x.is_finite() || x.abs() >= 4503599627370496.0 {
        return x;
    }
    let f = x.floor();
    let r = if x - f >= 0.5 { f + 1.0 } else { f };
    if r == 0.0 && x < 0.0 {
        -0.0
    } else {
        r
    }
}
static mut RNG: u64 = 0x9E3779B97F4A7C15;
#[no_mangle]
pub unsafe extern "C" fn rt_random() -> f64 {
    RNG ^= RNG << 13;
    RNG ^= RNG >> 7;
    RNG ^= RNG << 17;
    (RNG >> 11) as f64 / (1u64 << 53) as f64
}
#[no_mangle]
pub extern "C" fn rt_now_ms() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}
#[no_mangle]
pub extern "C" fn rt_perf_now() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

#[inline]
fn esize(kind: u8) -> usize {
    if kind == KIND_ARR_BYTE {
        1
    } else {
        8
    }
}

#[inline]
unsafe fn arr_get(a: *const ArrObj, i: usize) -> u64 {
    if (*a).hdr.kind == KIND_ARR_BYTE {
        *((*a).data as *const u8).add(i) as u64
    } else {
        *(*a).data.add(i)
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_array_new(kind: u32, cap: u64) -> *mut Hdr {
    let o = new_obj(ARR_SIZE, kind as u8, 0, 0, 0);
    let a = o as *mut ArrObj;
    (*a).len = 0;
    (*a).cap = cap;
    (*a).data = if cap > 0 { raw_alloc(cap as usize * esize(kind as u8)) as *mut u64 } else { std::ptr::null_mut() };
    o
}

#[cold]
unsafe fn array_grow(a: *mut ArrObj) {
    let ncap = if (*a).cap == 0 { 4 } else { (*a).cap * 2 };
    let sz = esize((*a).hdr.kind);
    let nd = raw_alloc(ncap as usize * sz) as *mut u64;
    if (*a).cap != 0 {
        std::ptr::copy_nonoverlapping((*a).data as *const u8, nd as *mut u8, (*a).len as usize * sz);
        raw_free((*a).data as *mut u8, (*a).cap as usize * sz);
    }
    (*a).data = nd;
    (*a).cap = ncap;
}

#[no_mangle]
pub unsafe extern "C" fn rt_array_push(arr: *mut Hdr, v: u64) {
    let a = arr as *mut ArrObj;
    if (*a).len == (*a).cap {
        array_grow(a);
    }
    if (*a).hdr.kind == KIND_ARR_BYTE {
        *((*a).data as *mut u8).add((*a).len as usize) = v as u8;
    } else {
        *(*a).data.add((*a).len as usize) = v;
    }
    (*a).len += 1;
}

#[no_mangle]
pub unsafe extern "C" fn rt_array_pop(arr: *mut Hdr) -> u64 {
    let a = arr as *mut ArrObj;
    if (*a).len == 0 {
        rt_panic_str("RangeError: pop() on empty array (strict subset: no `undefined`)");
    }
    (*a).len -= 1;
    arr_get(a, (*a).len as usize)
}

#[no_mangle]
pub unsafe extern "C" fn rt_oob(idx: i64, len: u64) -> ! {
    rt_panic_str(&format!("RangeError: index {} out of bounds (length {})", idx, len));
}

#[no_mangle]
pub unsafe extern "C" fn rt_array_slice(arr: *const Hdr, a: f64, b: f64) -> *mut Hdr {
    let src = arr as *const ArrObj;
    let n = (*src).len as i64;
    let norm = |x: i64| if x < 0 { (n + x).max(0) } else { x.min(n) };
    let (lo, hi) = (norm(sat(a)), norm(sat(b)));
    let out = rt_array_new((*arr).kind as u32, (hi - lo).max(0) as u64);
    for i in lo..hi {
        let v = arr_get(src, i as usize);
        if (*arr).kind == KIND_ARR_PTR {
            rt_retain(v as *mut Hdr);
        }
        rt_array_push(out, v);
    }
    out
}

#[no_mangle]
pub unsafe extern "C" fn rt_array_join(arr: *const Hdr, sep: *const Hdr, elem: u32) -> *mut Hdr {
    let a = arr as *const ArrObj;
    let mut out = String::new();
    for i in 0..(*a).len as usize {
        if i > 0 {
            out.push_str(str_ref(sep));
        }
        let v = arr_get(a, i);
        match elem {
            0 => out.push_str(&js_num_to_string(f64::from_bits(v))),
            1 => out.push_str(if v != 0 { "true" } else { "false" }),
            _ => out.push_str(str_ref(v as *const Hdr)),
        }
    }
    new_str(&out)
}

#[no_mangle]
pub unsafe extern "C" fn rt_array_reverse(arr: *mut Hdr) {
    let a = arr as *mut ArrObj;
    if (*a).hdr.kind == KIND_ARR_BYTE {
        std::slice::from_raw_parts_mut((*a).data as *mut u8, (*a).len as usize).reverse();
    } else {
        std::slice::from_raw_parts_mut((*a).data, (*a).len as usize).reverse();
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_array_sort_num(arr: *mut Hdr) {
    let a = arr as *mut ArrObj;
    std::slice::from_raw_parts_mut((*a).data, (*a).len as usize)
        .sort_unstable_by(|x, y| f64::from_bits(*x).total_cmp(&f64::from_bits(*y)));
}

struct Out(UnsafeCell<Vec<u8>>);
unsafe impl Sync for Out {}
static OUT: Out = Out(UnsafeCell::new(Vec::new()));

#[inline]
fn out() -> &'static mut Vec<u8> {
    unsafe { &mut *OUT.0.get() }
}

pub fn flush_out() {
    let o = out();
    if !o.is_empty() {
        let so = std::io::stdout();
        let mut l = so.lock();
        let _ = l.write_all(o);
        let _ = l.flush();
        o.clear();
    }
}

#[inline]
fn emit(b: &[u8]) {
    let o = out();
    o.extend_from_slice(b);
    if o.len() > 1 << 16 {
        flush_out();
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_print_str(s: *const Hdr) {
    emit(str_bytes(s));
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_str_quoted(s: *const Hdr) {
    emit(b"'");
    emit(str_bytes(s));
    emit(b"'");
}
#[no_mangle]
pub extern "C" fn rt_print_num(x: f64) {
    emit(js_num_to_string(x).as_bytes());
}
#[no_mangle]
pub extern "C" fn rt_print_bool(b: u8) {
    emit(if b != 0 { b"true" } else { b"false" });
}
#[no_mangle]
pub unsafe extern "C" fn rt_print_lit(p: *const u8, len: u64) {
    emit(std::slice::from_raw_parts(p, len as usize));
}
#[no_mangle]
pub extern "C" fn rt_print_null() {
    emit(b"null");
}
#[no_mangle]
pub extern "C" fn rt_print_sep() {
    emit(b" ");
}
#[no_mangle]
pub extern "C" fn rt_print_nl() {
    emit(b"\n");
}

#[no_mangle]
pub unsafe extern "C" fn rt_print_array(arr: *const Hdr, base: u32, levels: u32) {
    let a = arr as *const ArrObj;
    let n = (*a).len as usize;
    if n == 0 {
        emit(b"[]");
        return;
    }
    emit(b"[ ");
    for i in 0..n {
        if i > 0 {
            emit(b", ");
        }
        let v = arr_get(a, i);
        if levels > 1 {
            rt_print_array(v as *const Hdr, base, levels - 1);
        } else {
            match base {
                0 => rt_print_num(f64::from_bits(v)),
                1 => rt_print_bool(v as u8),
                _ => rt_print_str_quoted(v as *const Hdr),
            }
        }
    }
    emit(b" ]");
}

pub fn rt_panic_str(msg: &str) -> ! {
    flush_out();
    overture_base::log::warn("rt", format_args!("Uncaught {msg}"));
    std::process::exit(1);
}

#[no_mangle]
pub unsafe extern "C" fn rt_throw(s: *const Hdr) -> ! {
    rt_panic_str(str_ref(s));
}

#[no_mangle]
pub extern "C" fn rt_init() {}

#[no_mangle]
pub extern "C" fn rt_live_objects() -> i64 {
    heap().live
}

#[no_mangle]
pub extern "C" fn rt_shutdown() -> i32 {
    flush_out();
    if overture_base::options().debug_leak_check {
        let live = heap().live;
        if live != 0 {
            overture_base::log::warn("rt", format_args!("LEAK: {live} object(s) still alive at exit"));
            return 3;
        }
        overture_base::log::warn("rt", format_args!("leak check: 0 objects alive"));
    }
    0
}

pub fn symbols() -> Vec<(&'static str, *const u8)> {
    macro_rules! syms { ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const u8)),*] }; }
    syms![
        rt_free,
        rt_retain,
        rt_release,
        rt_alloc_struct,
        rt_str_concat,
        rt_str_concat3,
        rt_str_concat4,
        rt_str_concat5,
        rt_str_concat6,
        rt_str_eq,
        rt_str_cmp,
        rt_str_len,
        rt_str_char_at,
        rt_str_char_code_at,
        rt_str_slice,
        rt_str_index_of,
        rt_str_includes,
        rt_str_starts_with,
        rt_str_ends_with,
        rt_str_to_upper,
        rt_str_to_lower,
        rt_str_trim,
        rt_str_repeat,
        rt_str_split,
        rt_str_from_utf8,
        rt_num_to_str,
        rt_num_to_fixed,
        rt_bool_to_str,
        rt_parse_float,
        rt_parse_int,
        rt_sin,
        rt_cos,
        rt_tan,
        rt_asin,
        rt_acos,
        rt_atan,
        rt_exp,
        rt_log,
        rt_log2,
        rt_log10,
        rt_cbrt,
        rt_pow,
        rt_atan2,
        rt_fmod,
        rt_round,
        rt_random,
        rt_now_ms,
        rt_perf_now,
        rt_array_new,
        rt_array_push,
        rt_array_pop,
        rt_oob,
        rt_array_slice,
        rt_array_join,
        rt_array_reverse,
        rt_array_sort_num,
        rt_print_str,
        rt_print_str_quoted,
        rt_print_num,
        rt_print_bool,
        rt_print_lit,
        rt_print_null,
        rt_print_sep,
        rt_print_nl,
        rt_print_array,
        rt_throw,
        rt_init,
        rt_live_objects,
        rt_shutdown,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn number_format() {
        assert_eq!(js_num_to_string(1.0), "1");
        assert_eq!(js_num_to_string(-1.5), "-1.5");
        assert_eq!(js_num_to_string(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(js_num_to_string(1e21), "1e+21");
        assert_eq!(js_num_to_string(1e-7), "1e-7");
        assert_eq!(js_num_to_string(123456789012345680000.0), "123456789012345680000");
        assert_eq!(js_num_to_string(0.000001), "0.000001");
    }
}
