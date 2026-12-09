use crate::common::*;
use overture_wasm::*;

#[test]
fn br_table_switch() {
    let i = instance(
        r#"(module
          (func (export "sw") (param i32) (result i32)
            (block $d
              (block $c
                (block $b
                  (block $a
                    local.get 0
                    br_table $a $b $c $d)
                  i32.const 100
                  return)
                i32.const 200
                return)
              i32.const 300
              return)
            i32.const 400)
          (func (export "sel") (param i32) (result i32)
            (block $outer (result i32)
              (block $inner (result i32)
                i32.const 7
                local.get 0
                br_table $inner $outer $outer)
              i32.const 1
              i32.add)))"#,
    );
    assert_eq!(call1(&i, "sw", &[i32s(0)]), Val::I32(100));
    assert_eq!(call1(&i, "sw", &[i32s(1)]), Val::I32(200));
    assert_eq!(call1(&i, "sw", &[i32s(2)]), Val::I32(300));
    assert_eq!(call1(&i, "sw", &[i32s(3)]), Val::I32(400));
    assert_eq!(call1(&i, "sw", &[i32s(99)]), Val::I32(400));
    assert_eq!(call1(&i, "sw", &[i32s(-1)]), Val::I32(400));
    assert_eq!(call1(&i, "sel", &[i32s(0)]), Val::I32(8));
    assert_eq!(call1(&i, "sel", &[i32s(1)]), Val::I32(7));
    assert_eq!(call1(&i, "sel", &[i32s(5)]), Val::I32(7));
}

#[test]
fn loops_with_br_table_dispatch() {
    let i = instance(
        r#"(module
          (func (export "run") (param i32) (result i32)
            (local $state i32) (local $acc i32)
            (block $done
              (loop $top
                local.get $acc
                local.get $state
                i32.add
                local.set $acc
                local.get $state
                local.get 0
                i32.ge_u
                br_if $done
                (block $s2 (block $s1 (block $s0
                  local.get $state
                  i32.const 3
                  i32.rem_u
                  br_table $s0 $s1 $s2)
                  local.get $state
                  i32.const 1
                  i32.add
                  local.set $state
                  br $top)
                  local.get $state
                  i32.const 2
                  i32.add
                  local.set $state
                  br $top)
                local.get $state
                i32.const 3
                i32.add
                local.set $state
                br $top))
            local.get $acc))"#,
    );
    let mut state = 0i32;
    let mut acc = 0i32;
    loop {
        acc += state;
        if state >= 50 {
            break;
        }
        state += match state % 3 {
            0 => 1,
            1 => 2,
            _ => 3,
        };
    }
    assert_eq!(call1(&i, "run", &[i32s(50)]), Val::I32(acc));
}

#[test]
fn loop_sum_and_nested_blocks() {
    let i = instance(
        r#"(module
          (func (export "sum") (param i32) (result i32)
            (local $i i32) (local $s i32)
            (loop $l
              local.get $i
              i32.const 1
              i32.add
              local.tee $i
              local.get $s
              i32.add
              local.set $s
              local.get $i
              local.get 0
              i32.lt_s
              br_if $l)
            local.get $s)
          (func (export "early") (param i32) (result i32)
            local.get 0
            if
              i32.const 11
              return
            end
            i32.const 22)
          (func (export "sel") (param i32 i32 i32) (result i32)
            local.get 0
            local.get 1
            local.get 2
            select)
          (func (export "drop") (param i32) (result i32)
            local.get 0
            i32.const 99
            drop)
          (func (export "locals") (result i32 i64 f32 f64)
            (local i32 i64 f32 f64)
            local.get 0 local.get 1 local.get 2 local.get 3)
          (func (export "unreach") (result i32)
            unreachable
            i32.const 1)
          (func (export "deadcode") (param i32) (result i32)
            block (result i32)
              i32.const 5
              br 0
              i32.const 6
              i32.add
            end
            local.get 0
            i32.add))"#,
    );
    assert_eq!(call1(&i, "sum", &[i32s(100)]), Val::I32(5050));
    assert_eq!(call1(&i, "early", &[i32s(1)]), Val::I32(11));
    assert_eq!(call1(&i, "early", &[i32s(0)]), Val::I32(22));
    assert_eq!(call1(&i, "sel", &[i32s(1), i32s(2), i32s(1)]), Val::I32(1));
    assert_eq!(call1(&i, "sel", &[i32s(1), i32s(2), i32s(0)]), Val::I32(2));
    assert_eq!(call1(&i, "drop", &[i32s(4)]), Val::I32(4));
    assert_eq!(call(&i, "locals", &[]).unwrap(), vec![Val::I32(0), Val::I64(0), Val::F32(0.0), Val::F64(0.0)]);
    assert_eq!(trap(&i, "unreach", &[]), Trap::Unreachable);
    assert_eq!(call1(&i, "deadcode", &[i32s(10)]), Val::I32(15));
}

#[test]
fn multi_value() {
    let i = instance(
        r#"(module
          (func $swap (param i32 i32) (result i32 i32) local.get 1 local.get 0)
          (func (export "swap_sub") (param i32 i32) (result i32)
            local.get 0
            local.get 1
            call $swap
            i32.sub)
          (func $many (param i32) (result i32 i64 f32 f64 i32)
            local.get 0
            local.get 0
            i64.extend_i32_s
            local.get 0
            f32.convert_i32_s
            local.get 0
            f64.convert_i32_s
            local.get 0
            i32.const 1
            i32.add)
          (func (export "many") (param i32) (result i32 i64 f32 f64 i32)
            local.get 0
            call $many)
          (func (export "block_params") (param i32 i32) (result i32)
            local.get 0
            local.get 1
            (block (param i32 i32) (result i32)
              i32.mul))
          (func (export "loop_params") (param i32) (result i32)
            i32.const 0
            local.get 0
            (loop $l (param i32 i32) (result i32)
              local.set 0
              local.get 0
              i32.add
              local.get 0
              i32.const 1
              i32.sub
              local.tee 0
              local.get 0
              br_if $l
              drop
              ))
          (func (export "if_params") (param i32) (result i32)
            i32.const 10
            i32.const 20
            local.get 0
            (if (param i32 i32) (result i32)
              (then i32.add)
              (else i32.sub)))
          (func (export "block_multi") (param i32) (result i32 i32)
            (block (result i32 i32)
              local.get 0
              i32.const 100
              local.get 0
              br_if 0
              drop
              drop
              i32.const 7
              i32.const 8)))"#,
    );
    assert_eq!(call1(&i, "swap_sub", &[i32s(10), i32s(3)]), Val::I32(-7));
    assert_eq!(
        call(&i, "many", &[i32s(4)]).unwrap(),
        vec![Val::I32(4), Val::I64(4), Val::F32(4.0), Val::F64(4.0), Val::I32(5)]
    );
    assert_eq!(call1(&i, "block_params", &[i32s(6), i32s(7)]), Val::I32(42));
    assert_eq!(call1(&i, "loop_params", &[i32s(4)]), Val::I32(10));
    assert_eq!(call1(&i, "if_params", &[i32s(1)]), Val::I32(30));
    assert_eq!(call1(&i, "if_params", &[i32s(0)]), Val::I32(-10));
    assert_eq!(call(&i, "block_multi", &[i32s(5)]).unwrap(), vec![Val::I32(5), Val::I32(100)]);
    assert_eq!(call(&i, "block_multi", &[i32s(0)]).unwrap(), vec![Val::I32(7), Val::I32(8)]);
}

#[test]
fn stack_overflow_traps_and_recovers() {
    let i = instance(
        r#"(module
          (func $r (export "r") (param i32) (result i32)
            local.get 0
            i32.const 1
            i32.add
            call $r)
          (type $t (func (param i32) (result i32)))
          (table 1 funcref)
          (elem (i32.const 0) $ind)
          (func $ind (export "ind") (param i32) (result i32)
            local.get 0
            i32.const 0
            call_indirect (type $t))
          (func (export "ok") (param i32) (result i32) local.get 0))"#,
    );
    assert_eq!(trap(&i, "r", &[i32s(0)]), Trap::StackOverflow);
    assert_eq!(trap(&i, "ind", &[i32s(0)]), Trap::StackOverflow);
    assert_eq!(call1(&i, "ok", &[i32s(3)]), Val::I32(3));
    assert_eq!(trap(&i, "r", &[i32s(0)]), Trap::StackOverflow);
}

#[test]
fn deep_but_finite_recursion() {
    let i = instance(
        r#"(module
          (func $d (export "depth") (param i32) (result i32)
            local.get 0
            i32.eqz
            if (result i32)
              i32.const 0
            else
              local.get 0
              i32.const 1
              i32.sub
              call $d
              i32.const 1
              i32.add
            end))"#,
    );
    assert_eq!(call1(&i, "depth", &[i32s(2000)]), Val::I32(2000));
}

#[test]
fn argument_mismatch_is_rejected() {
    let i = instance(r#"(module (func (export "f") (param i32) (result i32) local.get 0))"#);
    assert!(call(&i, "f", &[]).is_err());
    assert!(call(&i, "f", &[i64s(1)]).is_err());
    assert_eq!(call1(&i, "f", &[i32s(1)]), Val::I32(1));
}
