use anyhow::Result;
use overture_engine::aot;
use overture_engine::bytecode::{FuncCode, NativeFn};
use std::cell::Cell;
use std::rc::Rc;

fn step_loop() -> NativeFn {
    aot::ov_step_loop
}

fn compile_fast(code: &FuncCode) -> Option<(usize, usize, Vec<(u32, u32)>)> {
    use crate::fast::b3emit::backend::Target;
    use crate::fast::b3emit::define as b3;
    let attempt = overture_base::crash::guarded(std::panic::AssertUnwindSafe(|| -> Result<Option<(usize, usize, Vec<(u32, u32)>)>> {
        let Some(built) = b3::define(Target::Jit, code, None, &[], b3::Mode::Fast)? else { return Ok(None) };
        if !built.ok {
            return Ok(None);
        }
        let jit = b3::compile_jit(built)?;
        Ok(Some((jit.start, jit.size, jit.rows)))
    }));
    match attempt {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            overture_base::log::debug("tier", format_args!("fast codegen failed for {}: {e}", code.name.to_string()));
            None
        }
        Err(_) => {
            overture_base::log::debug("tier", format_args!("fast codegen panicked for {} ({} ops), using the bytecode stepper", code.name.to_string(), code.ops.len()));
            None
        }
    }
}

pub fn compile_tree(root: &Rc<FuncCode>) {
    let all = aot::flatten(root);
    let use_fast = overture_base::options().opt_fast;
    let max_fast: usize = overture_base::options().opt_fast_max;
    let mut natives = Vec::with_capacity(all.len());
    let mut fasts: Vec<Option<overture_engine::fast::FastFn>> = Vec::with_capacity(all.len());
    for (fi, code) in all.iter().enumerate() {
        natives.push(Some(step_loop()));
        if overture_base::log::enabled(overture_base::log::Level::Debug, "tier") {
            overture_base::log::debug("tier", format_args!("fn {fi} {} kind={:?} ops={} eligible={}", code.name.to_string(), code.kind, code.ops.len(), crate::fast::eligible(code)));
        }
        let skip = overture_base::options().opt_fast_skip.iter().any(|n| *n == code.name.to_string());
        let mut f = None;
        if use_fast && !skip && fi < max_fast && crate::fast::eligible(code) {
            if let Some((start, size, rows)) = compile_fast(code) {
                if crate::fast::pcmap::enabled() {
                    let rows = rows.into_iter().map(|(off, pc)| overture_engine::stackmap::Row { off, pc }).collect();
                    overture_engine::stackmap::register(start, size, Rc::as_ptr(code), false, overture_engine::stackmap::Table::Owned(rows));
                }
                f = Some(unsafe { std::mem::transmute::<usize, overture_engine::fast::FastFn>(start) });
            }
        }
        if f.is_none() {
            crate::fast::report_fallback(code, "jit");
        }
        fasts.push(f);
    }
    aot::attach(root, &natives);
    overture_engine::fast::attach_fast(root, &fasts);
}

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
}

fn hook(root: &Rc<FuncCode>) {
    if ON.with(|o| o.get()) {
        compile_tree(root);
    }
}

pub fn release_native_jit() {
    ON.with(|o| o.set(false));
}

pub fn enable_native_jit(_optimize: bool) -> Result<()> {
    ON.with(|o| o.set(true));
    aot::set_compile_hook(hook);
    Ok(())
}
