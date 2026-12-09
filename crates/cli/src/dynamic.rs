use anyhow::{anyhow, Result};
use overture_engine::builtins::inspect;
use overture_engine::Vm;
use std::path::Path;

pub fn run(file: &Path, jit: bool) -> Result<i32> {
    overture_engine::gc::init_engine_thread();
    let source = overture_compiler::dynbuild::prepare(file)?.text;
    if source.contains("overture:ui") && overture_compiler::dynbuild::ui_linked() {
        return run_linked(file);
    }
    overture_engine::features::register_all();
    let mut vm = Vm::new();
    vm.set_stack_budget(64 << 20);
    vm.script_origin = std::rc::Rc::from(std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf()).to_string_lossy().as_ref());
    if jit {
        overture_compiler::bc::enable_native_jit(true)?;
    }
    let result = vm.run_main(|vm| vm.run_script(&source).map(|_| ()));
    match result {
        Ok(_) => Ok(vm.run_exit_hook().unwrap_or(0)),
        Err(e) => {
            eprintln!("Uncaught {}", inspect(&mut vm, &e));
            Ok(1)
        }
    }
}

fn run_linked(file: &Path) -> Result<i32> {
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("app");
    let dir = std::env::temp_dir().join(format!("overture-run-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let exe = dir.join(if cfg!(windows) { format!("{stem}.exe") } else { stem.to_string() });
    let opts = overture_compiler::CompileOptions::default();
    let built = overture_compiler::dynbuild::build_executable(file, &exe, &opts, false);
    let status = built.and_then(|rep| std::process::Command::new(&rep.exe).status().map_err(|e| anyhow!("cannot start {}: {e}", rep.exe.display())));
    let _ = std::fs::remove_dir_all(&dir);
    Ok(status?.code().unwrap_or(1))
}
