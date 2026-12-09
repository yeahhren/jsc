use crate::common::*;
use overture_wasm::*;

const MEM: &str = r#"
(module
  (memory (export "mem") 1 3)
  (data (i32.const 0) "\01\02\03\04\05\06\07\08")
  (data (i32.const 100) "hello")
  (data $passive "abcdef")
  (func (export "ld32") (param i32) (result i32) local.get 0 i32.load)
  (func (export "ld32o") (param i32) (result i32) local.get 0 i32.load offset=4)
  (func (export "ld64") (param i32) (result i64) local.get 0 i64.load)
  (func (export "ldf32") (param i32) (result f32) local.get 0 f32.load)
  (func (export "ldf64") (param i32) (result f64) local.get 0 f64.load)
  (func (export "ld8s") (param i32) (result i32) local.get 0 i32.load8_s)
  (func (export "ld8u") (param i32) (result i32) local.get 0 i32.load8_u)
  (func (export "ld16s") (param i32) (result i32) local.get 0 i32.load16_s)
  (func (export "ld16u") (param i32) (result i32) local.get 0 i32.load16_u)
  (func (export "ld64_8s") (param i32) (result i64) local.get 0 i64.load8_s)
  (func (export "ld64_8u") (param i32) (result i64) local.get 0 i64.load8_u)
  (func (export "ld64_16s") (param i32) (result i64) local.get 0 i64.load16_s)
  (func (export "ld64_16u") (param i32) (result i64) local.get 0 i64.load16_u)
  (func (export "ld64_32s") (param i32) (result i64) local.get 0 i64.load32_s)
  (func (export "ld64_32u") (param i32) (result i64) local.get 0 i64.load32_u)
  (func (export "ldbig") (param i32) (result i32) local.get 0 i32.load offset=4294967295)
  (func (export "st32") (param i32 i32) local.get 0 local.get 1 i32.store)
  (func (export "st64") (param i32 i64) local.get 0 local.get 1 i64.store)
  (func (export "stf32") (param i32 f32) local.get 0 local.get 1 f32.store)
  (func (export "stf64") (param i32 f64) local.get 0 local.get 1 f64.store)
  (func (export "st8") (param i32 i32) local.get 0 local.get 1 i32.store8)
  (func (export "st16") (param i32 i32) local.get 0 local.get 1 i32.store16)
  (func (export "st64_8") (param i32 i64) local.get 0 local.get 1 i64.store8)
  (func (export "st64_16") (param i32 i64) local.get 0 local.get 1 i64.store16)
  (func (export "st64_32") (param i32 i64) local.get 0 local.get 1 i64.store32)
  (func (export "size") (result i32) memory.size)
  (func (export "grow") (param i32) (result i32) local.get 0 memory.grow)
  (func (export "fill") (param i32 i32 i32) local.get 0 local.get 1 local.get 2 memory.fill)
  (func (export "copy") (param i32 i32 i32) local.get 0 local.get 1 local.get 2 memory.copy)
  (func (export "init") (param i32 i32 i32) local.get 0 local.get 1 local.get 2 memory.init $passive)
  (func (export "drop") data.drop $passive)
  (func (export "grow_keep") (result i32)
    i32.const 8
    i32.const 42
    i32.store
    i32.const 1
    memory.grow
    drop
    i32.const 8
    i32.load)
)
"#;

#[test]
fn loads_and_data_segments() {
    let i = instance(MEM);
    assert_eq!(call1(&i, "ld32", &[i32s(0)]), Val::I32(0x04030201));
    assert_eq!(call1(&i, "ld32", &[i32s(1)]), Val::I32(0x05040302));
    assert_eq!(call1(&i, "ld32o", &[i32s(0)]), Val::I32(0x08070605));
    assert_eq!(call1(&i, "ld64", &[i32s(0)]), Val::I64(0x0807060504030201));
    assert_eq!(call1(&i, "ld8u", &[i32s(100)]), Val::I32(b'h' as i32));
    assert_eq!(call1(&i, "ld8u", &[i32s(104)]), Val::I32(b'o' as i32));
    assert_eq!(call1(&i, "ld32", &[i32s(65532)]), Val::I32(0));
}

#[test]
fn store_load_roundtrip_all_widths() {
    let i = instance(MEM);
    call(&i, "st32", &[i32s(200), i32s(-2)]).unwrap();
    assert_eq!(call1(&i, "ld32", &[i32s(200)]), Val::I32(-2));
    assert_eq!(call1(&i, "ld8s", &[i32s(200)]), Val::I32(-2));
    assert_eq!(call1(&i, "ld8u", &[i32s(200)]), Val::I32(254));
    assert_eq!(call1(&i, "ld16s", &[i32s(200)]), Val::I32(-2));
    assert_eq!(call1(&i, "ld16u", &[i32s(200)]), Val::I32(65534));
    assert_eq!(call1(&i, "ld64_8s", &[i32s(200)]), Val::I64(-2));
    assert_eq!(call1(&i, "ld64_8u", &[i32s(200)]), Val::I64(254));
    assert_eq!(call1(&i, "ld64_16s", &[i32s(200)]), Val::I64(-2));
    assert_eq!(call1(&i, "ld64_16u", &[i32s(200)]), Val::I64(65534));
    assert_eq!(call1(&i, "ld64_32s", &[i32s(200)]), Val::I64(-2));
    assert_eq!(call1(&i, "ld64_32u", &[i32s(200)]), Val::I64(0xfffffffe));
    call(&i, "st64", &[i32s(300), i64s(0x1122334455667788)]).unwrap();
    assert_eq!(call1(&i, "ld64", &[i32s(300)]), Val::I64(0x1122334455667788));
    assert_eq!(call1(&i, "ld32", &[i32s(304)]), Val::I32(0x11223344));
    call(&i, "stf32", &[i32s(400), f32s(1.5)]).unwrap();
    assert_eq!(call1(&i, "ldf32", &[i32s(400)]), Val::F32(1.5));
    assert_eq!(call1(&i, "ld32", &[i32s(400)]), Val::I32(1.5f32.to_bits() as i32));
    call(&i, "stf64", &[i32s(408), f64s(-2.25)]).unwrap();
    assert_eq!(call1(&i, "ldf64", &[i32s(408)]), Val::F64(-2.25));
    call(&i, "st8", &[i32s(500), i32s(0x1ff)]).unwrap();
    assert_eq!(call1(&i, "ld32", &[i32s(500)]), Val::I32(0xff));
    call(&i, "st16", &[i32s(504), i32s(0x1ffff)]).unwrap();
    assert_eq!(call1(&i, "ld32", &[i32s(504)]), Val::I32(0xffff));
    call(&i, "st64_8", &[i32s(508), i64s(0x1234)]).unwrap();
    assert_eq!(call1(&i, "ld32", &[i32s(508)]), Val::I32(0x34));
    call(&i, "st64_16", &[i32s(512), i64s(0x123456)]).unwrap();
    assert_eq!(call1(&i, "ld32", &[i32s(512)]), Val::I32(0x3456));
    call(&i, "st64_32", &[i32s(516), i64s(0x1_2345_6789)]).unwrap();
    assert_eq!(call1(&i, "ld32", &[i32s(516)]), Val::I32(0x2345_6789));
    assert_eq!(call1(&i, "ld32", &[i32s(520)]), Val::I32(0));
}

#[test]
fn bounds_checks() {
    let i = instance(MEM);
    assert_eq!(call1(&i, "ld32", &[i32s(65532)]), Val::I32(0));
    assert_eq!(trap(&i, "ld32", &[i32s(65533)]), Trap::MemoryOutOfBounds);
    assert_eq!(trap(&i, "ld32", &[i32s(65536)]), Trap::MemoryOutOfBounds);
    assert_eq!(trap(&i, "ld32", &[i32s(-1)]), Trap::MemoryOutOfBounds);
    assert_eq!(trap(&i, "ld32o", &[i32s(65530)]), Trap::MemoryOutOfBounds);
    assert_eq!(call1(&i, "ld32o", &[i32s(65528)]), Val::I32(0));
    assert_eq!(trap(&i, "ldbig", &[i32s(0)]), Trap::MemoryOutOfBounds);
    assert_eq!(trap(&i, "ldbig", &[i32s(-1)]), Trap::MemoryOutOfBounds);
    assert_eq!(call1(&i, "ld8u", &[i32s(65535)]), Val::I32(0));
    assert_eq!(trap(&i, "ld64", &[i32s(65529)]), Trap::MemoryOutOfBounds);
    assert_eq!(trap(&i, "st32", &[i32s(65533), i32s(1)]), Trap::MemoryOutOfBounds);
    assert_eq!(trap(&i, "st8", &[i32s(65536), i32s(1)]), Trap::MemoryOutOfBounds);
    assert_eq!(call(&i, "st8", &[i32s(65535), i32s(1)]).unwrap(), vec![]);
    assert_eq!(call1(&i, "ld8u", &[i32s(65535)]), Val::I32(1));
    assert_eq!(trap(&i, "st64", &[i32s(65530), i64s(1)]), Trap::MemoryOutOfBounds);
    assert_eq!(call1(&i, "ld32", &[i32s(0)]), Val::I32(0x04030201));
}

#[test]
fn grow_and_size() {
    let i = instance(MEM);
    assert_eq!(call1(&i, "size", &[]), Val::I32(1));
    assert_eq!(trap(&i, "ld32", &[i32s(65536)]), Trap::MemoryOutOfBounds);
    call(&i, "st32", &[i32s(16), i32s(0xdeadbeefu32 as i32)]).unwrap();
    assert_eq!(call1(&i, "grow", &[i32s(1)]), Val::I32(1));
    assert_eq!(call1(&i, "size", &[]), Val::I32(2));
    assert_eq!(call1(&i, "ld32", &[i32s(16)]), Val::I32(0xdeadbeefu32 as i32));
    assert_eq!(call1(&i, "ld32", &[i32s(65536)]), Val::I32(0));
    call(&i, "st32", &[i32s(131068), i32s(7)]).unwrap();
    assert_eq!(call1(&i, "ld32", &[i32s(131068)]), Val::I32(7));
    assert_eq!(trap(&i, "ld32", &[i32s(131069)]), Trap::MemoryOutOfBounds);
    assert_eq!(call1(&i, "grow", &[i32s(0)]), Val::I32(2));
    assert_eq!(call1(&i, "grow", &[i32s(1)]), Val::I32(2));
    assert_eq!(call1(&i, "grow", &[i32s(1)]), Val::I32(-1));
    assert_eq!(call1(&i, "size", &[]), Val::I32(3));
    assert_eq!(call1(&i, "grow", &[i32s(-1)]), Val::I32(-1));
    assert_eq!(call1(&i, "ld32", &[i32s(16)]), Val::I32(0xdeadbeefu32 as i32));
    match i.export("mem") {
        Some(Extern::Memory(m)) => {
            assert_eq!(m.size_pages(), 3);
            let (p, len) = m.data_ptr_len();
            assert_eq!(len, 3 * 65536);
            assert_eq!(unsafe { *p.add(16) }, 0xef);
        }
        _ => panic!("no memory export"),
    }
}

#[test]
fn memory_reloaded_after_grow() {
    let i = instance(MEM);
    assert_eq!(call1(&i, "grow_keep", &[]), Val::I32(42));
    let j = instance(
        r#"(module
          (memory 1)
          (func (export "run") (result i32)
            (local $i i32)
            (loop $l
              local.get $i
              i32.const 16
              i32.shl
              local.get $i
              i32.store
              i32.const 1
              memory.grow
              drop
              local.get $i
              i32.const 1
              i32.add
              local.tee $i
              i32.const 40
              i32.lt_u
              br_if $l)
            i32.const 0
            i32.load
            i32.const 39
            i32.const 16
            i32.shl
            i32.load
            i32.add))"#,
    );
    assert_eq!(call1(&j, "run", &[]), Val::I32(39));
}

#[test]
fn bulk_memory() {
    let i = instance(MEM);
    call(&i, "fill", &[i32s(1000), i32s(0xab), i32s(8)]).unwrap();
    assert_eq!(call1(&i, "ld64", &[i32s(1000)]), Val::I64(0xabababababababab_u64 as i64));
    assert_eq!(call1(&i, "ld8u", &[i32s(1008)]), Val::I32(0));
    call(&i, "fill", &[i32s(65536), i32s(1), i32s(0)]).unwrap();
    assert_eq!(trap(&i, "fill", &[i32s(65536), i32s(1), i32s(1)]), Trap::MemoryOutOfBounds);
    assert_eq!(trap(&i, "fill", &[i32s(65537), i32s(1), i32s(0)]), Trap::MemoryOutOfBounds);
    call(&i, "copy", &[i32s(2000), i32s(0), i32s(8)]).unwrap();
    assert_eq!(call1(&i, "ld64", &[i32s(2000)]), Val::I64(0x0807060504030201));
    call(&i, "copy", &[i32s(2), i32s(0), i32s(8)]).unwrap();
    assert_eq!(call1(&i, "ld64", &[i32s(2)]), Val::I64(0x0807060504030201));
    assert_eq!(call1(&i, "ld8u", &[i32s(0)]), Val::I32(1));
    assert_eq!(call1(&i, "ld8u", &[i32s(1)]), Val::I32(2));
    call(&i, "copy", &[i32s(0), i32s(2), i32s(8)]).unwrap();
    assert_eq!(call1(&i, "ld64", &[i32s(0)]), Val::I64(0x0807060504030201));
    assert_eq!(trap(&i, "copy", &[i32s(65530), i32s(0), i32s(10)]), Trap::MemoryOutOfBounds);
    assert_eq!(trap(&i, "copy", &[i32s(0), i32s(65530), i32s(10)]), Trap::MemoryOutOfBounds);
    call(&i, "init", &[i32s(3000), i32s(1), i32s(3)]).unwrap();
    assert_eq!(call1(&i, "ld8u", &[i32s(3000)]), Val::I32(b'b' as i32));
    assert_eq!(call1(&i, "ld8u", &[i32s(3002)]), Val::I32(b'd' as i32));
    assert_eq!(call1(&i, "ld8u", &[i32s(3003)]), Val::I32(0));
    assert_eq!(trap(&i, "init", &[i32s(3000), i32s(4), i32s(3)]), Trap::MemoryOutOfBounds);
    assert_eq!(trap(&i, "init", &[i32s(65535), i32s(0), i32s(2)]), Trap::MemoryOutOfBounds);
    call(&i, "drop", &[]).unwrap();
    assert_eq!(trap(&i, "init", &[i32s(3000), i32s(0), i32s(1)]), Trap::MemoryOutOfBounds);
    call(&i, "init", &[i32s(3000), i32s(0), i32s(0)]).unwrap();
}

#[test]
fn host_sees_wasm_memory_and_vice_versa() {
    let i = instance(MEM);
    let m = match i.export("mem") {
        Some(Extern::Memory(m)) => m,
        _ => panic!("no memory"),
    };
    let (p, len) = m.data_ptr_len();
    assert_eq!(len, 65536);
    unsafe { std::ptr::copy_nonoverlapping([9u8, 8, 7, 6].as_ptr(), p.add(600), 4) };
    assert_eq!(call1(&i, "ld32", &[i32s(600)]), Val::I32(0x06070809));
    call(&i, "st32", &[i32s(700), i32s(0x01020304)]).unwrap();
    assert_eq!(unsafe { *p.add(700) }, 4);
    assert_eq!(m.grow(1), Some(1));
    assert_eq!(call1(&i, "size", &[]), Val::I32(2));
    assert_eq!(call1(&i, "ld32", &[i32s(700)]), Val::I32(0x01020304));
}

#[test]
fn data_segment_out_of_bounds_fails_instantiation() {
    let m = module(r#"(module (memory 1) (data (i32.const 65535) "ab"))"#);
    match Instance::new(&m, vec![]) {
        Err(InstantiateError::Trap(Trap::MemoryOutOfBounds)) => {}
        Err(e) => panic!("unexpected error {e}"),
        Ok(_) => panic!("instantiation should fail"),
    }
}

#[test]
fn shared_imported_memory() {
    let mem = Memory::new_owned(1, Some(4));
    let a = module(r#"(module (import "env" "mem" (memory 1 4)) (func (export "put") (param i32 i32) local.get 0 local.get 1 i32.store))"#);
    let b = module(r#"(module (import "env" "mem" (memory 1 4)) (func (export "get") (param i32) (result i32) local.get 0 i32.load) (func (export "grow") (result i32) i32.const 1 memory.grow))"#);
    let ia = Instance::new(&a, vec![ImportValue::Memory(mem.clone())]).unwrap();
    let ib = Instance::new(&b, vec![ImportValue::Memory(mem.clone())]).unwrap();
    call(&ia, "put", &[i32s(64), i32s(12345)]).unwrap();
    assert_eq!(call1(&ib, "get", &[i32s(64)]), Val::I32(12345));
    assert_eq!(call1(&ib, "grow", &[]), Val::I32(1));
    call(&ia, "put", &[i32s(65536 + 8), i32s(77)]).unwrap();
    assert_eq!(call1(&ib, "get", &[i32s(65536 + 8)]), Val::I32(77));
    assert_eq!(mem.size_pages(), 2);
}
