use crate::common::*;
use overture_wasm::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn host(f: impl Fn(&[Val]) -> Result<Vec<Val>, String> + 'static) -> HostFn {
    Rc::new(f)
}

#[test]
fn host_import_values_and_multi_results() {
    let m = module(
        r#"(module
          (import "env" "add" (func $add (param i32 i32) (result i32)))
          (import "env" "multi" (func $multi (param i32) (result i32 i64 f32 f64)))
          (import "env" "log" (func $log (param i64 f64)))
          (func (export "run") (param i32 i32) (result i32) local.get 0 local.get 1 call $add)
          (func (export "multi") (param i32) (result i32 i64 f32 f64) local.get 0 call $multi)
          (func (export "log") (param i64 f64) local.get 0 local.get 1 call $log))"#,
    );
    let logged = Rc::new(RefCell::new(Vec::new()));
    let l2 = logged.clone();
    let imports = vec![
        ImportValue::Func(
            FuncType { params: vec![ValType::I32, ValType::I32], results: vec![ValType::I32] },
            host(|a| match (a[0], a[1]) {
                (Val::I32(x), Val::I32(y)) => Ok(vec![Val::I32(x.wrapping_add(y))]),
                _ => Err("bad args".to_string()),
            }),
        ),
        ImportValue::Func(
            FuncType { params: vec![ValType::I32], results: vec![ValType::I32, ValType::I64, ValType::F32, ValType::F64] },
            host(|a| match a[0] {
                Val::I32(x) => Ok(vec![Val::I32(x), Val::I64(x as i64 * 1_000_000_000_000), Val::F32(x as f32 / 2.0), Val::F64(-(x as f64))]),
                _ => Err("bad args".to_string()),
            }),
        ),
        ImportValue::Func(
            FuncType { params: vec![ValType::I64, ValType::F64], results: vec![] },
            host(move |a| {
                l2.borrow_mut().push((a[0], a[1]));
                Ok(vec![])
            }),
        ),
    ];
    let i = Instance::new(&m, imports).unwrap();
    assert_eq!(call1(&i, "run", &[i32s(40), i32s(2)]), Val::I32(42));
    assert_eq!(call1(&i, "run", &[i32s(i32::MAX), i32s(1)]), Val::I32(i32::MIN));
    assert_eq!(
        call(&i, "multi", &[i32s(3)]).unwrap(),
        vec![Val::I32(3), Val::I64(3_000_000_000_000), Val::F32(1.5), Val::F64(-3.0)]
    );
    call(&i, "log", &[i64s(-9), f64s(0.5)]).unwrap();
    assert_eq!(logged.borrow().as_slice(), &[(Val::I64(-9), Val::F64(0.5))]);
}

#[test]
fn host_error_becomes_trap_and_recovers() {
    let m = module(
        r#"(module
          (import "env" "fail" (func $fail (param i32) (result i32)))
          (func (export "run") (param i32) (result i32) local.get 0 call $fail i32.const 1 i32.add))"#,
    );
    let i = Instance::new(
        &m,
        vec![ImportValue::Func(
            FuncType { params: vec![ValType::I32], results: vec![ValType::I32] },
            host(|a| match a[0] {
                Val::I32(0) => Err("boom".to_string()),
                Val::I32(x) => Ok(vec![Val::I32(x * 2)]),
                _ => unreachable!(),
            }),
        )],
    )
    .unwrap();
    assert_eq!(trap(&i, "run", &[i32s(0)]), Trap::Host("boom".to_string()));
    assert_eq!(call1(&i, "run", &[i32s(5)]), Val::I32(11));
}

#[test]
fn host_wrong_result_type_traps() {
    let m = module(
        r#"(module
          (import "env" "f" (func $f (result i32)))
          (func (export "run") (result i32) call $f))"#,
    );
    let i = Instance::new(
        &m,
        vec![ImportValue::Func(FuncType { params: vec![], results: vec![ValType::I32] }, host(|_| Ok(vec![Val::I64(1)])))],
    )
    .unwrap();
    assert!(matches!(trap(&i, "run", &[]), Trap::Host(_)));
}

#[test]
fn host_calls_back_into_wasm() {
    let m = module(
        r#"(module
          (import "env" "cb" (func $cb (param i32) (result i32)))
          (func (export "double") (param i32) (result i32) local.get 0 i32.const 2 i32.mul)
          (func (export "run") (param i32) (result i32) local.get 0 call $cb i32.const 1 i32.add))"#,
    );
    let slot: Rc<RefCell<Option<FuncRef>>> = Rc::new(RefCell::new(None));
    let s2 = slot.clone();
    let depth = Rc::new(Cell::new(0));
    let d2 = depth.clone();
    let i = Instance::new(
        &m,
        vec![ImportValue::Func(
            FuncType { params: vec![ValType::I32], results: vec![ValType::I32] },
            host(move |a| {
                d2.set(d2.get() + 1);
                let f = s2.borrow().clone().unwrap();
                f.call(a).map_err(|t| t.to_string())
            }),
        )],
    )
    .unwrap();
    *slot.borrow_mut() = Some(func(&i, "double"));
    assert_eq!(call1(&i, "run", &[i32s(20)]), Val::I32(41));
    assert_eq!(depth.get(), 1);
}

#[test]
fn trap_inside_callback_propagates() {
    let m = module(
        r#"(module
          (import "env" "cb" (func $cb (param i32) (result i32)))
          (func (export "div") (param i32 i32) (result i32) local.get 0 local.get 1 i32.div_s)
          (func (export "run") (param i32) (result i32) local.get 0 call $cb))"#,
    );
    let slot: Rc<RefCell<Option<FuncRef>>> = Rc::new(RefCell::new(None));
    let s2 = slot.clone();
    let i = Instance::new(
        &m,
        vec![ImportValue::Func(
            FuncType { params: vec![ValType::I32], results: vec![ValType::I32] },
            host(move |a| {
                let f = s2.borrow().clone().unwrap();
                let r = f.call(&[a[0], Val::I32(0)]).map_err(|t| t.to_string())?;
                Ok(r)
            }),
        )],
    )
    .unwrap();
    *slot.borrow_mut() = Some(func(&i, "div"));
    assert_eq!(trap(&i, "run", &[i32s(5)]), Trap::Host("integer divide by zero".to_string()));
}

#[test]
fn cross_instance_function_import_and_trap_propagation() {
    let a = instance(
        r#"(module
          (global $g (mut i32) (i32.const 0))
          (func (export "inc") (param i32) (result i32)
            global.get $g
            local.get 0
            i32.add
            global.set $g
            global.get $g)
          (func (export "div") (param i32 i32) (result i32) local.get 0 local.get 1 i32.div_s)
          (func (export "pair") (param i32) (result i32 i32) local.get 0 local.get 0 i32.const 1 i32.add))"#,
    );
    let b = module(
        r#"(module
          (import "a" "inc" (func $inc (param i32) (result i32)))
          (import "a" "div" (func $div (param i32 i32) (result i32)))
          (import "a" "pair" (func $pair (param i32) (result i32 i32)))
          (func (export "twice") (param i32) (result i32)
            local.get 0 call $inc drop
            local.get 0 call $inc)
          (func (export "div") (param i32 i32) (result i32) local.get 0 local.get 1 call $div i32.const 1 i32.add)
          (func (export "pair_sum") (param i32) (result i32) local.get 0 call $pair i32.add))"#,
    );
    let ib = Instance::new(&b, vec![ImportValue::Func2(func(&a, "inc")), ImportValue::Func2(func(&a, "div")), ImportValue::Func2(func(&a, "pair"))]).unwrap();
    assert_eq!(call1(&ib, "twice", &[i32s(5)]), Val::I32(10));
    assert_eq!(call1(&ib, "twice", &[i32s(1)]), Val::I32(12));
    assert_eq!(call1(&ib, "div", &[i32s(9), i32s(3)]), Val::I32(4));
    assert_eq!(trap(&ib, "div", &[i32s(9), i32s(0)]), Trap::DivideByZero);
    assert_eq!(call1(&ib, "div", &[i32s(9), i32s(3)]), Val::I32(4));
    assert_eq!(call1(&ib, "pair_sum", &[i32s(10)]), Val::I32(21));
}

#[test]
fn globals_imports_and_exports() {
    let m = module(
        r#"(module
          (import "env" "ro" (global $ro i32))
          (import "env" "rw" (global $rw (mut i64)))
          (global $own (export "own") (mut i32) (i32.const 5))
          (global $c (export "c") f64 (f64.const 1.5))
          (global $derived i32 (global.get $ro))
          (func (export "ro") (result i32) global.get $ro)
          (func (export "derived") (result i32) global.get $derived)
          (func (export "bump") (result i64)
            global.get $rw
            i64.const 1
            i64.add
            global.set $rw
            global.get $rw)
          (func (export "get_own") (result i32) global.get $own)
          (func (export "set_own") (param i32) local.get 0 global.set $own))"#,
    );
    let ro = Global::new(ValType::I32, false, Val::I32(7));
    let rw = Global::new(ValType::I64, true, Val::I64(100));
    let i = Instance::new(&m, vec![ImportValue::Global(ro), ImportValue::Global(rw.clone())]).unwrap();
    assert_eq!(call1(&i, "ro", &[]), Val::I32(7));
    assert_eq!(call1(&i, "derived", &[]), Val::I32(7));
    assert_eq!(call1(&i, "bump", &[]), Val::I64(101));
    assert_eq!(rw.get(), Val::I64(101));
    rw.set(Val::I64(-5)).unwrap();
    assert_eq!(call1(&i, "bump", &[]), Val::I64(-4));
    let own = match i.export("own") {
        Some(Extern::Global(g)) => g,
        _ => panic!("no global"),
    };
    assert_eq!(own.get(), Val::I32(5));
    call(&i, "set_own", &[i32s(77)]).unwrap();
    assert_eq!(own.get(), Val::I32(77));
    own.set(Val::I32(3)).unwrap();
    assert_eq!(call1(&i, "get_own", &[]), Val::I32(3));
    assert!(own.set(Val::I64(3)).is_err());
    let c = match i.exports().into_iter().find(|(n, _)| n == "c") {
        Some((_, Extern::Global(g))) => g,
        _ => panic!("no const global"),
    };
    assert_eq!(c.get(), Val::F64(1.5));
    assert!(c.set(Val::F64(2.0)).is_err());
}

#[test]
fn start_function_runs() {
    let m = module(
        r#"(module
          (global $g (mut i32) (i32.const 0))
          (memory 1)
          (start $init)
          (func $init
            i32.const 10
            global.set $g
            i32.const 0
            i32.const 99
            i32.store)
          (func (export "g") (result i32) global.get $g)
          (func (export "m") (result i32) i32.const 0 i32.load))"#,
    );
    let i = Instance::new(&m, vec![]).unwrap();
    assert_eq!(call1(&i, "g", &[]), Val::I32(10));
    assert_eq!(call1(&i, "m", &[]), Val::I32(99));
}

#[test]
fn start_function_trap_fails_instantiation() {
    let m = module(r#"(module (start $s) (func $s unreachable))"#);
    match Instance::new(&m, vec![]) {
        Err(InstantiateError::Trap(Trap::Unreachable)) => {}
        Err(e) => panic!("unexpected error {e}"),
        Ok(_) => panic!("instantiation should fail"),
    }
}

#[test]
fn link_errors() {
    let m = module(
        r#"(module
          (import "env" "f" (func (param i32) (result i32)))
          (import "env" "g" (global i32))
          (import "env" "m" (memory 2)))"#,
    );
    let good_f = || ImportValue::Func(FuncType { params: vec![ValType::I32], results: vec![ValType::I32] }, host(|a| Ok(vec![a[0]])));
    let good_g = || ImportValue::Global(Global::new(ValType::I32, false, Val::I32(0)));
    let good_m = || ImportValue::Memory(Memory::new_owned(2, None));
    assert!(Instance::new(&m, vec![good_f(), good_g(), good_m()]).is_ok());
    assert!(matches!(Instance::new(&m, vec![good_f(), good_g()]), Err(InstantiateError::Link(_))));
    assert!(matches!(
        Instance::new(&m, vec![ImportValue::Func(FuncType { params: vec![], results: vec![] }, host(|_| Ok(vec![]))), good_g(), good_m()]),
        Err(InstantiateError::Link(_))
    ));
    assert!(matches!(
        Instance::new(&m, vec![good_f(), ImportValue::Global(Global::new(ValType::I64, false, Val::I64(0))), good_m()]),
        Err(InstantiateError::Link(_))
    ));
    assert!(matches!(
        Instance::new(&m, vec![good_f(), ImportValue::Global(Global::new(ValType::I32, true, Val::I32(0))), good_m()]),
        Err(InstantiateError::Link(_))
    ));
    assert!(matches!(
        Instance::new(&m, vec![good_f(), good_g(), ImportValue::Memory(Memory::new_owned(1, None))]),
        Err(InstantiateError::Link(_))
    ));
    assert!(matches!(Instance::new(&m, vec![good_g(), good_f(), good_m()]), Err(InstantiateError::Link(_))));
}

#[test]
fn module_metadata() {
    let bytes = wat::parse_str(
        r#"(module
          (import "env" "f" (func (param i32)))
          (import "env" "mem" (memory 1 2))
          (import "env" "t" (table 3 funcref))
          (import "env" "g" (global (mut i64)))
          (func (export "a") (param i32) (result f64) f64.const 0)
          (export "m" (memory 0))
          (global (export "gl") i32 (i32.const 1))
          (@custom "meta" "hello"))"#,
    )
    .unwrap();
    if let Err(e) = Module::new(&bytes) {
        panic!("{e}");
    }
    assert!(Module::validate(&bytes));
    assert!(!Module::validate(&bytes[..bytes.len() - 3]));
    assert!(!Module::validate(b"not wasm"));
    assert!(Module::new(b"not wasm").is_err());
    let m = Module::new(&bytes).unwrap();
    assert_eq!(m.imports().len(), 4);
    assert_eq!(m.imports()[0].module, "env");
    assert_eq!(m.imports()[0].name, "f");
    assert_eq!(m.imports()[0].ty, ExternType::Func(FuncType { params: vec![ValType::I32], results: vec![] }));
    assert_eq!(m.imports()[1].ty, ExternType::Memory { min: 1, max: Some(2) });
    assert_eq!(m.imports()[2].ty, ExternType::Table { elem_funcref: true, min: 3, max: None });
    assert_eq!(m.imports()[3].ty, ExternType::Global { ty: ValType::I64, mutable: true });
    assert_eq!(m.exports().len(), 3);
    assert_eq!(m.exports()[0].ty, ExternType::Func(FuncType { params: vec![ValType::I32], results: vec![ValType::F64] }));
    assert_eq!(m.exports()[1].ty, ExternType::Memory { min: 1, max: Some(2) });
    assert_eq!(m.exports()[2].ty, ExternType::Global { ty: ValType::I32, mutable: false });
    assert_eq!(m.custom_sections("meta"), vec![b"hello".as_slice()]);
    assert!(m.custom_sections("nope").is_empty());
}
