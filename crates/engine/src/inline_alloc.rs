use crate::fast::FastCtx;
use crate::fast_ic::{PropCache, KIND_LIT};
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, ALL};
use crate::value::Value;
use crate::vm::Vm;

pub const TMPL_WORDS: usize = 40;

#[repr(C)]
pub struct InlineAlloc {
    pub cursor: *mut usize,
    pub limit: *const usize,
    pub base: usize,
    pub starts: usize,
    pub serial: *mut u32,
    pub live: *mut usize,
    pub obj_words: usize,
    pub obj_tmpl: [u64; TMPL_WORDS],
    pub arr_tmpl: [u64; TMPL_WORDS],
}

pub const IA_CURSOR: i32 = std::mem::offset_of!(InlineAlloc, cursor) as i32;
pub const IA_LIMIT: i32 = std::mem::offset_of!(InlineAlloc, limit) as i32;
pub const IA_BASE: i32 = std::mem::offset_of!(InlineAlloc, base) as i32;
pub const IA_STARTS: i32 = std::mem::offset_of!(InlineAlloc, starts) as i32;
pub const IA_SERIAL: i32 = std::mem::offset_of!(InlineAlloc, serial) as i32;
pub const IA_LIVE: i32 = std::mem::offset_of!(InlineAlloc, live) as i32;
pub const IA_OBJ_TMPL: i32 = std::mem::offset_of!(InlineAlloc, obj_tmpl) as i32;
pub const IA_ARR_TMPL: i32 = std::mem::offset_of!(InlineAlloc, arr_tmpl) as i32;

pub const SYMBOL: &str = "ov_inline_alloc";

#[no_mangle]
#[allow(non_upper_case_globals)]
pub static mut ov_inline_alloc: InlineAlloc = InlineAlloc {
    cursor: std::ptr::null_mut(),
    limit: std::ptr::null(),
    base: 0,
    starts: 0,
    serial: std::ptr::null_mut(),
    live: std::ptr::null_mut(),
    obj_words: 0,
    obj_tmpl: [0; TMPL_WORDS],
    arr_tmpl: [0; TMPL_WORDS],
};

pub fn obj_payload_words() -> usize {
    (crate::objref::OBJ_BASE - crate::objref::HEADER) / 8
}

pub fn init() {
    unsafe {
        let s = &mut *crate::gc::space::SPACE.get();
        let a = &mut *std::ptr::addr_of_mut!(ov_inline_alloc);
        a.cursor = std::ptr::addr_of_mut!(s.cur);
        a.limit = std::ptr::addr_of!(s.lim);
        a.base = s.base;
        a.starts = s.starts;
        a.serial = std::ptr::addr_of_mut!(crate::gc::handle::SERIAL);
        a.live = std::ptr::addr_of_mut!(crate::gc::handle::LIVE);
        let words = obj_payload_words();
        let prop_words = std::mem::size_of::<Prop>() / 8;
        if words + prop_words > TMPL_WORDS {
            return;
        }
        let o = Obj::with_inline(None, Class::Ordinary, 1);
        let p = o.0.addr() as *const u64;
        for i in 0..words {
            a.obj_tmpl[i] = *p.add(i);
        }
        let arr = Obj::with_inline(None, Class::Array, 1);
        {
            let d = &mut *arr.0.data.as_ptr();
            d.props.init_array(Vec::new(), 0.0);
            let sh = d.props.shape_addr();
            let Some(l) = crate::layout::measure() else { return };
            let vp = *((arr.0.addr() + l.vals_ptr as usize) as *const usize);
            if sh <= 1 || vp != arr.0.addr() + crate::objref::OBJ_INLINE - crate::objref::HEADER {
                return;
            }
            std::rc::Rc::increment_strong_count((sh + crate::property::RC_HDR) as *const crate::shape::Shape);
        }
        let p = arr.0.addr() as *const u64;
        for i in 0..words + prop_words {
            a.arr_tmpl[i] = *p.add(i);
        }
        a.obj_words = words;
    }
}

pub fn ready() -> bool {
    unsafe { (*std::ptr::addr_of!(ov_inline_alloc)).obj_words != 0 }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_cell_alloc(kind: u32, total: usize) -> *mut u8 {
    crate::objref::alloc_cell(kind as u8, total)
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_newlit(vm: *mut Vm, ctx: *const FastCtx, dst: *mut Value, cache: *mut PropCache, keys: *const u32, n: u32, h: u64) {
    let code = &*(*ctx).code;
    let n = n as usize;
    let o = Obj::with_inline(Some((*vm).intr.object_proto.clone()), Class::Ordinary, n);
    {
        let d = &mut *o.0.data.as_ptr();
        for i in 0..n {
            let key = PropKey::from_jsstr(code.strs[*keys.add(i) as usize].clone());
            d.props.insert(key, Prop::data(Value::Undefined, ALL));
        }
        let sh = d.props.shape_addr();
        let c = &mut *cache;
        if sh > 1 && d.props.named_count() == n && (c.kind != KIND_LIT || c.to != sh || c.holder != h as usize) {
            std::rc::Rc::increment_strong_count((sh + crate::property::RC_HDR) as *const crate::shape::Shape);
            c.shape = 0;
            c.holder = h as usize;
            c.to = sh;
            c.idx = n as u32;
            c.kind = KIND_LIT;
        }
    }
    std::ptr::write(dst, Value::Obj(o));
}

pub fn lit_hash<'a>(keys: impl Iterator<Item = &'a [u16]>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for k in keys {
        for u in k.iter().copied().chain(std::iter::once(0xFFFFu16)) {
            h ^= u as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h | 1
}

pub fn symbols() -> Vec<(&'static str, usize)> {
    vec![
        (SYMBOL, std::ptr::addr_of!(ov_inline_alloc) as usize),
        ("ov_f_cell_alloc", ov_f_cell_alloc as *const () as usize),
        ("ov_f_newlit", ov_f_newlit as *const () as usize),
    ]
}
