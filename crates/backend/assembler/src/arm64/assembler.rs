// Ported from JavaScriptCore assembler/ARM64Assembler.h, BSD-2-Clause, Copyright Apple Inc.

use crate::arm64::registers::{FPRegisterID, RegisterID, SPRegisterID};
use crate::simd::{element_byte_size, SIMDLane};
use crate::buffer::AssemblerBuffer;
use crate::common::{is_int, is_int9, is_uint12, is_valid_scaled_uimm12, is_valid_signed_imm7, is_valid_signed_imm9, ARM64LogicalImmediate};

pub type LogicalImmediate = ARM64LogicalImmediate;

pub fn is_4_byte_aligned(ptr: *const u8) -> bool {
    (ptr as usize) & 0x3 == 0
}

pub const fn is_uint5(value: i32) -> bool {
    value & !0x1f == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UInt5(pub i32);

impl UInt5 {
    pub fn new(value: i32) -> Self {
        debug_assert!(is_uint5(value));
        UInt5(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UInt12(pub i32);

impl UInt12 {
    pub fn new(value: i32) -> Self {
        debug_assert!(is_uint12(value as i64));
        UInt12(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PostIndex(pub i32);

impl PostIndex {
    pub fn new(value: i32) -> Self {
        debug_assert!(is_int9(value));
        PostIndex(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreIndex(pub i32);

impl PreIndex {
    pub fn new(value: i32) -> Self {
        debug_assert!(is_int9(value));
        PreIndex(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairPostIndex(pub i32);

impl PairPostIndex {
    pub fn new(value: i32) -> Self {
        debug_assert!(is_int(11, value as i64));
        PairPostIndex(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairPreIndex(pub i32);

impl PairPreIndex {
    pub fn new(value: i32) -> Self {
        debug_assert!(is_int(11, value as i64));
        PairPreIndex(value)
    }
}

pub const fn get_halfword(value: u64, which: i32) -> u16 {
    (value >> (which << 4)) as u16
}

pub const fn is_sp(reg: RegisterID) -> bool {
    matches!(reg, RegisterID::Sp)
}

pub const fn is_zr(reg: RegisterID) -> bool {
    matches!(reg, RegisterID::Zr)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BranchIslandPool {
    pub emitted_offset: i32,
    pub number_of_islands: u32,
    pub linked_offset: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct BranchIsland {
    pub pool: u32,
    pub index: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct FarBranch {
    pub record: u32,
    pub first_island: u32,
}

#[derive(Clone, Debug, Default)]
pub struct ARM64BranchIslands {
    pub pools: Vec<BranchIslandPool>,
    pub islands: Vec<BranchIsland>,
    pub far_branches: Vec<FarBranch>,
}

impl ARM64BranchIslands {
    pub fn size(&self) -> usize {
        self.islands.len() * 4
    }

    pub fn islands_of(&self, far_branch: usize) -> &[BranchIsland] {
        let end = if far_branch + 1 < self.far_branches.len() {
            self.far_branches[far_branch + 1].first_island as usize
        } else {
            self.islands.len()
        };
        &self.islands[self.far_branches[far_branch].first_island as usize..end]
    }

    pub fn size_of_pools_between(&self, first_pool: usize, emitted_end: i64) -> usize {
        let mut size = 0;
        let mut index = first_pool;
        while index < self.pools.len() && self.pools[index].emitted_offset as i64 <= emitted_end {
            size += self.pools[index].number_of_islands as usize * 4;
            index += 1;
        }
        size
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Condition {
    EQ,
    NE,
    HS,
    LO,
    MI,
    PL,
    VS,
    VC,
    HI,
    LS,
    GE,
    LT,
    GT,
    LE,
    AL,
    Invalid,
}

#[allow(non_upper_case_globals)]
impl Condition {
    pub const CS: Condition = Condition::HS;
    pub const CC: Condition = Condition::LO;

    pub const fn from_u8(v: u8) -> Condition {
        unsafe { std::mem::transmute(v & 15) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ShiftType {
    LSL,
    LSR,
    ASR,
    ROR,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ExtendType {
    UXTB,
    UXTH,
    UXTW,
    UXTX,
    SXTB,
    SXTH,
    SXTW,
    SXTX,
}

pub const DONT_SET_FLAGS: bool = false;
pub const S: bool = true;

pub const fn jump_enum_with_size(index: u8, value: u8) -> u8 {
    (value << 4) | index
}

pub const fn jump_enum_size(jump: u8) -> u8 {
    jump >> 4
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum JumpType {
    JumpFixed = jump_enum_with_size(0, 0),
    JumpNoCondition = jump_enum_with_size(1, 4),
    JumpCondition = jump_enum_with_size(2, 8),
    JumpCompareAndBranch = jump_enum_with_size(3, 8),
    JumpTestBit = jump_enum_with_size(4, 8),
    JumpNoConditionFixedSize = jump_enum_with_size(5, 4),
    JumpConditionFixedSize = jump_enum_with_size(6, 8),
    JumpCompareAndBranchFixedSize = jump_enum_with_size(7, 8),
    JumpTestBitFixedSize = jump_enum_with_size(8, 8),
}

impl JumpType {
    pub const fn from_u8(v: u8) -> JumpType {
        match v & 15 {
            0 => JumpType::JumpFixed,
            1 => JumpType::JumpNoCondition,
            2 => JumpType::JumpCondition,
            3 => JumpType::JumpCompareAndBranch,
            4 => JumpType::JumpTestBit,
            5 => JumpType::JumpNoConditionFixedSize,
            6 => JumpType::JumpConditionFixedSize,
            7 => JumpType::JumpCompareAndBranchFixedSize,
            _ => JumpType::JumpTestBitFixedSize,
        }
    }

    pub const fn size(self) -> u8 {
        jump_enum_size(self as u8)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum JumpLinkType {
    LinkInvalid = jump_enum_with_size(0, 0),
    LinkJumpNoCondition = jump_enum_with_size(1, 4),
    LinkJumpConditionDirect = jump_enum_with_size(2, 4),
    LinkJumpCondition = jump_enum_with_size(3, 8),
    LinkJumpCompareAndBranch = jump_enum_with_size(4, 8),
    LinkJumpCompareAndBranchDirect = jump_enum_with_size(5, 4),
    LinkJumpTestBit = jump_enum_with_size(6, 8),
    LinkJumpTestBitDirect = jump_enum_with_size(7, 4),
}

impl JumpLinkType {
    pub const fn size(self) -> u8 {
        jump_enum_size(self as u8)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum BranchType {
    JMP,
    CALL,
    RET,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum BranchEncoding {
    Direct,
    DirectThenNop,
    InvertedThenJump,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ThunkOrNot {
    NotThunk = 0,
    Thunk = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BranchTargetType {
    DirectBranch,
    IndirectBranch,
}

pub const DIRECT_BRANCH: bool = false;
pub const INDIRECT_BRANCH: bool = true;

pub const JIT_MEMCPY_REPATCH: bool = true;
pub const MEMCPY_REPATCH: bool = false;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkRecord {
    pub from: i64,
    pub to: i64,
    pub compare_register: RegisterID,
    pub jump_type: JumpType,
    pub link_type: JumpLinkType,
    pub condition: Condition,
    pub bit_number: u32,
    pub is_64bit: bool,
    pub is_thunk: ThunkOrNot,
    pub branch_type: BranchType,
}

impl LinkRecord {
    fn base(from: isize, to: isize, is_thunk: ThunkOrNot) -> Self {
        LinkRecord {
            from: from as i64,
            to: to as i64,
            compare_register: RegisterID::Zr,
            jump_type: JumpType::JumpNoCondition,
            link_type: JumpLinkType::LinkInvalid,
            condition: Condition::Invalid,
            bit_number: 0,
            is_64bit: false,
            is_thunk,
            branch_type: BranchType::JMP,
        }
    }

    pub fn new_call(from: isize, to: isize, is_thunk: ThunkOrNot) -> Self {
        let mut r = Self::base(from, to, is_thunk);
        r.branch_type = BranchType::CALL;
        r
    }

    pub fn new(from: isize, to: isize, jump_type: JumpType, condition: Condition, is_thunk: ThunkOrNot) -> Self {
        let mut r = Self::base(from, to, is_thunk);
        r.jump_type = jump_type;
        r.condition = condition;
        r
    }

    pub fn new_compare(
        from: isize,
        to: isize,
        jump_type: JumpType,
        condition: Condition,
        is_64bit: bool,
        compare_register: RegisterID,
        is_thunk: ThunkOrNot,
    ) -> Self {
        let mut r = Self::new(from, to, jump_type, condition, is_thunk);
        r.is_64bit = is_64bit;
        r.compare_register = compare_register;
        r
    }

    pub fn new_test_bit(
        from: isize,
        to: isize,
        jump_type: JumpType,
        condition: Condition,
        bit_number: u32,
        compare_register: RegisterID,
        is_thunk: ThunkOrNot,
    ) -> Self {
        let mut r = Self::new(from, to, jump_type, condition, is_thunk);
        r.bit_number = bit_number;
        r.compare_register = compare_register;
        r
    }

    pub fn from(&self) -> isize {
        self.from as isize
    }

    pub fn set_from(&mut self, from: isize) {
        self.from = from as i64;
    }

    pub fn to(&self) -> isize {
        self.to as isize
    }

    pub fn jump_type(&self) -> JumpType {
        self.jump_type
    }

    pub fn link_type(&self) -> JumpLinkType {
        self.link_type
    }

    pub fn branch_type(&self) -> BranchType {
        self.branch_type
    }

    pub fn set_link_type(&mut self, link_type: JumpLinkType) {
        debug_assert!(self.link_type == JumpLinkType::LinkInvalid);
        self.link_type = link_type;
    }

    pub fn condition(&self) -> Condition {
        self.condition
    }

    pub fn is_64bit(&self) -> bool {
        self.is_64bit
    }

    pub fn is_thunk(&self) -> bool {
        self.is_thunk == ThunkOrNot::Thunk
    }

    pub fn bit_number(&self) -> u32 {
        self.bit_number
    }

    pub fn compare_register(&self) -> RegisterID {
        self.compare_register
    }
}

pub type Datasize = i32;
pub const DATASIZE_32: Datasize = 0;
pub const DATASIZE_64: Datasize = 1;
pub const DATASIZE_128: Datasize = 2;
pub const DATASIZE_16: Datasize = 3;

pub type MemOpSize = i32;
pub const MEM_OP_SIZE_8_OR_128: MemOpSize = 0;
pub const MEM_OP_SIZE_16: MemOpSize = 1;
pub const MEM_OP_SIZE_32: MemOpSize = 2;
pub const MEM_OP_SIZE_64: MemOpSize = 3;

pub type AddOp = i32;
pub const ADD_OP_ADD: AddOp = 0;
pub const ADD_OP_SUB: AddOp = 1;

pub type BitfieldOp = i32;
pub const BITFIELD_OP_SBFM: BitfieldOp = 0;
pub const BITFIELD_OP_BFM: BitfieldOp = 1;
pub const BITFIELD_OP_UBFM: BitfieldOp = 2;

pub type DataOp1Source = i32;
pub const DATA_OP_RBIT: DataOp1Source = 0;
pub const DATA_OP_REV16: DataOp1Source = 1;
pub const DATA_OP_REV32: DataOp1Source = 2;
pub const DATA_OP_REV64: DataOp1Source = 3;
pub const DATA_OP_CLZ: DataOp1Source = 4;
pub const DATA_OP_CLS: DataOp1Source = 5;

pub type DataOp2Source = i32;
pub const DATA_OP_UDIV: DataOp2Source = 2;
pub const DATA_OP_SDIV: DataOp2Source = 3;
pub const DATA_OP_LSLV: DataOp2Source = 8;
pub const DATA_OP_LSRV: DataOp2Source = 9;
pub const DATA_OP_ASRV: DataOp2Source = 10;
pub const DATA_OP_RORV: DataOp2Source = 11;

pub type DataOp3Source = i32;
pub const DATA_OP_MADD: DataOp3Source = 0;
pub const DATA_OP_MSUB: DataOp3Source = 1;
pub const DATA_OP_SMADDL: DataOp3Source = 2;
pub const DATA_OP_SMSUBL: DataOp3Source = 3;
pub const DATA_OP_SMULH: DataOp3Source = 4;
pub const DATA_OP_UMADDL: DataOp3Source = 10;
pub const DATA_OP_UMSUBL: DataOp3Source = 11;
pub const DATA_OP_UMULH: DataOp3Source = 12;

pub type ExcepnOp = i32;
pub const EXCEPN_OP_EXCEPTION: ExcepnOp = 0;
pub const EXCEPN_OP_BREAKPOINT: ExcepnOp = 1;
pub const EXCEPN_OP_HALT: ExcepnOp = 2;
pub const EXCEPN_OP_DCPS: ExcepnOp = 5;

pub type FPCmpOp = i32;
pub const FP_CMP_OP_FCMP: FPCmpOp = 0x00;
pub const FP_CMP_OP_FCMP0: FPCmpOp = 0x08;
pub const FP_CMP_OP_FCMPE: FPCmpOp = 0x10;
pub const FP_CMP_OP_FCMPE0: FPCmpOp = 0x18;

pub type FPCondCmpOp = i32;
pub const FP_COND_CMP_OP_FCMP: FPCondCmpOp = 0;
pub const FP_COND_CMP_OP_FCMPE: FPCondCmpOp = 1;

pub type FPDataOp1Source = i32;
pub const FP_DATA_OP_FMOV: FPDataOp1Source = 0;
pub const FP_DATA_OP_FABS: FPDataOp1Source = 1;
pub const FP_DATA_OP_FNEG: FPDataOp1Source = 2;
pub const FP_DATA_OP_FSQRT: FPDataOp1Source = 3;
pub const FP_DATA_OP_FCVT_TO_SINGLE: FPDataOp1Source = 4;
pub const FP_DATA_OP_FCVT_TO_DOUBLE: FPDataOp1Source = 5;
pub const FP_DATA_OP_FCVT_TO_HALF: FPDataOp1Source = 7;
pub const FP_DATA_OP_FRINTN: FPDataOp1Source = 8;
pub const FP_DATA_OP_FRINTP: FPDataOp1Source = 9;
pub const FP_DATA_OP_FRINTM: FPDataOp1Source = 10;
pub const FP_DATA_OP_FRINTZ: FPDataOp1Source = 11;
pub const FP_DATA_OP_FRINTA: FPDataOp1Source = 12;
pub const FP_DATA_OP_FRINTX: FPDataOp1Source = 14;
pub const FP_DATA_OP_FRINTI: FPDataOp1Source = 15;

pub type FPDataOp2Source = i32;
pub const FP_DATA_OP_FMUL: FPDataOp2Source = 0;
pub const FP_DATA_OP_FDIV: FPDataOp2Source = 1;
pub const FP_DATA_OP_FADD: FPDataOp2Source = 2;
pub const FP_DATA_OP_FSUB: FPDataOp2Source = 3;
pub const FP_DATA_OP_FMAX: FPDataOp2Source = 4;
pub const FP_DATA_OP_FMIN: FPDataOp2Source = 5;
pub const FP_DATA_OP_FMAXNM: FPDataOp2Source = 6;
pub const FP_DATA_OP_FMINNM: FPDataOp2Source = 7;
pub const FP_DATA_OP_FNMUL: FPDataOp2Source = 8;

pub type FPDataOp4Source = i32;
pub const FP_DATA_OP_FRINT32Z: FPDataOp4Source = 0b00;
pub const FP_DATA_OP_FRINT32X: FPDataOp4Source = 0b01;
pub const FP_DATA_OP_FRINT64Z: FPDataOp4Source = 0b10;
pub const FP_DATA_OP_FRINT64X: FPDataOp4Source = 0b11;

pub const SIMD_LOGICAL_OP: i32 = 0x03;

pub type SIMD3SameLogical = i32;
pub const SIMD_LOGICAL_OP_AND: SIMD3SameLogical = 0x00;
pub const SIMD_LOGICAL_OP_BIC: SIMD3SameLogical = 0x01;
pub const SIMD_LOGICAL_OP_ORR: SIMD3SameLogical = 0x02;
pub const SIMD_LOGICAL_OP_ORN: SIMD3SameLogical = 0x03;
pub const SIMD_LOGICAL_OP_EOR: SIMD3SameLogical = 0x80;
pub const SIMD_LOGICAL_OP_BSL: SIMD3SameLogical = 0x81;
pub const SIMD_LOGICAL_OP_BIT: SIMD3SameLogical = 0x82;
pub const SIMD_LOGICAL_OP_BIF: SIMD3SameLogical = 0x83;

pub type FPIntConvOp = i32;
pub const FP_INT_CONV_OP_FCVTNS: FPIntConvOp = 0x00;
pub const FP_INT_CONV_OP_FCVTNU: FPIntConvOp = 0x01;
pub const FP_INT_CONV_OP_SCVTF: FPIntConvOp = 0x02;
pub const FP_INT_CONV_OP_UCVTF: FPIntConvOp = 0x03;
pub const FP_INT_CONV_OP_FCVTAS: FPIntConvOp = 0x04;
pub const FP_INT_CONV_OP_FCVTAU: FPIntConvOp = 0x05;
pub const FP_INT_CONV_OP_FMOV_QTOX: FPIntConvOp = 0x06;
pub const FP_INT_CONV_OP_FMOV_XTOQ: FPIntConvOp = 0x07;
pub const FP_INT_CONV_OP_FCVTPS: FPIntConvOp = 0x08;
pub const FP_INT_CONV_OP_FCVTPU: FPIntConvOp = 0x09;
pub const FP_INT_CONV_OP_FMOV_QTOX_TOP: FPIntConvOp = 0x0e;
pub const FP_INT_CONV_OP_FMOV_XTOQ_TOP: FPIntConvOp = 0x0f;
pub const FP_INT_CONV_OP_FCVTMS: FPIntConvOp = 0x10;
pub const FP_INT_CONV_OP_FCVTMU: FPIntConvOp = 0x11;
pub const FP_INT_CONV_OP_FCVTZS: FPIntConvOp = 0x18;
pub const FP_INT_CONV_OP_FCVTZU: FPIntConvOp = 0x19;

pub type LogicalOp = i32;
pub const LOGICAL_OP_AND: LogicalOp = 0;
pub const LOGICAL_OP_ORR: LogicalOp = 1;
pub const LOGICAL_OP_EOR: LogicalOp = 2;
pub const LOGICAL_OP_ANDS: LogicalOp = 3;

pub type MemOp = i32;
pub const MEM_OP_STORE: MemOp = 0;
pub const MEM_OP_LOAD: MemOp = 1;
pub const MEM_OP_STORE_V128: MemOp = 2;
pub const MEM_OP_LOAD_V128: MemOp = 3;
pub const MEM_OP_PREFETCH: MemOp = 2;
pub const MEM_OP_LOAD_SIGNED64: MemOp = 2;
pub const MEM_OP_LOAD_SIGNED32: MemOp = 3;

pub type MemPairOpSize = i32;
pub const MEM_PAIR_OP_32: MemPairOpSize = 0;
pub const MEM_PAIR_OP_LOAD_SIGNED_32: MemPairOpSize = 1;
pub const MEM_PAIR_OP_64: MemPairOpSize = 2;
pub const MEM_PAIR_OP_V32: MemPairOpSize = MEM_PAIR_OP_32;
pub const MEM_PAIR_OP_V64: MemPairOpSize = 1;
pub const MEM_PAIR_OP_V128: MemPairOpSize = 2;

pub type MoveWideOp = i32;
pub const MOVE_WIDE_OP_N: MoveWideOp = 0;
pub const MOVE_WIDE_OP_Z: MoveWideOp = 2;
pub const MOVE_WIDE_OP_K: MoveWideOp = 3;

pub type LdrLiteralOp = i32;
pub const LDR_LITERAL_OP_32BIT: LdrLiteralOp = 0;
pub const LDR_LITERAL_OP_64BIT: LdrLiteralOp = 1;
pub const LDR_LITERAL_OP_LDRSW: LdrLiteralOp = 2;
pub const LDR_LITERAL_OP_128BIT: LdrLiteralOp = 2;

pub type ExoticLoadFence = i32;
pub const EXOTIC_LOAD_FENCE_NONE: ExoticLoadFence = 0;
pub const EXOTIC_LOAD_FENCE_ACQUIRE: ExoticLoadFence = 1;

pub type ExoticLoadAtomic = i32;
pub const EXOTIC_LOAD_ATOMIC_LINK: ExoticLoadAtomic = 0;
pub const EXOTIC_LOAD_ATOMIC_NONE: ExoticLoadAtomic = 1;

pub type ExoticStoreFence = i32;
pub const EXOTIC_STORE_FENCE_NONE: ExoticStoreFence = 0;
pub const EXOTIC_STORE_FENCE_RELEASE: ExoticStoreFence = 1;

pub const fn datasize_of(datasize: i32) -> Datasize {
    if datasize == 64 {
        DATASIZE_64
    } else if datasize == 128 {
        DATASIZE_128
    } else if datasize == 16 {
        DATASIZE_16
    } else {
        DATASIZE_32
    }
}

pub const fn memopsize_of(datasize: i32) -> MemOpSize {
    if datasize == 8 || datasize == 128 {
        MEM_OP_SIZE_8_OR_128
    } else if datasize == 16 {
        MEM_OP_SIZE_16
    } else if datasize == 32 {
        MEM_OP_SIZE_32
    } else {
        MEM_OP_SIZE_64
    }
}

pub const fn mempairopsize_int(datasize: i32) -> MemPairOpSize {
    if datasize == 64 {
        MEM_PAIR_OP_64
    } else {
        MEM_PAIR_OP_32
    }
}

pub const fn mempairopsize_fp(datasize: i32) -> MemPairOpSize {
    if datasize == 128 {
        MEM_PAIR_OP_V128
    } else if datasize == 64 {
        MEM_PAIR_OP_V64
    } else {
        MEM_PAIR_OP_32
    }
}

const fn u(x: u32) -> i32 {
    x as i32
}

const fn f(r: FPRegisterID) -> i32 {
    r as i32
}

pub struct ARM64Assembler {
    pub jumps_to_link: Vec<LinkRecord>,
    pub branch_islands: Option<Box<ARM64BranchIslands>>,
    pub index_of_last_watchpoint: i32,
    pub index_of_tail_of_last_watchpoint: i32,
    pub buffer: AssemblerBuffer,
    pub signs_link_register: bool,
}

impl Default for ARM64Assembler {
    fn default() -> Self {
        Self::new()
    }
}

impl ARM64Assembler {
    pub const INSTRUCTION_SIZE: usize = 4;
    pub const MAX_POINTER_BITS: isize = 48;
    pub const NUMBER_OF_ADDRESS_ENCODING_INSTRUCTIONS: isize = Self::MAX_POINTER_BITS / 16;

    pub fn new() -> Self {
        ARM64Assembler {
            jumps_to_link: Vec::with_capacity(64),
            branch_islands: None,
            index_of_last_watchpoint: i32::MIN,
            index_of_tail_of_last_watchpoint: i32::MIN,
            buffer: AssemblerBuffer::new(),
            signs_link_register: false,
        }
    }

    pub fn sign_link_register_from_here_on(&mut self) {
        self.signs_link_register = true;
    }

    pub fn signs_link_register(&self) -> bool {
        self.signs_link_register
    }

    pub const fn first_register() -> RegisterID {
        RegisterID::X0
    }

    pub const fn last_register() -> RegisterID {
        RegisterID::Sp
    }

    pub const fn number_of_registers() -> u32 {
        32
    }

    pub const fn first_sp_register() -> SPRegisterID {
        SPRegisterID::Pc
    }

    pub const fn last_sp_register() -> SPRegisterID {
        SPRegisterID::Fpsr
    }

    pub const fn number_of_sp_registers() -> u32 {
        3
    }

    pub const fn first_fp_register() -> FPRegisterID {
        FPRegisterID::Q0
    }

    pub const fn last_fp_register() -> FPRegisterID {
        FPRegisterID::Q31
    }

    pub const fn number_of_fp_registers() -> u32 {
        32
    }

    pub fn gpr_name(id: RegisterID) -> &'static str {
        id.name()
    }

    pub fn spr_name(id: SPRegisterID) -> &'static str {
        match id {
            SPRegisterID::Pc => "pc",
            SPRegisterID::Nzcv => "nzcv",
            SPRegisterID::Fpsr => "fpsr",
        }
    }

    pub fn fpr_name(id: FPRegisterID) -> &'static str {
        id.name()
    }

    pub fn buffer(&self) -> &AssemblerBuffer {
        &self.buffer
    }

    pub fn buffer_mut(&mut self) -> &mut AssemblerBuffer {
        &mut self.buffer
    }

    pub fn invert(cond: Condition) -> Condition {
        debug_assert!(cond < Condition::AL);
        Condition::from_u8(cond as u8 ^ 1)
    }

    pub fn can_encode_fp_imm<const DATASIZE: i32>(u64_: u64) -> bool {
        if DATASIZE == 64 {
            let masked = u64_ & 0b0_11111111100_0000111111111111111111111111111111111111111111111111u64;
            if masked == 0b0_01111111100_0000000000000000000000000000000000000000000000000000u64 {
                return true;
            }
            if masked == 0b0_10000000000_0000000000000000000000000000000000000000000000000000u64 {
                return true;
            }
            false
        } else if DATASIZE == 32 {
            let masked = (u64_ as u32) & 0b0_11111100_00001111111111111111111u32;
            if masked == 0b0_01111100_00000000000000000000000u32 {
                return true;
            }
            if masked == 0b0_10000000_00000000000000000000000u32 {
                return true;
            }
            false
        } else {
            let masked = (u64_ as u16) & 0b0_11100_0000111111u16;
            if masked == 0b0_01100_0000000000u16 {
                return true;
            }
            if masked == 0b0_10000_0000000000u16 {
                return true;
            }
            false
        }
    }

    pub fn can_encode_p_imm_offset<const DATASIZE: i32>(offset: i32) -> bool {
        is_valid_scaled_uimm12(DATASIZE, offset)
    }

    pub fn can_encode_s_imm_offset(offset: i32) -> bool {
        is_valid_signed_imm9(offset)
    }

    pub fn encode_fp_imm<const DATASIZE: i32>(u64_: u64) -> i32 {
        debug_assert!(Self::can_encode_fp_imm::<DATASIZE>(u64_));
        if DATASIZE == 64 {
            ((u64_ >> 56) as i32 & 0x80) | ((u64_ >> 48) as i32 & 0x7f)
        } else if DATASIZE == 32 {
            ((u64_ >> 24) as i32 & 0x80) | ((u64_ >> 19) as i32 & 0x7f)
        } else {
            ((u64_ >> 8) as i32 & 0x80) | ((u64_ >> 6) as i32 & 0x7f)
        }
    }

    pub fn encode_shift_amount<const DATASIZE: i32>(amount: i32) -> i32 {
        debug_assert!(amount == 0 || DATASIZE == (8 << amount));
        amount
    }

    pub fn encode_positive_immediate<const DATASIZE: i32>(pimm: u32) -> i32 {
        debug_assert!(pimm & ((DATASIZE as u32 / 8) - 1) == 0);
        (pimm / (DATASIZE as u32 / 8)) as i32
    }

    pub fn mem_pair_offset_shift(v: bool, size: MemPairOpSize) -> u32 {
        if v {
            return size as u32 + 2;
        }
        ((size as u32) >> 1) + 2
    }

    pub fn is_valid_ldp_imm<const DATASIZE: i32>(immediate: i32) -> bool {
        let shift = Self::mem_pair_offset_shift(false, mempairopsize_int(DATASIZE));
        is_valid_signed_imm7(immediate, shift as i32)
    }

    pub fn is_valid_ldp_fp_imm<const DATASIZE: i32>(immediate: i32) -> bool {
        let shift = Self::mem_pair_offset_shift(true, mempairopsize_fp(DATASIZE));
        is_valid_signed_imm7(immediate, shift as i32)
    }

    pub const fn simd_q_bit(lane: SIMDLane) -> bool {
        element_byte_size(lane) == 8
    }

    pub fn encode_lane_and_index(lane: SIMDLane, lane_index: u32) -> i32 {
        match element_byte_size(lane) {
            1 => {
                debug_assert!(lane_index < 16);
                (0b00001 | (lane_index << 1)) as i32
            }
            2 => {
                debug_assert!(lane_index < 8);
                (0b00010 | (lane_index << 2)) as i32
            }
            4 => {
                debug_assert!(lane_index < 4);
                (0b00100 | (lane_index << 3)) as i32
            }
            8 => {
                debug_assert!(lane_index < 2);
                (0b01000 | (lane_index << 4)) as i32
            }
            _ => panic!("encode_lane_and_index"),
        }
    }

    pub fn size_for_integral_simd_op(lane: SIMDLane) -> i32 {
        match element_byte_size(lane) {
            1 => 0,
            2 => 1,
            4 => 2,
            8 => 3,
            _ => panic!("size_for_integral_simd_op"),
        }
    }

    pub fn size_for_floating_point_simd_op(lane: SIMDLane) -> bool {
        assert!(element_byte_size(lane) == 4 || element_byte_size(lane) == 8);
        element_byte_size(lane) != 4
    }

    #[inline(always)]
    pub fn insn(&mut self, instruction: i32) {
        self.buffer.put_int(instruction);
    }

    pub fn x_or_sp(reg: RegisterID) -> i32 {
        debug_assert!(!is_zr(reg));
        (reg as i32) & 31
    }

    pub fn x_or_zr(reg: RegisterID) -> i32 {
        debug_assert!(!is_sp(reg));
        (reg as i32) & 31
    }

    pub fn x_or_zr_as_fpr(reg: RegisterID) -> FPRegisterID {
        FPRegisterID::from_index(Self::x_or_zr(reg) as u8)
    }

    pub fn x_or_zr_or_sp(use_zr: bool, reg: RegisterID) -> i32 {
        if use_zr {
            Self::x_or_zr(reg)
        } else {
            Self::x_or_sp(reg)
        }
    }

    pub fn disassemble_x_or_sp(reg: i32) -> RegisterID {
        if reg == 31 {
            RegisterID::Sp
        } else {
            RegisterID::from_index(reg as u8)
        }
    }

    pub fn disassemble_x_or_zr(reg: i32) -> RegisterID {
        if reg == 31 {
            RegisterID::Zr
        } else {
            RegisterID::from_index(reg as u8)
        }
    }

    pub fn disassemble_x_or_zr_or_sp(use_zr: bool, reg: i32) -> RegisterID {
        if reg == 31 {
            if use_zr {
                RegisterID::Zr
            } else {
                RegisterID::Sp
            }
        } else {
            RegisterID::from_index(reg as u8)
        }
    }

    pub fn is_pc_relative(instruction: i32) -> bool {
        (instruction & 0x1f000000) == 0x10000000
    }

    pub fn is_add_subtract_immediate(instruction: i32) -> bool {
        (instruction & 0x1f000000) == 0x11000000
    }

    pub fn is_load_register_literal(instruction: i32) -> bool {
        (instruction & 0x3b000000) == 0x18000000
    }

    pub fn is_unconditional_branch_immediate(instruction: i32) -> bool {
        (instruction & 0x7c000000) == 0x14000000
    }

    pub fn is_conditional_branch_immediate(instruction: i32) -> bool {
        (instruction & u(0xff000010)) == 0x54000000
    }

    pub fn is_compare_and_branch_immediate(instruction: i32) -> bool {
        (instruction & 0x7e000000) == 0x34000000
    }

    pub fn is_test_and_branch_immediate(instruction: i32) -> bool {
        (instruction & 0x7e000000) == 0x36000000
    }

    pub fn is_move_wide_immediate(instruction: i32) -> bool {
        (instruction & 0x1f800000) == 0x12800000
    }

    pub fn destination_register(instruction: i32) -> RegisterID {
        Self::disassemble_x_or_zr(instruction & 0x1f)
    }

    pub fn read_instructions<const N: usize>(bytes: &[u8]) -> [i32; N] {
        assert!(bytes.len() == N * Self::INSTRUCTION_SIZE);
        let mut out = [0i32; N];
        for (i, o) in out.iter_mut().enumerate() {
            *o = i32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        }
        out
    }

    pub fn write_instructions<const N: usize>(bytes: &mut [u8], instructions: &[i32; N]) {
        assert!(bytes.len() == N * Self::INSTRUCTION_SIZE);
        for (i, ins) in instructions.iter().enumerate() {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&ins.to_le_bytes());
        }
    }

    pub fn far_address_register(two_words: &[u8]) -> RegisterID {
        let [first, second] = Self::read_instructions::<2>(two_words);
        assert!(Self::is_pc_relative(first));
        assert!(Self::is_add_subtract_immediate(second));
        let rd = Self::destination_register(first);
        assert!(!is_zr(rd));
        assert!(Self::destination_register(second) == rd);
        rd
    }

    pub unsafe fn read_insn(address: *const u8) -> i32 {
        std::ptr::read_unaligned(address as *const i32)
    }

    pub unsafe fn disassemble_add_subtract_immediate(
        address: *const u8,
        sf: &mut Datasize,
        op: &mut AddOp,
        s: &mut bool,
        shift: &mut i32,
        imm12: &mut i32,
        rn: &mut RegisterID,
        rd: &mut RegisterID,
    ) -> bool {
        let insn = Self::read_insn(address);
        *sf = (insn >> 31) & 1;
        *op = (insn >> 30) & 1;
        *s = (insn >> 29) & 1 != 0;
        *shift = (insn >> 22) & 1;
        *imm12 = (insn >> 10) & 0xfff;
        *rn = Self::disassemble_x_or_sp((insn >> 5) & 0x1f);
        *rd = Self::disassemble_x_or_zr_or_sp(*s, insn & 0x1f);
        (insn & 0x1f800000) == 0x11000000
    }

    pub unsafe fn disassemble_load_store_register_unsigned_immediate(
        address: *const u8,
        size: &mut MemOpSize,
        v: &mut bool,
        opc: &mut MemOp,
        imm12: &mut i32,
        rn: &mut RegisterID,
        rt: &mut RegisterID,
    ) -> bool {
        let insn = Self::read_insn(address);
        *size = (insn >> 30) & 3;
        *v = (insn >> 26) & 1 != 0;
        *opc = (insn >> 22) & 3;
        *imm12 = (insn >> 10) & 0xfff;
        *rn = Self::disassemble_x_or_sp((insn >> 5) & 0x1f);
        *rt = if *v { RegisterID::from_index((insn & 0x1f) as u8) } else { Self::disassemble_x_or_zr(insn & 0x1f) };
        if (insn & 0x3b000000) != 0x39000000 {
            return false;
        }
        if *v {
            return !(*size != 0 && (*opc & 2) != 0);
        }
        !((*size == MEM_OP_SIZE_64 && *opc == MEM_OP_PREFETCH) || ((*size & 2) != 0 && *opc == MEM_OP_LOAD_SIGNED32))
    }

    pub unsafe fn disassemble_move_wide_imediate(
        address: *const u8,
        sf: &mut Datasize,
        opc: &mut MoveWideOp,
        hw: &mut i32,
        imm16: &mut u16,
        rd: &mut RegisterID,
    ) -> bool {
        let insn = Self::read_insn(address);
        *sf = (insn >> 31) & 1;
        *opc = (insn >> 29) & 3;
        *hw = (insn >> 21) & 3;
        *imm16 = (insn >> 5) as u16;
        *rd = Self::disassemble_x_or_zr(insn & 0x1f);
        (insn & 0x1f800000) == 0x12800000 && *opc != 1 && (*sf != 0 || *hw < 2)
    }

    pub unsafe fn disassemble_nop(address: *const u8) -> bool {
        Self::read_insn(address) as u32 == 0xd503201f
    }

    pub unsafe fn disassemble_compare_and_branch_immediate(
        address: *const u8,
        sf: &mut Datasize,
        op: &mut bool,
        imm19: &mut i32,
        rt: &mut RegisterID,
    ) -> bool {
        let insn = Self::read_insn(address);
        *sf = (insn >> 31) & 1;
        *op = (insn >> 24) & 0x1 != 0;
        *imm19 = (insn << 8) >> 13;
        *rt = Self::disassemble_x_or_zr(insn & 0x1f);
        (insn & 0x7e000000) == 0x34000000
    }

    pub unsafe fn disassemble_conditional_branch_immediate(
        address: *const u8,
        op01: &mut u32,
        imm19: &mut i32,
        condition: &mut Condition,
    ) -> bool {
        let insn = Self::read_insn(address);
        *op01 = (((insn >> 23) & 0x2) | ((insn >> 4) & 0x1)) as u32;
        *imm19 = (insn << 8) >> 13;
        *condition = Condition::from_u8((insn & 0xf) as u8);
        (insn & u(0xff000010)) == 0x54000000
    }

    pub unsafe fn disassemble_test_and_branch_immediate(
        address: *const u8,
        op: &mut bool,
        bit_number: &mut u32,
        imm14: &mut i32,
        rt: &mut RegisterID,
    ) -> bool {
        let insn = Self::read_insn(address);
        *op = (insn >> 24) & 0x1 != 0;
        *imm14 = (insn << 13) >> 18;
        *bit_number = (((insn >> 26) & 0x20) | ((insn >> 19) & 0x1f)) as u32;
        *rt = Self::disassemble_x_or_zr(insn & 0x1f);
        (insn & 0x7e000000) == 0x36000000
    }

    pub unsafe fn disassemble_unconditional_branch_immediate(address: *const u8, op: &mut bool, imm26: &mut i32) -> bool {
        let insn = Self::read_insn(address);
        *op = (insn >> 31) & 1 != 0;
        *imm26 = (insn << 6) >> 6;
        (insn & 0x7c000000) == 0x14000000
    }

    #[inline(always)]
    pub fn add_subtract_extended_register(
        sf: Datasize,
        op: AddOp,
        s: bool,
        rm: RegisterID,
        option: ExtendType,
        imm3: i32,
        rn: RegisterID,
        rd: RegisterID,
    ) -> i32 {
        debug_assert!((0..=4).contains(&imm3));
        let opt = 0;
        0x0b200000
            | sf << 31
            | op << 30
            | (s as i32) << 29
            | opt << 22
            | Self::x_or_zr(rm) << 16
            | (option as i32) << 13
            | (imm3 & 0x7) << 10
            | Self::x_or_sp(rn) << 5
            | Self::x_or_zr_or_sp(s, rd)
    }

    #[inline(always)]
    pub fn add_subtract_immediate(sf: Datasize, op: AddOp, s: bool, shift: i32, imm12: i32, rn: RegisterID, rd: RegisterID) -> i32 {
        debug_assert!(shift < 2);
        debug_assert!(is_uint12(imm12 as i64));
        0x11000000
            | sf << 31
            | op << 30
            | (s as i32) << 29
            | shift << 22
            | (imm12 & 0xfff) << 10
            | Self::x_or_sp(rn) << 5
            | Self::x_or_zr_or_sp(s, rd)
    }

    #[inline(always)]
    pub fn add_subtract_shifted_register(
        sf: Datasize,
        op: AddOp,
        s: bool,
        shift: ShiftType,
        rm: RegisterID,
        imm6: i32,
        rn: RegisterID,
        rd: RegisterID,
    ) -> i32 {
        debug_assert!((shift as i32) < 3);
        debug_assert!(imm6 & (if sf != 0 { !63 } else { !31 }) == 0);
        0x0b000000
            | sf << 31
            | op << 30
            | (s as i32) << 29
            | (shift as i32) << 22
            | Self::x_or_zr(rm) << 16
            | (imm6 & 0x3f) << 10
            | Self::x_or_zr(rn) << 5
            | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn add_subtract_with_carry(sf: Datasize, op: AddOp, s: bool, rm: RegisterID, rn: RegisterID, rd: RegisterID) -> i32 {
        let opcode2 = 0;
        0x1a000000
            | sf << 31
            | op << 30
            | (s as i32) << 29
            | Self::x_or_zr(rm) << 16
            | opcode2 << 10
            | Self::x_or_zr(rn) << 5
            | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn bitfield(sf: Datasize, opc: BitfieldOp, immr: i32, imms: i32, rn: RegisterID, rd: RegisterID) -> i32 {
        debug_assert!(0 <= immr && immr < (if sf != 0 { 64 } else { 32 }));
        debug_assert!(0 <= imms && imms < (if sf != 0 { 64 } else { 32 }));
        let n = sf;
        0x13000000
            | sf << 31
            | opc << 29
            | n << 22
            | (immr & 0x3f) << 16
            | (imms & 0x3f) << 10
            | Self::x_or_zr(rn) << 5
            | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn compare_and_branch_immediate(sf: Datasize, op: bool, imm19: i32, rt: RegisterID) -> i32 {
        debug_assert!(imm19 == (imm19 << 13) >> 13);
        0x34000000 | sf << 31 | (op as i32) << 24 | (imm19 & 0x7ffff) << 5 | Self::x_or_zr(rt)
    }

    #[inline(always)]
    pub fn conditional_branch_immediate(imm19: i32, cond: Condition) -> i32 {
        debug_assert!(imm19 == (imm19 << 13) >> 13);
        let o1 = 0;
        let o0 = 0;
        0x54000000 | o1 << 24 | (imm19 & 0x7ffff) << 5 | o0 << 4 | cond as i32
    }

    #[inline(always)]
    pub fn conditional_compare_immediate(sf: Datasize, op: AddOp, imm5: i32, cond: Condition, rn: RegisterID, nzcv: i32) -> i32 {
        debug_assert!(imm5 & !0x1f == 0);
        debug_assert!(nzcv < 16);
        debug_assert!(cond < Condition::AL);
        let s = 1;
        let o2 = 0;
        let o3 = 0;
        0x1a400800
            | sf << 31
            | op << 30
            | s << 29
            | (imm5 & 0x1f) << 16
            | (cond as i32) << 12
            | o2 << 10
            | Self::x_or_zr(rn) << 5
            | o3 << 4
            | (nzcv & 0xf)
    }

    #[inline(always)]
    pub fn conditional_compare_register(sf: Datasize, op: AddOp, rm: RegisterID, cond: Condition, rn: RegisterID, nzcv: i32) -> i32 {
        debug_assert!(nzcv < 16);
        debug_assert!(cond < Condition::AL);
        let s = 1;
        let o2 = 0;
        let o3 = 0;
        0x1a400000
            | sf << 31
            | op << 30
            | s << 29
            | Self::x_or_zr(rm) << 16
            | (cond as i32) << 12
            | o2 << 10
            | Self::x_or_zr(rn) << 5
            | o3 << 4
            | (nzcv & 0xf)
    }

    #[inline(always)]
    pub fn conditional_select(sf: Datasize, op: bool, rm: RegisterID, cond: Condition, op2: bool, rn: RegisterID, rd: RegisterID) -> i32 {
        let s = 0;
        debug_assert!(cond < Condition::AL);
        0x1a800000
            | sf << 31
            | (op as i32) << 30
            | s << 29
            | Self::x_or_zr(rm) << 16
            | (cond as i32) << 12
            | (op2 as i32) << 10
            | Self::x_or_zr(rn) << 5
            | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn data_processing_1_source(sf: Datasize, opcode: DataOp1Source, rn: RegisterID, rd: RegisterID) -> i32 {
        let s = 0;
        let opcode2 = 0;
        0x5ac00000 | sf << 31 | s << 29 | opcode2 << 16 | opcode << 10 | Self::x_or_zr(rn) << 5 | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn data_processing_2_source(sf: Datasize, rm: RegisterID, opcode: DataOp2Source, rn: RegisterID, rd: RegisterID) -> i32 {
        let s = 0;
        0x1ac00000 | sf << 31 | s << 29 | Self::x_or_zr(rm) << 16 | opcode << 10 | Self::x_or_zr(rn) << 5 | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn data_processing_3_source(
        sf: Datasize,
        opcode: DataOp3Source,
        rm: RegisterID,
        ra: RegisterID,
        rn: RegisterID,
        rd: RegisterID,
    ) -> i32 {
        let op54 = opcode >> 4;
        let op31 = (opcode >> 1) & 7;
        let op0 = opcode & 1;
        0x1b000000
            | sf << 31
            | op54 << 29
            | op31 << 21
            | Self::x_or_zr(rm) << 16
            | op0 << 15
            | Self::x_or_zr(ra) << 10
            | Self::x_or_zr(rn) << 5
            | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn excepn_generation(opc: ExcepnOp, imm16: u16, ll: i32) -> i32 {
        debug_assert!(if opc == EXCEPN_OP_BREAKPOINT || opc == EXCEPN_OP_HALT { ll == 0 } else { ll != 0 && ll < 4 });
        let op2 = 0;
        u(0xd4000000) | opc << 21 | (imm16 as i32) << 5 | op2 << 2 | ll
    }

    #[inline(always)]
    pub fn excepn_generation_imm_mask() -> i32 {
        (u16::MAX as i32) << 5
    }

    #[inline(always)]
    pub fn extract(sf: Datasize, rm: RegisterID, imms: i32, rn: RegisterID, rd: RegisterID) -> i32 {
        debug_assert!(0 <= imms && imms < (if sf != 0 { 64 } else { 32 }));
        let op21 = 0;
        let n = sf;
        let o0 = 0;
        0x13800000
            | sf << 31
            | op21 << 29
            | n << 22
            | o0 << 21
            | Self::x_or_zr(rm) << 16
            | (imms & 0x3f) << 10
            | Self::x_or_zr(rn) << 5
            | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn floating_point_compare(type_: Datasize, rm: FPRegisterID, rn: FPRegisterID, opcode2: FPCmpOp) -> i32 {
        let m = 0;
        let s = 0;
        let op = 0;
        0x1e202000 | m << 31 | s << 29 | type_ << 22 | f(rm) << 16 | op << 14 | f(rn) << 5 | opcode2
    }

    #[inline(always)]
    pub fn floating_point_conditional_compare(
        type_: Datasize,
        rm: FPRegisterID,
        cond: Condition,
        rn: FPRegisterID,
        op: FPCondCmpOp,
        nzcv: i32,
    ) -> i32 {
        debug_assert!(nzcv & !0xf == 0);
        debug_assert!(cond < Condition::AL);
        let m = 0;
        let s = 0;
        0x1e200400 | m << 31 | s << 29 | type_ << 22 | f(rm) << 16 | (cond as i32) << 12 | f(rn) << 5 | op << 4 | (nzcv & 0xf)
    }

    #[inline(always)]
    pub fn floating_point_conditional_select(type_: Datasize, rm: FPRegisterID, cond: Condition, rn: FPRegisterID, rd: FPRegisterID) -> i32 {
        debug_assert!(cond < Condition::AL);
        let m = 0;
        let s = 0;
        0x1e200c00 | m << 31 | s << 29 | type_ << 22 | f(rm) << 16 | (cond as i32) << 12 | f(rn) << 5 | f(rd)
    }

    #[inline(always)]
    pub fn floating_point_immediate(type_: Datasize, imm8: i32, rd: FPRegisterID) -> i32 {
        let m = 0;
        let s = 0;
        let imm5 = 0;
        0x1e201000 | m << 31 | s << 29 | type_ << 22 | (imm8 & 0xff) << 13 | imm5 << 5 | f(rd)
    }

    #[inline(always)]
    pub fn floating_point_integer_conversions(
        sf: Datasize,
        type_: Datasize,
        rmode_opcode: FPIntConvOp,
        rn: FPRegisterID,
        rd: FPRegisterID,
    ) -> i32 {
        debug_assert!(sf == DATASIZE_32 || sf == DATASIZE_64);
        let s = 0;
        0x1e200000 | ((sf as u32) << 31) as i32 | s << 29 | type_ << 22 | rmode_opcode << 16 | f(rn) << 5 | f(rd)
    }

    #[inline(always)]
    pub fn floating_point_integer_conversions_fr(
        sf: Datasize,
        type_: Datasize,
        rmode_opcode: FPIntConvOp,
        rn: FPRegisterID,
        rd: RegisterID,
    ) -> i32 {
        Self::floating_point_integer_conversions(sf, type_, rmode_opcode, rn, Self::x_or_zr_as_fpr(rd))
    }

    #[inline(always)]
    pub fn floating_point_integer_conversions_rf(
        sf: Datasize,
        type_: Datasize,
        rmode_opcode: FPIntConvOp,
        rn: RegisterID,
        rd: FPRegisterID,
    ) -> i32 {
        Self::floating_point_integer_conversions(sf, type_, rmode_opcode, Self::x_or_zr_as_fpr(rn), rd)
    }

    #[inline(always)]
    pub fn floating_point_data_processing_1_source(type_: Datasize, opcode: FPDataOp1Source, rn: FPRegisterID, rd: FPRegisterID) -> i32 {
        let m = 0;
        let s = 0;
        0x1e204000 | m << 31 | s << 29 | type_ << 22 | opcode << 15 | f(rn) << 5 | f(rd)
    }

    #[inline(always)]
    pub fn floating_point_data_processing_2_source(
        type_: Datasize,
        rm: FPRegisterID,
        opcode: FPDataOp2Source,
        rn: FPRegisterID,
        rd: FPRegisterID,
    ) -> i32 {
        let m = 0;
        let s = 0;
        0x1e200800 | m << 31 | s << 29 | type_ << 22 | f(rm) << 16 | opcode << 12 | f(rn) << 5 | f(rd)
    }

    #[inline(always)]
    pub fn vector_data_processing_logical(
        datasize: i32,
        u_and_size: SIMD3SameLogical,
        vm: FPRegisterID,
        vn: FPRegisterID,
        vd: FPRegisterID,
    ) -> i32 {
        let q = (datasize == 128) as i32;
        0xe200400 | q << 30 | u_and_size << 22 | f(vm) << 16 | SIMD_LOGICAL_OP << 11 | f(vn) << 5 | f(vd)
    }

    #[inline(always)]
    pub fn floating_point_data_processing_3_source(
        type_: Datasize,
        o1: bool,
        rm: FPRegisterID,
        o2: AddOp,
        ra: FPRegisterID,
        rn: FPRegisterID,
        rd: FPRegisterID,
    ) -> i32 {
        let m = 0;
        let s = 0;
        0x1f000000
            | m << 31
            | s << 29
            | type_ << 22
            | (o1 as i32) << 21
            | f(rm) << 16
            | o2 << 15
            | f(ra) << 10
            | f(rn) << 5
            | f(rd)
    }

    #[inline(always)]
    pub fn floating_point_data_processing_4_source(type_: Datasize, opcode: FPDataOp4Source, rn: FPRegisterID, rd: FPRegisterID) -> i32 {
        let m = 0;
        let s = 0;
        0b0_0_0_11110_00_10100_00_10000_00000_00000 | m << 31 | s << 29 | type_ << 22 | opcode << 15 | f(rn) << 5 | f(rd)
    }

    #[inline(always)]
    pub fn load_register_literal(opc: LdrLiteralOp, v: bool, imm19: i32, rt: FPRegisterID) -> i32 {
        debug_assert!(is_int(19, imm19 as i64));
        0x18000000 | opc << 30 | (v as i32) << 26 | (imm19 & 0x7ffff) << 5 | f(rt)
    }

    #[inline(always)]
    pub fn load_register_literal_r(opc: LdrLiteralOp, v: bool, imm19: i32, rt: RegisterID) -> i32 {
        Self::load_register_literal(opc, v, imm19, Self::x_or_zr_as_fpr(rt))
    }

    #[inline(always)]
    pub fn load_store_register_post_index(size: MemOpSize, v: bool, opc: MemOp, imm9: i32, rn: RegisterID, rt: FPRegisterID) -> i32 {
        debug_assert!(!(size != 0 && v && (opc & 2) != 0));
        debug_assert!(!((size & 2) != 0 && !v && opc == 3));
        assert!(is_int9(imm9));
        0x38000400 | size << 30 | (v as i32) << 26 | opc << 22 | (imm9 & 0x1ff) << 12 | Self::x_or_sp(rn) << 5 | f(rt)
    }

    #[inline(always)]
    pub fn load_store_register_post_index_r(size: MemOpSize, v: bool, opc: MemOp, imm9: i32, rn: RegisterID, rt: RegisterID) -> i32 {
        debug_assert!(rn != rt);
        Self::load_store_register_post_index(size, v, opc, imm9, rn, Self::x_or_zr_as_fpr(rt))
    }

    fn pair_imm7(size: MemPairOpSize, v: bool, opc: MemOp, immediate: i32, rt: i32, rt2: i32) -> i32 {
        debug_assert!(size < 3);
        debug_assert!(opc == (opc & 1));
        debug_assert!(v || size != MEM_PAIR_OP_LOAD_SIGNED_32 || opc == MEM_OP_LOAD);
        debug_assert!(opc != MEM_OP_LOAD || rt != rt2 || (!v && rt == 31));
        let shift = Self::mem_pair_offset_shift(v, size);
        assert!(is_valid_signed_imm7(immediate, shift as i32));
        let imm7 = immediate >> shift;
        debug_assert!((imm7 << shift) == immediate && is_int(7, imm7 as i64));
        imm7
    }

    #[inline(always)]
    pub fn load_store_register_pair_post_index(
        size: MemPairOpSize,
        v: bool,
        opc: MemOp,
        immediate: i32,
        rn: RegisterID,
        rt: FPRegisterID,
        rt2: FPRegisterID,
    ) -> i32 {
        let imm7 = Self::pair_imm7(size, v, opc, immediate, f(rt), f(rt2));
        0x28800000 | size << 30 | (v as i32) << 26 | opc << 22 | (imm7 & 0x7f) << 15 | f(rt2) << 10 | Self::x_or_sp(rn) << 5 | f(rt)
    }

    #[inline(always)]
    pub fn load_store_register_pair_post_index_r(
        size: MemPairOpSize,
        v: bool,
        opc: MemOp,
        immediate: i32,
        rn: RegisterID,
        rt: RegisterID,
        rt2: RegisterID,
    ) -> i32 {
        debug_assert!(rn != rt && rn != rt2);
        Self::load_store_register_pair_post_index(size, v, opc, immediate, rn, Self::x_or_zr_as_fpr(rt), Self::x_or_zr_as_fpr(rt2))
    }

    #[inline(always)]
    pub fn load_store_register_pre_index(size: MemOpSize, v: bool, opc: MemOp, imm9: i32, rn: RegisterID, rt: FPRegisterID) -> i32 {
        debug_assert!(!(size != 0 && v && (opc & 2) != 0));
        debug_assert!(!((size & 2) != 0 && !v && opc == 3));
        assert!(is_int9(imm9));
        0x38000c00 | size << 30 | (v as i32) << 26 | opc << 22 | (imm9 & 0x1ff) << 12 | Self::x_or_sp(rn) << 5 | f(rt)
    }

    #[inline(always)]
    pub fn load_store_register_pre_index_r(size: MemOpSize, v: bool, opc: MemOp, imm9: i32, rn: RegisterID, rt: RegisterID) -> i32 {
        debug_assert!(rn != rt);
        Self::load_store_register_pre_index(size, v, opc, imm9, rn, Self::x_or_zr_as_fpr(rt))
    }

    #[inline(always)]
    pub fn load_store_register_pair_pre_index(
        size: MemPairOpSize,
        v: bool,
        opc: MemOp,
        immediate: i32,
        rn: RegisterID,
        rt: FPRegisterID,
        rt2: FPRegisterID,
    ) -> i32 {
        let imm7 = Self::pair_imm7(size, v, opc, immediate, f(rt), f(rt2));
        0x29800000 | size << 30 | (v as i32) << 26 | opc << 22 | (imm7 & 0x7f) << 15 | f(rt2) << 10 | Self::x_or_sp(rn) << 5 | f(rt)
    }

    #[inline(always)]
    pub fn load_store_register_pair_pre_index_r(
        size: MemPairOpSize,
        v: bool,
        opc: MemOp,
        immediate: i32,
        rn: RegisterID,
        rt: RegisterID,
        rt2: RegisterID,
    ) -> i32 {
        debug_assert!(rn != rt && rn != rt2);
        Self::load_store_register_pair_pre_index(size, v, opc, immediate, rn, Self::x_or_zr_as_fpr(rt), Self::x_or_zr_as_fpr(rt2))
    }

    #[inline(always)]
    pub fn load_store_register_pair_offset(
        size: MemPairOpSize,
        v: bool,
        opc: MemOp,
        immediate: i32,
        rn: RegisterID,
        rt: FPRegisterID,
        rt2: FPRegisterID,
    ) -> i32 {
        let imm7 = Self::pair_imm7(size, v, opc, immediate, f(rt), f(rt2));
        0x29000000 | size << 30 | (v as i32) << 26 | opc << 22 | (imm7 & 0x7f) << 15 | f(rt2) << 10 | Self::x_or_sp(rn) << 5 | f(rt)
    }

    #[inline(always)]
    pub fn load_store_register_pair_offset_r(
        size: MemPairOpSize,
        v: bool,
        opc: MemOp,
        immediate: i32,
        rn: RegisterID,
        rt: RegisterID,
        rt2: RegisterID,
    ) -> i32 {
        Self::load_store_register_pair_offset(size, v, opc, immediate, rn, Self::x_or_zr_as_fpr(rt), Self::x_or_zr_as_fpr(rt2))
    }

    #[inline(always)]
    pub fn load_store_register_pair_non_temporal(
        size: MemPairOpSize,
        v: bool,
        opc: MemOp,
        immediate: i32,
        rn: RegisterID,
        rt: FPRegisterID,
        rt2: FPRegisterID,
    ) -> i32 {
        let imm7 = Self::pair_imm7(size, v, opc, immediate, f(rt), f(rt2));
        0x28000000 | size << 30 | (v as i32) << 26 | opc << 22 | (imm7 & 0x7f) << 15 | f(rt2) << 10 | Self::x_or_sp(rn) << 5 | f(rt)
    }

    #[inline(always)]
    pub fn load_store_register_pair_non_temporal_r(
        size: MemPairOpSize,
        v: bool,
        opc: MemOp,
        immediate: i32,
        rn: RegisterID,
        rt: RegisterID,
        rt2: RegisterID,
    ) -> i32 {
        Self::load_store_register_pair_non_temporal(size, v, opc, immediate, rn, Self::x_or_zr_as_fpr(rt), Self::x_or_zr_as_fpr(rt2))
    }

    #[inline(always)]
    pub fn load_store_register_register_offset(
        size: MemOpSize,
        v: bool,
        opc: MemOp,
        rm: RegisterID,
        option: ExtendType,
        s: bool,
        rn: RegisterID,
        rt: FPRegisterID,
    ) -> i32 {
        debug_assert!(!(size != 0 && v && (opc & 2) != 0));
        debug_assert!(!((size & 2) != 0 && !v && opc == 3));
        debug_assert!((option as i32) & 2 != 0);
        0x38200800
            | size << 30
            | (v as i32) << 26
            | opc << 22
            | Self::x_or_zr(rm) << 16
            | (option as i32) << 13
            | (s as i32) << 12
            | Self::x_or_sp(rn) << 5
            | f(rt)
    }

    #[inline(always)]
    pub fn load_store_register_register_offset_r(
        size: MemOpSize,
        v: bool,
        opc: MemOp,
        rm: RegisterID,
        option: ExtendType,
        s: bool,
        rn: RegisterID,
        rt: RegisterID,
    ) -> i32 {
        Self::load_store_register_register_offset(size, v, opc, rm, option, s, rn, Self::x_or_zr_as_fpr(rt))
    }

    #[inline(always)]
    pub fn load_store_register_unscaled_immediate(size: MemOpSize, v: bool, opc: MemOp, imm9: i32, rn: RegisterID, rt: FPRegisterID) -> i32 {
        debug_assert!(!(size != 0 && v && (opc & 2) != 0));
        debug_assert!(!((size & 2) != 0 && !v && opc == 3));
        debug_assert!(is_int9(imm9));
        0x38000000 | size << 30 | (v as i32) << 26 | opc << 22 | (imm9 & 0x1ff) << 12 | Self::x_or_sp(rn) << 5 | f(rt)
    }

    #[inline(always)]
    pub fn load_store_register_unscaled_immediate_r(size: MemOpSize, v: bool, opc: MemOp, imm9: i32, rn: RegisterID, rt: RegisterID) -> i32 {
        debug_assert!(is_int9(imm9));
        Self::load_store_register_unscaled_immediate(size, v, opc, imm9, rn, Self::x_or_zr_as_fpr(rt))
    }

    #[inline(always)]
    pub fn load_store_register_unsigned_immediate(size: MemOpSize, v: bool, opc: MemOp, imm12: i32, rn: RegisterID, rt: FPRegisterID) -> i32 {
        debug_assert!(!(size != 0 && v && (opc & 2) != 0));
        debug_assert!(!((size & 2) != 0 && !v && opc == 3));
        debug_assert!(is_uint12(imm12 as i64));
        0x39000000 | size << 30 | (v as i32) << 26 | opc << 22 | (imm12 & 0xfff) << 10 | Self::x_or_sp(rn) << 5 | f(rt)
    }

    #[inline(always)]
    pub fn load_store_register_unsigned_immediate_r(size: MemOpSize, v: bool, opc: MemOp, imm12: i32, rn: RegisterID, rt: RegisterID) -> i32 {
        Self::load_store_register_unsigned_immediate(size, v, opc, imm12, rn, Self::x_or_zr_as_fpr(rt))
    }

    #[inline(always)]
    pub fn logical_immediate(sf: Datasize, opc: LogicalOp, n_immr_imms: i32, rn: RegisterID, rd: RegisterID) -> i32 {
        debug_assert!(n_immr_imms & (if sf != 0 { !0x1fff } else { !0xfff }) == 0);
        0x12000000 | sf << 31 | opc << 29 | n_immr_imms << 10 | Self::x_or_zr(rn) << 5 | Self::x_or_zr_or_sp(opc == LOGICAL_OP_ANDS, rd)
    }

    #[inline(always)]
    pub fn logical_shifted_register(
        sf: Datasize,
        opc: LogicalOp,
        shift: ShiftType,
        n: bool,
        rm: RegisterID,
        imm6: i32,
        rn: RegisterID,
        rd: RegisterID,
    ) -> i32 {
        debug_assert!(imm6 & (if sf != 0 { !63 } else { !31 }) == 0);
        0x0a000000
            | sf << 31
            | opc << 29
            | (shift as i32) << 22
            | (n as i32) << 21
            | Self::x_or_zr(rm) << 16
            | (imm6 & 0x3f) << 10
            | Self::x_or_zr(rn) << 5
            | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn move_wide_imediate(sf: Datasize, opc: MoveWideOp, hw: i32, imm16: u16, rd: RegisterID) -> i32 {
        debug_assert!(hw < (if sf != 0 { 4 } else { 2 }));
        0x12800000 | sf << 31 | opc << 29 | hw << 21 | (imm16 as i32) << 5 | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn unconditional_branch_immediate(op: bool, imm26: isize) -> i32 {
        assert!(is_int(26, imm26 as i64));
        0x14000000 | ((op as u32) << 31) as i32 | ((imm26 as i32) & 0x3ffffff)
    }

    #[inline(always)]
    pub fn pc_relative(op: bool, imm21: i32, rd: RegisterID) -> i32 {
        debug_assert!(imm21 == (imm21 << 11) >> 11);
        let immlo = imm21 & 3;
        let immhi = (imm21 >> 2) & 0x7ffff;
        0x10000000 | ((op as u32) << 31) as i32 | immlo << 29 | immhi << 5 | Self::x_or_zr(rd)
    }

    #[inline(always)]
    pub fn system(l: bool, op0: i32, op1: i32, crn: i32, crm: i32, op2: i32, rt: RegisterID) -> i32 {
        u(0xd5000000) | (l as i32) << 21 | op0 << 19 | op1 << 16 | crn << 12 | crm << 8 | op2 << 5 | Self::x_or_zr(rt)
    }

    #[inline(always)]
    pub fn hint_pseudo(imm: i32) -> i32 {
        debug_assert!(imm & !0x7f == 0);
        Self::system(false, 0, 3, 2, (imm >> 3) & 0xf, imm & 0x7, RegisterID::Zr)
    }

    #[inline(always)]
    pub fn nop_pseudo() -> i32 {
        Self::hint_pseudo(0)
    }

    #[inline(always)]
    pub fn data_cache_zero_virtual_address(rt: RegisterID) -> i32 {
        Self::system(false, 1, 0x3, 0x7, 0x4, 0x1, rt)
    }

    #[inline(always)]
    pub fn test_and_branch_immediate(op: bool, b50: i32, imm14: i32, rt: RegisterID) -> i32 {
        debug_assert!(b50 & !0x3f == 0);
        debug_assert!(imm14 == (imm14 << 18) >> 18);
        let b5 = b50 >> 5;
        let b40 = b50 & 0x1f;
        0x36000000 | b5 << 31 | (op as i32) << 24 | b40 << 19 | (imm14 & 0x3fff) << 5 | Self::x_or_zr(rt)
    }

    #[inline(always)]
    pub fn unconditional_branch_register(opc: BranchType, rn: RegisterID) -> i32 {
        let op2 = 0x1f;
        let op3 = 0;
        let op4 = 0;
        u(0xd6000000) | (opc as i32) << 21 | op2 << 16 | op3 << 10 | Self::x_or_zr(rn) << 5 | op4
    }

    pub fn exotic_load(size: MemOpSize, fence: ExoticLoadFence, atomic: ExoticLoadAtomic, dst: RegisterID, src: RegisterID) -> i32 {
        0x085f7c00 | size << 30 | fence << 15 | atomic << 23 | Self::x_or_sp(src) << 5 | Self::x_or_zr(dst)
    }

    pub fn store_release(size: MemOpSize, src: RegisterID, dst: RegisterID) -> i32 {
        0x089ffc00 | size << 30 | Self::x_or_sp(dst) << 5 | Self::x_or_zr(src)
    }

    pub fn exotic_store(size: MemOpSize, fence: ExoticStoreFence, result: RegisterID, src: RegisterID, dst: RegisterID) -> i32 {
        debug_assert!(result != src);
        debug_assert!(result != dst);
        0x08007c00 | size << 30 | Self::x_or_zr(result) << 16 | fence << 15 | Self::x_or_sp(dst) << 5 | Self::x_or_zr(src)
    }

    pub fn fjcvtzs_insn(dn: FPRegisterID, rd: RegisterID) -> i32 {
        0x1e7e0000 | (f(dn) << 5) | Self::x_or_zr(rd)
    }

    pub fn simd_general(scalar: bool, q: bool, imm5: i32, imm4: i32, rn: i32, rd: i32) -> i32 {
        0b0_0_0_01110000_00000_0_00_0_0_1_00000_00000
            | ((q as i32) << 30)
            | ((scalar as i32) << 28)
            | (imm5 << 16)
            | (imm4 << 11)
            | (rn << 5)
            | rd
    }

    pub fn simd_floating_point_vector_compare(
        u_: bool,
        e: bool,
        ac: bool,
        lane: SIMDLane,
        rd: FPRegisterID,
        rn: FPRegisterID,
        rm: FPRegisterID,
    ) -> i32 {
        let sz = Self::size_for_floating_point_simd_op(lane);
        0b01001110001000001110010000000000
            | ((u_ as i32) << 29)
            | ((e as i32) << 23)
            | ((sz as i32) << 22)
            | (f(rm) << 16)
            | ((ac as i32) << 11)
            | (f(rn) << 5)
            | f(rd)
    }

    #[inline(always)]
    pub fn simd_move_immediate(q: bool, op: bool, cmode: u8, op2: bool, imm: u8, rd: FPRegisterID) -> i32 {
        (0b0_0_0_0111100000_000_0000_01_00000_00000u32
            | ((q as u32) << 30)
            | ((op as u32) << 29)
            | (((imm >> 5) as u32) << 16)
            | ((cmode as u32) << 12)
            | ((op2 as u32) << 11)
            | (((imm & 0b11111) as u32) << 5)
            | f(rd) as u32) as i32
    }
}
