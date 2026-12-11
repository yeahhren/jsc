// Ported from JavaScriptCore assembler/RelocationKind.h and aot/image/AOTRelocation.h, BSD-2-Clause, Copyright Oven, Inc.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PCRelativeReach {
    Near,
    Far,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum RelocationKind {
    Call,
    Jump,
    ShortJump,
    ConditionalJump,
    ShortConditionalJump,
    ConditionalJumpThenNop,
    TestBitJump,
    TestBitJumpThenNop,
    InvertedJumpThenJump,
    AddressNear,
    AddressFar,
    Load64,
    Distance32,
    InstanceOffset,
    Number32,
    InstanceAccess,
    NumberWord,
}

pub const NUMBER_OF_RELOCATION_KINDS: u32 = 17;

pub const fn transfers_control(kind: RelocationKind) -> bool {
    matches!(
        kind,
        RelocationKind::Call
            | RelocationKind::Jump
            | RelocationKind::ShortJump
            | RelocationKind::ConditionalJump
            | RelocationKind::ShortConditionalJump
            | RelocationKind::ConditionalJumpThenNop
            | RelocationKind::TestBitJump
            | RelocationKind::TestBitJumpThenNop
            | RelocationKind::InvertedJumpThenJump
    )
}

pub const fn address_kind_for(reach: PCRelativeReach) -> RelocationKind {
    match reach {
        PCRelativeReach::Near => RelocationKind::AddressNear,
        PCRelativeReach::Far => RelocationKind::AddressFar,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkedSite {
    pub offset: u32,
    pub target: u32,
    pub kind: RelocationKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectRelocationKind {
    X86Rel32,
    X86Abs64,
    X86RipRelative32,
    Arm64Branch26,
    Arm64CondBranch19,
    Arm64AdrpPage21,
    Arm64AddLo12,
    Arm64LdrLo12 { scale_log2: u8 },
    Arm64MovWide { shift: u8 },
    Abs64,
    Abs32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Symbol(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Relocation {
    pub offset: u32,
    pub kind: ObjectRelocationKind,
    pub symbol: Symbol,
    pub addend: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalFixup {
    pub offset: u32,
    pub kind: ObjectRelocationKind,
    pub target_offset: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelocatableCode {
    pub bytes: Vec<u8>,
    pub relocations: Vec<Relocation>,
    pub local_fixups: Vec<LocalFixup>,
    pub linked_sites: Vec<LinkedSite>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkFailure {
    ProcessAddressInCode,
    OutOfPCRelativeReach,
    OutOfMemory,
}
