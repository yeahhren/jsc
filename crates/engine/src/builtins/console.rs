use super::inspect::{format_args, inspect};
use crate::value::Value;
use crate::vm::Vm;
use std::io::Write;

fn emit(vm: &mut Vm, args: &[Value], to_stderr: bool) {
    let line = format_args(vm, args);
    if to_stderr {
        let _ = writeln!(std::io::stderr(), "{line}");
    } else {
        let _ = writeln!(std::io::stdout(), "{line}");
    }
}

pub fn init(vm: &mut Vm) {
    let console = vm.new_object();
    for (name, stderr) in
        [("log", false), ("info", false), ("debug", false), ("error", true), ("warn", true), ("trace", true)]
    {
        vm.def_fn(&console, name, 0, move |vm, _, args, _| {
            emit(vm, args, stderr);
            Ok(Value::Undefined)
        });
    }
    vm.def_fn(&console, "dir", 0, |vm, _, args, _| {
        let v = args.first().cloned().unwrap_or(Value::Undefined);
        let s = inspect(vm, &v);
        let _ = writeln!(std::io::stdout(), "{s}");
        Ok(Value::Undefined)
    });
    super::install_global(vm, "console", Value::Obj(console));
}
