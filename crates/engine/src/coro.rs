use crate::bytecode::FuncCode;
use crate::env::Env;
use crate::fast::{FastCtx, FastFn};
use crate::gc::trace::{Trace, Tracer};
use crate::interp::{Flow, Resume};
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

pub const MODE_NEXT: u32 = 0;
pub const MODE_THROW: u32 = 1;
pub const MODE_RETURN: u32 = 2;

pub struct CoRec {
    pub state: u32,
    pub mode: u32,
    pub val: Value,
    pub env: usize,
    pub tries: Vec<usize>,
    slots: Slots,
    pub code: Rc<FuncCode>,
    pub cenv: Option<Env>,
    pub this: Value,
    pub func: Obj,
    pub ff: FastFn,
    pub dirty: bool,
}

static mut DIRTY: Vec<*const CoRec> = Vec::new();

const INLINE_SLOTS: usize = 8;

pub struct Slots {
    len: usize,
    inl: [std::mem::MaybeUninit<Value>; INLINE_SLOTS],
    heap: Vec<Value>,
}

impl Slots {
    fn new() -> Slots {
        Slots { len: 0, inl: [const { std::mem::MaybeUninit::uninit() }; INLINE_SLOTS], heap: Vec::new() }
    }

    fn buf(&mut self, n: usize) -> *mut Value {
        if n <= INLINE_SLOTS {
            self.inl.as_mut_ptr() as *mut Value
        } else {
            self.heap.reserve(n);
            self.heap.as_mut_ptr()
        }
    }

    fn ptr(&self) -> *const Value {
        if self.len <= INLINE_SLOTS {
            self.inl.as_ptr() as *const Value
        } else {
            self.heap.as_ptr()
        }
    }

    fn as_slice(&self) -> &[Value] {
        unsafe { std::slice::from_raw_parts(self.ptr(), self.len) }
    }

    fn clear(&mut self) {
        let n = std::mem::replace(&mut self.len, 0);
        let p = if n <= INLINE_SLOTS { self.inl.as_mut_ptr() as *mut Value } else { self.heap.as_mut_ptr() };
        unsafe { std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(p, n)) };
    }
}

impl Drop for Slots {
    fn drop(&mut self) {
        self.clear();
    }
}

unsafe fn mark_dirty(r: &mut CoRec) {
    if !r.dirty {
        r.dirty = true;
        (*std::ptr::addr_of_mut!(DIRTY)).push(r as *const CoRec);
    }
}

pub fn trace_dirty(t: &mut dyn Tracer) {
    unsafe {
        let d = &mut *std::ptr::addr_of_mut!(DIRTY);
        for p in d.iter() {
            (**p).trace(t);
        }
    }
}

pub fn clear_dirty() {
    unsafe {
        let d = &mut *std::ptr::addr_of_mut!(DIRTY);
        for p in d.iter() {
            (*(*p as *mut CoRec)).dirty = false;
        }
        d.clear();
    }
}

pub fn resumable(code: &FuncCode) -> bool {
    matches!(code.kind, crate::object::ClosureKind::Generator | crate::object::ClosureKind::AsyncGenerator | crate::object::ClosureKind::Async | crate::object::ClosureKind::AsyncArrow)
}

impl CoRec {
    pub fn new(code: Rc<FuncCode>, cenv: Option<Env>, this: Value, func: Obj, ff: FastFn) -> Box<CoRec> {
        Box::new(CoRec::make(code, cenv, this, func, ff))
    }

    pub fn make(code: Rc<FuncCode>, cenv: Option<Env>, this: Value, func: Obj, ff: FastFn) -> CoRec {
        CoRec { state: 0, mode: MODE_NEXT, val: Value::Undefined, env: 0, tries: Vec::new(), slots: Slots::new(), code, cenv, this, func, ff, dirty: false }
    }

    pub fn unlist(&mut self) {
        if self.dirty {
            unsafe {
                let d = &mut *std::ptr::addr_of_mut!(DIRTY);
                let me = self as *const CoRec;
                if let Some(i) = d.iter().rposition(|p| *p == me) {
                    d.swap_remove(i);
                }
            }
            self.dirty = false;
        }
    }

    pub fn relist(&mut self) {
        unsafe { mark_dirty(self) }
    }
}

impl Drop for CoRec {
    fn drop(&mut self) {
        if self.dirty {
            unsafe {
                let d = &mut *std::ptr::addr_of_mut!(DIRTY);
                let me = self as *const CoRec;
                if let Some(i) = d.iter().position(|p| *p == me) {
                    d.swap_remove(i);
                }
            }
        }
        if self.env != 0 {
            drop(unsafe { std::mem::transmute::<usize, Env>(self.env) });
            self.env = 0;
        }
    }
}

impl Trace for CoRec {
    fn trace(&self, t: &mut dyn Tracer) {
        self.val.trace(t);
        self.slots.as_slice().trace(t);
        self.cenv.trace(t);
        self.this.trace(t);
        self.func.trace(t);
        if self.env != 0 {
            let e = std::mem::ManuallyDrop::new(unsafe { std::mem::transmute::<usize, Env>(self.env) });
            (*e).trace(t);
        }
        for &w in self.tries.iter() {
            if w != 0 {
                let e = std::mem::ManuallyDrop::new(unsafe { std::mem::transmute::<usize, Env>(w) });
                (*e).trace(t);
            }
        }
    }
}

pub enum Step {
    Suspend(Value),
    Raw(Value),
    Await(Value),
    Done(Value),
}

pub unsafe fn run(vm: &mut Vm, rec: *mut CoRec, args: &[Value]) -> JsResult<Step> {
    let r = &mut *rec;
    if let Some(f) = r.code.resume.get() {
        r.ff = f;
    }
    let r = &*rec;
    let ctx = FastCtx { code: &*r.code, env: &r.cenv, this: &r.this, func: &r.func, nt: std::ptr::null() };
    let ff = r.ff;
    vm.co_cur = rec as usize;
    let mut out = std::mem::MaybeUninit::<Value>::uninit();
    let st = ff(vm, &ctx, args.as_ptr(), args.len() as u32, out.as_mut_ptr());
    let v = out.assume_init();
    match st {
        0 => Ok(Step::Done(v)),
        2 => Ok(Step::Suspend(v)),
        3 => Ok(Step::Raw(v)),
        4 => Ok(Step::Await(v)),
        _ => Err(v),
    }
}

pub unsafe fn resume(vm: &mut Vm, rec: *mut CoRec, mode: Resume) -> JsResult<Step> {
    let (m, v) = match mode {
        Resume::Next(v) => (MODE_NEXT, v),
        Resume::Throw(v) => (MODE_THROW, v),
        Resume::Return(v) => (MODE_RETURN, v),
    };
    (*rec).mode = m;
    crate::gc::collect::shade_value(&v);
    (*rec).val = v;
    mark_dirty(&mut *rec);
    run(vm, rec, &[])
}

pub unsafe fn resume_flow(vm: &mut Vm, rec: *mut CoRec, mode: Resume) -> JsResult<Flow> {
    match resume(vm, rec, mode)? {
        Step::Suspend(v) => Ok(Flow::Yield(v)),
        Step::Raw(v) => Ok(Flow::YieldResult(v)),
        Step::Await(v) => Ok(Flow::Await(v)),
        Step::Done(v) => Ok(Flow::Return(v)),
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_enter(vm: *mut Vm) -> *mut CoRec {
    std::mem::replace(&mut (*vm).co_cur, 0) as *mut CoRec
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_restore(rec: *mut CoRec, base: *mut Value, ret: *mut Value, envp: *mut usize) -> u32 {
    let r = &mut *rec;
    if r.state == 0 {
        return 0;
    }
    let n = r.slots.len;
    let src = r.slots.ptr();
    if n > 0 {
        std::ptr::copy_nonoverlapping(src, base, n - 1);
        std::ptr::drop_in_place(ret);
        std::ptr::write(ret, std::ptr::read(src.add(n - 1)));
    }
    r.slots.len = 0;
    std::ptr::write(envp, std::mem::replace(&mut r.env, 0));
    r.state | (r.mode << 24)
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_try(rec: *mut CoRec, k: u32) -> usize {
    let r = &*rec;
    r.tries.get(k as usize).copied().unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_val(rec: *mut CoRec, dst: *mut Value) {
    let v = std::mem::replace(&mut (*rec).val, Value::Undefined);
    if dst.is_null() {
        drop(v);
    } else {
        std::ptr::drop_in_place(dst);
        std::ptr::write(dst, v);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_save(rec: *mut CoRec, base: *mut Value, live: u32, ret: *mut Value, env: usize, state: u32) {
    let r = &mut *rec;
    let live = live as usize;
    r.slots.clear();
    let dst = r.slots.buf(live + 1);
    std::ptr::copy_nonoverlapping(base, dst, live);
    std::ptr::write(dst.add(live), std::mem::replace(&mut *ret, Value::Undefined));
    r.slots.len = live + 1;
    if r.env != 0 {
        drop(std::mem::transmute::<usize, Env>(r.env));
    }
    r.env = env;
    r.state = state;
    if crate::gc::collect::marking() {
        for v in r.slots.as_slice().iter() {
            crate::gc::collect::shade_value(v);
        }
        if env != 0 {
            crate::gc::collect::shade_env(env);
        }
    }
    mark_dirty(r);
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_delegate(vm: *mut Vm, rec: *mut CoRec, base: *mut Value, ret: *mut Value, exc: *mut Value, out: *mut Value, first: u32) -> u32 {
    let vm = &mut *vm;
    let mode = if first != 0 {
        let iterable = std::mem::replace(&mut *base, Value::Undefined);
        match vm.get_iterator(&iterable) {
            Ok(r) => {
                *base = r.iter;
                *base.add(1) = r.next;
            }
            Err(e) => {
                std::ptr::write(exc, e);
                return 1;
            }
        }
        Resume::Next(Value::Undefined)
    } else {
        let r = &mut *rec;
        let v = std::mem::replace(&mut r.val, Value::Undefined);
        match r.mode {
            MODE_THROW => Resume::Throw(v),
            MODE_RETURN => Resume::Return(v),
            _ => Resume::Next(v),
        }
    };
    match crate::delegate::step_native(vm, &mut *base, &mut *base.add(1), mode) {
        Ok(crate::delegate::Delegated::Done(v)) => {
            *base = v;
            0
        }
        Ok(crate::delegate::Delegated::Return(v)) => {
            *ret = v;
            std::ptr::write(exc, Value::Empty);
            1
        }
        Ok(crate::delegate::Delegated::Yield(r)) => {
            std::ptr::write(out, r);
            2
        }
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_save_try(rec: *mut CoRec, k: u32, w: usize) {
    let r = &mut *rec;
    let k = k as usize;
    if r.tries.len() <= k {
        r.tries.resize(k + 1, 0);
    }
    r.tries[k] = w;
    if w != 0 && crate::gc::collect::marking() {
        crate::gc::collect::shade_env(w);
    }
    mark_dirty(r);
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_unwind(base: *mut Value, total: u32, exc: *mut Value, out: *mut Value, ret: *mut Value) -> u32 {
    let e = std::mem::replace(&mut *exc, Value::Undefined);
    let st = if e.is_empty() && !ret.is_null() {
        std::ptr::write(out, std::mem::replace(&mut *ret, Value::Undefined));
        0
    } else {
        std::ptr::write(out, e);
        1
    };
    for i in 0..total as usize {
        std::ptr::drop_in_place(base.add(i));
        std::ptr::write(base.add(i), Value::Undefined);
    }
    st
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_await_now(vm: *mut Vm, rec: *mut CoRec, slot: *mut Value) -> u32 {
    let vm = &mut *vm;
    if vm.inline_rec != rec as usize || !vm.jobs.is_empty() {
        return 0;
    }
    match (*slot).view() {
        crate::value::View::Obj(o) => match crate::promise::fulfilled_plain(vm, o) {
            Some(v) => {
                *slot = v;
                1
            }
            None => 0,
        },
        _ => 1,
    }
}

pub fn symbols() -> Vec<(&'static str, usize)> {
    vec![
        ("ov_r_await_now", ov_r_await_now as usize),
        ("ov_r_enter", ov_r_enter as usize),
        ("ov_r_restore", ov_r_restore as usize),
        ("ov_r_try", ov_r_try as usize),
        ("ov_r_val", ov_r_val as usize),
        ("ov_r_save", ov_r_save as usize),
        ("ov_r_delegate", ov_r_delegate as usize),
        ("ov_r_save_try", ov_r_save_try as usize),
        ("ov_r_unwind", ov_r_unwind as usize),
    ]
}
