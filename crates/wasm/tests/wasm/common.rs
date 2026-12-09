#![allow(dead_code)]

use overture_wasm::*;
use std::rc::Rc;

pub fn module(wat_src: &str) -> Module {
    let bytes = wat::parse_str(wat_src).expect("wat");
    match Module::with_verifier(&bytes, true) {
        Ok(m) => m,
        Err(e) => panic!("compile failed: {e}"),
    }
}

pub fn instance(wat_src: &str) -> Rc<Instance> {
    Instance::new(&module(wat_src), vec![]).expect("instantiate")
}

pub fn func(inst: &Instance, name: &str) -> FuncRef {
    match inst.export(name) {
        Some(Extern::Func(f)) => f,
        _ => panic!("no function export {name}"),
    }
}

pub fn call(inst: &Instance, name: &str, args: &[Val]) -> Result<Vec<Val>, Trap> {
    func(inst, name).call(args)
}

pub fn call1(inst: &Instance, name: &str, args: &[Val]) -> Val {
    match call(inst, name, args) {
        Ok(v) => v[0],
        Err(t) => panic!("{name} trapped: {t}"),
    }
}

pub fn trap(inst: &Instance, name: &str, args: &[Val]) -> Trap {
    match call(inst, name, args) {
        Ok(v) => panic!("{name} did not trap, returned {v:?}"),
        Err(t) => t,
    }
}

pub fn i32s(v: i32) -> Val {
    Val::I32(v)
}

pub fn i64s(v: i64) -> Val {
    Val::I64(v)
}

pub fn f32s(v: f32) -> Val {
    Val::F32(v)
}

pub fn f64s(v: f64) -> Val {
    Val::F64(v)
}
