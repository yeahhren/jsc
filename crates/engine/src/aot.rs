use crate::bytecode::{FuncCode, NativeFn};
use crate::interp::{Flow, Frame};
use crate::value::JsResult;
use crate::vm::Vm;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const SPECIAL: u32 = u32::MAX;

thread_local! {
    static OUTCOME: RefCell<Option<JsResult<Flow>>> = const { RefCell::new(None) };
    static PANIC: RefCell<Option<Box<dyn std::any::Any + Send>>> = const { RefCell::new(None) };
    static HOOK: Cell<Option<fn(&Rc<FuncCode>)>> = const { Cell::new(None) };
}

pub fn set_compile_hook(hook: fn(&Rc<FuncCode>)) {
    HOOK.with(|h| h.set(Some(hook)));
}

pub fn on_compiled(code: &Rc<FuncCode>) {
    if let Some(h) = HOOK.with(|h| h.get()) {
        h(code);
    }
}

pub fn flatten(root: &Rc<FuncCode>) -> Vec<Rc<FuncCode>> {
    fn walk(c: &Rc<FuncCode>, out: &mut Vec<Rc<FuncCode>>) {
        out.push(c.clone());
        for f in &c.funcs {
            walk(f, out);
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

pub fn attach(root: &Rc<FuncCode>, natives: &[Option<NativeFn>]) {
    for (code, n) in flatten(root).iter().zip(natives) {
        code.native.set(*n);
    }
}

pub unsafe fn run_native(vm: &mut Vm, f: &mut Frame, native: NativeFn) -> JsResult<Flow> {
    loop {
        native(vm as *mut Vm, f as *mut Frame, f.pc as u32);
        if let Some(p) = PANIC.with(|p| p.borrow_mut().take()) {
            std::panic::resume_unwind(p);
        }
        match OUTCOME.with(|o| o.borrow_mut().take()).expect("native code returned without an outcome") {
            Ok(Flow::Next) => {}
            Ok(other) => return Ok(other),
            Err(e) => f.handle_exception(e)?,
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_step(vm: *mut Vm, f: *mut Frame, i: u32) -> u32 {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| step_guarded(vm, f, i))) {
        Ok(r) => r,
        Err(p) => {
            PANIC.with(|slot| *slot.borrow_mut() = Some(p));
            SPECIAL
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_step_loop(vm: *mut Vm, f: *mut Frame, pc: u32) -> u32 {
    let mut pc = pc;
    loop {
        let r = ov_step(vm, f, pc);
        if r == SPECIAL {
            return 0;
        }
        pc = r;
    }
}

unsafe fn step_guarded(vm: *mut Vm, f: *mut Frame, i: u32) -> u32 {
    let (vm, f) = (&mut *vm, &mut *f);
    f.pc = i as usize;
    vm.ticks = vm.ticks.wrapping_add(1);
    if vm.ticks & 0xFFF == 0 {
        crate::gc::collect::poll(vm);
    }
    if (vm.ticks & 0xFFF == 0 || vm.aborted) && vm.deadline_exceeded() {
        f.handlers.clear();
        let r = vm.range_error::<()>("Execution time limit exceeded");
        OUTCOME.with(|o| *o.borrow_mut() = Some(r.map(|_| Flow::Next)));
        return SPECIAL;
    }
    let code: *const FuncCode = &*f.code;
    match crate::exec::step_slow(vm, f, &*code) {
        Ok(Flow::Next) => f.pc as u32,
        other => {
            OUTCOME.with(|o| *o.borrow_mut() = Some(other));
            SPECIAL
        }
    }
}

pub fn helper_symbols() -> Vec<(&'static str, usize)> {
    let mut v = vec![("ov_step", ov_step as usize), ("ov_step_loop", ov_step_loop as usize)];
    v.extend(crate::fast::symbols());
    v.extend(crate::coro::symbols());
    v.extend(crate::tni::symbols());
    v
}

pub fn trace_roots(t: &mut dyn crate::gc::trace::Tracer) {
    use crate::gc::trace::Trace;
    OUTCOME.with(|o| {
        if let Ok(b) = o.try_borrow() {
            if let Some(Ok(flow)) = b.as_ref() {
                match flow {
                    Flow::Return(v) | Flow::Yield(v) | Flow::YieldResult(v) | Flow::Await(v) => v.trace(t),
                    _ => {}
                }
            }
            if let Some(Err(v)) = b.as_ref() {
                v.trace(t);
            }
        }
    });
}
