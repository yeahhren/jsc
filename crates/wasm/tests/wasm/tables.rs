use crate::common::*;
use overture_wasm::*;

const TAB: &str = r#"
(module
  (type $ii (func (param i32) (result i32)))
  (type $v (func (result i32)))
  (table (export "tab") 6 funcref)
  (elem (i32.const 0) $double $triple $zero)
  (elem $pass func $triple $double)
  (elem declare func $zero)
  (func $double (type $ii) local.get 0 i32.const 2 i32.mul)
  (func $triple (type $ii) local.get 0 i32.const 3 i32.mul)
  (func $zero (type $v) i32.const 0)
  (func (export "call") (param i32 i32) (result i32)
    local.get 1
    local.get 0
    call_indirect (type $ii))
  (func (export "callv") (param i32) (result i32)
    local.get 0
    call_indirect (type $v))
  (func (export "isnull") (param i32) (result i32) local.get 0 table.get ref.is_null)
  (func (export "setnull") (param i32) local.get 0 ref.null func table.set)
  (func (export "setdouble") (param i32) local.get 0 ref.func $double table.set)
  (func (export "size") (result i32) table.size)
  (func (export "grow") (param i32) (result i32) ref.null func local.get 0 table.grow)
  (func (export "growtriple") (param i32) (result i32) ref.func $triple local.get 0 table.grow)
  (func (export "fill") (param i32 i32) local.get 0 ref.func $triple local.get 1 table.fill)
  (func (export "copy") (param i32 i32 i32) local.get 0 local.get 1 local.get 2 table.copy)
  (func (export "init") (param i32 i32 i32) local.get 0 local.get 1 local.get 2 table.init $pass)
  (func (export "edrop") elem.drop $pass)
)
"#;

#[test]
fn call_indirect_dispatch_and_traps() {
    let i = instance(TAB);
    assert_eq!(call1(&i, "call", &[i32s(0), i32s(21)]), Val::I32(42));
    assert_eq!(call1(&i, "call", &[i32s(1), i32s(21)]), Val::I32(63));
    assert_eq!(call1(&i, "callv", &[i32s(2)]), Val::I32(0));
    assert_eq!(trap(&i, "call", &[i32s(2), i32s(1)]), Trap::IndirectCallTypeMismatch);
    assert_eq!(trap(&i, "callv", &[i32s(0)]), Trap::IndirectCallTypeMismatch);
    assert_eq!(trap(&i, "call", &[i32s(3), i32s(1)]), Trap::IndirectCallToNull);
    assert_eq!(trap(&i, "call", &[i32s(5), i32s(1)]), Trap::IndirectCallToNull);
    assert_eq!(trap(&i, "call", &[i32s(6), i32s(1)]), Trap::TableOutOfBounds);
    assert_eq!(trap(&i, "call", &[i32s(-1), i32s(1)]), Trap::TableOutOfBounds);
    assert_eq!(call1(&i, "call", &[i32s(0), i32s(5)]), Val::I32(10));
}

#[test]
fn table_ops() {
    let i = instance(TAB);
    assert_eq!(call1(&i, "isnull", &[i32s(0)]), Val::I32(0));
    assert_eq!(call1(&i, "isnull", &[i32s(4)]), Val::I32(1));
    assert_eq!(trap(&i, "isnull", &[i32s(6)]), Trap::TableOutOfBounds);
    call(&i, "setdouble", &[i32s(4)]).unwrap();
    assert_eq!(call1(&i, "call", &[i32s(4), i32s(8)]), Val::I32(16));
    call(&i, "setnull", &[i32s(4)]).unwrap();
    assert_eq!(trap(&i, "call", &[i32s(4), i32s(8)]), Trap::IndirectCallToNull);
    assert_eq!(trap(&i, "setnull", &[i32s(6)]), Trap::TableOutOfBounds);
    assert_eq!(call1(&i, "size", &[]), Val::I32(6));
    assert_eq!(call1(&i, "grow", &[i32s(2)]), Val::I32(6));
    assert_eq!(call1(&i, "size", &[]), Val::I32(8));
    assert_eq!(trap(&i, "call", &[i32s(7), i32s(1)]), Trap::IndirectCallToNull);
    assert_eq!(call1(&i, "growtriple", &[i32s(2)]), Val::I32(8));
    assert_eq!(call1(&i, "call", &[i32s(9), i32s(5)]), Val::I32(15));
    call(&i, "fill", &[i32s(3), i32s(3)]).unwrap();
    assert_eq!(call1(&i, "call", &[i32s(4), i32s(5)]), Val::I32(15));
    assert_eq!(trap(&i, "fill", &[i32s(9), i32s(2)]), Trap::TableOutOfBounds);
    call(&i, "copy", &[i32s(0), i32s(4), i32s(2)]).unwrap();
    assert_eq!(call1(&i, "call", &[i32s(1), i32s(5)]), Val::I32(15));
    call(&i, "copy", &[i32s(6), i32s(0), i32s(2)]).unwrap();
    assert_eq!(call1(&i, "call", &[i32s(6), i32s(5)]), Val::I32(15));
    assert_eq!(trap(&i, "copy", &[i32s(9), i32s(0), i32s(2)]), Trap::TableOutOfBounds);
    assert_eq!(trap(&i, "copy", &[i32s(0), i32s(9), i32s(2)]), Trap::TableOutOfBounds);
    assert_eq!(call1(&i, "grow", &[i32s(100000000)]), Val::I32(-1));
}

#[test]
fn passive_element_segments() {
    let i = instance(TAB);
    call(&i, "init", &[i32s(3), i32s(0), i32s(2)]).unwrap();
    assert_eq!(call1(&i, "call", &[i32s(3), i32s(5)]), Val::I32(15));
    assert_eq!(call1(&i, "call", &[i32s(4), i32s(5)]), Val::I32(10));
    assert_eq!(trap(&i, "init", &[i32s(5), i32s(0), i32s(2)]), Trap::TableOutOfBounds);
    assert_eq!(trap(&i, "init", &[i32s(0), i32s(1), i32s(2)]), Trap::TableOutOfBounds);
    call(&i, "edrop", &[]).unwrap();
    assert_eq!(trap(&i, "init", &[i32s(0), i32s(0), i32s(1)]), Trap::TableOutOfBounds);
    call(&i, "init", &[i32s(0), i32s(0), i32s(0)]).unwrap();
}

#[test]
fn host_access_to_exported_table() {
    let i = instance(TAB);
    let t = match i.export("tab") {
        Some(Extern::Table(t)) => t,
        _ => panic!("no table"),
    };
    assert_eq!(t.size(), 6);
    let f = t.get(1).unwrap().unwrap();
    assert_eq!(f.call(&[i32s(7)]).unwrap(), vec![Val::I32(21)]);
    assert!(t.get(4).unwrap().is_none());
    assert!(t.get(6).is_none());
    let other = instance(r#"(module (func (export "q") (param i32) (result i32) local.get 0 i32.const 100 i32.add))"#);
    let q = func(&other, "q");
    assert!(t.set(4, Some(q.clone())));
    assert_eq!(call1(&i, "call", &[i32s(4), i32s(1)]), Val::I32(101));
    assert!(!t.set(6, None));
    assert_eq!(t.grow(2, Some(q)), Some(6));
    assert_eq!(call1(&i, "call", &[i32s(7), i32s(2)]), Val::I32(102));
    assert!(t.set(0, None));
    assert_eq!(trap(&i, "call", &[i32s(0), i32s(1)]), Trap::IndirectCallToNull);
}

#[test]
fn shared_table_between_instances() {
    let tab = Table::new(2, Some(4));
    let a = module(
        r#"(module (import "env" "tab" (table 2 4 funcref))
            (func $f (result i32) i32.const 11)
            (elem (i32.const 0) $f))"#,
    );
    let b = module(
        r#"(module (import "env" "tab" (table 2 4 funcref))
            (type $t (func (result i32)))
            (func (export "call0") (result i32) i32.const 0 call_indirect (type $t)))"#,
    );
    Instance::new(&a, vec![ImportValue::Table(tab.clone())]).unwrap();
    let ib = Instance::new(&b, vec![ImportValue::Table(tab.clone())]).unwrap();
    assert_eq!(call1(&ib, "call0", &[]), Val::I32(11));
}

#[test]
fn element_segment_out_of_bounds_fails_instantiation() {
    let m = module(r#"(module (table 1 funcref) (func $f) (elem (i32.const 1) $f))"#);
    match Instance::new(&m, vec![]) {
        Err(InstantiateError::Trap(Trap::TableOutOfBounds)) => {}
        Err(e) => panic!("unexpected error {e}"),
        Ok(_) => panic!("instantiation should fail"),
    }
}
