use crate::common::*;
use overture_wasm::*;

const FIB: &str = r#"
(module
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
    end)
  (func (export "fact") (param i64) (result i64)
    local.get 0
    i64.eqz
    if (result i64)
      i64.const 1
    else
      local.get 0
      local.get 0
      i64.const 1
      i64.sub
      call 1
      i64.mul
    end))
"#;

#[test]
fn fib_and_factorial() {
    let i = instance(FIB);
    assert_eq!(call1(&i, "fib", &[i32s(10)]), Val::I32(55));
    assert_eq!(call1(&i, "fib", &[i32s(20)]), Val::I32(6765));
    assert_eq!(call1(&i, "fact", &[i64s(20)]), Val::I64(2432902008176640000));
    assert_eq!(call1(&i, "fact", &[i64s(0)]), Val::I64(1));
}
