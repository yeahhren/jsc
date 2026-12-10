use crate::bytecode::FuncCode;
use crate::env::Env;
use crate::fast::{FastCtx, FastFn};
use crate::gc::trace::{Trace, Tracer};
use crate::interp::{Flow, Resume};
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::cell::Cell;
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
    pub slots: Vec<Value>,
    pub code: Rc<FuncCode>,
    pub cenv: Option<Env>,
    pub this: Value,
    pub func: Obj,
    pub ff: FastFn,
}

pub fn resumable(code: &FuncCode) -> bool {
    matches!(code.kind, crate::object::ClosureKind::Generator | crate::object::ClosureKind::Async | crate::object::ClosureKind::AsyncArrow)
}

thread_local! {
    static CUR: Cell<*mut CoRec> = const { Cell::new(std::ptr::null_mut()) };
}

impl CoRec {
    pub fn new(code: Rc<FuncCode>, cenv: Option<Env>, this: Value, func: Obj, ff: FastFn) -> Box<CoRec> {
        Box::new(CoRec { state: 0, mode: MODE_NEXT, val: Value::Undefined, env: 0, tries: Vec::new(), slots: Vec::new(), code, cenv, this, func, ff })
    }
}

impl Drop for CoRec {
    fn drop(&mut self) {
        if self.env != 0 {
            drop(unsafe { std::mem::transmute::<usize, Env>(self.env) });
            self.env = 0;
        }
    }
}

impl Trace for CoRec {
    fn trace(&self, t: &mut dyn Tracer) {
        self.val.trace(t);
        self.slots.trace(t);
        self.cenv.trace(t);
        self.this.trace(t);
        self.func.trace(t);
        if self.env != 0 {
            let e = std::mem::ManuallyDrop::new(unsafe { std::mem::transmute::<usize, Env>(self.env) });
            (*e).trace(t);
        }
    }
}

pub enum Step {
    Suspend(Value),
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
    CUR.with(|c| c.set(rec));
    let mut out = std::mem::MaybeUninit::<Value>::uninit();
    let st = ff(vm, &ctx, args.as_ptr(), args.len() as u32, out.as_mut_ptr());
    let v = out.assume_init();
    match st {
        0 => Ok(Step::Done(v)),
        2 => Ok(Step::Suspend(v)),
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
    (*rec).val = v;
    run(vm, rec, &[])
}

pub unsafe fn resume_flow(vm: &mut Vm, rec: *mut CoRec, mode: Resume) -> JsResult<Flow> {
    match resume(vm, rec, mode)? {
        Step::Suspend(v) => Ok(Flow::Yield(v)),
        Step::Done(v) => Ok(Flow::Return(v)),
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_enter(_vm: *mut Vm) -> *mut CoRec {
    CUR.with(|c| c.replace(std::ptr::null_mut()))
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_restore(rec: *mut CoRec, base: *mut Value, ret: *mut Value, envp: *mut usize) -> u32 {
    let r = &mut *rec;
    if r.state == 0 {
        return 0;
    }
    let n = r.slots.len();
    let src = r.slots.as_ptr();
    if n > 0 {
        for i in 0..n - 1 {
            std::ptr::drop_in_place(base.add(i));
            std::ptr::write(base.add(i), std::ptr::read(src.add(i)));
        }
        std::ptr::drop_in_place(ret);
        std::ptr::write(ret, std::ptr::read(src.add(n - 1)));
    }
    r.slots.set_len(0);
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
    r.slots.clear();
    r.slots.reserve(live as usize + 1);
    for i in 0..live as usize {
        r.slots.push(std::mem::replace(&mut *base.add(i), Value::Undefined));
    }
    r.slots.push(std::mem::replace(&mut *ret, Value::Undefined));
    if r.env != 0 {
        drop(std::mem::transmute::<usize, Env>(r.env));
    }
    r.env = env;
    r.state = state;
}

#[no_mangle]
pub unsafe extern "C" fn ov_r_save_try(rec: *mut CoRec, k: u32, w: usize) {
    let r = &mut *rec;
    let k = k as usize;
    if r.tries.len() <= k {
        r.tries.resize(k + 1, 0);
    }
    r.tries[k] = w;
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
        ("ov_r_save_try", ov_r_save_try as usize),
        ("ov_r_unwind", ov_r_unwind as usize),
    ]
}
