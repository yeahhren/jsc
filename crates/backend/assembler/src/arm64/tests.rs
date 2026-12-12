use super::macro_assembler::MacroAssemblerARM64;
use super::registers::RegisterID as R;
use crate::abstract_masm::TrustedImmPtr;
use crate::link_buffer::{LinkBuffer, LinkableMacroAssembler};
use crate::relocation::{ObjectRelocationKind as K, PCRelativeReach, RelocationKind, Symbol};

fn word(b: &[u8], at: u32) -> u32 {
    u32::from_le_bytes(b[at as usize..at as usize + 4].try_into().unwrap())
}

#[test]
fn object_mode_materialises_symbols_with_adrp_add() {
    let mut m = MacroAssemblerARM64::new();
    let far = m.call();
    let ptr = m.move_with_patch_pr(TrustedImmPtr(0), R::X3);
    let addr = m.move_pc_relative_address(R::X5, PCRelativeReach::Far);
    let num = m.move_number32_with_patch(R::X7);
    m.ret();
    let mut lb = LinkBuffer::new_object(&mut m);
    lb.link_call_to_symbol(far, Symbol(1), 0);
    lb.patch_with_symbol(ptr, Symbol(2), 8);
    lb.link_relocation_to_symbol(addr, RelocationKind::AddressFar, Symbol(3), 0);
    lb.link_relocation_to_symbol(num, RelocationKind::Number32, Symbol(4), 0);
    let out = lb.finalize_object();
    assert!(out.relocations.iter().all(|r| !matches!(r.kind, K::Arm64MovWide { .. })));
    assert_eq!(out.relocations.len(), 8);
    for pair in out.relocations.chunks(2) {
        assert_eq!(pair[0].kind, K::Arm64AdrpPage21);
        assert_eq!(pair[1].kind, K::Arm64AddLo12);
        assert_eq!(pair[1].offset, pair[0].offset + 4);
        assert_eq!(pair[0].symbol, pair[1].symbol);
    }
    let call = out.relocations[0].offset;
    assert_eq!(word(&out.bytes, call), 0x9000_0010);
    assert_eq!(word(&out.bytes, call + 4), 0x9100_0210);
    assert_eq!(word(&out.bytes, call + 8), 0xd503_201f);
    assert_eq!(word(&out.bytes, call + 12), 0xd63f_0200);
    let p = out.relocations[2].offset;
    assert_eq!(word(&out.bytes, p), 0x9000_0003);
    assert_eq!(word(&out.bytes, p + 4), 0x9100_0063);
    let n = out.relocations[6].offset;
    assert_eq!(word(&out.bytes, n), 0x9000_0007);
    assert_eq!(word(&out.bytes, n + 4), 0x9100_00e7);
}

#[test]
fn conditional_symbol_branches_skip_over_an_unconditional_b() {
    let mut code = Vec::new();
    for w in [0x5400_0000u32, 0xd503_201f, 0x3600_0001, 0xd503_201f] {
        code.extend_from_slice(&w.to_le_bytes());
    }
    MacroAssemblerARM64::prepare_relocation_for_symbol(RelocationKind::ConditionalJumpThenNop, &mut code, 0);
    MacroAssemblerARM64::prepare_relocation_for_symbol(RelocationKind::TestBitJumpThenNop, &mut code, 8);
    assert_eq!(word(&code, 0), 0x5400_0041);
    assert_eq!(word(&code, 4), 0x1400_0000);
    assert_eq!(word(&code, 8), 0x3700_0041);
    assert_eq!(word(&code, 12), 0x1400_0000);
    let mut kinds = Vec::new();
    MacroAssemblerARM64::relocation_object_kinds(RelocationKind::ConditionalJumpThenNop, 0, &mut kinds);
    assert_eq!(kinds, vec![(4, K::Arm64Branch26)]);
}
