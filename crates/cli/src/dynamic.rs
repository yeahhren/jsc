use anyhow::{anyhow, Result};
use overture_engine::builtins::inspect;
use overture_engine::Vm;
use std::path::Path;

pub fn run(file: &Path, jit: bool) -> Result<i32> {
    overture_engine::gc::init_engine_thread();
    let source = overture_compiler::dynbuild::prepare(file)?.text;
    let mut vm = Vm::new();
    vm.set_stack_budget(64 << 20);
    if jit {
        overture_compiler::bc::enable_native_jit(true)?;
    }
    let result = vm.run_script(&source).and_then(|_| vm.run_event_loop());
    match result {
        Ok(_) => Ok(vm.run_exit_hook().unwrap_or(0)),
        Err(e) => {
            eprintln!("Uncaught {}", inspect(&mut vm, &e));
            Ok(1)
        }
    }
}
