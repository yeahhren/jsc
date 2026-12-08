use crate::value::View;
use super::install_global;
use crate::native::arg;
use crate::value::Value;
use crate::vm::Vm;

pub fn init(vm: &mut Vm) {
    let g = vm.global.clone();
    install_global(vm, "globalThis", Value::Obj(g.clone()));
    g.set_raw("undefined", Value::Undefined, 0);
    g.set_raw("NaN", Value::Num(f64::NAN), 0);
    g.set_raw("Infinity", Value::Num(f64::INFINITY), 0);
    let eval = vm.native_fn("eval", 1, |vm, _, args, _| match arg(args, 0).view() {
        View::Str(s) => vm.eval_code(&s, None, 0),
        other => Ok(other.to_value()),
    });
    vm.intr.protos.insert("eval", eval.clone());
    install_global(vm, "eval", Value::Obj(eval));
}
