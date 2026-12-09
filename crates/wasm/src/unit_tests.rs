use crate::info::intern_type;
use crate::runtime::PAGE;
use crate::*;

#[test]
fn owned_memory_grows_and_zero_fills() {
    let m = Memory::new_owned(1, Some(3));
    assert_eq!(m.size_pages(), 1);
    let (p, len) = m.data_ptr_len();
    assert_eq!(len, PAGE);
    assert_eq!(p as usize % PAGE, 0);
    unsafe { *p.add(10) = 7 };
    assert_eq!(m.grow(1), Some(1));
    let (p2, len2) = m.data_ptr_len();
    assert_eq!(len2, 2 * PAGE);
    assert_eq!(unsafe { *p2.add(10) }, 7);
    assert_eq!(unsafe { *p2.add(PAGE + 5) }, 0);
    assert_eq!(m.grow(0), Some(2));
    assert_eq!(m.grow(1), Some(2));
    assert_eq!(m.grow(1), None);
    assert_eq!(m.size_pages(), 3);
}

#[test]
fn zero_sized_memory_is_valid() {
    let m = Memory::new_owned(0, None);
    assert_eq!(m.size_pages(), 0);
    assert_eq!(m.data_ptr_len().1, 0);
    assert_eq!(m.grow(2), Some(0));
    assert_eq!(m.size_pages(), 2);
}

#[test]
fn global_checks_type_and_mutability() {
    let g = Global::new(ValType::F32, true, Val::F32(1.5));
    assert_eq!(g.get(), Val::F32(1.5));
    assert!(g.set(Val::F32(2.5)).is_ok());
    assert!(g.set(Val::I32(1)).is_err());
    assert_eq!(g.get(), Val::F32(2.5));
    let c = Global::new(ValType::I64, false, Val::I64(-1));
    assert_eq!(c.get(), Val::I64(-1));
    assert!(c.set(Val::I64(0)).is_err());
}

#[test]
fn table_bounds_and_growth() {
    let t = Table::new(2, Some(3));
    assert_eq!(t.size(), 2);
    assert!(t.get(0).unwrap().is_none());
    assert!(t.get(2).is_none());
    assert!(!t.set(2, None));
    assert_eq!(t.grow(1, None), Some(2));
    assert_eq!(t.grow(1, None), None);
    assert_eq!(t.size(), 3);
}

#[test]
fn val_bits_roundtrip() {
    for v in [Val::I32(-5), Val::I64(i64::MIN), Val::F32(-0.0), Val::F64(1e300)] {
        let back = Val::from_bits(v.ty(), v.to_bits());
        assert_eq!(back.to_bits(), v.to_bits());
    }
    assert_eq!(Val::from_bits(ValType::I32, 0xffff_ffff_ffff_fffe), Val::I32(-2));
}

#[test]
fn type_interning_is_stable() {
    let a = FuncType { params: vec![ValType::I32], results: vec![ValType::I64] };
    let b = FuncType { params: vec![ValType::I32], results: vec![ValType::I64] };
    let c = FuncType { params: vec![ValType::I64], results: vec![ValType::I64] };
    assert_eq!(intern_type(&a), intern_type(&b));
    assert_ne!(intern_type(&a), intern_type(&c));
}

#[test]
fn trap_messages_are_distinct() {
    let all = [
        Trap::Unreachable,
        Trap::MemoryOutOfBounds,
        Trap::DivideByZero,
        Trap::IntegerOverflow,
        Trap::InvalidConversionToInteger,
        Trap::IndirectCallToNull,
        Trap::IndirectCallTypeMismatch,
        Trap::TableOutOfBounds,
        Trap::StackOverflow,
    ];
    let msgs: Vec<String> = all.iter().map(|t| t.to_string()).collect();
    for (i, a) in msgs.iter().enumerate() {
        for b in &msgs[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_eq!(Trap::Host("x".to_string()).to_string(), "x");
}
