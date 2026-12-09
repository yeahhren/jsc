use crate::common::*;
use overture_wasm::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[test]
fn many_parameters_of_mixed_types() {
    let i = instance(
        r#"(module
          (func $sum (param i32 i64 f32 f64 i32 i64 f32 f64 i32 i64 f32 f64 i32 i64) (result f64)
            local.get 0 f64.convert_i32_s
            local.get 1 f64.convert_i64_s f64.add
            local.get 2 f64.promote_f32 f64.add
            local.get 3 f64.add
            local.get 4 f64.convert_i32_s f64.add
            local.get 5 f64.convert_i64_s f64.add
            local.get 6 f64.promote_f32 f64.add
            local.get 7 f64.add
            local.get 8 f64.convert_i32_s f64.add
            local.get 9 f64.convert_i64_s f64.add
            local.get 10 f64.promote_f32 f64.add
            local.get 11 f64.add
            local.get 12 f64.convert_i32_s f64.add
            local.get 13 f64.convert_i64_s f64.add)
          (func (export "run") (result f64)
            i32.const 1 i64.const 2 f32.const 3 f64.const 4
            i32.const 5 i64.const 6 f32.const 7 f64.const 8
            i32.const 9 i64.const 10 f32.const 11 f64.const 12
            i32.const 13 i64.const 14
            call $sum))"#,
    );
    assert_eq!(call1(&i, "run", &[]), Val::F64(105.0));
}

#[test]
fn many_results_through_indirect_and_direct_calls() {
    let i = instance(
        r#"(module
          (type $t (func (param i32) (result i32 i64 f32 f64 i32 i32)))
          (table 1 funcref)
          (elem (i32.const 0) $m)
          (func $m (type $t)
            local.get 0
            local.get 0 i64.extend_i32_s
            local.get 0 f32.convert_i32_s
            local.get 0 f64.convert_i32_s
            local.get 0 i32.const 1 i32.add
            local.get 0 i32.const 2 i32.add)
          (func (export "ind") (param i32) (result i32 i64 f32 f64 i32 i32)
            local.get 0
            i32.const 0
            call_indirect (type $t))
          (func (export "dir") (param i32) (result i32)
            local.get 0
            call $m
            i32.add
            drop
            drop
            drop
            drop
            drop
            i32.const 1))"#,
    );
    assert_eq!(
        call(&i, "ind", &[i32s(7)]).unwrap(),
        vec![Val::I32(7), Val::I64(7), Val::F32(7.0), Val::F64(7.0), Val::I32(8), Val::I32(9)]
    );
}

#[test]
fn exported_host_function_is_callable() {
    let m = module(
        r#"(module
          (import "env" "h" (func $h (param i32) (result i32 i32)))
          (export "h" (func $h))
          (func (export "via") (param i32) (result i32) local.get 0 call $h i32.add))"#,
    );
    let i = Instance::new(
        &m,
        vec![ImportValue::Func(
            FuncType { params: vec![ValType::I32], results: vec![ValType::I32, ValType::I32] },
            Rc::new(|a| match a[0] {
                Val::I32(x) => Ok(vec![Val::I32(x), Val::I32(x * 10)]),
                _ => Err("bad".to_string()),
            }),
        )],
    )
    .unwrap();
    assert_eq!(call(&i, "h", &[i32s(3)]).unwrap(), vec![Val::I32(3), Val::I32(30)]);
    assert_eq!(call1(&i, "via", &[i32s(3)]), Val::I32(33));
}

#[test]
fn reexported_imported_wasm_function_keeps_working() {
    let a = instance(r#"(module (func (export "f") (param i32) (result i32) local.get 0 i32.const 5 i32.add))"#);
    let b = module(r#"(module (import "a" "f" (func $f (param i32) (result i32))) (export "g" (func $f)))"#);
    let ib = Instance::new(&b, vec![ImportValue::Func2(func(&a, "f"))]).unwrap();
    drop(a);
    assert_eq!(call1(&ib, "g", &[i32s(1)]), Val::I32(6));
}

#[test]
fn select_and_float_locals() {
    let i = instance(
        r#"(module
          (func (export "pick") (param f64 f64 i32) (result f64) local.get 0 local.get 1 local.get 2 select)
          (func (export "pickf") (param f32 f32 i32) (result f32) local.get 0 local.get 1 local.get 2 select (result f32))
          (func (export "acc") (param f64) (result f64)
            (local f64 f64)
            local.get 0 local.set 1
            local.get 1 local.get 1 f64.mul local.tee 2
            local.get 2 f64.add))"#,
    );
    assert_eq!(call1(&i, "pick", &[f64s(1.5), f64s(2.5), i32s(1)]), Val::F64(1.5));
    assert_eq!(call1(&i, "pick", &[f64s(1.5), f64s(2.5), i32s(0)]), Val::F64(2.5));
    assert_eq!(call1(&i, "pickf", &[f32s(1.5), f32s(2.5), i32s(7)]), Val::F32(1.5));
    assert_eq!(call1(&i, "acc", &[f64s(3.0)]), Val::F64(18.0));
}

#[test]
fn host_grows_memory_between_calls() {
    let m = module(
        r#"(module
          (import "env" "grow" (func $grow))
          (memory (export "mem") 1 4)
          (func (export "run") (result i32)
            i32.const 0
            i32.const 5
            i32.store
            call $grow
            i32.const 65536
            i32.const 6
            i32.store
            i32.const 0
            i32.load
            i32.const 65536
            i32.load
            i32.add))"#,
    );
    let slot: Rc<RefCell<Option<Rc<Memory>>>> = Rc::new(RefCell::new(None));
    let s2 = slot.clone();
    let i = Instance::new(
        &m,
        vec![ImportValue::Func(
            FuncType { params: vec![], results: vec![] },
            Rc::new(move |_| {
                let mem = s2.borrow().clone().unwrap();
                mem.grow(1).ok_or_else(|| "grow failed".to_string())?;
                Ok(vec![])
            }),
        )],
    )
    .unwrap();
    match i.export("mem") {
        Some(Extern::Memory(mem)) => *slot.borrow_mut() = Some(mem),
        _ => panic!("no memory"),
    }
    assert_eq!(call1(&i, "run", &[]), Val::I32(11));
}

struct CountingBacking {
    buf: RefCell<Vec<u8>>,
    grows: Cell<u32>,
}

impl MemoryBacking for CountingBacking {
    fn ptr_len(&self) -> (*mut u8, usize) {
        let mut b = self.buf.borrow_mut();
        (b.as_mut_ptr(), b.len())
    }

    fn grow(&self, delta_pages: u32) -> Option<u32> {
        let mut b = self.buf.borrow_mut();
        let old = b.len() / 65536;
        let n = b.len() + delta_pages as usize * 65536;
        b.resize(n, 0);
        self.grows.set(self.grows.get() + 1);
        Some(old as u32)
    }
}

#[test]
fn custom_memory_backing() {
    let backing = Rc::new(CountingBacking { buf: RefCell::new(vec![0; 65536]), grows: Cell::new(0) });
    let mem = Memory::from_backing(backing.clone(), 1, Some(3));
    let m = module(
        r#"(module (import "env" "mem" (memory 1 3))
          (func (export "st") (param i32 i32) local.get 0 local.get 1 i32.store)
          (func (export "ld") (param i32) (result i32) local.get 0 i32.load)
          (func (export "grow") (param i32) (result i32) local.get 0 memory.grow))"#,
    );
    let i = Instance::new(&m, vec![ImportValue::Memory(mem.clone())]).unwrap();
    call(&i, "st", &[i32s(12), i32s(99)]).unwrap();
    assert_eq!(backing.buf.borrow()[12], 99);
    assert_eq!(call1(&i, "grow", &[i32s(1)]), Val::I32(1));
    assert_eq!(backing.grows.get(), 1);
    assert_eq!(call1(&i, "ld", &[i32s(12)]), Val::I32(99));
    assert_eq!(call1(&i, "grow", &[i32s(5)]), Val::I32(-1));
    backing.buf.borrow_mut()[70000] = 5;
    assert_eq!(call1(&i, "ld", &[i32s(70000)]), Val::I32(5));
}

#[test]
fn many_live_values_spill_correctly() {
    let mut body = String::new();
    for k in 0..40 {
        body.push_str(&format!("local.get 0 i32.const {k} i32.add\n"));
    }
    for _ in 0..39 {
        body.push_str("i32.add\n");
    }
    let src = format!("(module (func (export \"f\") (param i32) (result i32) {body}))");
    let i = instance(&src);
    let expected: i32 = (0..40).map(|k| 3 + k).sum();
    assert_eq!(call1(&i, "f", &[i32s(3)]), Val::I32(expected));
}

#[test]
fn unreachable_code_after_branches_is_tolerated() {
    let i = instance(
        r#"(module
          (func (export "f") (param i32) (result i32)
            block (result i32)
              local.get 0
              if
                i32.const 1
                br 1
              else
                unreachable
              end
              i32.const 9
            end)
          (func (export "g") (param i32) (result i32)
            (block $out (result i32)
              i32.const 8
              local.get 0
              br_if $out
              drop
              i32.const 3
              return)
            drop
            i32.const 4)
          (func (export "h") (result i32)
            i32.const 1
            return
            i32.const 2
            i32.const 3
            i32.add))"#,
    );
    assert_eq!(call1(&i, "f", &[i32s(1)]), Val::I32(1));
    assert_eq!(trap(&i, "f", &[i32s(0)]), Trap::Unreachable);
    assert_eq!(call1(&i, "g", &[i32s(5)]), Val::I32(4));
    assert_eq!(call1(&i, "g", &[i32s(0)]), Val::I32(3));
    assert_eq!(call1(&i, "h", &[]), Val::I32(1));
}

#[test]
fn unsupported_features_are_rejected_at_compile_time() {
    let simd = wat::parse_str(r#"(module (func (result v128) v128.const i64x2 0 0))"#).unwrap();
    assert!(!Module::validate(&simd));
    assert!(Module::new(&simd).is_err());
}
