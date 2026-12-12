use crate::bytecode::ScopeLayout;
use crate::object::Obj;
use crate::value::Value;
use crate::gc::handle::{self, Header, K_ENV, T_ENV};
use std::cell::{Ref, RefCell, RefMut};
use std::num::NonZeroU64;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

pub const MAX_INLINE_VARS: usize = 512;

pub enum EnvKind {
    Declarative,
    Object(Obj),
}

#[repr(C)]
pub struct EnvVars {
    ptr: *mut Value,
    len: u32,
    cap: u32,
    spilled: u64,
}

impl EnvVars {
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.len as usize
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline(always)]
    pub fn is_spilled(&self) -> bool {
        self.spilled != 0
    }

    #[inline(always)]
    pub fn capacity(&self) -> usize {
        self.cap as usize
    }

    pub fn push(&mut self, v: Value) {
        if self.len == self.cap {
            self.spill(((self.cap as usize) * 2).max(4));
        }
        unsafe { self.ptr.add(self.len as usize).write(v) };
        self.len += 1;
    }

    fn spill(&mut self, cap: usize) {
        let mut v: Vec<Value> = Vec::with_capacity(cap);
        unsafe {
            std::ptr::copy_nonoverlapping(self.ptr, v.as_mut_ptr(), self.len as usize);
            v.set_len(self.len as usize);
            if self.spilled != 0 {
                let old = Vec::from_raw_parts(self.ptr, 0, self.cap as usize);
                drop(old);
            }
        }
        let mut v = std::mem::ManuallyDrop::new(v);
        self.ptr = v.as_mut_ptr();
        self.cap = v.capacity() as u32;
        self.spilled = 1;
        unsafe { crate::gc::mm::note_env_vars(self as *const EnvVars as usize) };
    }

    fn from_vec(v: Vec<Value>) -> EnvVars {
        let mut v = std::mem::ManuallyDrop::new(v);
        EnvVars { ptr: v.as_mut_ptr(), len: v.len() as u32, cap: v.capacity() as u32, spilled: 1 }
    }
}

impl Drop for EnvVars {
    fn drop(&mut self) {
        unsafe {
            if self.spilled != 0 {
                drop(Vec::from_raw_parts(self.ptr, self.len as usize, self.cap as usize));
            } else if self.len != 0 {
                std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(self.ptr, self.len as usize));
            }
        }
    }
}

impl Deref for EnvVars {
    type Target = [Value];

    #[inline(always)]
    fn deref(&self) -> &[Value] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len as usize) }
    }
}

impl DerefMut for EnvVars {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [Value] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len as usize) }
    }
}

#[repr(C)]
pub struct EnvData {
    pub vars: EnvVars,
    pub layout: Rc<ScopeLayout>,
    pub kind: EnvKind,
    pub parent: Option<Env>,
}

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Env(NonZeroU64);

#[repr(C)]
struct EnvBox {
    hdr: Header,
    cell: RefCell<EnvData>,
    inline: [Value; 0],
}

pub const ENV_HEADER: usize = std::mem::offset_of!(EnvBox, cell);
pub const ENV_INLINE: usize = std::mem::offset_of!(EnvBox, inline);
pub const ENV_BASE: usize = std::mem::size_of::<EnvBox>();

thread_local! {
    static EMPTY_LAYOUT: Rc<ScopeLayout> = ScopeLayout::empty();
}

pub fn empty_layout() -> Rc<ScopeLayout> {
    EMPTY_LAYOUT.with(|l| l.clone())
}

#[inline(always)]
pub fn env_cell_bytes(n: usize) -> usize {
    (ENV_BASE + n * std::mem::size_of::<Value>() + 15) & !15
}

impl Env {
    #[inline(always)]
    unsafe fn alloc_raw(n: usize) -> (*mut u8, *mut Value) {
        let payload = crate::objref::alloc_cell(K_ENV, ENV_BASE + n * std::mem::size_of::<Value>());
        (payload, payload.add(ENV_INLINE - ENV_HEADER) as *mut Value)
    }

    #[inline(always)]
    unsafe fn finish(payload: *mut u8, vars: EnvVars, layout: Rc<ScopeLayout>, kind: EnvKind, parent: Option<Env>) -> Env {
        (payload as *mut RefCell<EnvData>).write(RefCell::new(EnvData { vars, layout, kind, parent }));
        let d = (*(payload as *const RefCell<EnvData>)).as_ptr();
        if crate::gc::mm::ENV_VARS_OFF == 0 {
            crate::gc::mm::ENV_VARS_OFF = std::ptr::addr_of!((*d).vars) as usize - payload as usize;
        }
        if (*d).vars.is_spilled() {
            crate::gc::mm::own(payload as usize);
        }
        Env(NonZeroU64::new_unchecked(handle::word_of(T_ENV, payload as usize)))
    }

    #[inline]
    fn alloc_with<F: FnMut(usize) -> Value>(n: usize, layout: Rc<ScopeLayout>, kind: EnvKind, parent: Option<Env>, mut fill: F) -> Env {
        unsafe {
            if n > MAX_INLINE_VARS {
                let v: Vec<Value> = (0..n).map(fill).collect();
                let (payload, _) = Env::alloc_raw(0);
                return Env::finish(payload, EnvVars::from_vec(v), layout, kind, parent);
            }
            let (payload, inline) = Env::alloc_raw(n);
            for i in 0..n {
                inline.add(i).write(fill(i));
            }
            let vars = EnvVars { ptr: inline, len: n as u32, cap: n as u32, spilled: 0 };
            Env::finish(payload, vars, layout, kind, parent)
        }
    }

    #[inline(always)]
    pub fn addr(&self) -> usize {
        (self.0.get() & handle::PTR_MASK) as usize
    }

    #[inline(always)]
    pub fn word(&self) -> u64 {
        self.0.get()
    }

    #[inline(always)]
    pub fn from_addr(p: usize) -> Env {
        Env(unsafe { NonZeroU64::new_unchecked(handle::word_of(T_ENV, p)) })
    }

    #[inline(always)]
    pub fn cell_ptr(&self) -> *const RefCell<EnvData> {
        self.addr() as *const RefCell<EnvData>
    }

    #[inline(always)]
    pub fn ptr_eq(&self, other: &Env) -> bool {
        self.0 == other.0
    }

    pub fn new(layout: Rc<ScopeLayout>, parent: Option<Env>) -> Env {
        let n = layout.tdz.len();
        let l = layout.clone();
        Env::alloc_with(n, layout, EnvKind::Declarative, parent, |i| if l.tdz[i] { Value::Empty } else { Value::Undefined })
    }

    pub fn with_object(obj: Obj, parent: Option<Env>) -> Env {
        Env::alloc_with(0, empty_layout(), EnvKind::Object(obj), parent, |_| Value::Undefined)
    }

    #[inline(always)]
    pub fn borrow(&self) -> Ref<'_, EnvData> {
        unsafe { (*self.cell_ptr()).borrow() }
    }

    #[inline(always)]
    pub fn borrow_mut(&self) -> RefMut<'_, EnvData> {
        crate::gc::collect::barrier(self.addr());
        unsafe { (*self.cell_ptr()).borrow_mut() }
    }

    pub fn parent(&self) -> Option<Env> {
        self.borrow().parent
    }

    pub fn ancestor(&self, hops: usize) -> Env {
        let mut env = *self;
        for _ in 0..hops {
            let next = env.parent().expect("scope chain shorter than compiled depth");
            env = next;
        }
        env
    }

    #[inline(always)]
    pub fn read_at(&self, hops: usize, slot: usize) -> Value {
        if hops == 0 {
            return self.get(slot);
        }
        self.ancestor(hops).get(slot)
    }

    pub fn write_at(&self, hops: usize, slot: usize, v: Value) -> bool {
        if hops == 0 {
            return self.write_initialized(slot, v);
        }
        self.ancestor(hops).write_initialized(slot, v)
    }

    fn write_initialized(&self, slot: usize, v: Value) -> bool {
        let mut d = self.borrow_mut();
        let cell = &mut d.vars[slot];
        if cell.is_empty() {
            return false;
        }
        *cell = v;
        true
    }

    #[inline(always)]
    pub fn get(&self, slot: usize) -> Value {
        self.borrow().vars[slot].clone()
    }

    pub fn set(&self, slot: usize, v: Value) {
        self.borrow_mut().vars[slot] = v;
    }

    pub fn copy(&self) -> Env {
        let d = self.borrow();
        let kind = match &d.kind {
            EnvKind::Declarative => EnvKind::Declarative,
            EnvKind::Object(o) => EnvKind::Object(*o),
        };
        let src: &[Value] = &d.vars;
        Env::alloc_with(src.len(), d.layout.clone(), kind, d.parent, |i| src[i].clone())
    }
}

pub const ENV_TMPL_WORDS: usize = 8;

#[derive(Clone, Copy, Default)]
pub struct EnvTemplate {
    pub words: u32,
    pub vars_ptr: u32,
    pub vars_lencap: u32,
    pub spilled: u32,
    pub layout: u32,
    pub parent: u32,
    pub inline: u32,
    pub tmpl: [u64; ENV_TMPL_WORDS],
}

pub fn env_template() -> Option<EnvTemplate> {
    let words = (ENV_BASE - ENV_HEADER) / 8;
    if words > ENV_TMPL_WORDS || std::mem::size_of::<RefCell<EnvData>>() != ENV_BASE - ENV_HEADER || std::mem::offset_of!(EnvVars, cap) != std::mem::offset_of!(EnvVars, len) + 4 {
        return None;
    }
    let mut buf = [0u64; ENV_TMPL_WORDS];
    let base = buf.as_mut_ptr() as usize;
    let layout = Rc::new(ScopeLayout { konst: Vec::new(), names: Vec::new(), tdz: Vec::new(), var_scope: false });
    let vars = EnvVars { ptr: std::ptr::NonNull::dangling().as_ptr(), len: 0, cap: 0, spilled: 0 };
    let cell = base as *mut RefCell<EnvData>;
    unsafe { cell.write(RefCell::new(EnvData { vars, layout, kind: EnvKind::Declarative, parent: None })) };
    let d = unsafe { &*(*cell).as_ptr() };
    let off = |p: usize| (p - base) as u32;
    let va = std::ptr::addr_of!(d.vars) as usize;
    let mut t = EnvTemplate {
        words: words as u32,
        vars_ptr: off(va + std::mem::offset_of!(EnvVars, ptr)),
        vars_lencap: off(va + std::mem::offset_of!(EnvVars, len)),
        spilled: off(va + std::mem::offset_of!(EnvVars, spilled)),
        layout: off(std::ptr::addr_of!(d.layout) as usize),
        parent: off(std::ptr::addr_of!(d.parent) as usize),
        inline: (ENV_INLINE - ENV_HEADER) as u32,
        tmpl: [0; ENV_TMPL_WORDS],
    };
    let kind_off = off(std::ptr::addr_of!(d.kind) as usize) as usize;
    t.tmpl[..words].copy_from_slice(&buf[..words]);
    unsafe { std::ptr::drop_in_place(cell) };
    if t.tmpl[t.parent as usize / 8] != 0 || t.tmpl[t.spilled as usize / 8] != 0 || kind_off % 8 != 0 {
        return None;
    }
    Some(t)
}

pub fn code_layout_offsets() -> Option<(u32, u32)> {
    let mut v: Vec<Rc<ScopeLayout>> = Vec::with_capacity(5);
    v.push(empty_layout());
    v.push(empty_layout());
    let words = unsafe { std::slice::from_raw_parts(&v as *const Vec<Rc<ScopeLayout>> as *const usize, 3) };
    let ptr = words.iter().position(|w| *w == v.as_ptr() as usize)?;
    let rc_word = unsafe { *(v.as_ptr() as *const usize) };
    if rc_word != Rc::as_ptr(&v[0]) as usize - 2 * std::mem::size_of::<usize>() {
        return None;
    }
    let fl = std::mem::offset_of!(crate::bytecode::FuncCode, fn_layout);
    let ls = std::mem::offset_of!(crate::bytecode::FuncCode, layouts) + ptr * 8;
    Some((fl as u32, ls as u32))
}

#[derive(Clone, Copy)]
pub struct EnvInline {
    pub t: EnvTemplate,
    pub code_fn_layout: u32,
    pub code_layouts: u32,
}

pub fn env_inline_info() -> Option<EnvInline> {
    static INFO: std::sync::OnceLock<Option<EnvInline>> = std::sync::OnceLock::new();
    *INFO.get_or_init(|| {
            let t = env_template()?;
            let (code_fn_layout, code_layouts) = code_layout_offsets()?;
            let patched = [t.vars_ptr, t.vars_lencap, t.layout, t.parent];
            if patched.iter().any(|o| o % 8 != 0) || t.inline != t.words * 8 {
                return None;
            }
            for w in 0..t.words as usize {
                if !patched.contains(&((w * 8) as u32)) && t.tmpl[w] != 0 {
                    return None;
                }
            }
            Some(EnvInline { t, code_fn_layout, code_layouts })
    })
}
