use crate::common::*;
use overture_wasm::*;
use std::time::Instant;

#[test]
fn fib_32_is_fast() {
    let i = instance(
        r#"(module
          (func $fib (export "fib") (param i32) (result i32)
            local.get 0
            i32.const 2
            i32.lt_s
            if (result i32)
              local.get 0
            else
              local.get 0
              i32.const 1
              i32.sub
              call $fib
              local.get 0
              i32.const 2
              i32.sub
              call $fib
              i32.add
            end))"#,
    );
    let t = Instant::now();
    let r = call1(&i, "fib", &[i32s(32)]);
    let dt = t.elapsed();
    assert_eq!(r, Val::I32(2178309));
    eprintln!("fib(32) took {dt:?}");
    assert!(dt.as_millis() < 1000, "fib(32) took {dt:?}");
}

#[test]
fn memory_loop_is_fast() {
    let i = instance(
        r#"(module
          (memory 16)
          (func (export "run") (param i32) (result i32)
            (local $i i32) (local $s i32)
            (loop $l
              local.get $i
              i32.const 2
              i32.shl
              i32.const 65535
              i32.and
              local.get $i
              i32.store
              local.get $s
              local.get $i
              i32.const 2
              i32.shl
              i32.const 65535
              i32.and
              i32.load
              i32.add
              local.set $s
              local.get $i
              i32.const 1
              i32.add
              local.tee $i
              local.get 0
              i32.lt_u
              br_if $l)
            local.get $s))"#,
    );
    let t = Instant::now();
    let r = call1(&i, "run", &[i32s(100_000_000)]);
    let dt = t.elapsed();
    eprintln!("memory loop took {dt:?} -> {r:?}");
    assert!(dt.as_millis() < 3000, "memory loop took {dt:?}");
}
