use super::install_global;
use crate::value::Value;
use crate::vm::Vm;

pub fn init(vm: &mut Vm) {
    let g = vm.global.clone();
    install_global(vm, "globalThis", Value::Obj(g.clone()));
    g.set_raw("undefined", Value::Undefined, 0);
    g.set_raw("NaN", Value::Num(f64::NAN), 0);
    g.set_raw("Infinity", Value::Num(f64::INFINITY), 0);
}
