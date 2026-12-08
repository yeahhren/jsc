use anyhow::{anyhow, Result};
use jsc_engine::builtins::inspect;
use jsc_engine::Vm;
use std::path::Path;

pub fn run(file: &Path, jit: bool) -> Result<i32> {
    jsc_engine::gc::init_engine_thread();
    let source = std::fs::read_to_string(file).map_err(|e| anyhow!("cannot read {}: {e}", file.display()))?;
    let mut vm = Vm::new();
    vm.set_stack_budget(64 << 20);
    if jit {
        jsc_compiler::bc::enable_native_jit(true)?;
    }
    let result = vm.run_script(&source).and_then(|_| vm.run_event_loop());
    match result {
        Ok(_) => Ok(0),
        Err(e) => {
            eprintln!("Uncaught {}", inspect(&mut vm, &e));
            Ok(1)
        }
    }
}
