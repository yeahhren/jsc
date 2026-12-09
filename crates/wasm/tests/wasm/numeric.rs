use crate::common::*;
use overture_wasm::*;
use std::rc::Rc;

fn ops(list: &[(&str, &str, &str)]) -> Rc<Instance> {
    let mut s = String::from("(module\n");
    for (op, params, result) in list {
        let ps: Vec<&str> = params.split_whitespace().collect();
        let decl: String = ps.iter().map(|p| format!("(param {p}) ")).collect();
        let gets: String = (0..ps.len()).map(|i| format!("local.get {i} ")).collect();
        s.push_str(&format!("(func (export \"{op}\") {decl}(result {result}) {gets}{op})\n"));
    }
    s.push(')');
    instance(&s)
}

fn r32(v: Val) -> u32 {
    match v {
        Val::F32(f) => f.to_bits(),
        Val::I32(i) => i as u32,
        _ => panic!("not 32-bit"),
    }
}

fn r64(v: Val) -> u64 {
    match v {
        Val::F64(f) => f.to_bits(),
        Val::I64(i) => i as u64,
        _ => panic!("not 64-bit"),
    }
}

fn is_nan32(v: Val) -> bool {
    matches!(v, Val::F32(f) if f.is_nan())
}

fn is_nan64(v: Val) -> bool {
    matches!(v, Val::F64(f) if f.is_nan())
}

#[test]
fn i32_arithmetic() {
    let i = ops(&[
        ("i32.add", "i32 i32", "i32"),
        ("i32.sub", "i32 i32", "i32"),
        ("i32.mul", "i32 i32", "i32"),
        ("i32.div_s", "i32 i32", "i32"),
        ("i32.div_u", "i32 i32", "i32"),
        ("i32.rem_s", "i32 i32", "i32"),
        ("i32.rem_u", "i32 i32", "i32"),
        ("i32.and", "i32 i32", "i32"),
        ("i32.or", "i32 i32", "i32"),
        ("i32.xor", "i32 i32", "i32"),
        ("i32.shl", "i32 i32", "i32"),
        ("i32.shr_s", "i32 i32", "i32"),
        ("i32.shr_u", "i32 i32", "i32"),
        ("i32.rotl", "i32 i32", "i32"),
        ("i32.rotr", "i32 i32", "i32"),
        ("i32.clz", "i32", "i32"),
        ("i32.ctz", "i32", "i32"),
        ("i32.popcnt", "i32", "i32"),
        ("i32.eqz", "i32", "i32"),
    ]);
    let c = |n: &str, a: i32, b: i32| call1(&i, n, &[i32s(a), i32s(b)]);
    let u = |n: &str, a: i32| call1(&i, n, &[i32s(a)]);
    assert_eq!(c("i32.add", i32::MAX, 1), Val::I32(i32::MIN));
    assert_eq!(c("i32.sub", i32::MIN, 1), Val::I32(i32::MAX));
    assert_eq!(c("i32.mul", 0x10000, 0x10000), Val::I32(0));
    assert_eq!(c("i32.mul", -3, 7), Val::I32(-21));
    assert_eq!(c("i32.div_s", -7, 2), Val::I32(-3));
    assert_eq!(c("i32.div_s", 7, -2), Val::I32(-3));
    assert_eq!(c("i32.div_u", -1, 2), Val::I32(0x7fffffff));
    assert_eq!(c("i32.rem_s", -7, 2), Val::I32(-1));
    assert_eq!(c("i32.rem_s", 7, -2), Val::I32(1));
    assert_eq!(c("i32.rem_s", i32::MIN, -1), Val::I32(0));
    assert_eq!(c("i32.rem_u", -1, 10), Val::I32((u32::MAX % 10) as i32));
    assert_eq!(c("i32.and", 0xf0f0, 0xff00), Val::I32(0xf000));
    assert_eq!(c("i32.or", 0xf0f0, 0xff00), Val::I32(0xfff0));
    assert_eq!(c("i32.xor", 0xf0f0, 0xff00), Val::I32(0x0ff0));
    assert_eq!(c("i32.shl", 1, 33), Val::I32(2));
    assert_eq!(c("i32.shl", 1, 31), Val::I32(i32::MIN));
    assert_eq!(c("i32.shr_s", -8, 1), Val::I32(-4));
    assert_eq!(c("i32.shr_s", -8, 33), Val::I32(-4));
    assert_eq!(c("i32.shr_u", -8, 1), Val::I32(0x7ffffffc));
    assert_eq!(c("i32.rotl", i32::MIN | 1, 1), Val::I32(3));
    assert_eq!(c("i32.rotl", 0x12345678, 36), Val::I32(0x23456781));
    assert_eq!(c("i32.rotr", 1, 1), Val::I32(i32::MIN));
    assert_eq!(c("i32.rotr", 0x12345678, 36), Val::I32(0x81234567u32 as i32));
    assert_eq!(u("i32.clz", 0), Val::I32(32));
    assert_eq!(u("i32.clz", 1), Val::I32(31));
    assert_eq!(u("i32.clz", -1), Val::I32(0));
    assert_eq!(u("i32.ctz", 0), Val::I32(32));
    assert_eq!(u("i32.ctz", 8), Val::I32(3));
    assert_eq!(u("i32.popcnt", 0xff), Val::I32(8));
    assert_eq!(u("i32.popcnt", -1), Val::I32(32));
    assert_eq!(u("i32.eqz", 0), Val::I32(1));
    assert_eq!(u("i32.eqz", 5), Val::I32(0));
    assert_eq!(trap(&i, "i32.div_s", &[i32s(i32::MIN), i32s(-1)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i32.div_s", &[i32s(1), i32s(0)]), Trap::DivideByZero);
    assert_eq!(trap(&i, "i32.div_u", &[i32s(1), i32s(0)]), Trap::DivideByZero);
    assert_eq!(trap(&i, "i32.rem_s", &[i32s(1), i32s(0)]), Trap::DivideByZero);
    assert_eq!(trap(&i, "i32.rem_u", &[i32s(1), i32s(0)]), Trap::DivideByZero);
    assert_eq!(call1(&i, "i32.add", &[i32s(1), i32s(2)]), Val::I32(3));
}

#[test]
fn i64_arithmetic() {
    let i = ops(&[
        ("i64.add", "i64 i64", "i64"),
        ("i64.mul", "i64 i64", "i64"),
        ("i64.div_s", "i64 i64", "i64"),
        ("i64.div_u", "i64 i64", "i64"),
        ("i64.rem_s", "i64 i64", "i64"),
        ("i64.rem_u", "i64 i64", "i64"),
        ("i64.shl", "i64 i64", "i64"),
        ("i64.shr_s", "i64 i64", "i64"),
        ("i64.shr_u", "i64 i64", "i64"),
        ("i64.rotl", "i64 i64", "i64"),
        ("i64.rotr", "i64 i64", "i64"),
        ("i64.clz", "i64", "i64"),
        ("i64.ctz", "i64", "i64"),
        ("i64.popcnt", "i64", "i64"),
        ("i64.eqz", "i64", "i32"),
        ("i64.lt_s", "i64 i64", "i32"),
        ("i64.lt_u", "i64 i64", "i32"),
        ("i64.ge_s", "i64 i64", "i32"),
        ("i64.ge_u", "i64 i64", "i32"),
    ]);
    let c = |n: &str, a: i64, b: i64| call1(&i, n, &[i64s(a), i64s(b)]);
    let u = |n: &str, a: i64| call1(&i, n, &[i64s(a)]);
    assert_eq!(c("i64.add", i64::MAX, 1), Val::I64(i64::MIN));
    assert_eq!(c("i64.mul", 1 << 32, 1 << 32), Val::I64(0));
    assert_eq!(c("i64.div_s", -7, 2), Val::I64(-3));
    assert_eq!(c("i64.div_u", -1, 2), Val::I64(i64::MAX));
    assert_eq!(c("i64.rem_s", i64::MIN, -1), Val::I64(0));
    assert_eq!(c("i64.rem_s", -7, 2), Val::I64(-1));
    assert_eq!(c("i64.rem_u", -1, 10), Val::I64((u64::MAX % 10) as i64));
    assert_eq!(c("i64.shl", 1, 65), Val::I64(2));
    assert_eq!(c("i64.shr_s", -8, 1), Val::I64(-4));
    assert_eq!(c("i64.shr_u", -8, 1), Val::I64(0x7ffffffffffffffc));
    assert_eq!(c("i64.rotl", i64::MIN | 1, 1), Val::I64(3));
    assert_eq!(c("i64.rotr", 1, 1), Val::I64(i64::MIN));
    assert_eq!(u("i64.clz", 0), Val::I64(64));
    assert_eq!(u("i64.clz", 1), Val::I64(63));
    assert_eq!(u("i64.ctz", 0), Val::I64(64));
    assert_eq!(u("i64.ctz", 1 << 40), Val::I64(40));
    assert_eq!(u("i64.popcnt", -1), Val::I64(64));
    assert_eq!(u("i64.eqz", 0), Val::I32(1));
    assert_eq!(u("i64.eqz", 1 << 40), Val::I32(0));
    assert_eq!(c("i64.lt_s", -1, 0), Val::I32(1));
    assert_eq!(c("i64.lt_u", -1, 0), Val::I32(0));
    assert_eq!(c("i64.ge_s", -1, 0), Val::I32(0));
    assert_eq!(c("i64.ge_u", -1, 0), Val::I32(1));
    assert_eq!(trap(&i, "i64.div_s", &[i64s(i64::MIN), i64s(-1)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i64.div_s", &[i64s(1), i64s(0)]), Trap::DivideByZero);
    assert_eq!(trap(&i, "i64.rem_u", &[i64s(1), i64s(0)]), Trap::DivideByZero);
}

#[test]
fn i32_comparisons() {
    let i = ops(&[
        ("i32.eq", "i32 i32", "i32"),
        ("i32.ne", "i32 i32", "i32"),
        ("i32.lt_s", "i32 i32", "i32"),
        ("i32.lt_u", "i32 i32", "i32"),
        ("i32.gt_s", "i32 i32", "i32"),
        ("i32.gt_u", "i32 i32", "i32"),
        ("i32.le_s", "i32 i32", "i32"),
        ("i32.le_u", "i32 i32", "i32"),
        ("i32.ge_s", "i32 i32", "i32"),
        ("i32.ge_u", "i32 i32", "i32"),
    ]);
    let c = |n: &str, a: i32, b: i32| call1(&i, n, &[i32s(a), i32s(b)]);
    assert_eq!(c("i32.eq", 3, 3), Val::I32(1));
    assert_eq!(c("i32.ne", 3, 3), Val::I32(0));
    assert_eq!(c("i32.lt_s", -1, 0), Val::I32(1));
    assert_eq!(c("i32.lt_u", -1, 0), Val::I32(0));
    assert_eq!(c("i32.gt_s", -1, 0), Val::I32(0));
    assert_eq!(c("i32.gt_u", -1, 0), Val::I32(1));
    assert_eq!(c("i32.le_s", 5, 5), Val::I32(1));
    assert_eq!(c("i32.le_u", -1, 0), Val::I32(0));
    assert_eq!(c("i32.ge_s", 5, 6), Val::I32(0));
    assert_eq!(c("i32.ge_u", 0, -1), Val::I32(0));
}

#[test]
fn f32_arithmetic() {
    let i = ops(&[
        ("f32.add", "f32 f32", "f32"),
        ("f32.sub", "f32 f32", "f32"),
        ("f32.mul", "f32 f32", "f32"),
        ("f32.div", "f32 f32", "f32"),
        ("f32.min", "f32 f32", "f32"),
        ("f32.max", "f32 f32", "f32"),
        ("f32.copysign", "f32 f32", "f32"),
        ("f32.abs", "f32", "f32"),
        ("f32.neg", "f32", "f32"),
        ("f32.ceil", "f32", "f32"),
        ("f32.floor", "f32", "f32"),
        ("f32.trunc", "f32", "f32"),
        ("f32.nearest", "f32", "f32"),
        ("f32.sqrt", "f32", "f32"),
        ("f32.eq", "f32 f32", "i32"),
        ("f32.ne", "f32 f32", "i32"),
        ("f32.lt", "f32 f32", "i32"),
        ("f32.ge", "f32 f32", "i32"),
    ]);
    let c = |n: &str, a: f32, b: f32| call1(&i, n, &[f32s(a), f32s(b)]);
    let u = |n: &str, a: f32| call1(&i, n, &[f32s(a)]);
    assert_eq!(c("f32.add", 1.5, 2.25), Val::F32(3.75));
    assert_eq!(c("f32.sub", 1.5, 2.25), Val::F32(-0.75));
    assert_eq!(c("f32.mul", 1.5, 2.0), Val::F32(3.0));
    assert_eq!(c("f32.div", 1.0, 0.0), Val::F32(f32::INFINITY));
    assert_eq!(c("f32.div", -1.0, 0.0), Val::F32(f32::NEG_INFINITY));
    assert!(is_nan32(c("f32.div", 0.0, 0.0)));
    assert_eq!(r32(c("f32.min", 0.0, -0.0)), (-0.0f32).to_bits());
    assert_eq!(r32(c("f32.min", -0.0, 0.0)), (-0.0f32).to_bits());
    assert_eq!(r32(c("f32.max", -0.0, 0.0)), 0.0f32.to_bits());
    assert_eq!(r32(c("f32.max", 0.0, -0.0)), 0.0f32.to_bits());
    assert!(is_nan32(c("f32.min", 1.0, f32::NAN)));
    assert!(is_nan32(c("f32.min", f32::NAN, 1.0)));
    assert!(is_nan32(c("f32.max", 1.0, f32::NAN)));
    assert_eq!(c("f32.min", 1.0, 2.0), Val::F32(1.0));
    assert_eq!(c("f32.max", 1.0, 2.0), Val::F32(2.0));
    assert_eq!(c("f32.max", f32::NEG_INFINITY, 2.0), Val::F32(2.0));
    assert_eq!(c("f32.copysign", 1.0, -0.0), Val::F32(-1.0));
    assert_eq!(c("f32.copysign", -3.0, 1.0), Val::F32(3.0));
    assert_eq!(u("f32.abs", -2.5), Val::F32(2.5));
    assert_eq!(u("f32.neg", 2.5), Val::F32(-2.5));
    assert_eq!(r32(u("f32.neg", 0.0)), (-0.0f32).to_bits());
    assert_eq!(u("f32.ceil", 1.2), Val::F32(2.0));
    assert_eq!(r32(u("f32.ceil", -0.5)), (-0.0f32).to_bits());
    assert_eq!(u("f32.floor", -1.2), Val::F32(-2.0));
    assert_eq!(u("f32.trunc", -1.7), Val::F32(-1.0));
    assert_eq!(u("f32.nearest", 2.5), Val::F32(2.0));
    assert_eq!(u("f32.nearest", 3.5), Val::F32(4.0));
    assert_eq!(u("f32.nearest", -2.5), Val::F32(-2.0));
    assert_eq!(u("f32.nearest", 0.5), Val::F32(0.0));
    assert_eq!(r32(u("f32.nearest", -0.4)), (-0.0f32).to_bits());
    assert_eq!(u("f32.sqrt", 16.0), Val::F32(4.0));
    assert!(is_nan32(u("f32.sqrt", -1.0)));
    assert_eq!(c("f32.eq", f32::NAN, f32::NAN), Val::I32(0));
    assert_eq!(c("f32.ne", f32::NAN, f32::NAN), Val::I32(1));
    assert_eq!(c("f32.lt", f32::NAN, 1.0), Val::I32(0));
    assert_eq!(c("f32.ge", f32::NAN, 1.0), Val::I32(0));
    assert_eq!(c("f32.lt", 1.0, 2.0), Val::I32(1));
    assert_eq!(c("f32.eq", 0.0, -0.0), Val::I32(1));
}

#[test]
fn f64_arithmetic() {
    let i = ops(&[
        ("f64.add", "f64 f64", "f64"),
        ("f64.div", "f64 f64", "f64"),
        ("f64.min", "f64 f64", "f64"),
        ("f64.max", "f64 f64", "f64"),
        ("f64.copysign", "f64 f64", "f64"),
        ("f64.floor", "f64", "f64"),
        ("f64.ceil", "f64", "f64"),
        ("f64.trunc", "f64", "f64"),
        ("f64.nearest", "f64", "f64"),
        ("f64.sqrt", "f64", "f64"),
        ("f64.abs", "f64", "f64"),
        ("f64.neg", "f64", "f64"),
        ("f64.le", "f64 f64", "i32"),
        ("f64.gt", "f64 f64", "i32"),
    ]);
    let c = |n: &str, a: f64, b: f64| call1(&i, n, &[f64s(a), f64s(b)]);
    let u = |n: &str, a: f64| call1(&i, n, &[f64s(a)]);
    assert_eq!(c("f64.add", 0.1, 0.2), Val::F64(0.1 + 0.2));
    assert_eq!(c("f64.div", 1.0, 3.0), Val::F64(1.0 / 3.0));
    assert_eq!(r64(c("f64.min", 0.0, -0.0)), (-0.0f64).to_bits());
    assert_eq!(r64(c("f64.max", -0.0, 0.0)), 0.0f64.to_bits());
    assert!(is_nan64(c("f64.min", f64::NAN, 0.0)));
    assert!(is_nan64(c("f64.max", 0.0, f64::NAN)));
    assert_eq!(c("f64.copysign", 2.0, -1.0), Val::F64(-2.0));
    assert_eq!(u("f64.floor", 2.7), Val::F64(2.0));
    assert_eq!(u("f64.ceil", 2.1), Val::F64(3.0));
    assert_eq!(u("f64.trunc", -2.7), Val::F64(-2.0));
    assert_eq!(u("f64.nearest", 2.5), Val::F64(2.0));
    assert_eq!(u("f64.nearest", 1.5), Val::F64(2.0));
    assert_eq!(u("f64.nearest", -1.5), Val::F64(-2.0));
    assert_eq!(u("f64.nearest", 1e300), Val::F64(1e300));
    assert_eq!(u("f64.sqrt", 2.0), Val::F64(2.0f64.sqrt()));
    assert_eq!(r64(u("f64.abs", -0.0)), 0.0f64.to_bits());
    assert_eq!(u("f64.neg", f64::INFINITY), Val::F64(f64::NEG_INFINITY));
    assert_eq!(c("f64.le", 1.0, 1.0), Val::I32(1));
    assert_eq!(c("f64.gt", f64::NAN, 1.0), Val::I32(0));
}

#[test]
fn conversions() {
    let i = ops(&[
        ("i32.wrap_i64", "i64", "i32"),
        ("i64.extend_i32_s", "i32", "i64"),
        ("i64.extend_i32_u", "i32", "i64"),
        ("i32.trunc_f32_s", "f32", "i32"),
        ("i32.trunc_f32_u", "f32", "i32"),
        ("i32.trunc_f64_s", "f64", "i32"),
        ("i32.trunc_f64_u", "f64", "i32"),
        ("i64.trunc_f32_s", "f32", "i64"),
        ("i64.trunc_f32_u", "f32", "i64"),
        ("i64.trunc_f64_s", "f64", "i64"),
        ("i64.trunc_f64_u", "f64", "i64"),
        ("f32.convert_i32_s", "i32", "f32"),
        ("f32.convert_i32_u", "i32", "f32"),
        ("f32.convert_i64_s", "i64", "f32"),
        ("f32.convert_i64_u", "i64", "f32"),
        ("f64.convert_i32_s", "i32", "f64"),
        ("f64.convert_i32_u", "i32", "f64"),
        ("f64.convert_i64_s", "i64", "f64"),
        ("f64.convert_i64_u", "i64", "f64"),
        ("f32.demote_f64", "f64", "f32"),
        ("f64.promote_f32", "f32", "f64"),
        ("i32.reinterpret_f32", "f32", "i32"),
        ("i64.reinterpret_f64", "f64", "i64"),
        ("f32.reinterpret_i32", "i32", "f32"),
        ("f64.reinterpret_i64", "i64", "f64"),
        ("i32.extend8_s", "i32", "i32"),
        ("i32.extend16_s", "i32", "i32"),
        ("i64.extend8_s", "i64", "i64"),
        ("i64.extend16_s", "i64", "i64"),
        ("i64.extend32_s", "i64", "i64"),
    ]);
    assert_eq!(call1(&i, "i32.wrap_i64", &[i64s(0x1_2345_6789)]), Val::I32(0x2345_6789));
    assert_eq!(call1(&i, "i32.wrap_i64", &[i64s(-1)]), Val::I32(-1));
    assert_eq!(call1(&i, "i64.extend_i32_s", &[i32s(-5)]), Val::I64(-5));
    assert_eq!(call1(&i, "i64.extend_i32_u", &[i32s(-1)]), Val::I64(0xffff_ffff));
    assert_eq!(call1(&i, "i32.reinterpret_f32", &[f32s(1.0)]), Val::I32(0x3f80_0000));
    assert_eq!(call1(&i, "f32.reinterpret_i32", &[i32s(0x4000_0000)]), Val::F32(2.0));
    assert_eq!(call1(&i, "i64.reinterpret_f64", &[f64s(1.0)]), Val::I64(0x3ff0_0000_0000_0000));
    assert_eq!(call1(&i, "f64.reinterpret_i64", &[i64s(0x4000_0000_0000_0000)]), Val::F64(2.0));
    assert_eq!(call1(&i, "f32.convert_i32_s", &[i32s(-16777217)]), Val::F32(-16777216.0));
    assert_eq!(call1(&i, "f32.convert_i32_u", &[i32s(-1)]), Val::F32(4294967296.0));
    assert_eq!(call1(&i, "f32.convert_i64_s", &[i64s(i64::MIN)]), Val::F32(-9.223372e18));
    assert_eq!(call1(&i, "f32.convert_i64_u", &[i64s(-1)]), Val::F32(1.8446744e19));
    assert_eq!(call1(&i, "f64.convert_i32_s", &[i32s(-7)]), Val::F64(-7.0));
    assert_eq!(call1(&i, "f64.convert_i32_u", &[i32s(-1)]), Val::F64(4294967295.0));
    assert_eq!(call1(&i, "f64.convert_i64_s", &[i64s(i64::MIN)]), Val::F64(-9.223372036854775808e18));
    assert_eq!(call1(&i, "f64.convert_i64_u", &[i64s(-1)]), Val::F64(1.8446744073709552e19));
    assert_eq!(call1(&i, "f64.convert_i64_u", &[i64s(1 << 63)]), Val::F64(9.223372036854775808e18));
    assert_eq!(call1(&i, "f32.demote_f64", &[f64s(1e40)]), Val::F32(f32::INFINITY));
    assert_eq!(call1(&i, "f32.demote_f64", &[f64s(1.5)]), Val::F32(1.5));
    assert_eq!(call1(&i, "f64.promote_f32", &[f32s(1.5)]), Val::F64(1.5));
    assert!(is_nan64(call1(&i, "f64.promote_f32", &[f32s(f32::NAN)])));
    assert_eq!(call1(&i, "i32.extend8_s", &[i32s(0x80)]), Val::I32(-128));
    assert_eq!(call1(&i, "i32.extend8_s", &[i32s(0x17f)]), Val::I32(0x7f));
    assert_eq!(call1(&i, "i32.extend16_s", &[i32s(0x8000)]), Val::I32(-32768));
    assert_eq!(call1(&i, "i64.extend8_s", &[i64s(0xff)]), Val::I64(-1));
    assert_eq!(call1(&i, "i64.extend16_s", &[i64s(0x8001)]), Val::I64(-32767));
    assert_eq!(call1(&i, "i64.extend32_s", &[i64s(0x8000_0000)]), Val::I64(-2147483648));
    assert_eq!(call1(&i, "i64.extend32_s", &[i64s(0x1_7fff_ffff)]), Val::I64(0x7fff_ffff));
}

#[test]
fn trapping_truncation() {
    let i = ops(&[
        ("i32.trunc_f32_s", "f32", "i32"),
        ("i32.trunc_f32_u", "f32", "i32"),
        ("i32.trunc_f64_s", "f64", "i32"),
        ("i32.trunc_f64_u", "f64", "i32"),
        ("i64.trunc_f32_s", "f32", "i64"),
        ("i64.trunc_f32_u", "f32", "i64"),
        ("i64.trunc_f64_s", "f64", "i64"),
        ("i64.trunc_f64_u", "f64", "i64"),
    ]);
    assert_eq!(call1(&i, "i32.trunc_f32_s", &[f32s(-1.9)]), Val::I32(-1));
    assert_eq!(call1(&i, "i32.trunc_f32_s", &[f32s(-2147483648.0)]), Val::I32(i32::MIN));
    assert_eq!(call1(&i, "i32.trunc_f32_s", &[f32s(2147483520.0)]), Val::I32(2147483520));
    assert_eq!(trap(&i, "i32.trunc_f32_s", &[f32s(2147483648.0)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i32.trunc_f32_s", &[f32s(-2147483904.0)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i32.trunc_f32_s", &[f32s(f32::NAN)]), Trap::InvalidConversionToInteger);
    assert_eq!(trap(&i, "i32.trunc_f32_s", &[f32s(f32::INFINITY)]), Trap::IntegerOverflow);
    assert_eq!(call1(&i, "i32.trunc_f32_u", &[f32s(-0.9)]), Val::I32(0));
    assert_eq!(call1(&i, "i32.trunc_f32_u", &[f32s(4294967040.0)]), Val::I32(-256));
    assert_eq!(trap(&i, "i32.trunc_f32_u", &[f32s(-1.0)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i32.trunc_f32_u", &[f32s(4294967296.0)]), Trap::IntegerOverflow);
    assert_eq!(call1(&i, "i32.trunc_f64_s", &[f64s(-2147483648.9)]), Val::I32(i32::MIN));
    assert_eq!(call1(&i, "i32.trunc_f64_s", &[f64s(2147483647.9)]), Val::I32(i32::MAX));
    assert_eq!(trap(&i, "i32.trunc_f64_s", &[f64s(-2147483649.0)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i32.trunc_f64_s", &[f64s(2147483648.0)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i32.trunc_f64_s", &[f64s(f64::NAN)]), Trap::InvalidConversionToInteger);
    assert_eq!(call1(&i, "i32.trunc_f64_u", &[f64s(4294967295.9)]), Val::I32(-1));
    assert_eq!(call1(&i, "i32.trunc_f64_u", &[f64s(-0.99)]), Val::I32(0));
    assert_eq!(trap(&i, "i32.trunc_f64_u", &[f64s(-1.0)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i32.trunc_f64_u", &[f64s(4294967296.0)]), Trap::IntegerOverflow);
    assert_eq!(call1(&i, "i64.trunc_f32_s", &[f32s(-9223372036854775808.0)]), Val::I64(i64::MIN));
    assert_eq!(trap(&i, "i64.trunc_f32_s", &[f32s(9223372036854775808.0)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i64.trunc_f32_u", &[f32s(-1.0)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i64.trunc_f32_u", &[f32s(f32::NAN)]), Trap::InvalidConversionToInteger);
    assert_eq!(call1(&i, "i64.trunc_f64_s", &[f64s(-9223372036854775808.0)]), Val::I64(i64::MIN));
    assert_eq!(call1(&i, "i64.trunc_f64_s", &[f64s(9223372036854774784.0)]), Val::I64(9223372036854774784));
    assert_eq!(trap(&i, "i64.trunc_f64_s", &[f64s(9223372036854775808.0)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i64.trunc_f64_s", &[f64s(f64::NEG_INFINITY)]), Trap::IntegerOverflow);
    assert_eq!(call1(&i, "i64.trunc_f64_u", &[f64s(18446744073709549568.0)]), Val::I64(18446744073709549568u64 as i64));
    assert_eq!(call1(&i, "i64.trunc_f64_u", &[f64s(9223372036854775808.0)]), Val::I64(i64::MIN));
    assert_eq!(call1(&i, "i64.trunc_f64_u", &[f64s(-0.5)]), Val::I64(0));
    assert_eq!(trap(&i, "i64.trunc_f64_u", &[f64s(18446744073709551616.0)]), Trap::IntegerOverflow);
    assert_eq!(trap(&i, "i64.trunc_f64_u", &[f64s(-1.0)]), Trap::IntegerOverflow);
    assert_eq!(call1(&i, "i32.trunc_f32_s", &[f32s(3.0)]), Val::I32(3));
}

#[test]
fn saturating_truncation() {
    let i = ops(&[
        ("i32.trunc_sat_f32_s", "f32", "i32"),
        ("i32.trunc_sat_f32_u", "f32", "i32"),
        ("i32.trunc_sat_f64_s", "f64", "i32"),
        ("i32.trunc_sat_f64_u", "f64", "i32"),
        ("i64.trunc_sat_f32_s", "f32", "i64"),
        ("i64.trunc_sat_f32_u", "f32", "i64"),
        ("i64.trunc_sat_f64_s", "f64", "i64"),
        ("i64.trunc_sat_f64_u", "f64", "i64"),
    ]);
    assert_eq!(call1(&i, "i32.trunc_sat_f32_s", &[f32s(f32::NAN)]), Val::I32(0));
    assert_eq!(call1(&i, "i32.trunc_sat_f32_s", &[f32s(1e10)]), Val::I32(i32::MAX));
    assert_eq!(call1(&i, "i32.trunc_sat_f32_s", &[f32s(-1e10)]), Val::I32(i32::MIN));
    assert_eq!(call1(&i, "i32.trunc_sat_f32_s", &[f32s(-3.9)]), Val::I32(-3));
    assert_eq!(call1(&i, "i32.trunc_sat_f32_u", &[f32s(-5.0)]), Val::I32(0));
    assert_eq!(call1(&i, "i32.trunc_sat_f32_u", &[f32s(1e20)]), Val::I32(-1));
    assert_eq!(call1(&i, "i32.trunc_sat_f32_u", &[f32s(f32::NAN)]), Val::I32(0));
    assert_eq!(call1(&i, "i32.trunc_sat_f64_s", &[f64s(f64::INFINITY)]), Val::I32(i32::MAX));
    assert_eq!(call1(&i, "i32.trunc_sat_f64_s", &[f64s(f64::NEG_INFINITY)]), Val::I32(i32::MIN));
    assert_eq!(call1(&i, "i32.trunc_sat_f64_u", &[f64s(4294967295.5)]), Val::I32(-1));
    assert_eq!(call1(&i, "i32.trunc_sat_f64_u", &[f64s(-0.5)]), Val::I32(0));
    assert_eq!(call1(&i, "i64.trunc_sat_f32_s", &[f32s(1e30)]), Val::I64(i64::MAX));
    assert_eq!(call1(&i, "i64.trunc_sat_f32_s", &[f32s(-1e30)]), Val::I64(i64::MIN));
    assert_eq!(call1(&i, "i64.trunc_sat_f32_u", &[f32s(1e30)]), Val::I64(-1));
    assert_eq!(call1(&i, "i64.trunc_sat_f64_s", &[f64s(f64::NAN)]), Val::I64(0));
    assert_eq!(call1(&i, "i64.trunc_sat_f64_s", &[f64s(1e30)]), Val::I64(i64::MAX));
    assert_eq!(call1(&i, "i64.trunc_sat_f64_u", &[f64s(1e30)]), Val::I64(-1));
    assert_eq!(call1(&i, "i64.trunc_sat_f64_u", &[f64s(-1e30)]), Val::I64(0));
    assert_eq!(call1(&i, "i64.trunc_sat_f64_u", &[f64s(12345.9)]), Val::I64(12345));
}
