// Ported from JavaScriptCore assembler/testmasm.cpp, BSD-2-Clause, Copyright Apple Inc.

use super::macro_assembler::{Address, MacroAssemblerX86_64, RelationalCondition, ResultCondition};
use super::registers::RegisterID as R;
use crate::abstract_masm::{TrustedImm32, TrustedImm64};
use crate::cpu::CpuFeatures;
use crate::executable::ExecutableMemory;
use crate::link_buffer::LinkBuffer;
use crate::relocation::{ObjectRelocationKind, Symbol};

fn masm() -> MacroAssemblerX86_64 {
    MacroAssemblerX86_64::with_features(CpuFeatures::baseline_x86_64())
}

fn bytes(f: impl FnOnce(&mut MacroAssemblerX86_64)) -> Vec<u8> {
    let mut m = masm();
    f(&mut m);
    m.assembler.take_code()
}

#[cfg(windows)]
const ARG0: R = R::Ecx;
#[cfg(windows)]
const ARG1: R = R::Edx;
#[cfg(not(windows))]
const ARG0: R = R::Edi;
#[cfg(not(windows))]
const ARG1: R = R::Esi;

fn compile(f: impl FnOnce(&mut MacroAssemblerX86_64)) -> (ExecutableMemory, usize) {
    let mut m = masm();
    f(&mut m);
    let mut mem = ExecutableMemory::allocate(4096).unwrap();
    let lb = LinkBuffer::new_jit(&mut m, &mut mem, 0).unwrap();
    let code = lb.finalize_code();
    assert!(mem.make_executable());
    (mem, code.code.0)
}

#[test]
fn golden_integer_forms() {
    assert_eq!(bytes(|m| m.move_rr(R::Eax, R::Ecx)), [0x48, 0x89, 0xc1]);
    assert_eq!(bytes(|m| m.add32_ir(TrustedImm32(1), R::Eax)), [0xff, 0xc0]);
    assert_eq!(bytes(|m| m.add32_ir(TrustedImm32(8), R::Eax)), [0x83, 0xc0, 0x08]);
    assert_eq!(bytes(|m| m.add64_rr(R::R8, R::R15)), [0x4d, 0x01, 0xc7]);
    assert_eq!(bytes(|m| m.move_ir(TrustedImm32(0), R::Edx)), [0x31, 0xd2]);
    assert_eq!(bytes(|m| m.move_qr(TrustedImm64(-1), R::Eax)), [0x48, 0xc7, 0xc0, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(bytes(|m| m.load64_mr(Address::new(R::Esp, 8), R::Eax)), [0x48, 0x8b, 0x44, 0x24, 0x08]);
    assert_eq!(bytes(|m| m.load32_mr(Address::new(R::R13, 0), R::Eax)), [0x41, 0x8b, 0x45, 0x00]);
    assert_eq!(bytes(|m| m.ret()), [0xc3]);
}

#[test]
fn golden_byte_register_rex() {
    assert_eq!(bytes(|m| m.zero_extend8_to32_rr(R::Esi, R::Eax)), [0x40, 0x0f, 0xb6, 0xc6]);
    assert_eq!(bytes(|m| m.zero_extend8_to32_rr(R::Ecx, R::Eax)), [0x0f, 0xb6, 0xc1]);
}

#[test]
fn golden_branch_and_far_call() {
    let code = bytes(|m| {
        let _ = m.branch32_rr(RelationalCondition::Equal, R::Eax, R::Ecx);
    });
    assert_eq!(&code[..4], [0x39, 0xc8, 0x0f, 0x84]);
    assert_eq!(code.len(), 8);
    let code = bytes(|m| {
        let _ = m.call();
    });
    assert_eq!(&code[..2], [0x49, 0xbb]);
    assert_eq!(&code[10..], [0x41, 0xff, 0xd3]);
}

#[test]
fn execute_add32() {
    let (_mem, entry) = compile(|m| {
        m.move_rr(ARG0, R::Eax);
        m.add32_rr(ARG1, R::Eax);
        m.ret();
    });
    let f: extern "C" fn(i32, i32) -> i32 = unsafe { std::mem::transmute(entry) };
    assert_eq!(f(40, 2), 42);
    assert_eq!(f(i32::MAX, 1), i32::MIN);
}

#[test]
fn execute_branch_and_link() {
    let (_mem, entry) = compile(|m| {
        let negative = m.branch_test64_rr(ResultCondition::Signed, ARG0, ARG0);
        m.move_ir(TrustedImm32(1), R::Eax);
        m.ret();
        negative.link(m);
        m.move_ir(TrustedImm32(-1), R::Eax);
        m.ret();
    });
    let f: extern "C" fn(i64) -> i32 = unsafe { std::mem::transmute(entry) };
    assert_eq!(f(5), 1);
    assert_eq!(f(-5), -1);
}

#[test]
fn execute_clz_ctz() {
    let (_mem, entry) = compile(|m| {
        m.count_leading_zeros32_rr(ARG0, R::Eax);
        m.ret();
    });
    let f: extern "C" fn(u32) -> u32 = unsafe { std::mem::transmute(entry) };
    for v in [0u32, 1, 0x8000_0000, 0x00f0_0000] {
        assert_eq!(f(v), v.leading_zeros());
    }
    let (_mem2, entry) = compile(|m| {
        m.count_trailing_zeros64_rr(ARG0, R::Eax);
        m.ret();
    });
    let g: extern "C" fn(u64) -> u64 = unsafe { std::mem::transmute(entry) };
    for v in [0u64, 1, 1 << 63, 0x100] {
        assert_eq!(g(v), v.trailing_zeros() as u64);
    }
}

#[test]
fn execute_shift_through_ecx() {
    let (_mem, entry) = compile(|m| {
        m.lshift32_rrr(ARG0, ARG1, R::Eax);
        m.ret();
    });
    let f: extern "C" fn(i32, i32) -> i32 = unsafe { std::mem::transmute(entry) };
    assert_eq!(f(3, 4), 48);
}

#[test]
fn object_mode_records_relocations() {
    let mut m = masm();
    let near = m.near_call();
    let far = m.call();
    let j = m.jump();
    m.ret();
    let mut lb = LinkBuffer::new_object(&mut m);
    lb.link_call_to_symbol(near, Symbol(1), -4);
    lb.link_call_to_symbol(far, Symbol(2), 0);
    lb.link_jump_to_symbol(j, Symbol(3), -4);
    let out = lb.finalize_object();
    assert_eq!(out.relocations.len(), 3);
    assert_eq!(out.relocations[0].offset, 1);
    assert_eq!(out.relocations[0].kind, ObjectRelocationKind::X86Rel32);
    assert_eq!(out.relocations[1].offset, 7);
    assert_eq!(out.relocations[1].kind, ObjectRelocationKind::X86Abs64);
    assert_eq!(out.relocations[2].kind, ObjectRelocationKind::X86Rel32);
    assert_eq!(*out.bytes.last().unwrap(), 0xc3);
}

#[test]
fn shortens_forward_and_backward_jumps() {
    use crate::link_buffer::LinkableMacroAssembler;
    let mut m = masm();
    m.set_shortens_jumps(true);
    let top = m.label();
    let forward = m.jump();
    m.nop();
    forward.link(&mut m);
    let backward = m.branch32_rr(RelationalCondition::Equal, R::Eax, R::Ecx);
    backward.link_to(top, &mut m);
    let linked = m.take_linked_code();
    assert_eq!(&linked.bytes[..3], &[0xeb, 0x01, 0x90]);
    assert_eq!(&linked.bytes[3..], &[0x39, 0xc8, 0x74, 0xf9]);
    assert_eq!(linked.shifts, vec![(5, 3), (14, 7)]);
}
