// Ported from JavaScriptCore assembler/X86Assembler.h, BSD-2-Clause, Copyright Apple Inc.

#![allow(non_upper_case_globals)]

use super::registers::{RegisterID, XMMRegisterID};
use super::jump_shortening::{
    collect_x86_linked_jumps, shorten_x86_jumps, X86EmittedJump, X86JumpKind, X86JumpShift, X86JumpShortener, X86LinkedJump, X86ShortReturn,
};
use crate::buffer::{AssemblerBuffer, AssemblerLabel};
use crate::common::can_sign_extend_8_32;
use crate::executable::perform_jit_memcpy;

type R = RegisterID;
type X = XMMRegisterID;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Condition {
    O = 0,
    NO,
    B,
    AE,
    E,
    NE,
    BE,
    A,
    S,
    NS,
    P,
    NP,
    L,
    GE,
    LE,
    G,
}

impl Condition {
    pub const C: Condition = Condition::B;
    pub const NC: Condition = Condition::AE;

    pub const fn from_u8(v: u8) -> Condition {
        unsafe { std::mem::transmute(v & 15) }
    }

    pub const fn invert(self) -> Condition {
        Condition::from_u8(self as u8 ^ 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RoundingType {
    ToNearestWithTiesToEven = 0,
    TowardNegativeInfiniti = 1,
    TowardInfiniti = 2,
    TowardZero = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PackedCompareCondition {
    EqualAndOrdered = 0,
    LessThanAndOrdered = 1,
    LessThanOrEqualAndOrdered = 2,
    Unordered = 3,
    NotEqualOrUnordered = 4,
    GreaterThanOrEqualOrUnordered = 5,
    GreaterThanOrUnordered = 6,
    Ordered = 7,
    EqualOrUnordered = 8,
    NotGreaterThanOrEqualOrUnordered = 9,
    NotGreaterThanOrUnordered = 10,
    False = 11,
    NotEqualAndOrdered = 12,
    GreaterThanOrEqualAndOrdered = 13,
    GreaterThanAndOrdered = 14,
    True = 15,
}

pub const OP_ADD_EvGv: u8 = 0x01;
pub const OP_ADD_GvEv: u8 = 0x03;
pub const OP_ADD_EAXIv: u8 = 0x05;
pub const OP_OR_EvGv: u8 = 0x09;
pub const OP_OR_GvEv: u8 = 0x0B;
pub const OP_OR_EAXIv: u8 = 0x0D;
pub const OP_2BYTE_ESCAPE: u8 = 0x0F;
pub const OP_ADC_EvGv: u8 = 0x11;
pub const OP_SBB_EvGv: u8 = 0x19;
pub const OP_AND_EvGv: u8 = 0x21;
pub const OP_AND_GvEv: u8 = 0x23;
pub const OP_SUB_EvGv: u8 = 0x29;
pub const OP_SUB_GvEv: u8 = 0x2B;
pub const OP_SUB_EAXIv: u8 = 0x2D;
pub const PRE_PREDICT_BRANCH_NOT_TAKEN: u8 = 0x2E;
pub const OP_XOR_EvGv: u8 = 0x31;
pub const OP_XOR_GvEv: u8 = 0x33;
pub const OP_XOR_EAXIv: u8 = 0x35;
pub const OP_CMP_EvGv: u8 = 0x39;
pub const OP_CMP_GvEv: u8 = 0x3B;
pub const OP_CMP_EAXIv: u8 = 0x3D;
pub const PRE_REX: u8 = 0x40;
pub const OP_PUSH_EAX: u8 = 0x50;
pub const OP_POP_EAX: u8 = 0x58;
pub const OP_MOVSXD_GvEv: u8 = 0x63;
pub const PRE_GS: u8 = 0x65;
pub const PRE_OPERAND_SIZE: u8 = 0x66;
pub const PRE_SSE_66: u8 = 0x66;
pub const PRE_SSE_00: u8 = 0x00;
pub const OP_PUSH_Iz: u8 = 0x68;
pub const OP_IMUL_GvEvIz: u8 = 0x69;
pub const OP_GROUP1_EbIb: u8 = 0x80;
pub const OP_GROUP1_EvIz: u8 = 0x81;
pub const OP_GROUP1_EvIb: u8 = 0x83;
pub const OP_TEST_EbGb: u8 = 0x84;
pub const OP_TEST_EvGv: u8 = 0x85;
pub const OP_XCHG_EvGb: u8 = 0x86;
pub const OP_XCHG_EvGv: u8 = 0x87;
pub const OP_MOV_EbGb: u8 = 0x88;
pub const OP_MOV_EvGv: u8 = 0x89;
pub const OP_MOV_GvEv: u8 = 0x8B;
pub const OP_LEA: u8 = 0x8D;
pub const OP_GROUP1A_Ev: u8 = 0x8F;
pub const OP_NOP: u8 = 0x90;
pub const OP_XCHG_EAX: u8 = 0x90;
pub const OP_PAUSE: u8 = 0x90;
pub const OP_CDQ: u8 = 0x99;
pub const OP_MOV_EAXOv: u8 = 0xA1;
pub const OP_MOV_OvEAX: u8 = 0xA3;
pub const OP_MOVS_YvXv: u8 = 0xA5;
pub const OP_TEST_ALIb: u8 = 0xA8;
pub const OP_TEST_EAXIv: u8 = 0xA9;
pub const OP_STOS_YvEAX: u8 = 0xAB;
pub const OP_MOV_EAXIv: u8 = 0xB8;
pub const OP_GROUP2_EvIb: u8 = 0xC1;
pub const OP_RET_Iw: u8 = 0xC2;
pub const OP_RET: u8 = 0xC3;
pub const OP_GROUP11_EvIb: u8 = 0xC6;
pub const OP_GROUP11_EvIz: u8 = 0xC7;
pub const OP_LEAVE: u8 = 0xC9;
pub const OP_INT3: u8 = 0xCC;
pub const OP_GROUP2_Ev1: u8 = 0xD1;
pub const OP_GROUP2_EvCL: u8 = 0xD3;
pub const OP_ESCAPE_D9: u8 = 0xD9;
pub const OP_ESCAPE_DD: u8 = 0xDD;
pub const OP_CALL_rel32: u8 = 0xE8;
pub const OP_JMP_rel32: u8 = 0xE9;
pub const OP_JMP_rel8: u8 = 0xEB;
pub const PRE_LOCK: u8 = 0xF0;
pub const PRE_SSE_F2: u8 = 0xF2;
pub const PRE_SSE_F3: u8 = 0xF3;
pub const OP_HLT: u8 = 0xF4;
pub const OP_GROUP3_Eb: u8 = 0xF6;
pub const OP_GROUP3_EbIb: u8 = 0xF6;
pub const OP_GROUP3_Ev: u8 = 0xF7;
pub const OP_GROUP3_EvIz: u8 = 0xF7;
pub const OP_CLC: u8 = 0xF8;
pub const OP_STC: u8 = 0xF9;
pub const OP_GROUP5_Ev: u8 = 0xFF;

pub const OP2_UD2: u8 = 0x0B;
pub const OP2_MOVSD_VsdWsd: u8 = 0x10;
pub const OP2_MOVSD_WsdVsd: u8 = 0x11;
pub const OP2_MOVDDUP_VqWq: u8 = 0x12;
pub const OP2_MOVHLPS_VqUq: u8 = 0x12;
pub const OP2_MOVSLDUP_VqWq: u8 = 0x12;
pub const OP2_UNPCKLPD_VpdWpd: u8 = 0x14;
pub const OP2_UNPCKHPD_VpdWpd: u8 = 0x15;
pub const OP2_MOVSHDUP_VqWq: u8 = 0x16;
pub const OP2_MOVLHPS_VqUq: u8 = 0x16;
pub const OP2_GROUP16: u8 = 0x18;
pub const OP2_MOVAPS_VpsWps: u8 = 0x28;
pub const OP2_MOVAPS_WpsVps: u8 = 0x29;
pub const OP2_CVTSI2SD_VsdEd: u8 = 0x2A;
pub const OP2_CVTTSD2SI_GdWsd: u8 = 0x2C;
pub const OP2_UCOMISD_VsdWsd: u8 = 0x2E;
pub const OP2_RDTSC: u8 = 0x31;
pub const OP2_3BYTE_ESCAPE_38: u8 = 0x38;
pub const OP2_3BYTE_ESCAPE_3A: u8 = 0x3A;
pub const OP2_CMOVCC: u8 = 0x40;
pub const OP2_MOVMSKPD_VdEd: u8 = 0x50;
pub const OP2_SQRTSD_VsdWsd: u8 = 0x51;
pub const OP2_ANDPS_VpsWps: u8 = 0x54;
pub const OP2_ANDNPS_VpsWps: u8 = 0x55;
pub const OP2_ORPS_VpsWps: u8 = 0x56;
pub const OP2_XORPS_VpsWps: u8 = 0x57;
pub const OP2_ADDSD_VsdWsd: u8 = 0x58;
pub const OP2_MULSD_VsdWsd: u8 = 0x59;
pub const OP2_CVTSD2SS_VsdWsd: u8 = 0x5A;
pub const OP2_CVTDQ2PS_VsdWsd: u8 = 0x5B;
pub const OP2_SUBSD_VsdWsd: u8 = 0x5C;
pub const OP2_MINSD_VsdWsd: u8 = 0x5D;
pub const OP2_DIVSD_VsdWsd: u8 = 0x5E;
pub const OP2_MAXSD_VsdWsd: u8 = 0x5F;
pub const OP2_MOVD_VdEd: u8 = 0x6E;
pub const OP2_MOVDQA_VdqWdq: u8 = 0x6F;
pub const OP2_PSHUFD_VdqWdqIb: u8 = 0x70;
pub const OP2_PSLLW_UdqIb: u8 = 0x71;
pub const OP2_PSLLD_UdqIb: u8 = 0x72;
pub const OP2_PSLLQ_UdqIb: u8 = 0x73;
pub const OP2_VZEROUPPER: u8 = 0x77;
pub const OP2_MOVD_EdVd: u8 = 0x7E;
pub const OP2_JCC_rel32: u8 = 0x80;
pub const OP_SETCC: u8 = 0x90;
pub const OP2_CPUID: u8 = 0xA2;
pub const OP2_BT_EvEv: u8 = 0xA3;
pub const OP2_3BYTE_ESCAPE_AE: u8 = 0xAE;
pub const OP2_IMUL_GvEv: u8 = 0xAF;
pub const OP2_CMPXCHGb: u8 = 0xB0;
pub const OP2_CMPXCHG: u8 = 0xB1;
pub const OP2_BTR: u8 = 0xB3;
pub const OP2_MOVZX_GvEb: u8 = 0xB6;
pub const OP2_MOVZX_GvEw: u8 = 0xB7;
pub const OP2_POPCNT: u8 = 0xB8;
pub const OP2_GROUP_BT_EvIb: u8 = 0xBA;
pub const OP2_BSF: u8 = 0xBC;
pub const OP2_TZCNT: u8 = 0xBC;
pub const OP2_BSR: u8 = 0xBD;
pub const OP2_LZCNT: u8 = 0xBD;
pub const OP2_MOVSX_GvEb: u8 = 0xBE;
pub const OP2_MOVSX_GvEw: u8 = 0xBF;
pub const OP2_XADDb: u8 = 0xC0;
pub const OP2_XADD: u8 = 0xC1;
pub const OP2_CMPPS_VpsWpsIb: u8 = 0xC2;
pub const OP2_PINSRW_VdqRdqp: u8 = 0xC4;
pub const OP2_PEXTRW_GdUdIb: u8 = 0xC5;
pub const OP2_SHUFPS_VpdWpdIb: u8 = 0xC6;
pub const OP2_BSWAP: u8 = 0xC8;
pub const OP2_PMOVMSKB_GdqpUdq: u8 = 0xD7;
pub const OP2_PAND_VdqWdq: u8 = 0xDB;
pub const OP2_CVTTPD2DQ_VdqWdq: u8 = 0xE6;
pub const OP2_POR_VdqWdq: u8 = 0xEB;
pub const OP2_PXOR_VdqWdq: u8 = 0xEF;

pub const OP3_PSHUFB_VdqWdq: u8 = 0x00;
pub const OP3_ROUNDPS_VpsWpsIb: u8 = 0x08;
pub const OP3_ROUNDPD_VpdWpdIb: u8 = 0x09;
pub const OP3_ROUNDSS_VssWssIb: u8 = 0x0A;
pub const OP3_ROUNDSD_VsdWsdIb: u8 = 0x0B;
pub const OP3_VPBLENDW_VxHxWxIb: u8 = 0x0E;
pub const OP3_PALIGNR_VdqWdqIb: u8 = 0x0F;
pub const OP3_PEXTRB_MbVdqIb: u8 = 0x14;
pub const OP3_PEXTRW_MwVdqIb: u8 = 0x15;
pub const OP3_PEXTRD_EyVdqIb: u8 = 0x16;
pub const OP3_EXTRACTPS_EdVdqIb: u8 = 0x17;
pub const OP3_PTEST_VdqWdq: u8 = 0x17;
pub const OP3_VBROADCASTSS_VxWd: u8 = 0x18;
pub const OP3_PINSRB_VdqRdqpIb: u8 = 0x20;
pub const OP3_INSERTPS_VpsUpsIb: u8 = 0x21;
pub const OP3_PINSRD_VdqEdIb: u8 = 0x22;
pub const OP3_BLENDVPD_VpdWpdXMM0: u8 = 0x4B;
pub const OP3_LFENCE: u8 = 0xE8;
pub const OP3_MFENCE: u8 = 0xF0;
pub const OP3_SFENCE: u8 = 0xF8;

pub const GROUP1_OP_ADD: u8 = 0;
pub const GROUP1_OP_OR: u8 = 1;
pub const GROUP1_OP_ADC: u8 = 2;
pub const GROUP1_OP_SBB: u8 = 3;
pub const GROUP1_OP_AND: u8 = 4;
pub const GROUP1_OP_SUB: u8 = 5;
pub const GROUP1_OP_XOR: u8 = 6;
pub const GROUP1_OP_CMP: u8 = 7;
pub const GROUP1A_OP_POP: u8 = 0;
pub const GROUP2_OP_ROL: u8 = 0;
pub const GROUP2_OP_ROR: u8 = 1;
pub const GROUP2_OP_RCL: u8 = 2;
pub const GROUP2_OP_RCR: u8 = 3;
pub const GROUP2_OP_SHL: u8 = 4;
pub const GROUP2_OP_SHR: u8 = 5;
pub const GROUP2_OP_SAR: u8 = 7;
pub const GROUP3_OP_TEST: u8 = 0;
pub const GROUP3_OP_NOT: u8 = 2;
pub const GROUP3_OP_NEG: u8 = 3;
pub const GROUP3_OP_MUL: u8 = 4;
pub const GROUP3_OP_IMUL: u8 = 5;
pub const GROUP3_OP_DIV: u8 = 6;
pub const GROUP3_OP_IDIV: u8 = 7;
pub const GROUP5_OP_CALLN: u8 = 2;
pub const GROUP5_OP_JMPN: u8 = 4;
pub const GROUP5_OP_PUSH: u8 = 6;
pub const GROUP11_MOV: u8 = 0;
pub const GROUP14_OP_PSLLQ: u8 = 6;
pub const GROUP14_OP_PSRAQ: u8 = 4;
pub const GROUP14_OP_PSRLQ: u8 = 2;
pub const GROUP14_OP_PSLLDQ: u8 = 7;
pub const GROUP16_OP_PREFETCHT0: u8 = 1;
pub const ESCAPE_D9_FSTP_singleReal: u8 = 3;
pub const ESCAPE_DD_FSTP_doubleReal: u8 = 3;
pub const GROUP_BT_OP_BT: u8 = 4;

const ModRmMemoryNoDisp: u8 = 0;
const ModRmMemoryDisp8: u8 = 1 << 6;
const ModRmMemoryDisp32: u8 = 2 << 6;
const ModRmRegister: u8 = 3 << 6;
const NO_BASE: u8 = 5;
const HAS_SIB: u8 = 4;
const NO_INDEX: u8 = 4;
const NO_BASE2: u8 = 13;
const HAS_SIB2: u8 = 12;

#[derive(Clone, Copy, Debug)]
enum Rm {
    R(u8),
    M(u8, i32),
    M32(u8, i32),
    M8(u8, i32),
    B(u8, u8, u8, i32),
    Addr(u32),
    Rip,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rex {
    IfNeeded,
    W,
    If(bool),
}

const E0F: &[u8] = &[0x0F];
const E38: &[u8] = &[0x0F, 0x38];
const E3A: &[u8] = &[0x0F, 0x3A];
const NONE: &[u8] = &[];

fn m(base: R, offset: i32) -> Rm {
    Rm::M(base as u8, offset)
}

fn bi(base: R, index: R, scale: i32, offset: i32) -> Rm {
    Rm::B(base as u8, index as u8, scale as u8, offset)
}

fn rr(r: R) -> Rm {
    Rm::R(r as u8)
}

fn xr(r: X) -> Rm {
    Rm::R(r as u8)
}

fn vex_pp(prefix: u8) -> u8 {
    match prefix {
        PRE_SSE_66 => 1,
        PRE_SSE_F3 => 2,
        PRE_SSE_F2 => 3,
        _ => 0,
    }
}

#[derive(Clone, Default, Debug)]
pub struct X86Assembler {
    buffer: AssemblerBuffer,
    index_of_last_watchpoint: i32,
    index_of_tail_of_last_watchpoint: i32,
    records_jumps: bool,
    start_of_rare_code: u32,
    emitted_jumps: Vec<X86EmittedJump>,
    jumps_to_next_instruction: Vec<u32>,
    linked_jumps: Vec<X86LinkedJump>,
    short_returns: Vec<X86ShortReturn>,
}

impl X86Assembler {
    pub fn new() -> Self {
        X86Assembler {
            buffer: AssemblerBuffer::new(),
            index_of_last_watchpoint: i32::MIN,
            index_of_tail_of_last_watchpoint: i32::MIN,
            records_jumps: false,
            start_of_rare_code: u32::MAX,
            emitted_jumps: Vec::new(),
            jumps_to_next_instruction: Vec::new(),
            linked_jumps: Vec::new(),
            short_returns: Vec::new(),
        }
    }

    pub fn buffer(&self) -> &AssemblerBuffer {
        &self.buffer
    }

    pub fn buffer_mut(&mut self) -> &mut AssemblerBuffer {
        &mut self.buffer
    }

    pub fn code_size(&self) -> usize {
        self.buffer.code_size()
    }

    pub fn data(&self) -> &[u8] {
        self.buffer.data()
    }

    pub fn take_code(&mut self) -> Vec<u8> {
        self.buffer.take()
    }

    #[inline]
    fn put(&mut self, b: u8) {
        self.buffer.put_byte_unchecked(b as i32);
    }

    #[inline]
    fn put_int(&mut self, v: i32) {
        self.buffer.put_int_unchecked(v);
    }

    fn prefix(&mut self, p: u8) {
        self.put(p);
    }

    fn emit_rex(&mut self, w: bool, r: u8, x: u8, b: u8) {
        self.put(PRE_REX | ((w as u8) << 3) | ((r >> 3) << 2) | ((x >> 3) << 1) | (b >> 3));
    }

    fn rm_xb(rm: Rm) -> (u8, u8) {
        match rm {
            Rm::R(r) => (0, r),
            Rm::M(b, _) | Rm::M32(b, _) | Rm::M8(b, _) => (0, b),
            Rm::B(b, i, _, _) => (i, b),
            Rm::Addr(_) | Rm::Rip => (0, 0),
        }
    }

    fn put_modrm(&mut self, mode: u8, reg: u8, rm: u8) {
        self.put(mode | ((reg & 7) << 3) | (rm & 7));
    }

    fn put_modrm_sib(&mut self, mode: u8, reg: u8, base: u8, index: u8, scale: u8) {
        self.put_modrm(mode, reg, HAS_SIB);
        self.put((scale << 6) | ((index & 7) << 3) | (base & 7));
    }

    fn modrm(&mut self, reg: u8, rm: Rm) {
        match rm {
            Rm::R(r) => self.put_modrm(ModRmRegister, reg, r),
            Rm::M(base, offset) => {
                if base == HAS_SIB || base == HAS_SIB2 {
                    if offset == 0 {
                        self.put_modrm_sib(ModRmMemoryNoDisp, reg, base, NO_INDEX, 0);
                    } else if can_sign_extend_8_32(offset) {
                        self.put_modrm_sib(ModRmMemoryDisp8, reg, base, NO_INDEX, 0);
                        self.put(offset as u8);
                    } else {
                        self.put_modrm_sib(ModRmMemoryDisp32, reg, base, NO_INDEX, 0);
                        self.put_int(offset);
                    }
                } else if offset == 0 && base != NO_BASE && base != NO_BASE2 {
                    self.put_modrm(ModRmMemoryNoDisp, reg, base);
                } else if can_sign_extend_8_32(offset) {
                    self.put_modrm(ModRmMemoryDisp8, reg, base);
                    self.put(offset as u8);
                } else {
                    self.put_modrm(ModRmMemoryDisp32, reg, base);
                    self.put_int(offset);
                }
            }
            Rm::M8(base, offset) => {
                if base == HAS_SIB || base == HAS_SIB2 {
                    self.put_modrm_sib(ModRmMemoryDisp8, reg, base, NO_INDEX, 0);
                } else {
                    self.put_modrm(ModRmMemoryDisp8, reg, base);
                }
                self.put(offset as u8);
            }
            Rm::M32(base, offset) => {
                if base == HAS_SIB || base == HAS_SIB2 {
                    self.put_modrm_sib(ModRmMemoryDisp32, reg, base, NO_INDEX, 0);
                } else {
                    self.put_modrm(ModRmMemoryDisp32, reg, base);
                }
                self.put_int(offset);
            }
            Rm::B(base, index, scale, offset) => {
                debug_assert!(index != NO_INDEX);
                if offset == 0 && base != NO_BASE && base != NO_BASE2 {
                    self.put_modrm_sib(ModRmMemoryNoDisp, reg, base, index, scale);
                } else if can_sign_extend_8_32(offset) {
                    self.put_modrm_sib(ModRmMemoryDisp8, reg, base, index, scale);
                    self.put(offset as u8);
                } else {
                    self.put_modrm_sib(ModRmMemoryDisp32, reg, base, index, scale);
                    self.put_int(offset);
                }
            }
            Rm::Addr(address) => {
                self.put_modrm_sib(ModRmMemoryNoDisp, reg, NO_BASE, NO_INDEX, 0);
                self.put_int(address as i32);
            }
            Rm::Rip => {
                self.put_modrm(ModRmMemoryNoDisp, reg, NO_BASE);
                self.put_int(0);
            }
        }
    }

    fn op(&mut self, rex: Rex, esc: &[u8], opcode: u8, reg: u8, rm: Rm) {
        let (x, b) = Self::rm_xb(rm);
        match rex {
            Rex::IfNeeded => {
                if (reg | x | b) >= 8 {
                    self.emit_rex(false, reg, x, b)
                }
            }
            Rex::W => self.emit_rex(true, reg, x, b),
            Rex::If(c) => {
                if c {
                    self.emit_rex(false, reg, x, b)
                }
            }
        }
        for &e in esc {
            self.put(e);
        }
        self.put(opcode);
        self.modrm(reg, rm);
    }

    fn op_plus_reg(&mut self, w: bool, esc: &[u8], opcode: u8, reg: u8) {
        if w {
            self.emit_rex(true, 0, 0, reg);
        } else if reg >= 8 {
            self.emit_rex(false, 0, 0, reg);
        }
        for &e in esc {
            self.put(e);
        }
        self.put(opcode + (reg & 7));
    }

    fn one(&mut self, opcode: u8, reg: u8, rm: Rm) {
        self.op(Rex::IfNeeded, NONE, opcode, reg, rm);
    }

    fn one64(&mut self, opcode: u8, reg: u8, rm: Rm) {
        self.op(Rex::W, NONE, opcode, reg, rm);
    }

    fn two(&mut self, opcode: u8, reg: u8, rm: Rm) {
        self.op(Rex::IfNeeded, E0F, opcode, reg, rm);
    }

    fn two64(&mut self, opcode: u8, reg: u8, rm: Rm) {
        self.op(Rex::W, E0F, opcode, reg, rm);
    }

    fn byte_rex(reg: u8, rm: Rm, reg_is_byte: bool) -> Rex {
        let rb = if reg_is_byte { reg } else { 0 };
        match rm {
            Rm::R(b) | Rm::M(b, _) | Rm::M8(b, _) | Rm::M32(b, _) => Rex::If((rb | b) >= 4),
            Rm::B(b, i, _, _) => Rex::If(rb >= 4 || (i | b) >= 8),
            _ => Rex::If(rb >= 4),
        }
    }

    fn one8(&mut self, opcode: u8, reg: u8, rm: Rm) {
        let rex = Self::byte_rex(reg, rm, true);
        self.op(rex, NONE, opcode, reg, rm);
    }

    fn one8_group(&mut self, opcode: u8, group: u8, rm: Rm) {
        let rex = Self::byte_rex(group, rm, false);
        self.op(rex, NONE, opcode, group, rm);
    }

    fn two8(&mut self, opcode: u8, reg: u8, rm: Rm) {
        let rex = Self::byte_rex(reg, rm, true);
        self.op(rex, E0F, opcode, reg, rm);
    }

    fn two8_group(&mut self, opcode: u8, group: u8, rm: Rm) {
        let rex = Self::byte_rex(group, rm, false);
        self.op(rex, E0F, opcode, group, rm);
    }

    fn imm8(&mut self, imm: i32) {
        self.put(imm as u8);
    }

    fn imm16(&mut self, imm: i32) {
        self.buffer.put_short_unchecked(imm);
    }

    fn imm32(&mut self, imm: i32) {
        self.put_int(imm);
    }

    fn imm64(&mut self, imm: i64) {
        self.buffer.put_int64_unchecked(imm);
    }

    fn immediate_rel32(&mut self) -> AssemblerLabel {
        self.put_int(0);
        self.buffer.label()
    }

    fn vex_two(&mut self, l: bool, pp: u8, r: u8, vvvv: u8) {
        self.put(0xC5);
        self.put((((r < 8) as u8) << 7) | (((!vvvv) & 0xf) << 3) | ((l as u8) << 2) | pp);
    }

    #[allow(clippy::too_many_arguments)]
    fn vex_three(&mut self, l: bool, pp: u8, mmmmm: u8, w1: bool, r: u8, x: u8, b: u8, vvvv: u8) {
        self.put(0xC4);
        self.put((((r < 8) as u8) << 7) | (((x < 8) as u8) << 6) | (((b < 8) as u8) << 5) | mmmmm);
        self.put(((w1 as u8) << 7) | (((!vvvv) & 0xf) << 3) | ((l as u8) << 2) | pp);
    }

    fn vex2op(&mut self, prefix: u8, w1: bool, opcode: u8, dest: u8, a: u8, rm: Rm) {
        let (x, b) = Self::rm_xb(rm);
        if (x | b) >= 8 || w1 {
            self.vex_three(false, vex_pp(prefix), 1, w1, dest, x, b, a);
        } else {
            self.vex_two(false, vex_pp(prefix), dest, a);
        }
        self.put(opcode);
        self.modrm(dest, rm);
    }

    fn vex2op_commutative(&mut self, prefix: u8, opcode: u8, dest: u8, mut a: u8, mut b: u8) {
        if b >= 8 {
            std::mem::swap(&mut a, &mut b);
        }
        self.vex2op(prefix, false, opcode, dest, a, Rm::R(b));
    }

    fn vex3op(&mut self, prefix: u8, implied: u8, w1: bool, opcode: u8, dest: u8, a: u8, rm: Rm) {
        let (x, b) = Self::rm_xb(rm);
        self.vex_three(false, vex_pp(prefix), implied, w1, dest, x, b, a);
        self.put(opcode);
        self.modrm(dest, rm);
    }

    pub fn push_r(&mut self, reg: R) {
        self.op_plus_reg(false, NONE, OP_PUSH_EAX, reg as u8);
    }

    pub fn pop_r(&mut self, reg: R) {
        self.op_plus_reg(false, NONE, OP_POP_EAX, reg as u8);
    }

    pub fn push_i32(&mut self, imm: i32) {
        self.put(OP_PUSH_Iz);
        self.imm32(imm);
    }

    pub fn push_m(&mut self, offset: i32, base: R) {
        self.one(OP_GROUP5_Ev, GROUP5_OP_PUSH, m(base, offset));
    }

    pub fn pop_m(&mut self, offset: i32, base: R) {
        self.one(OP_GROUP1A_Ev, GROUP1A_OP_POP, m(base, offset));
    }

    pub fn leave(&mut self) {
        self.put(OP_LEAVE);
    }

    fn group1_ir(&mut self, w: bool, group: u8, eax_op: Option<u8>, imm: i32, dst: R) {
        let rex = if w { Rex::W } else { Rex::IfNeeded };
        if can_sign_extend_8_32(imm) {
            self.op(rex, NONE, OP_GROUP1_EvIb, group, rr(dst));
            self.imm8(imm);
        } else {
            match eax_op {
                Some(op) if dst == R::Eax => {
                    if w {
                        self.put(PRE_REX | 8);
                    }
                    self.put(op);
                }
                _ => self.op(rex, NONE, OP_GROUP1_EvIz, group, rr(dst)),
            }
            self.imm32(imm);
        }
    }

    fn group1_im(&mut self, w: bool, group: u8, imm: i32, rm: Rm) {
        let rex = if w { Rex::W } else { Rex::IfNeeded };
        if can_sign_extend_8_32(imm) {
            self.op(rex, NONE, OP_GROUP1_EvIb, group, rm);
            self.imm8(imm);
        } else {
            self.op(rex, NONE, OP_GROUP1_EvIz, group, rm);
            self.imm32(imm);
        }
    }

    fn group1_w_im(&mut self, group: u8, imm: i32, rm: Rm) {
        self.prefix(PRE_OPERAND_SIZE);
        if can_sign_extend_8_32(imm) {
            self.one(OP_GROUP1_EvIb, group, rm);
            self.imm8(imm);
        } else {
            self.one(OP_GROUP1_EvIz, group, rm);
            self.imm16(imm);
        }
    }

    fn group1_b_im(&mut self, group: u8, imm: i32, rm: Rm) {
        self.one(OP_GROUP1_EbIb, group, rm);
        self.imm8(imm);
    }
}

macro_rules! alu {
    ($group:expr, $evgv:expr, $gvev:expr, $eax:expr, $evgb:expr,
     $l_rr:ident, $l_mr:ident, $l_mr_b:ident, $l_rm:ident, $l_rm_b:ident, $l_ir:ident, $l_im:ident, $l_im_b:ident,
     $q_rr:ident, $q_mr:ident, $q_mr_b:ident, $q_rm:ident, $q_rm_b:ident, $q_ir:ident, $q_im:ident, $q_im_b:ident,
     $w_rm:ident, $w_rm_b:ident, $w_im:ident, $w_im_b:ident, $b_rm:ident, $b_rm_b:ident, $b_im:ident, $b_im_b:ident) => {
        impl X86Assembler {
            pub fn $l_rr(&mut self, src: R, dst: R) {
                self.one($evgv, src as u8, rr(dst));
            }
            pub fn $l_mr(&mut self, offset: i32, base: R, dst: R) {
                self.one($gvev, dst as u8, m(base, offset));
            }
            pub fn $l_mr_b(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
                self.one($gvev, dst as u8, bi(base, index, scale, offset));
            }
            pub fn $l_rm(&mut self, src: R, offset: i32, base: R) {
                self.one($evgv, src as u8, m(base, offset));
            }
            pub fn $l_rm_b(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
                self.one($evgv, src as u8, bi(base, index, scale, offset));
            }
            pub fn $l_ir(&mut self, imm: i32, dst: R) {
                self.group1_ir(false, $group, $eax, imm, dst);
            }
            pub fn $l_im(&mut self, imm: i32, offset: i32, base: R) {
                self.group1_im(false, $group, imm, m(base, offset));
            }
            pub fn $l_im_b(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
                self.group1_im(false, $group, imm, bi(base, index, scale, offset));
            }
            pub fn $q_rr(&mut self, src: R, dst: R) {
                self.one64($evgv, src as u8, rr(dst));
            }
            pub fn $q_mr(&mut self, offset: i32, base: R, dst: R) {
                self.one64($gvev, dst as u8, m(base, offset));
            }
            pub fn $q_mr_b(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
                self.one64($gvev, dst as u8, bi(base, index, scale, offset));
            }
            pub fn $q_rm(&mut self, src: R, offset: i32, base: R) {
                self.one64($evgv, src as u8, m(base, offset));
            }
            pub fn $q_rm_b(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
                self.one64($evgv, src as u8, bi(base, index, scale, offset));
            }
            pub fn $q_ir(&mut self, imm: i32, dst: R) {
                self.group1_ir(true, $group, $eax, imm, dst);
            }
            pub fn $q_im(&mut self, imm: i32, offset: i32, base: R) {
                self.group1_im(true, $group, imm, m(base, offset));
            }
            pub fn $q_im_b(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
                self.group1_im(true, $group, imm, bi(base, index, scale, offset));
            }
            pub fn $w_rm(&mut self, src: R, offset: i32, base: R) {
                self.prefix(PRE_OPERAND_SIZE);
                self.one($evgv, src as u8, m(base, offset));
            }
            pub fn $w_rm_b(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
                self.prefix(PRE_OPERAND_SIZE);
                self.one($evgv, src as u8, bi(base, index, scale, offset));
            }
            pub fn $w_im(&mut self, imm: i32, offset: i32, base: R) {
                self.group1_w_im($group, imm, m(base, offset));
            }
            pub fn $w_im_b(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
                self.group1_w_im($group, imm, bi(base, index, scale, offset));
            }
            pub fn $b_rm(&mut self, src: R, offset: i32, base: R) {
                self.one8($evgb, src as u8, m(base, offset));
            }
            pub fn $b_rm_b(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
                self.one8($evgb, src as u8, bi(base, index, scale, offset));
            }
            pub fn $b_im(&mut self, imm: i32, offset: i32, base: R) {
                self.group1_b_im($group, imm, m(base, offset));
            }
            pub fn $b_im_b(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
                self.group1_b_im($group, imm, bi(base, index, scale, offset));
            }
        }
    };
}

alu!(GROUP1_OP_ADD, OP_ADD_EvGv, OP_ADD_GvEv, Some(OP_ADD_EAXIv), 0x00,
    addl_rr, addl_mr, addl_mr_bi, addl_rm, addl_rm_bi, addl_ir, addl_im, addl_im_bi,
    addq_rr, addq_mr, addq_mr_bi, addq_rm, addq_rm_bi, addq_ir, addq_im, addq_im_bi,
    addw_rm, addw_rm_bi, addw_im, addw_im_bi, addb_rm, addb_rm_bi, addb_im, addb_im_bi);
alu!(GROUP1_OP_OR, OP_OR_EvGv, OP_OR_GvEv, Some(OP_OR_EAXIv), 0x08,
    orl_rr, orl_mr, orl_mr_bi, orl_rm, orl_rm_bi, orl_ir, orl_im, orl_im_bi,
    orq_rr, orq_mr, orq_mr_bi, orq_rm, orq_rm_bi, orq_ir, orq_im, orq_im_bi,
    orw_rm, orw_rm_bi, orw_im, orw_im_bi, orb_rm, orb_rm_bi, orb_im, orb_im_bi);
alu!(GROUP1_OP_AND, OP_AND_EvGv, OP_AND_GvEv, None, 0x20,
    andl_rr, andl_mr, andl_mr_bi, andl_rm, andl_rm_bi, andl_ir, andl_im, andl_im_bi,
    andq_rr, andq_mr, andq_mr_bi, andq_rm, andq_rm_bi, andq_ir, andq_im, andq_im_bi,
    andw_rm, andw_rm_bi, andw_im, andw_im_bi, andb_rm, andb_rm_bi, andb_im, andb_im_bi);
alu!(GROUP1_OP_SUB, OP_SUB_EvGv, OP_SUB_GvEv, Some(OP_SUB_EAXIv), 0x28,
    subl_rr, subl_mr, subl_mr_bi, subl_rm, subl_rm_bi, subl_ir, subl_im, subl_im_bi,
    subq_rr, subq_mr, subq_mr_bi, subq_rm, subq_rm_bi, subq_ir, subq_im, subq_im_bi,
    subw_rm, subw_rm_bi, subw_im, subw_im_bi, subb_rm, subb_rm_bi, subb_im, subb_im_bi);
alu!(GROUP1_OP_XOR, OP_XOR_EvGv, OP_XOR_GvEv, Some(OP_XOR_EAXIv), 0x30,
    xorl_rr, xorl_mr, xorl_mr_bi, xorl_rm, xorl_rm_bi, xorl_ir, xorl_im, xorl_im_bi,
    xorq_rr, xorq_mr, xorq_mr_bi, xorq_rm, xorq_rm_bi, xorq_ir, xorq_im, xorq_im_bi,
    xorw_rm, xorw_rm_bi, xorw_im, xorw_im_bi, xorb_rm, xorb_rm_bi, xorb_im, xorb_im_bi);
alu!(GROUP1_OP_CMP, OP_CMP_EvGv, OP_CMP_GvEv, Some(OP_CMP_EAXIv), 0x38,
    cmpl_rr, cmpl_mr, cmpl_mr_bi, cmpl_rm, cmpl_rm_bi, cmpl_ir, cmpl_im, cmpl_im_bi,
    cmpq_rr, cmpq_mr, cmpq_mr_bi, cmpq_rm, cmpq_rm_bi, cmpq_ir, cmpq_im, cmpq_im_bi,
    cmpw_rm, cmpw_rm_bi, cmpw_im, cmpw_im_bi, cmpb_rm, cmpb_rm_bi, cmpb_im, cmpb_im_bi);

macro_rules! shifts {
    ($group:expr, $l_i:ident, $l_cl:ident, $q_i:ident, $q_cl:ident) => {
        impl X86Assembler {
            pub fn $l_i(&mut self, imm: i32, dst: R) {
                if imm == 1 {
                    self.one(OP_GROUP2_Ev1, $group, rr(dst));
                } else {
                    self.one(OP_GROUP2_EvIb, $group, rr(dst));
                    self.imm8(imm & 31);
                }
            }
            pub fn $l_cl(&mut self, dst: R) {
                self.one(OP_GROUP2_EvCL, $group, rr(dst));
            }
            pub fn $q_i(&mut self, imm: i32, dst: R) {
                if imm == 1 {
                    self.one64(OP_GROUP2_Ev1, $group, rr(dst));
                } else {
                    self.one64(OP_GROUP2_EvIb, $group, rr(dst));
                    self.imm8(imm & 63);
                }
            }
            pub fn $q_cl(&mut self, dst: R) {
                self.one64(OP_GROUP2_EvCL, $group, rr(dst));
            }
        }
    };
}

shifts!(GROUP2_OP_SAR, sarl_i8r, sarl_cl_r, sarq_i8r, sarq_cl_r);
shifts!(GROUP2_OP_SHR, shrl_i8r, shrl_cl_r, shrq_i8r, shrq_cl_r);
shifts!(GROUP2_OP_SHL, shll_i8r, shll_cl_r, shlq_i8r, shlq_cl_r);
shifts!(GROUP2_OP_ROR, rorl_i8r, rorl_cl_r, rorq_i8r, rorq_cl_r);
shifts!(GROUP2_OP_ROL, roll_i8r, roll_cl_r, rolq_i8r, rolq_cl_r);

macro_rules! group3 {
    ($group:expr, $l_r:ident, $q_r:ident, $l_m:ident, $q_m:ident, $w_m:ident, $b_m:ident) => {
        impl X86Assembler {
            pub fn $l_r(&mut self, dst: R) {
                self.one(OP_GROUP3_Ev, $group, rr(dst));
            }
            pub fn $q_r(&mut self, dst: R) {
                self.one64(OP_GROUP3_Ev, $group, rr(dst));
            }
            pub fn $l_m(&mut self, offset: i32, base: R) {
                self.one(OP_GROUP3_Ev, $group, m(base, offset));
            }
            pub fn $q_m(&mut self, offset: i32, base: R) {
                self.one64(OP_GROUP3_Ev, $group, m(base, offset));
            }
            pub fn $w_m(&mut self, offset: i32, base: R) {
                self.prefix(PRE_OPERAND_SIZE);
                self.one(OP_GROUP3_Ev, $group, m(base, offset));
            }
            pub fn $b_m(&mut self, offset: i32, base: R) {
                self.one(OP_GROUP3_Eb, $group, m(base, offset));
            }
        }
    };
}

macro_rules! group3_bi {
    ($group:expr, $l_m:ident, $q_m:ident, $w_m:ident, $b_m:ident) => {
        impl X86Assembler {
            pub fn $l_m(&mut self, offset: i32, base: R, index: R, scale: i32) {
                self.one(OP_GROUP3_Ev, $group, bi(base, index, scale, offset));
            }
            pub fn $q_m(&mut self, offset: i32, base: R, index: R, scale: i32) {
                self.one64(OP_GROUP3_Ev, $group, bi(base, index, scale, offset));
            }
            pub fn $w_m(&mut self, offset: i32, base: R, index: R, scale: i32) {
                self.prefix(PRE_OPERAND_SIZE);
                self.one(OP_GROUP3_Ev, $group, bi(base, index, scale, offset));
            }
            pub fn $b_m(&mut self, offset: i32, base: R, index: R, scale: i32) {
                self.one(OP_GROUP3_Eb, $group, bi(base, index, scale, offset));
            }
        }
    };
}

group3_bi!(GROUP3_OP_NEG, negl_m_bi, negq_m_bi, negw_m_bi, negb_m_bi);
group3_bi!(GROUP3_OP_NOT, notl_m_bi, notq_m_bi, notw_m_bi, notb_m_bi);

group3!(GROUP3_OP_NEG, negl_r, negq_r, negl_m, negq_m, negw_m, negb_m);
group3!(GROUP3_OP_NOT, notl_r, notq_r, notl_m, notq_m, notw_m, notb_m);
group3!(GROUP3_OP_MUL, mull_r, mulq_r, mull_m, mulq_m, mulw_m, mulb_m);
group3!(GROUP3_OP_IMUL, imull_r, imulq_r, imull_m, imulq_m, imulw_m, imulb_m);
group3!(GROUP3_OP_DIV, divl_r, divq_r, divl_m, divq_m, divw_m, divb_m);
group3!(GROUP3_OP_IDIV, idivl_r, idivq_r, idivl_m, idivq_m, idivw_m, idivb_m);

impl X86Assembler {
    pub fn adcq_rr(&mut self, src: R, dst: R) {
        self.one64(OP_ADC_EvGv, src as u8, rr(dst));
    }

    pub fn sbbq_rr(&mut self, src: R, dst: R) {
        self.one64(OP_SBB_EvGv, src as u8, rr(dst));
    }

    pub fn sbbl_ir(&mut self, imm: i32, dst: R) {
        self.group1_ir(false, GROUP1_OP_SBB, None, imm, dst);
    }

    pub fn adcl_ir(&mut self, imm: i32, dst: R) {
        self.group1_ir(false, GROUP1_OP_ADC, None, imm, dst);
    }

    pub fn dec_r(&mut self, dst: R) {
        self.one(OP_GROUP5_Ev, GROUP1_OP_OR, rr(dst));
    }

    pub fn decq_r(&mut self, dst: R) {
        self.one64(OP_GROUP5_Ev, GROUP1_OP_OR, rr(dst));
    }

    pub fn inc_r(&mut self, dst: R) {
        self.one(OP_GROUP5_Ev, GROUP1_OP_ADD, rr(dst));
    }

    pub fn incq_r(&mut self, dst: R) {
        self.one64(OP_GROUP5_Ev, GROUP1_OP_ADD, rr(dst));
    }

    pub fn incq_m(&mut self, offset: i32, base: R) {
        self.one64(OP_GROUP5_Ev, GROUP1_OP_ADD, m(base, offset));
    }

    pub fn illegal_instruction(&mut self) {
        self.put(OP_2BYTE_ESCAPE);
        self.put(OP2_UD2);
    }

    pub fn cmpl_ir_force32(&mut self, imm: i32, dst: R) {
        self.one(OP_GROUP1_EvIz, GROUP1_OP_CMP, rr(dst));
        self.imm32(imm);
    }

    pub fn cmpl_im_force32(&mut self, imm: i32, offset: i32, base: R) {
        self.op(Rex::IfNeeded, NONE, OP_GROUP1_EvIz, GROUP1_OP_CMP, Rm::M32(base as u8, offset));
        self.imm32(imm);
    }

    pub fn cmpw_ir(&mut self, imm: i32, dst: R) {
        self.prefix(PRE_OPERAND_SIZE);
        if can_sign_extend_8_32(imm) {
            self.one(OP_GROUP1_EvIb, GROUP1_OP_CMP, rr(dst));
            self.imm8(imm);
        } else {
            self.one(OP_GROUP1_EvIz, GROUP1_OP_CMP, rr(dst));
            self.imm16(imm);
        }
    }

    pub fn cmpw_rr(&mut self, src: R, dst: R) {
        self.prefix(PRE_OPERAND_SIZE);
        self.one(OP_CMP_EvGv, src as u8, rr(dst));
    }

    pub fn cmpb_ir(&mut self, imm: i32, dst: R) {
        self.one8_group(OP_GROUP1_EbIb, GROUP1_OP_CMP, rr(dst));
        self.imm8(imm);
    }

    pub fn testl_rr(&mut self, src: R, dst: R) {
        self.one(OP_TEST_EvGv, src as u8, rr(dst));
    }

    pub fn testl_i32r(&mut self, imm: i32, dst: R) {
        if dst == R::Eax {
            self.put(OP_TEST_EAXIv);
        } else {
            self.one(OP_GROUP3_EvIz, GROUP3_OP_TEST, rr(dst));
        }
        self.imm32(imm);
    }

    pub fn testl_i32m(&mut self, imm: i32, offset: i32, base: R) {
        self.one(OP_GROUP3_EvIz, GROUP3_OP_TEST, m(base, offset));
        self.imm32(imm);
    }

    pub fn testl_i32m_bi(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
        self.one(OP_GROUP3_EvIz, GROUP3_OP_TEST, bi(base, index, scale, offset));
        self.imm32(imm);
    }

    pub fn testb_rr(&mut self, src: R, dst: R) {
        self.one8(OP_TEST_EbGb, src as u8, rr(dst));
    }

    pub fn testb_im(&mut self, imm: i32, offset: i32, base: R) {
        self.one(OP_GROUP3_EbIb, GROUP3_OP_TEST, m(base, offset));
        self.imm8(imm);
    }

    pub fn testb_im_bi(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
        self.one(OP_GROUP3_EbIb, GROUP3_OP_TEST, bi(base, index, scale, offset));
        self.imm8(imm);
    }

    pub fn testb_i8r(&mut self, imm: i32, dst: R) {
        if dst == R::Eax {
            self.put(OP_TEST_ALIb);
        } else {
            self.one8_group(OP_GROUP3_EbIb, GROUP3_OP_TEST, rr(dst));
        }
        self.imm8(imm);
    }

    pub fn testq_rr(&mut self, src: R, dst: R) {
        self.one64(OP_TEST_EvGv, src as u8, rr(dst));
    }

    pub fn testq_rm(&mut self, src: R, offset: i32, base: R) {
        self.one64(OP_TEST_EvGv, src as u8, m(base, offset));
    }

    pub fn testq_i32r(&mut self, imm: i32, dst: R) {
        if dst == R::Eax {
            self.put(PRE_REX | 8);
            self.put(OP_TEST_EAXIv);
        } else {
            self.one64(OP_GROUP3_EvIz, GROUP3_OP_TEST, rr(dst));
        }
        self.imm32(imm);
    }

    pub fn testq_i32m(&mut self, imm: i32, offset: i32, base: R) {
        self.one64(OP_GROUP3_EvIz, GROUP3_OP_TEST, m(base, offset));
        self.imm32(imm);
    }

    pub fn testq_i32m_bi(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
        self.one64(OP_GROUP3_EvIz, GROUP3_OP_TEST, bi(base, index, scale, offset));
        self.imm32(imm);
    }

    pub fn testw_rr(&mut self, src: R, dst: R) {
        self.prefix(PRE_OPERAND_SIZE);
        self.one(OP_TEST_EvGv, src as u8, rr(dst));
    }

    pub fn testw_im(&mut self, imm: i32, offset: i32, base: R) {
        self.prefix(PRE_OPERAND_SIZE);
        self.one(OP_GROUP3_EvIz, GROUP3_OP_TEST, m(base, offset));
        self.imm16(imm);
    }

    pub fn bt_ir(&mut self, bit_offset: i32, test_value: R) {
        if bit_offset >= 32 {
            self.two64(OP2_GROUP_BT_EvIb, GROUP_BT_OP_BT, rr(test_value));
        } else {
            self.two(OP2_GROUP_BT_EvIb, GROUP_BT_OP_BT, rr(test_value));
        }
        self.imm8(bit_offset);
    }

    pub fn bt_im(&mut self, bit_offset: i32, offset: i32, base: R) {
        self.two(OP2_GROUP_BT_EvIb, GROUP_BT_OP_BT, m(base, offset));
        self.imm8(bit_offset);
    }

    pub fn btw_im(&mut self, bit_offset: i32, offset: i32, base: R) {
        self.two64(OP2_GROUP_BT_EvIb, GROUP_BT_OP_BT, m(base, offset));
        self.imm8(bit_offset);
    }

    pub fn bt_rr(&mut self, bit_offset: R, test_value: R) {
        self.two(OP2_BT_EvEv, bit_offset as u8, rr(test_value));
    }

    pub fn btq_rr(&mut self, bit_offset: R, test_value: R) {
        self.two64(OP2_BT_EvEv, bit_offset as u8, rr(test_value));
    }

    pub fn btrq_rr(&mut self, index: R, dst: R) {
        self.two64(OP2_BTR, index as u8, rr(dst));
    }

    pub fn imull_rr(&mut self, src: R, dst: R) {
        self.two(OP2_IMUL_GvEv, dst as u8, rr(src));
    }

    pub fn imull_mr(&mut self, offset: i32, base: R, dst: R) {
        self.two(OP2_IMUL_GvEv, dst as u8, m(base, offset));
    }

    pub fn imull_i32r(&mut self, src: R, value: i32, dst: R) {
        self.one(OP_IMUL_GvEvIz, dst as u8, rr(src));
        self.imm32(value);
    }

    pub fn imulq_rr(&mut self, src: R, dst: R) {
        self.two64(OP2_IMUL_GvEv, dst as u8, rr(src));
    }

    pub fn imulq_mr(&mut self, offset: i32, base: R, dst: R) {
        self.two64(OP2_IMUL_GvEv, dst as u8, m(base, offset));
    }

    pub fn imulq_i32r(&mut self, src: R, value: i32, dst: R) {
        self.one64(OP_IMUL_GvEvIz, dst as u8, rr(src));
        self.imm32(value);
    }

    pub fn cdq(&mut self) {
        self.put(OP_CDQ);
    }

    pub fn cqo(&mut self) {
        self.put(PRE_REX | 8);
        self.put(OP_CDQ);
    }

    pub fn lzcnt_rr(&mut self, src: R, dst: R) {
        self.prefix(PRE_SSE_F3);
        self.two(OP2_LZCNT, dst as u8, rr(src));
    }

    pub fn lzcnt_mr(&mut self, offset: i32, base: R, dst: R) {
        self.prefix(PRE_SSE_F3);
        self.two(OP2_LZCNT, dst as u8, m(base, offset));
    }

    pub fn lzcntq_rr(&mut self, src: R, dst: R) {
        self.prefix(PRE_SSE_F3);
        self.two64(OP2_LZCNT, dst as u8, rr(src));
    }

    pub fn lzcntq_mr(&mut self, offset: i32, base: R, dst: R) {
        self.prefix(PRE_SSE_F3);
        self.two64(OP2_LZCNT, dst as u8, m(base, offset));
    }

    pub fn bsr_rr(&mut self, src: R, dst: R) {
        self.two(OP2_BSR, dst as u8, rr(src));
    }

    pub fn bsr_mr(&mut self, offset: i32, base: R, dst: R) {
        self.two(OP2_BSR, dst as u8, m(base, offset));
    }

    pub fn bsrq_rr(&mut self, src: R, dst: R) {
        self.two64(OP2_BSR, dst as u8, rr(src));
    }

    pub fn bsrq_mr(&mut self, offset: i32, base: R, dst: R) {
        self.two64(OP2_BSR, dst as u8, m(base, offset));
    }

    pub fn bswapl_r(&mut self, dst: R) {
        self.op_plus_reg(false, E0F, OP2_BSWAP, dst as u8);
    }

    pub fn bswapq_r(&mut self, dst: R) {
        self.op_plus_reg(true, E0F, OP2_BSWAP, dst as u8);
    }

    pub fn tzcnt_rr(&mut self, src: R, dst: R) {
        self.prefix(PRE_SSE_F3);
        self.two(OP2_TZCNT, dst as u8, rr(src));
    }

    pub fn tzcntq_rr(&mut self, src: R, dst: R) {
        self.prefix(PRE_SSE_F3);
        self.two64(OP2_TZCNT, dst as u8, rr(src));
    }

    pub fn bsf_rr(&mut self, src: R, dst: R) {
        self.two(OP2_BSF, dst as u8, rr(src));
    }

    pub fn bsfq_rr(&mut self, src: R, dst: R) {
        self.two64(OP2_BSF, dst as u8, rr(src));
    }

    pub fn popcnt_rr(&mut self, src: R, dst: R) {
        self.prefix(PRE_SSE_F3);
        self.two(OP2_POPCNT, dst as u8, rr(src));
    }

    pub fn popcnt_mr(&mut self, offset: i32, base: R, dst: R) {
        self.prefix(PRE_SSE_F3);
        self.two(OP2_POPCNT, dst as u8, m(base, offset));
    }

    pub fn popcntq_rr(&mut self, src: R, dst: R) {
        self.prefix(PRE_SSE_F3);
        self.two64(OP2_POPCNT, dst as u8, rr(src));
    }

    pub fn popcntq_mr(&mut self, offset: i32, base: R, dst: R) {
        self.prefix(PRE_SSE_F3);
        self.two64(OP2_POPCNT, dst as u8, m(base, offset));
    }

    pub fn rolw_i8r(&mut self, imm: i32, dst: R) {
        self.prefix(PRE_OPERAND_SIZE);
        if imm == 1 {
            self.one(OP_GROUP2_Ev1, GROUP2_OP_ROL, rr(dst));
        } else {
            self.one(OP_GROUP2_EvIb, GROUP2_OP_ROL, rr(dst));
            self.imm8(imm & 15);
        }
    }

    pub fn set_cc_r(&mut self, cond: Condition, dst: R) {
        self.two8_group(OP_SETCC + cond as u8, 0, rr(dst));
    }

    pub fn sete_r(&mut self, dst: R) {
        self.set_cc_r(Condition::E, dst);
    }

    pub fn setz_r(&mut self, dst: R) {
        self.sete_r(dst);
    }

    pub fn setne_r(&mut self, dst: R) {
        self.set_cc_r(Condition::NE, dst);
    }

    pub fn setnz_r(&mut self, dst: R) {
        self.setne_r(dst);
    }

    pub fn setnp_r(&mut self, dst: R) {
        self.set_cc_r(Condition::NP, dst);
    }

    pub fn setp_r(&mut self, dst: R) {
        self.set_cc_r(Condition::P, dst);
    }

    pub fn rep_movsq(&mut self) {
        self.prefix(PRE_SSE_F3);
        self.put(PRE_REX | 8);
        self.put(OP_MOVS_YvXv);
    }

    pub fn rep_stosq(&mut self) {
        self.prefix(PRE_SSE_F3);
        self.put(PRE_REX | 8);
        self.put(OP_STOS_YvEAX);
    }

    pub fn fstps(&mut self, offset: i32, base: R) {
        self.one(OP_ESCAPE_D9, ESCAPE_D9_FSTP_singleReal, m(base, offset));
    }

    pub fn fstpl(&mut self, offset: i32, base: R) {
        self.one(OP_ESCAPE_DD, ESCAPE_DD_FSTP_doubleReal, m(base, offset));
    }

    pub fn xchgl_rr(&mut self, src: R, dst: R) {
        if src == R::Eax {
            self.op_plus_reg(false, NONE, OP_XCHG_EAX, dst as u8);
        } else if dst == R::Eax {
            self.op_plus_reg(false, NONE, OP_XCHG_EAX, src as u8);
        } else {
            self.one(OP_XCHG_EvGv, src as u8, rr(dst));
        }
    }

    pub fn xchgq_rr(&mut self, src: R, dst: R) {
        if src == R::Eax {
            self.op_plus_reg(true, NONE, OP_XCHG_EAX, dst as u8);
        } else if dst == R::Eax {
            self.op_plus_reg(true, NONE, OP_XCHG_EAX, src as u8);
        } else {
            self.one64(OP_XCHG_EvGv, src as u8, rr(dst));
        }
    }

    pub fn xchgb_rm(&mut self, src: R, offset: i32, base: R) {
        self.one8(OP_XCHG_EvGb, src as u8, m(base, offset));
    }

    pub fn xchgb_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.one8(OP_XCHG_EvGb, src as u8, bi(base, index, scale, offset));
    }

    pub fn xchgw_rm(&mut self, src: R, offset: i32, base: R) {
        self.prefix(PRE_OPERAND_SIZE);
        self.one(OP_XCHG_EvGv, src as u8, m(base, offset));
    }

    pub fn xchgw_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.prefix(PRE_OPERAND_SIZE);
        self.one(OP_XCHG_EvGv, src as u8, bi(base, index, scale, offset));
    }

    pub fn xchgl_rm(&mut self, src: R, offset: i32, base: R) {
        self.one(OP_XCHG_EvGv, src as u8, m(base, offset));
    }

    pub fn xchgl_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.one(OP_XCHG_EvGv, src as u8, bi(base, index, scale, offset));
    }

    pub fn xchgq_rm(&mut self, src: R, offset: i32, base: R) {
        self.one64(OP_XCHG_EvGv, src as u8, m(base, offset));
    }

    pub fn xchgq_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.one64(OP_XCHG_EvGv, src as u8, bi(base, index, scale, offset));
    }

    pub fn movl_rr(&mut self, src: R, dst: R) {
        self.one(OP_MOV_EvGv, src as u8, rr(dst));
    }

    pub fn movl_rm(&mut self, src: R, offset: i32, base: R) {
        self.one(OP_MOV_EvGv, src as u8, m(base, offset));
    }

    pub fn movl_rm_disp32(&mut self, src: R, offset: i32, base: R) {
        self.one(OP_MOV_EvGv, src as u8, Rm::M32(base as u8, offset));
    }

    pub fn movl_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.one(OP_MOV_EvGv, src as u8, bi(base, index, scale, offset));
    }

    pub fn movl_m_eax(&mut self, addr: usize) {
        self.put(OP_MOV_EAXOv);
        self.imm64(addr as i64);
    }

    pub fn movl_eax_m(&mut self, addr: usize) {
        self.put(OP_MOV_OvEAX);
        self.imm64(addr as i64);
    }

    pub fn movq_m_eax(&mut self, addr: usize) {
        self.put(PRE_REX | 8);
        self.put(OP_MOV_EAXOv);
        self.imm64(addr as i64);
    }

    pub fn movq_eax_m(&mut self, addr: usize) {
        self.put(PRE_REX | 8);
        self.put(OP_MOV_OvEAX);
        self.imm64(addr as i64);
    }

    pub fn movl_mr(&mut self, offset: i32, base: R, dst: R) {
        self.one(OP_MOV_GvEv, dst as u8, m(base, offset));
    }

    pub fn movl_mr_disp32(&mut self, offset: i32, base: R, dst: R) {
        self.one(OP_MOV_GvEv, dst as u8, Rm::M32(base as u8, offset));
    }

    pub fn movl_mr_disp8(&mut self, offset: i32, base: R, dst: R) {
        self.one(OP_MOV_GvEv, dst as u8, Rm::M8(base as u8, offset));
    }

    pub fn movl_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.one(OP_MOV_GvEv, dst as u8, bi(base, index, scale, offset));
    }

    pub fn movl_mr_addr(&mut self, address: u32, dst: R) {
        self.one(OP_MOV_GvEv, dst as u8, Rm::Addr(address));
    }

    pub fn movl_i32r(&mut self, imm: i32, dst: R) {
        self.op_plus_reg(false, NONE, OP_MOV_EAXIv, dst as u8);
        self.imm32(imm);
    }

    pub fn movl_i32m(&mut self, imm: i32, offset: i32, base: R) {
        self.one(OP_GROUP11_EvIz, GROUP11_MOV, m(base, offset));
        self.imm32(imm);
    }

    pub fn movl_i32m_bi(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
        self.one(OP_GROUP11_EvIz, GROUP11_MOV, bi(base, index, scale, offset));
        self.imm32(imm);
    }

    pub fn movb_i8m(&mut self, imm: i32, offset: i32, base: R) {
        self.one(OP_GROUP11_EvIb, GROUP11_MOV, m(base, offset));
        self.imm8(imm);
    }

    pub fn movb_i8m_bi(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
        self.one(OP_GROUP11_EvIb, GROUP11_MOV, bi(base, index, scale, offset));
        self.imm8(imm);
    }

    pub fn movb_rm(&mut self, src: R, offset: i32, base: R) {
        self.one8(OP_MOV_EbGb, src as u8, m(base, offset));
    }

    pub fn movb_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.one8(OP_MOV_EbGb, src as u8, bi(base, index, scale, offset));
    }

    pub fn movw_rm(&mut self, src: R, offset: i32, base: R) {
        self.prefix(PRE_OPERAND_SIZE);
        self.one(OP_MOV_EvGv, src as u8, m(base, offset));
    }

    pub fn movw_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.prefix(PRE_OPERAND_SIZE);
        self.one(OP_MOV_EvGv, src as u8, bi(base, index, scale, offset));
    }

    pub fn movw_im(&mut self, imm: i32, offset: i32, base: R) {
        self.prefix(PRE_OPERAND_SIZE);
        self.one(OP_GROUP11_EvIz, GROUP11_MOV, m(base, offset));
        self.imm16(imm);
    }

    pub fn movw_im_bi(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
        self.prefix(PRE_OPERAND_SIZE);
        self.one(OP_GROUP11_EvIz, GROUP11_MOV, bi(base, index, scale, offset));
        self.imm16(imm);
    }

    pub fn movq_rr(&mut self, src: R, dst: R) {
        self.one64(OP_MOV_EvGv, src as u8, rr(dst));
    }

    pub fn movq_rm(&mut self, src: R, offset: i32, base: R) {
        self.one64(OP_MOV_EvGv, src as u8, m(base, offset));
    }

    pub fn movq_rm_disp32(&mut self, src: R, offset: i32, base: R) {
        self.one64(OP_MOV_EvGv, src as u8, Rm::M32(base as u8, offset));
    }

    pub fn movq_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.one64(OP_MOV_EvGv, src as u8, bi(base, index, scale, offset));
    }

    pub fn movl_rm_addr(&mut self, src: R, address: u32) {
        self.one(OP_MOV_EvGv, src as u8, Rm::Addr(address));
    }

    pub fn movq_rm_addr(&mut self, src: R, address: u32) {
        self.one64(OP_MOV_EvGv, src as u8, Rm::Addr(address));
    }

    pub fn movq_mr(&mut self, offset: i32, base: R, dst: R) {
        self.one64(OP_MOV_GvEv, dst as u8, m(base, offset));
    }

    pub fn movq_mr_disp32(&mut self, offset: i32, base: R, dst: R) {
        self.one64(OP_MOV_GvEv, dst as u8, Rm::M32(base as u8, offset));
    }

    pub fn movq_mr_disp8(&mut self, offset: i32, base: R, dst: R) {
        self.one64(OP_MOV_GvEv, dst as u8, Rm::M8(base as u8, offset));
    }

    pub fn movq_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.one64(OP_MOV_GvEv, dst as u8, bi(base, index, scale, offset));
    }

    pub fn movq_mr_addr(&mut self, address: u32, dst: R) {
        self.one64(OP_MOV_GvEv, dst as u8, Rm::Addr(address));
    }

    pub fn movq_i32m(&mut self, imm: i32, offset: i32, base: R) {
        self.one64(OP_GROUP11_EvIz, GROUP11_MOV, m(base, offset));
        self.imm32(imm);
    }

    pub fn movq_i32m_bi(&mut self, imm: i32, offset: i32, base: R, index: R, scale: i32) {
        self.one64(OP_GROUP11_EvIz, GROUP11_MOV, bi(base, index, scale, offset));
        self.imm32(imm);
    }

    pub fn movq_i64r(&mut self, imm: i64, dst: R) {
        self.op_plus_reg(true, NONE, OP_MOV_EAXIv, dst as u8);
        self.imm64(imm);
    }

    pub fn mov_i32r(&mut self, imm: i32, dst: R) {
        self.one64(OP_GROUP11_EvIz, GROUP11_MOV, rr(dst));
        self.imm32(imm);
    }

    pub fn movsxdq_rr(&mut self, src: R, dst: R) {
        self.one64(OP_MOVSXD_GvEv, dst as u8, rr(src));
    }

    pub fn movsxdq_mr(&mut self, offset: i32, base: R, dst: R) {
        self.one64(OP_MOVSXD_GvEv, dst as u8, m(base, offset));
    }

    pub fn movsxdq_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.one64(OP_MOVSXD_GvEv, dst as u8, bi(base, index, scale, offset));
    }

    pub fn movzwl_mr(&mut self, offset: i32, base: R, dst: R) {
        self.two(OP2_MOVZX_GvEw, dst as u8, m(base, offset));
    }

    pub fn movzwl_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.two(OP2_MOVZX_GvEw, dst as u8, bi(base, index, scale, offset));
    }

    pub fn movswl_mr(&mut self, offset: i32, base: R, dst: R) {
        self.two(OP2_MOVSX_GvEw, dst as u8, m(base, offset));
    }

    pub fn movswl_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.two(OP2_MOVSX_GvEw, dst as u8, bi(base, index, scale, offset));
    }

    pub fn movswq_mr(&mut self, offset: i32, base: R, dst: R) {
        self.two64(OP2_MOVSX_GvEw, dst as u8, m(base, offset));
    }

    pub fn movswq_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.two64(OP2_MOVSX_GvEw, dst as u8, bi(base, index, scale, offset));
    }

    pub fn movzbl_mr(&mut self, offset: i32, base: R, dst: R) {
        self.two(OP2_MOVZX_GvEb, dst as u8, m(base, offset));
    }

    pub fn movzbl_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.two(OP2_MOVZX_GvEb, dst as u8, bi(base, index, scale, offset));
    }

    pub fn movsbl_mr(&mut self, offset: i32, base: R, dst: R) {
        self.two(OP2_MOVSX_GvEb, dst as u8, m(base, offset));
    }

    pub fn movsbl_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.two(OP2_MOVSX_GvEb, dst as u8, bi(base, index, scale, offset));
    }

    pub fn movsbq_mr(&mut self, offset: i32, base: R, dst: R) {
        self.two64(OP2_MOVSX_GvEb, dst as u8, m(base, offset));
    }

    pub fn movsbq_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.two64(OP2_MOVSX_GvEb, dst as u8, bi(base, index, scale, offset));
    }

    pub fn movzbl_rr(&mut self, src: R, dst: R) {
        self.two8(OP2_MOVZX_GvEb, dst as u8, rr(src));
    }

    pub fn movsbl_rr(&mut self, src: R, dst: R) {
        self.two8(OP2_MOVSX_GvEb, dst as u8, rr(src));
    }

    pub fn movsbq_rr(&mut self, src: R, dst: R) {
        self.two64(OP2_MOVSX_GvEb, dst as u8, rr(src));
    }

    pub fn movzwl_rr(&mut self, src: R, dst: R) {
        self.two(OP2_MOVZX_GvEw, dst as u8, rr(src));
    }

    pub fn movswl_rr(&mut self, src: R, dst: R) {
        self.two(OP2_MOVSX_GvEw, dst as u8, rr(src));
    }

    pub fn movswq_rr(&mut self, src: R, dst: R) {
        self.two64(OP2_MOVSX_GvEw, dst as u8, rr(src));
    }

    pub fn cmovl_rr(&mut self, cond: Condition, src: R, dst: R) {
        self.two(OP2_CMOVCC + cond as u8, dst as u8, rr(src));
    }

    pub fn cmovl_mr(&mut self, cond: Condition, offset: i32, base: R, dst: R) {
        self.two(OP2_CMOVCC + cond as u8, dst as u8, m(base, offset));
    }

    pub fn cmovl_mr_bi(&mut self, cond: Condition, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.two(OP2_CMOVCC + cond as u8, dst as u8, bi(base, index, scale, offset));
    }

    pub fn cmovel_rr(&mut self, src: R, dst: R) {
        self.cmovl_rr(Condition::E, src, dst);
    }

    pub fn cmovnel_rr(&mut self, src: R, dst: R) {
        self.cmovl_rr(Condition::NE, src, dst);
    }

    pub fn cmovpl_rr(&mut self, src: R, dst: R) {
        self.cmovl_rr(Condition::P, src, dst);
    }

    pub fn cmovnpl_rr(&mut self, src: R, dst: R) {
        self.cmovl_rr(Condition::NP, src, dst);
    }

    pub fn cmovq_rr(&mut self, cond: Condition, src: R, dst: R) {
        self.two64(OP2_CMOVCC + cond as u8, dst as u8, rr(src));
    }

    pub fn cmovq_mr(&mut self, cond: Condition, offset: i32, base: R, dst: R) {
        self.two64(OP2_CMOVCC + cond as u8, dst as u8, m(base, offset));
    }

    pub fn cmovq_mr_bi(&mut self, cond: Condition, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.two64(OP2_CMOVCC + cond as u8, dst as u8, bi(base, index, scale, offset));
    }

    pub fn cmoveq_rr(&mut self, src: R, dst: R) {
        self.cmovq_rr(Condition::E, src, dst);
    }

    pub fn cmovneq_rr(&mut self, src: R, dst: R) {
        self.cmovq_rr(Condition::NE, src, dst);
    }

    pub fn cmovpq_rr(&mut self, src: R, dst: R) {
        self.cmovq_rr(Condition::P, src, dst);
    }

    pub fn cmovnpq_rr(&mut self, src: R, dst: R) {
        self.cmovq_rr(Condition::NP, src, dst);
    }

    pub fn leal_mr(&mut self, offset: i32, base: R, dst: R) {
        self.one(OP_LEA, dst as u8, m(base, offset));
    }

    pub fn leal_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.one(OP_LEA, dst as u8, bi(base, index, scale, offset));
    }

    pub fn leaq_mr(&mut self, offset: i32, base: R, dst: R) {
        self.one64(OP_LEA, dst as u8, m(base, offset));
    }

    pub fn leaq_mr_disp32(&mut self, offset: i32, base: R, dst: R) {
        self.one64(OP_LEA, dst as u8, Rm::M32(base as u8, offset));
    }

    pub fn leaq_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: R) {
        self.one64(OP_LEA, dst as u8, bi(base, index, scale, offset));
    }

    pub fn leaq_rip(&mut self, dst: R) {
        self.one64(OP_LEA, dst as u8, Rm::Rip);
    }

    pub fn movq_rip(&mut self, dst: R) {
        self.one64(OP_MOV_GvEv, dst as u8, Rm::Rip);
    }

    pub fn cmpq_rip(&mut self, left: R) {
        self.one64(OP_CMP_GvEv, left as u8, Rm::Rip);
    }

    fn sse_rip(&mut self, prefix: u8, opcode: u8, dst: X) {
        self.prefix(prefix);
        self.two(opcode, dst as u8, Rm::Rip);
    }

    pub fn movsd_rip(&mut self, dst: X) {
        self.sse_rip(PRE_SSE_F2, OP2_MOVSD_VsdWsd, dst);
    }

    pub fn addsd_rip(&mut self, dst: X) {
        self.sse_rip(PRE_SSE_F2, OP2_ADDSD_VsdWsd, dst);
    }

    pub fn subsd_rip(&mut self, dst: X) {
        self.sse_rip(PRE_SSE_F2, OP2_SUBSD_VsdWsd, dst);
    }

    pub fn mulsd_rip(&mut self, dst: X) {
        self.sse_rip(PRE_SSE_F2, OP2_MULSD_VsdWsd, dst);
    }

    pub fn divsd_rip(&mut self, dst: X) {
        self.sse_rip(PRE_SSE_F2, OP2_DIVSD_VsdWsd, dst);
    }

    pub fn call(&mut self) -> AssemblerLabel {
        self.put(OP_CALL_rel32);
        self.immediate_rel32()
    }

    pub fn call_r(&mut self, dst: R) -> AssemblerLabel {
        self.one(OP_GROUP5_Ev, GROUP5_OP_CALLN, rr(dst));
        self.buffer.label()
    }

    pub fn call_m(&mut self, offset: i32, base: R) {
        self.one(OP_GROUP5_Ev, GROUP5_OP_CALLN, m(base, offset));
    }

    pub fn jmp(&mut self) -> AssemblerLabel {
        self.put(OP_JMP_rel32);
        let end = self.immediate_rel32();
        self.did_emit_jump(end, X86JumpKind::Unconditional, 0)
    }

    pub fn jmp_r(&mut self, dst: R) -> AssemblerLabel {
        self.one(OP_GROUP5_Ev, GROUP5_OP_JMPN, rr(dst));
        self.buffer.label()
    }

    pub fn jmp_m(&mut self, offset: i32, base: R) {
        self.one(OP_GROUP5_Ev, GROUP5_OP_JMPN, m(base, offset));
    }

    pub fn jmp_m_bi(&mut self, offset: i32, base: R, index: R, scale: i32) {
        self.one(OP_GROUP5_Ev, GROUP5_OP_JMPN, bi(base, index, scale, offset));
    }

    pub fn j_cc(&mut self, cond: Condition) -> AssemblerLabel {
        self.put(OP_2BYTE_ESCAPE);
        self.put(OP2_JCC_rel32 + cond as u8);
        let end = self.immediate_rel32();
        self.did_emit_jump(end, X86JumpKind::Conditional, cond as u8)
    }

    pub fn jne(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::NE)
    }

    pub fn jnz(&mut self) -> AssemblerLabel {
        self.jne()
    }

    pub fn je(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::E)
    }

    pub fn jz(&mut self) -> AssemblerLabel {
        self.je()
    }

    pub fn jl(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::L)
    }

    pub fn jb(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::B)
    }

    pub fn jle(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::LE)
    }

    pub fn jbe(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::BE)
    }

    pub fn jge(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::GE)
    }

    pub fn jg(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::G)
    }

    pub fn ja(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::A)
    }

    pub fn jae(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::AE)
    }

    pub fn jo(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::O)
    }

    pub fn jnp(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::NP)
    }

    pub fn jp(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::P)
    }

    pub fn js(&mut self) -> AssemblerLabel {
        self.j_cc(Condition::S)
    }

    fn sse(&mut self, prefix: u8, esc: &[u8], w: bool, opcode: u8, reg: u8, rm: Rm) {
        if prefix != PRE_SSE_00 {
            self.prefix(prefix);
        }
        self.op(if w { Rex::W } else { Rex::IfNeeded }, esc, opcode, reg, rm);
    }
}

macro_rules! sse_scalar {
    ($prefix:expr, $opcode:expr, $rr:ident, $mr:ident, $mr_bi:ident) => {
        impl X86Assembler {
            pub fn $rr(&mut self, src: X, dst: X) {
                self.sse($prefix, E0F, false, $opcode, dst as u8, xr(src));
            }
            pub fn $mr(&mut self, offset: i32, base: R, dst: X) {
                self.sse($prefix, E0F, false, $opcode, dst as u8, m(base, offset));
            }
            pub fn $mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: X) {
                self.sse($prefix, E0F, false, $opcode, dst as u8, bi(base, index, scale, offset));
            }
        }
    };
}

sse_scalar!(PRE_SSE_F2, OP2_ADDSD_VsdWsd, addsd_rr, addsd_mr, addsd_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_ADDSD_VsdWsd, addss_rr, addss_mr, addss_mr_bi);
sse_scalar!(PRE_SSE_F2, OP2_SUBSD_VsdWsd, subsd_rr, subsd_mr, subsd_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_SUBSD_VsdWsd, subss_rr, subss_mr, subss_mr_bi);
sse_scalar!(PRE_SSE_F2, OP2_MULSD_VsdWsd, mulsd_rr, mulsd_mr, mulsd_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_MULSD_VsdWsd, mulss_rr, mulss_mr, mulss_mr_bi);
sse_scalar!(PRE_SSE_F2, OP2_DIVSD_VsdWsd, divsd_rr, divsd_mr, divsd_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_DIVSD_VsdWsd, divss_rr, divss_mr, divss_mr_bi);
sse_scalar!(PRE_SSE_F2, OP2_MINSD_VsdWsd, minsd_rr, minsd_mr, minsd_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_MINSD_VsdWsd, minss_rr, minss_mr, minss_mr_bi);
sse_scalar!(PRE_SSE_F2, OP2_MAXSD_VsdWsd, maxsd_rr, maxsd_mr, maxsd_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_MAXSD_VsdWsd, maxss_rr, maxss_mr, maxss_mr_bi);
sse_scalar!(PRE_SSE_F2, OP2_SQRTSD_VsdWsd, sqrtsd_rr, sqrtsd_mr, sqrtsd_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_SQRTSD_VsdWsd, sqrtss_rr, sqrtss_mr, sqrtss_mr_bi);
sse_scalar!(PRE_SSE_F2, OP2_CVTSD2SS_VsdWsd, cvtsd2ss_rr, cvtsd2ss_mr, cvtsd2ss_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_CVTSD2SS_VsdWsd, cvtss2sd_rr, cvtss2sd_mr, cvtss2sd_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_UCOMISD_VsdWsd, ucomisd_rr, ucomisd_mr, ucomisd_mr_bi);
sse_scalar!(PRE_SSE_00, OP2_UCOMISD_VsdWsd, ucomiss_rr, ucomiss_mr, ucomiss_mr_bi);
sse_scalar!(PRE_SSE_F2, OP2_MOVSD_VsdWsd, movsd_rr, movsd_mr, movsd_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_MOVSD_VsdWsd, movss_rr, movss_mr, movss_mr_bi);
sse_scalar!(PRE_SSE_00, OP2_MOVSD_VsdWsd, movups_rr, movups_mr, movups_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_MOVDQA_VdqWdq, movdqu_rr, movdqu_mr, movdqu_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_MOVDQA_VdqWdq, movdqa_rr, movdqa_mr, movdqa_mr_bi);
sse_scalar!(PRE_SSE_00, OP2_MOVAPS_VpsWps, movaps_rr, movaps_mr, movaps_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_MOVAPS_VpsWps, movapd_rr, movapd_mr, movapd_mr_bi);
sse_scalar!(PRE_SSE_00, OP2_ANDPS_VpsWps, andps_rr, andps_mr, andps_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_ANDPS_VpsWps, andpd_rr, andpd_mr, andpd_mr_bi);
sse_scalar!(PRE_SSE_00, OP2_ANDNPS_VpsWps, andnps_rr, andnps_mr, andnps_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_ANDNPS_VpsWps, andnpd_rr, andnpd_mr, andnpd_mr_bi);
sse_scalar!(PRE_SSE_00, OP2_ORPS_VpsWps, orps_rr, orps_mr, orps_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_ORPS_VpsWps, orpd_rr, orpd_mr, orpd_mr_bi);
sse_scalar!(PRE_SSE_00, OP2_XORPS_VpsWps, xorps_rr, xorps_mr, xorps_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_XORPS_VpsWps, xorpd_rr, xorpd_mr, xorpd_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_POR_VdqWdq, por_rr, por_mr, por_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_PAND_VdqWdq, pand_rr, pand_mr, pand_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_PXOR_VdqWdq, pxor_rr, pxor_mr, pxor_mr_bi);
sse_scalar!(PRE_SSE_66, 0x74, pcmpeqb_rr, pcmpeqb_mr, pcmpeqb_mr_bi);
sse_scalar!(PRE_SSE_66, 0x75, pcmpeqw_rr, pcmpeqw_mr, pcmpeqw_mr_bi);
sse_scalar!(PRE_SSE_66, 0x76, pcmpeqd_rr, pcmpeqd_mr, pcmpeqd_mr_bi);
sse_scalar!(PRE_SSE_66, 0x64, pcmpgtb_rr, pcmpgtb_mr, pcmpgtb_mr_bi);
sse_scalar!(PRE_SSE_66, 0x65, pcmpgtw_rr, pcmpgtw_mr, pcmpgtw_mr_bi);
sse_scalar!(PRE_SSE_66, 0x66, pcmpgtd_rr, pcmpgtd_mr, pcmpgtd_mr_bi);
sse_scalar!(PRE_SSE_00, 0x58, addps_rr, addps_mr, addps_mr_bi);
sse_scalar!(PRE_SSE_66, 0x58, addpd_rr, addpd_mr, addpd_mr_bi);
sse_scalar!(PRE_SSE_00, 0x5C, subps_rr, subps_mr, subps_mr_bi);
sse_scalar!(PRE_SSE_66, 0x5C, subpd_rr, subpd_mr, subpd_mr_bi);
sse_scalar!(PRE_SSE_00, 0x59, mulps_rr, mulps_mr, mulps_mr_bi);
sse_scalar!(PRE_SSE_66, 0x59, mulpd_rr, mulpd_mr, mulpd_mr_bi);
sse_scalar!(PRE_SSE_00, 0x5E, divps_rr, divps_mr, divps_mr_bi);
sse_scalar!(PRE_SSE_66, 0x5E, divpd_rr, divpd_mr, divpd_mr_bi);
sse_scalar!(PRE_SSE_00, 0x51, sqrtps_rr, sqrtps_mr, sqrtps_mr_bi);
sse_scalar!(PRE_SSE_66, 0x51, sqrtpd_rr, sqrtpd_mr, sqrtpd_mr_bi);
sse_scalar!(PRE_SSE_00, 0x5D, minps_rr, minps_mr, minps_mr_bi);
sse_scalar!(PRE_SSE_66, 0x5D, minpd_rr, minpd_mr, minpd_mr_bi);
sse_scalar!(PRE_SSE_00, 0x5F, maxps_rr, maxps_mr, maxps_mr_bi);
sse_scalar!(PRE_SSE_66, 0x5F, maxpd_rr, maxpd_mr, maxpd_mr_bi);
sse_scalar!(PRE_SSE_66, 0xFC, paddb_rr, paddb_mr, paddb_mr_bi);
sse_scalar!(PRE_SSE_66, 0xFD, paddw_rr, paddw_mr, paddw_mr_bi);
sse_scalar!(PRE_SSE_66, 0xFE, paddd_rr, paddd_mr, paddd_mr_bi);
sse_scalar!(PRE_SSE_66, 0xD4, paddq_rr, paddq_mr, paddq_mr_bi);
sse_scalar!(PRE_SSE_66, 0xF8, psubb_rr, psubb_mr, psubb_mr_bi);
sse_scalar!(PRE_SSE_66, 0xF9, psubw_rr, psubw_mr, psubw_mr_bi);
sse_scalar!(PRE_SSE_66, 0xFA, psubd_rr, psubd_mr, psubd_mr_bi);
sse_scalar!(PRE_SSE_66, 0xFB, psubq_rr, psubq_mr, psubq_mr_bi);
sse_scalar!(PRE_SSE_66, 0xD5, pmullw_rr, pmullw_mr, pmullw_mr_bi);
sse_scalar!(PRE_SSE_66, 0xEC, paddsb_rr, paddsb_mr, paddsb_mr_bi);
sse_scalar!(PRE_SSE_66, 0xDC, paddusb_rr, paddusb_mr, paddusb_mr_bi);
sse_scalar!(PRE_SSE_66, 0xED, paddsw_rr, paddsw_mr, paddsw_mr_bi);
sse_scalar!(PRE_SSE_66, 0xDD, paddusw_rr, paddusw_mr, paddusw_mr_bi);
sse_scalar!(PRE_SSE_66, 0xE8, psubsb_rr, psubsb_mr, psubsb_mr_bi);
sse_scalar!(PRE_SSE_66, 0xD8, psubusb_rr, psubusb_mr, psubusb_mr_bi);
sse_scalar!(PRE_SSE_66, 0xE9, psubsw_rr, psubsw_mr, psubsw_mr_bi);
sse_scalar!(PRE_SSE_66, 0xD9, psubusw_rr, psubusw_mr, psubusw_mr_bi);
sse_scalar!(PRE_SSE_66, 0xEE, pmaxsw_rr, pmaxsw_mr, pmaxsw_mr_bi);
sse_scalar!(PRE_SSE_66, 0xDE, pmaxub_rr, pmaxub_mr, pmaxub_mr_bi);
sse_scalar!(PRE_SSE_66, 0xEA, pminsw_rr, pminsw_mr, pminsw_mr_bi);
sse_scalar!(PRE_SSE_66, 0xDA, pminub_rr, pminub_mr, pminub_mr_bi);
sse_scalar!(PRE_SSE_66, 0xE0, pavgb_rr, pavgb_mr, pavgb_mr_bi);
sse_scalar!(PRE_SSE_66, 0xE3, pavgw_rr, pavgw_mr, pavgw_mr_bi);
sse_scalar!(PRE_SSE_66, 0x60, punpcklbw_rr, punpcklbw_mr, punpcklbw_mr_bi);
sse_scalar!(PRE_SSE_66, 0x61, punpcklwd_rr, punpcklwd_mr, punpcklwd_mr_bi);
sse_scalar!(PRE_SSE_66, 0x62, punpckldq_rr, punpckldq_mr, punpckldq_mr_bi);
sse_scalar!(PRE_SSE_66, 0x6C, punpcklqdq_rr, punpcklqdq_mr, punpcklqdq_mr_bi);
sse_scalar!(PRE_SSE_66, 0x63, packsswb_rr, packsswb_mr, packsswb_mr_bi);
sse_scalar!(PRE_SSE_66, 0x67, packuswb_rr, packuswb_mr, packuswb_mr_bi);
sse_scalar!(PRE_SSE_66, 0x6B, packssdw_rr, packssdw_mr, packssdw_mr_bi);
sse_scalar!(PRE_SSE_66, OP2_UNPCKLPD_VpdWpd, unpcklpd_rr, unpcklpd_mr, unpcklpd_mr_bi);
sse_scalar!(PRE_SSE_F2, OP2_MOVDDUP_VqWq, movddup_rr, movddup_mr, movddup_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_MOVSHDUP_VqWq, movshdup_rr, movshdup_mr, movshdup_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_MOVSLDUP_VqWq, movsldup_rr, movsldup_mr, movsldup_mr_bi);
sse_scalar!(PRE_SSE_00, OP2_MOVHLPS_VqUq, movhlps_rr, movhlps_mr, movhlps_mr_bi);
sse_scalar!(PRE_SSE_00, OP2_MOVLHPS_VqUq, movlhps_rr, movlhps_mr, movlhps_mr_bi);
sse_scalar!(PRE_SSE_00, OP2_CVTDQ2PS_VsdWsd, cvtdq2ps_rr, cvtdq2ps_mr, cvtdq2ps_mr_bi);
sse_scalar!(PRE_SSE_F3, OP2_CVTTPD2DQ_VdqWdq, cvtdq2pd_rr, cvtdq2pd_mr, cvtdq2pd_mr_bi);
sse_scalar!(PRE_SSE_00, 0x5A, cvtps2pd_rr, cvtps2pd_mr, cvtps2pd_mr_bi);
sse_scalar!(PRE_SSE_66, 0x5A, cvtpd2ps_rr, cvtpd2ps_mr, cvtpd2ps_mr_bi);
sse_scalar!(PRE_SSE_66, 0xF5, pmaddwd_rr, pmaddwd_mr, pmaddwd_mr_bi);
sse_scalar!(PRE_SSE_66, 0xF4, pmuludq_rr, pmuludq_mr, pmuludq_mr_bi);

macro_rules! sse38 {
    ($opcode:expr, $rr:ident) => {
        impl X86Assembler {
            pub fn $rr(&mut self, src: X, dst: X) {
                self.sse(PRE_SSE_66, E38, false, $opcode, dst as u8, xr(src));
            }
        }
    };
}

sse38!(OP3_PSHUFB_VdqWdq, pshufb_rr);
sse38!(0x1C, pabsb_rr);
sse38!(0x1D, pabsw_rr);
sse38!(0x1E, pabsd_rr);
sse38!(0x40, pmulld_rr);
sse38!(0x29, pcmpeqq_rr);
sse38!(0x37, pcmpgtq_rr);
sse38!(0x38, pminsb_rr);
sse38!(0x39, pminsd_rr);
sse38!(0x3A, pminuw_rr);
sse38!(0x3B, pminud_rr);
sse38!(0x3C, pmaxsb_rr);
sse38!(0x3D, pmaxsd_rr);
sse38!(0x3E, pmaxuw_rr);
sse38!(0x3F, pmaxud_rr);
sse38!(0x2B, packusdw_rr);
sse38!(0x20, pmovsxbw);
sse38!(0x30, pmovzxbw);
sse38!(0x23, pmovsxwd);
sse38!(0x33, pmovzxwd);
sse38!(0x25, pmovsxdq);
sse38!(0x35, pmovzxdq);
sse38!(OP3_PTEST_VdqWdq, ptest_rr);

impl X86Assembler {
    pub fn cvtsi2sd_rr(&mut self, src: R, dst: X) {
        self.sse(PRE_SSE_F2, E0F, false, OP2_CVTSI2SD_VsdEd, dst as u8, rr(src));
    }

    pub fn cvtsi2ss_rr(&mut self, src: R, dst: X) {
        self.sse(PRE_SSE_F3, E0F, false, OP2_CVTSI2SD_VsdEd, dst as u8, rr(src));
    }

    pub fn cvtsi2sdq_rr(&mut self, src: R, dst: X) {
        self.sse(PRE_SSE_F2, E0F, true, OP2_CVTSI2SD_VsdEd, dst as u8, rr(src));
    }

    pub fn cvtsi2ssq_rr(&mut self, src: R, dst: X) {
        self.sse(PRE_SSE_F3, E0F, true, OP2_CVTSI2SD_VsdEd, dst as u8, rr(src));
    }

    pub fn cvtsi2sdq_mr(&mut self, offset: i32, base: R, dst: X) {
        self.sse(PRE_SSE_F2, E0F, true, OP2_CVTSI2SD_VsdEd, dst as u8, m(base, offset));
    }

    pub fn cvtsi2ssq_mr(&mut self, offset: i32, base: R, dst: X) {
        self.sse(PRE_SSE_F3, E0F, true, OP2_CVTSI2SD_VsdEd, dst as u8, m(base, offset));
    }

    pub fn cvtsi2sd_mr(&mut self, offset: i32, base: R, dst: X) {
        self.sse(PRE_SSE_F2, E0F, false, OP2_CVTSI2SD_VsdEd, dst as u8, m(base, offset));
    }

    pub fn cvtsi2ss_mr(&mut self, offset: i32, base: R, dst: X) {
        self.sse(PRE_SSE_F3, E0F, false, OP2_CVTSI2SD_VsdEd, dst as u8, m(base, offset));
    }

    pub fn cvttsd2si_rr(&mut self, src: X, dst: R) {
        self.sse(PRE_SSE_F2, E0F, false, OP2_CVTTSD2SI_GdWsd, dst as u8, xr(src));
    }

    pub fn cvttss2si_rr(&mut self, src: X, dst: R) {
        self.sse(PRE_SSE_F3, E0F, false, OP2_CVTTSD2SI_GdWsd, dst as u8, xr(src));
    }

    pub fn cvttsd2siq_rr(&mut self, src: X, dst: R) {
        self.sse(PRE_SSE_F2, E0F, true, OP2_CVTTSD2SI_GdWsd, dst as u8, xr(src));
    }

    pub fn cvttss2siq_rr(&mut self, src: X, dst: R) {
        self.sse(PRE_SSE_F3, E0F, true, OP2_CVTTSD2SI_GdWsd, dst as u8, xr(src));
    }

    pub fn cvttps2dq_rr(&mut self, src: X, dst: X) {
        self.sse(PRE_SSE_F3, E0F, false, OP2_CVTDQ2PS_VsdWsd, dst as u8, xr(src));
    }

    pub fn movd_rr_xr(&mut self, src: X, dst: R) {
        self.sse(PRE_SSE_66, E0F, false, OP2_MOVD_EdVd, src as u8, rr(dst));
    }

    pub fn movd_rr_rx(&mut self, src: R, dst: X) {
        self.sse(PRE_SSE_66, E0F, false, OP2_MOVD_VdEd, dst as u8, rr(src));
    }

    pub fn movq_rr_xr(&mut self, src: X, dst: R) {
        self.sse(PRE_SSE_66, E0F, true, OP2_MOVD_EdVd, src as u8, rr(dst));
    }

    pub fn movq_rr_rx(&mut self, src: R, dst: X) {
        self.sse(PRE_SSE_66, E0F, true, OP2_MOVD_VdEd, dst as u8, rr(src));
    }

    pub fn movmskpd_rr(&mut self, src: X, dst: R) {
        self.sse(PRE_SSE_66, E0F, false, OP2_MOVMSKPD_VdEd, dst as u8, xr(src));
    }

    pub fn movmskps_rr(&mut self, src: X, dst: R) {
        self.sse(PRE_SSE_00, E0F, false, OP2_MOVMSKPD_VdEd, dst as u8, xr(src));
    }

    pub fn pmovmskb_rr(&mut self, src: X, dst: R) {
        self.sse(PRE_SSE_66, E0F, false, OP2_PMOVMSKB_GdqpUdq, dst as u8, xr(src));
    }

    pub fn movsd_rm(&mut self, src: X, offset: i32, base: R) {
        self.sse(PRE_SSE_F2, E0F, false, OP2_MOVSD_WsdVsd, src as u8, m(base, offset));
    }

    pub fn movsd_rm_bi(&mut self, src: X, offset: i32, base: R, index: R, scale: i32) {
        self.sse(PRE_SSE_F2, E0F, false, OP2_MOVSD_WsdVsd, src as u8, bi(base, index, scale, offset));
    }

    pub fn movss_rm(&mut self, src: X, offset: i32, base: R) {
        self.sse(PRE_SSE_F3, E0F, false, OP2_MOVSD_WsdVsd, src as u8, m(base, offset));
    }

    pub fn movss_rm_bi(&mut self, src: X, offset: i32, base: R, index: R, scale: i32) {
        self.sse(PRE_SSE_F3, E0F, false, OP2_MOVSD_WsdVsd, src as u8, bi(base, index, scale, offset));
    }

    pub fn movups_rm(&mut self, src: X, offset: i32, base: R) {
        self.sse(PRE_SSE_00, E0F, false, OP2_MOVSD_WsdVsd, src as u8, m(base, offset));
    }

    pub fn movups_rm_bi(&mut self, src: X, offset: i32, base: R, index: R, scale: i32) {
        self.sse(PRE_SSE_00, E0F, false, OP2_MOVSD_WsdVsd, src as u8, bi(base, index, scale, offset));
    }

    pub fn movdqu_rm(&mut self, src: X, offset: i32, base: R) {
        self.sse(PRE_SSE_F3, E0F, false, 0x7F, src as u8, m(base, offset));
    }

    pub fn movaps_rm(&mut self, src: X, offset: i32, base: R) {
        self.sse(PRE_SSE_00, E0F, false, OP2_MOVAPS_WpsVps, src as u8, m(base, offset));
    }

    pub fn pshufd_i8rr(&mut self, control: u8, src: X, dst: X) {
        self.sse(PRE_SSE_66, E0F, false, OP2_PSHUFD_VdqWdqIb, dst as u8, xr(src));
        self.imm8(control as i32);
    }

    pub fn pshuflw_i8rr(&mut self, control: u8, src: X, dst: X) {
        self.sse(PRE_SSE_F2, E0F, false, OP2_PSHUFD_VdqWdqIb, dst as u8, xr(src));
        self.imm8(control as i32);
    }

    pub fn pshufhw_i8rr(&mut self, control: u8, src: X, dst: X) {
        self.sse(PRE_SSE_F3, E0F, false, OP2_PSHUFD_VdqWdqIb, dst as u8, xr(src));
        self.imm8(control as i32);
    }

    pub fn shufps_i8rr(&mut self, control: u8, src: X, dst: X) {
        self.sse(PRE_SSE_00, E0F, false, OP2_SHUFPS_VpdWpdIb, dst as u8, xr(src));
        self.imm8(control as i32);
    }

    pub fn shufpd_i8rr(&mut self, control: u8, src: X, dst: X) {
        self.sse(PRE_SSE_66, E0F, false, OP2_SHUFPS_VpdWpdIb, dst as u8, xr(src));
        self.imm8(control as i32);
    }

    pub fn palignr_i8rr(&mut self, imm: u8, src: X, dst: X) {
        self.sse(PRE_SSE_66, E3A, false, OP3_PALIGNR_VdqWdqIb, dst as u8, xr(src));
        self.imm8(imm as i32);
    }

    pub fn pblendw_i8rr(&mut self, imm: u8, src: X, dst: X) {
        self.sse(PRE_SSE_66, E3A, false, OP3_VPBLENDW_VxHxWxIb, dst as u8, xr(src));
        self.imm8(imm as i32);
    }

    fn shift_imm(&mut self, opcode: u8, group: u8, imm: i32, dst: X) {
        self.sse(PRE_SSE_66, E0F, false, opcode, group, xr(dst));
        self.imm8(imm);
    }

    pub fn psllq_i8r(&mut self, imm: i32, dst: X) {
        self.shift_imm(OP2_PSLLQ_UdqIb, GROUP14_OP_PSLLQ, imm, dst);
    }

    pub fn psrlq_i8r(&mut self, imm: i32, dst: X) {
        self.shift_imm(OP2_PSLLQ_UdqIb, GROUP14_OP_PSRLQ, imm, dst);
    }

    pub fn pslldq_i8r(&mut self, imm: i32, dst: X) {
        self.shift_imm(OP2_PSLLQ_UdqIb, GROUP14_OP_PSLLDQ, imm, dst);
    }

    pub fn psrldq_i8r(&mut self, imm: i32, dst: X) {
        self.shift_imm(OP2_PSLLQ_UdqIb, 3, imm, dst);
    }

    pub fn pslld_i8r(&mut self, imm: i32, dst: X) {
        self.shift_imm(OP2_PSLLD_UdqIb, GROUP14_OP_PSLLQ, imm, dst);
    }

    pub fn psrld_i8r(&mut self, imm: i32, dst: X) {
        self.shift_imm(OP2_PSLLD_UdqIb, GROUP14_OP_PSRLQ, imm, dst);
    }

    pub fn psrad_i8r(&mut self, imm: i32, dst: X) {
        self.shift_imm(OP2_PSLLD_UdqIb, GROUP14_OP_PSRAQ, imm, dst);
    }

    pub fn psllw_i8r(&mut self, imm: i32, dst: X) {
        self.shift_imm(OP2_PSLLW_UdqIb, GROUP14_OP_PSLLQ, imm, dst);
    }

    pub fn psrlw_i8r(&mut self, imm: i32, dst: X) {
        self.shift_imm(OP2_PSLLW_UdqIb, GROUP14_OP_PSRLQ, imm, dst);
    }

    pub fn psraw_i8r(&mut self, imm: i32, dst: X) {
        self.shift_imm(OP2_PSLLW_UdqIb, GROUP14_OP_PSRAQ, imm, dst);
    }

    pub fn roundss_rr(&mut self, src: X, dst: X, rounding: RoundingType) {
        self.sse(PRE_SSE_66, E3A, false, OP3_ROUNDSS_VssWssIb, dst as u8, xr(src));
        self.imm8(rounding as i32);
    }

    pub fn roundss_mr(&mut self, offset: i32, base: R, dst: X, rounding: RoundingType) {
        self.sse(PRE_SSE_66, E3A, false, OP3_ROUNDSS_VssWssIb, dst as u8, m(base, offset));
        self.imm8(rounding as i32);
    }

    pub fn roundsd_rr(&mut self, src: X, dst: X, rounding: RoundingType) {
        self.sse(PRE_SSE_66, E3A, false, OP3_ROUNDSD_VsdWsdIb, dst as u8, xr(src));
        self.imm8(rounding as i32);
    }

    pub fn roundsd_mr(&mut self, offset: i32, base: R, dst: X, rounding: RoundingType) {
        self.sse(PRE_SSE_66, E3A, false, OP3_ROUNDSD_VsdWsdIb, dst as u8, m(base, offset));
        self.imm8(rounding as i32);
    }

    pub fn roundps_rr(&mut self, src: X, dst: X, rounding: RoundingType) {
        self.sse(PRE_SSE_66, E3A, false, OP3_ROUNDPS_VpsWpsIb, dst as u8, xr(src));
        self.imm8(rounding as i32);
    }

    pub fn roundpd_rr(&mut self, src: X, dst: X, rounding: RoundingType) {
        self.sse(PRE_SSE_66, E3A, false, OP3_ROUNDPD_VpdWpdIb, dst as u8, xr(src));
        self.imm8(rounding as i32);
    }

    pub fn pinsrb_i8rr(&mut self, lane: u8, rn: R, vd: X) {
        self.sse(PRE_SSE_66, E3A, false, OP3_PINSRB_VdqRdqpIb, vd as u8, rr(rn));
        self.imm8(lane as i32);
    }

    pub fn pinsrw_i8rr(&mut self, lane: u8, rn: R, vd: X) {
        self.sse(PRE_SSE_66, E0F, false, OP2_PINSRW_VdqRdqp, vd as u8, rr(rn));
        self.imm8(lane as i32);
    }

    pub fn pinsrd_i8rr(&mut self, lane: u8, rn: R, vd: X) {
        self.sse(PRE_SSE_66, E3A, false, OP3_PINSRD_VdqEdIb, vd as u8, rr(rn));
        self.imm8(lane as i32);
    }

    pub fn pinsrq_i8rr(&mut self, lane: u8, rn: R, vd: X) {
        self.sse(PRE_SSE_66, E3A, true, OP3_PINSRD_VdqEdIb, vd as u8, rr(rn));
        self.imm8(lane as i32);
    }

    pub fn insertps_i8rr(&mut self, control: u8, src: X, dst: X) {
        self.sse(PRE_SSE_66, E3A, false, OP3_INSERTPS_VpsUpsIb, dst as u8, xr(src));
        self.imm8(control as i32);
    }

    pub fn pextrb_i8rr(&mut self, lane: u8, vn: X, rd: R) {
        self.sse(PRE_SSE_66, E3A, false, OP3_PEXTRB_MbVdqIb, vn as u8, rr(rd));
        self.imm8(lane as i32);
    }

    pub fn pextrw_i8rr(&mut self, lane: u8, vn: X, rd: R) {
        self.sse(PRE_SSE_66, E3A, false, OP3_PEXTRW_MwVdqIb, vn as u8, rr(rd));
        self.imm8(lane as i32);
    }

    pub fn pextrd_i8rr(&mut self, lane: u8, vn: X, rd: R) {
        self.sse(PRE_SSE_66, E3A, false, OP3_PEXTRD_EyVdqIb, vn as u8, rr(rd));
        self.imm8(lane as i32);
    }

    pub fn pextrq_i8rr(&mut self, lane: u8, vn: X, rd: R) {
        self.sse(PRE_SSE_66, E3A, true, OP3_PEXTRD_EyVdqIb, vn as u8, rr(rd));
        self.imm8(lane as i32);
    }

    pub fn cmpps_rr(&mut self, cond: PackedCompareCondition, src: X, dst: X) {
        self.sse(PRE_SSE_00, E0F, false, OP2_CMPPS_VpsWpsIb, dst as u8, xr(src));
        self.imm8(cond as i32);
    }

    pub fn cmppd_rr(&mut self, cond: PackedCompareCondition, src: X, dst: X) {
        self.sse(PRE_SSE_66, E0F, false, OP2_CMPPS_VpsWpsIb, dst as u8, xr(src));
        self.imm8(cond as i32);
    }

    pub fn cmpsd_rr(&mut self, cond: PackedCompareCondition, src: X, dst: X) {
        self.sse(PRE_SSE_F2, E0F, false, OP2_CMPPS_VpsWpsIb, dst as u8, xr(src));
        self.imm8(cond as i32);
    }

    pub fn cmpss_rr(&mut self, cond: PackedCompareCondition, src: X, dst: X) {
        self.sse(PRE_SSE_F3, E0F, false, OP2_CMPPS_VpsWpsIb, dst as u8, xr(src));
        self.imm8(cond as i32);
    }

    pub fn vector_op_rr(&mut self, has_prefix66: bool, has_escape38: bool, opcode: u8, vn: X, vd: X) {
        let prefix = if has_prefix66 { PRE_SSE_66 } else { PRE_SSE_00 };
        let esc = if has_escape38 { E38 } else { E0F };
        self.sse(prefix, esc, false, opcode, vd as u8, xr(vn));
    }

    pub fn int3(&mut self) {
        self.put(OP_INT3);
    }

    pub fn is_int3(address: *const u8) -> bool {
        unsafe { *address == OP_INT3 }
    }

    pub fn hlt(&mut self) {
        self.put(OP_HLT);
    }

    pub fn ret(&mut self) {
        self.put(OP_RET);
    }

    pub fn ret_iw(&mut self, imm: u16) {
        self.put(OP_RET_Iw);
        self.imm16(imm as i32);
    }

    pub fn stc(&mut self) {
        self.put(OP_STC);
    }

    pub fn clc(&mut self) {
        self.put(OP_CLC);
    }

    pub fn predict_not_taken(&mut self) {
        self.put(PRE_PREDICT_BRANCH_NOT_TAKEN);
    }

    pub fn lock(&mut self) {
        self.put(PRE_LOCK);
    }

    pub fn gs(&mut self) {
        self.put(PRE_GS);
    }

    pub fn cmpxchgb_rm(&mut self, src: R, offset: i32, base: R) {
        self.two8(OP2_CMPXCHGb, src as u8, m(base, offset));
    }

    pub fn cmpxchgb_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.two8(OP2_CMPXCHGb, src as u8, bi(base, index, scale, offset));
    }

    pub fn cmpxchgw_rm(&mut self, src: R, offset: i32, base: R) {
        self.prefix(PRE_OPERAND_SIZE);
        self.two(OP2_CMPXCHG, src as u8, m(base, offset));
    }

    pub fn cmpxchgw_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.prefix(PRE_OPERAND_SIZE);
        self.two(OP2_CMPXCHG, src as u8, bi(base, index, scale, offset));
    }

    pub fn cmpxchgl_rm(&mut self, src: R, offset: i32, base: R) {
        self.two(OP2_CMPXCHG, src as u8, m(base, offset));
    }

    pub fn cmpxchgl_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.two(OP2_CMPXCHG, src as u8, bi(base, index, scale, offset));
    }

    pub fn cmpxchgq_rm(&mut self, src: R, offset: i32, base: R) {
        self.two64(OP2_CMPXCHG, src as u8, m(base, offset));
    }

    pub fn cmpxchgq_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.two64(OP2_CMPXCHG, src as u8, bi(base, index, scale, offset));
    }

    pub fn xaddb_rm(&mut self, src: R, offset: i32, base: R) {
        self.two8(OP2_XADDb, src as u8, m(base, offset));
    }

    pub fn xaddb_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.two8(OP2_XADDb, src as u8, bi(base, index, scale, offset));
    }

    pub fn xaddw_rm(&mut self, src: R, offset: i32, base: R) {
        self.prefix(PRE_OPERAND_SIZE);
        self.two(OP2_XADD, src as u8, m(base, offset));
    }

    pub fn xaddw_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.prefix(PRE_OPERAND_SIZE);
        self.two(OP2_XADD, src as u8, bi(base, index, scale, offset));
    }

    pub fn xaddl_rm(&mut self, src: R, offset: i32, base: R) {
        self.two(OP2_XADD, src as u8, m(base, offset));
    }

    pub fn xaddl_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.two(OP2_XADD, src as u8, bi(base, index, scale, offset));
    }

    pub fn xaddq_rm(&mut self, src: R, offset: i32, base: R) {
        self.two64(OP2_XADD, src as u8, m(base, offset));
    }

    pub fn xaddq_rm_bi(&mut self, src: R, offset: i32, base: R, index: R, scale: i32) {
        self.two64(OP2_XADD, src as u8, bi(base, index, scale, offset));
    }

    fn fence(&mut self, op3: u8) {
        self.put(OP_2BYTE_ESCAPE);
        self.put(OP2_3BYTE_ESCAPE_AE);
        self.put(op3);
    }

    pub fn lfence(&mut self) {
        self.fence(OP3_LFENCE);
    }

    pub fn mfence(&mut self) {
        self.fence(OP3_MFENCE);
    }

    pub fn sfence(&mut self) {
        self.fence(OP3_SFENCE);
    }

    pub fn prefetcht0(&mut self, offset: i32, base: R) {
        self.two(OP2_GROUP16, GROUP16_OP_PREFETCHT0, m(base, offset));
    }

    pub fn rdtsc(&mut self) {
        self.put(OP_2BYTE_ESCAPE);
        self.put(OP2_RDTSC);
    }

    pub fn pause(&mut self) {
        self.prefix(PRE_SSE_F3);
        self.put(OP_PAUSE);
    }

    pub fn cpuid(&mut self) {
        self.put(OP_2BYTE_ESCAPE);
        self.put(OP2_CPUID);
    }

    pub fn vzeroupper(&mut self) {
        self.vex_two(false, 0, 0, 0);
        self.put(OP2_VZEROUPPER);
    }

    pub fn nop(&mut self) {
        self.put(OP_NOP);
    }
}

macro_rules! vex_rrr {
    ($prefix:expr, $opcode:expr, $rrr:ident, $mrr:ident) => {
        impl X86Assembler {
            pub fn $rrr(&mut self, a: X, b: X, dst: X) {
                self.vex2op($prefix, false, $opcode, dst as u8, b as u8, xr(a));
            }
            pub fn $mrr(&mut self, offset: i32, base: R, b: X, dst: X) {
                self.vex2op($prefix, false, $opcode, dst as u8, b as u8, m(base, offset));
            }
        }
    };
}

macro_rules! vex_rrr_comm {
    ($prefix:expr, $opcode:expr, $rrr:ident, $mrr:ident) => {
        impl X86Assembler {
            pub fn $rrr(&mut self, a: X, b: X, dst: X) {
                self.vex2op_commutative($prefix, $opcode, dst as u8, b as u8, a as u8);
            }
            pub fn $mrr(&mut self, offset: i32, base: R, b: X, dst: X) {
                self.vex2op($prefix, false, $opcode, dst as u8, b as u8, m(base, offset));
            }
        }
    };
}

macro_rules! vex_mrr_bi {
    ($prefix:expr, $opcode:expr, $mrr_bi:ident) => {
        impl X86Assembler {
            pub fn $mrr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, b: X, dst: X) {
                self.vex2op($prefix, false, $opcode, dst as u8, b as u8, bi(base, index, scale, offset));
            }
        }
    };
}

vex_mrr_bi!(PRE_SSE_F2, OP2_ADDSD_VsdWsd, vaddsd_mrr_bi);
vex_mrr_bi!(PRE_SSE_F3, OP2_ADDSD_VsdWsd, vaddss_mrr_bi);
vex_mrr_bi!(PRE_SSE_F2, OP2_SUBSD_VsdWsd, vsubsd_mrr_bi);
vex_mrr_bi!(PRE_SSE_F3, OP2_SUBSD_VsdWsd, vsubss_mrr_bi);
vex_mrr_bi!(PRE_SSE_F2, OP2_MULSD_VsdWsd, vmulsd_mrr_bi);
vex_mrr_bi!(PRE_SSE_F3, OP2_MULSD_VsdWsd, vmulss_mrr_bi);
vex_mrr_bi!(PRE_SSE_F2, OP2_DIVSD_VsdWsd, vdivsd_mrr_bi);
vex_mrr_bi!(PRE_SSE_F3, OP2_DIVSD_VsdWsd, vdivss_mrr_bi);

vex_rrr_comm!(PRE_SSE_F2, OP2_ADDSD_VsdWsd, vaddsd_rrr, vaddsd_mrr);
vex_rrr_comm!(PRE_SSE_F3, OP2_ADDSD_VsdWsd, vaddss_rrr, vaddss_mrr);
vex_rrr!(PRE_SSE_F2, OP2_SUBSD_VsdWsd, vsubsd_rrr, vsubsd_mrr);
vex_rrr!(PRE_SSE_F3, OP2_SUBSD_VsdWsd, vsubss_rrr, vsubss_mrr);
vex_rrr_comm!(PRE_SSE_F2, OP2_MULSD_VsdWsd, vmulsd_rrr, vmulsd_mrr);
vex_rrr_comm!(PRE_SSE_F3, OP2_MULSD_VsdWsd, vmulss_rrr, vmulss_mrr);
vex_rrr!(PRE_SSE_F2, OP2_DIVSD_VsdWsd, vdivsd_rrr, vdivsd_mrr);
vex_rrr!(PRE_SSE_F3, OP2_DIVSD_VsdWsd, vdivss_rrr, vdivss_mrr);
vex_rrr!(PRE_SSE_F2, OP2_MINSD_VsdWsd, vminsd_rrr, vminsd_mrr);
vex_rrr!(PRE_SSE_F3, OP2_MINSD_VsdWsd, vminss_rrr, vminss_mrr);
vex_rrr!(PRE_SSE_F2, OP2_MAXSD_VsdWsd, vmaxsd_rrr, vmaxsd_mrr);
vex_rrr!(PRE_SSE_F3, OP2_MAXSD_VsdWsd, vmaxss_rrr, vmaxss_mrr);
vex_rrr!(PRE_SSE_F2, OP2_SQRTSD_VsdWsd, vsqrtsd_rrr, vsqrtsd_mrr);
vex_rrr!(PRE_SSE_F3, OP2_SQRTSD_VsdWsd, vsqrtss_rrr, vsqrtss_mrr);
vex_rrr!(PRE_SSE_F2, OP2_CVTSD2SS_VsdWsd, vcvtsd2ss_rrr, vcvtsd2ss_mrr);
vex_rrr!(PRE_SSE_F3, OP2_CVTSD2SS_VsdWsd, vcvtss2sd_rrr, vcvtss2sd_mrr);
vex_rrr!(PRE_SSE_F2, OP2_MOVSD_VsdWsd, vmovsd_rrr, vmovsd_mrr_unused);
vex_rrr!(PRE_SSE_00, OP2_MOVHLPS_VqUq, vmovhlps_rrr, vmovhlps_mrr);
vex_rrr_comm!(PRE_SSE_00, OP2_ANDPS_VpsWps, vandps_rrr, vandps_mrr);
vex_rrr_comm!(PRE_SSE_66, OP2_ANDPS_VpsWps, vandpd_rrr, vandpd_mrr);
vex_rrr!(PRE_SSE_00, OP2_ANDNPS_VpsWps, vandnps_rrr, vandnps_mrr);
vex_rrr!(PRE_SSE_66, OP2_ANDNPS_VpsWps, vandnpd_rrr, vandnpd_mrr);
vex_rrr_comm!(PRE_SSE_00, OP2_ORPS_VpsWps, vorps_rrr, vorps_mrr);
vex_rrr_comm!(PRE_SSE_66, OP2_ORPS_VpsWps, vorpd_rrr, vorpd_mrr);
vex_rrr_comm!(PRE_SSE_00, OP2_XORPS_VpsWps, vxorps_rrr, vxorps_mrr);
vex_rrr_comm!(PRE_SSE_66, OP2_XORPS_VpsWps, vxorpd_rrr, vxorpd_mrr);
vex_rrr_comm!(PRE_SSE_66, OP2_PAND_VdqWdq, vpand_rrr, vpand_mrr);
vex_rrr_comm!(PRE_SSE_66, OP2_POR_VdqWdq, vpor_rrr, vpor_mrr);
vex_rrr_comm!(PRE_SSE_66, OP2_PXOR_VdqWdq, vpxor_rrr, vpxor_mrr);
vex_rrr!(PRE_SSE_66, 0xDF, vpandn_rrr, vpandn_mrr);
vex_rrr_comm!(PRE_SSE_00, 0x58, vaddps_rrr, vaddps_mrr);
vex_rrr_comm!(PRE_SSE_66, 0x58, vaddpd_rrr, vaddpd_mrr);
vex_rrr!(PRE_SSE_00, 0x5C, vsubps_rrr, vsubps_mrr);
vex_rrr!(PRE_SSE_66, 0x5C, vsubpd_rrr, vsubpd_mrr);
vex_rrr_comm!(PRE_SSE_00, 0x59, vmulps_rrr, vmulps_mrr);
vex_rrr_comm!(PRE_SSE_66, 0x59, vmulpd_rrr, vmulpd_mrr);
vex_rrr!(PRE_SSE_00, 0x5E, vdivps_rrr, vdivps_mrr);
vex_rrr!(PRE_SSE_66, 0x5E, vdivpd_rrr, vdivpd_mrr);
vex_rrr!(PRE_SSE_00, 0x5D, vminps_rrr, vminps_mrr);
vex_rrr!(PRE_SSE_66, 0x5D, vminpd_rrr, vminpd_mrr);
vex_rrr!(PRE_SSE_00, 0x5F, vmaxps_rrr, vmaxps_mrr);
vex_rrr!(PRE_SSE_66, 0x5F, vmaxpd_rrr, vmaxpd_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xFC, vpaddb_rrr, vpaddb_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xFD, vpaddw_rrr, vpaddw_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xFE, vpaddd_rrr, vpaddd_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xD4, vpaddq_rrr, vpaddq_mrr);
vex_rrr!(PRE_SSE_66, 0xF8, vpsubb_rrr, vpsubb_mrr);
vex_rrr!(PRE_SSE_66, 0xF9, vpsubw_rrr, vpsubw_mrr);
vex_rrr!(PRE_SSE_66, 0xFA, vpsubd_rrr, vpsubd_mrr);
vex_rrr!(PRE_SSE_66, 0xFB, vpsubq_rrr, vpsubq_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xD5, vpmullw_rrr, vpmullw_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xF4, vpmuludq_rrr, vpmuludq_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xE4, vpmulhuw_rrr, vpmulhuw_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xE5, vpmulhw_rrr, vpmulhw_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xF5, vpmaddwd_rrr, vpmaddwd_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xEC, vpaddsb_rrr, vpaddsb_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xDC, vpaddusb_rrr, vpaddusb_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xED, vpaddsw_rrr, vpaddsw_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xDD, vpaddusw_rrr, vpaddusw_mrr);
vex_rrr!(PRE_SSE_66, 0xE8, vpsubsb_rrr, vpsubsb_mrr);
vex_rrr!(PRE_SSE_66, 0xD8, vpsubusb_rrr, vpsubusb_mrr);
vex_rrr!(PRE_SSE_66, 0xE9, vpsubsw_rrr, vpsubsw_mrr);
vex_rrr!(PRE_SSE_66, 0xD9, vpsubusw_rrr, vpsubusw_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xEE, vpmaxsw_rrr, vpmaxsw_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xDE, vpmaxub_rrr, vpmaxub_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xEA, vpminsw_rrr, vpminsw_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xDA, vpminub_rrr, vpminub_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xE0, vpavgb_rrr, vpavgb_mrr);
vex_rrr_comm!(PRE_SSE_66, 0xE3, vpavgw_rrr, vpavgw_mrr);
vex_rrr_comm!(PRE_SSE_66, 0x74, vpcmpeqb_rrr, vpcmpeqb_mrr);
vex_rrr_comm!(PRE_SSE_66, 0x75, vpcmpeqw_rrr, vpcmpeqw_mrr);
vex_rrr_comm!(PRE_SSE_66, 0x76, vpcmpeqd_rrr, vpcmpeqd_mrr);
vex_rrr!(PRE_SSE_66, 0x64, vpcmpgtb_rrr, vpcmpgtb_mrr);
vex_rrr!(PRE_SSE_66, 0x65, vpcmpgtw_rrr, vpcmpgtw_mrr);
vex_rrr!(PRE_SSE_66, 0x66, vpcmpgtd_rrr, vpcmpgtd_mrr);
vex_rrr!(PRE_SSE_66, 0x60, vpunpcklbw_rrr, vpunpcklbw_mrr);
vex_rrr!(PRE_SSE_66, 0x68, vpunpckhbw_rrr, vpunpckhbw_mrr);
vex_rrr!(PRE_SSE_66, 0x61, vpunpcklwd_rrr, vpunpcklwd_mrr);
vex_rrr!(PRE_SSE_66, 0x69, vpunpckhwd_rrr, vpunpckhwd_mrr);
vex_rrr!(PRE_SSE_66, 0x62, vpunpckldq_rrr, vpunpckldq_mrr);
vex_rrr!(PRE_SSE_66, 0x6A, vpunpckhdq_rrr, vpunpckhdq_mrr);
vex_rrr!(PRE_SSE_66, 0x6C, vpunpcklqdq_rrr, vpunpcklqdq_mrr);
vex_rrr!(PRE_SSE_66, 0x6D, vpunpckhqdq_rrr, vpunpckhqdq_mrr);
vex_rrr!(PRE_SSE_00, 0x14, vunpcklps_rrr, vunpcklps_mrr);
vex_rrr!(PRE_SSE_66, 0x14, vunpcklpd_rrr, vunpcklpd_mrr);
vex_rrr!(PRE_SSE_66, 0x15, vunpckhpd_rrr, vunpckhpd_mrr);
vex_rrr!(PRE_SSE_66, 0x63, vpacksswb_rrr, vpacksswb_mrr);
vex_rrr!(PRE_SSE_66, 0x67, vpackuswb_rrr, vpackuswb_mrr);
vex_rrr!(PRE_SSE_66, 0x6B, vpackssdw_rrr, vpackssdw_mrr);
vex_rrr!(PRE_SSE_66, 0xF1, vpsllw_rrr, vpsllw_mrr);
vex_rrr!(PRE_SSE_66, 0xF2, vpslld_rrr, vpslld_mrr);
vex_rrr!(PRE_SSE_66, 0xF3, vpsllq_rrr, vpsllq_mrr);
vex_rrr!(PRE_SSE_66, 0xD1, vpsrlw_rrr, vpsrlw_mrr);
vex_rrr!(PRE_SSE_66, 0xD2, vpsrld_rrr, vpsrld_mrr);
vex_rrr!(PRE_SSE_66, 0xD3, vpsrlq_rrr, vpsrlq_mrr);
vex_rrr!(PRE_SSE_66, 0xE1, vpsraw_rrr, vpsraw_mrr);
vex_rrr!(PRE_SSE_66, 0xE2, vpsrad_rrr, vpsrad_mrr);

macro_rules! vex38_rrr {
    ($opcode:expr, $rrr:ident) => {
        impl X86Assembler {
            pub fn $rrr(&mut self, a: X, b: X, dst: X) {
                self.vex3op(PRE_SSE_66, 2, false, $opcode, dst as u8, b as u8, xr(a));
            }
        }
    };
}

vex38_rrr!(OP3_PSHUFB_VdqWdq, vpshufb_rrr);
vex38_rrr!(0x28, vpmuldq_rrr);
vex38_rrr!(0x40, vpmulld_rrr);
vex38_rrr!(0x29, vpcmpeqq_rrr);
vex38_rrr!(0x37, vpcmpgtq_rrr);
vex38_rrr!(0x38, vpminsb_rrr);
vex38_rrr!(0x39, vpminsd_rrr);
vex38_rrr!(0x3A, vpminuw_rrr);
vex38_rrr!(0x3B, vpminud_rrr);
vex38_rrr!(0x3C, vpmaxsb_rrr);
vex38_rrr!(0x3D, vpmaxsd_rrr);
vex38_rrr!(0x3E, vpmaxuw_rrr);
vex38_rrr!(0x3F, vpmaxud_rrr);
vex38_rrr!(0x2B, vpackusdw_rrr);
vex38_rrr!(0x04, vpmaddubsw_rrr);
vex38_rrr!(0x0B, vpmulhrsw_rrr);

macro_rules! vex38_rr {
    ($opcode:expr, $rr:ident) => {
        impl X86Assembler {
            pub fn $rr(&mut self, src: X, dst: X) {
                self.vex3op(PRE_SSE_66, 2, false, $opcode, dst as u8, 0, xr(src));
            }
        }
    };
}

vex38_rr!(0x1C, vpabsb_rr);
vex38_rr!(0x1D, vpabsw_rr);
vex38_rr!(0x1E, vpabsd_rr);
vex38_rr!(0x20, vpmovsxbw_rr);
vex38_rr!(0x30, vpmovzxbw_rr);
vex38_rr!(0x23, vpmovsxwd_rr);
vex38_rr!(0x33, vpmovzxwd_rr);
vex38_rr!(0x25, vpmovsxdq_rr);
vex38_rr!(0x35, vpmovzxdq_rr);
vex38_rr!(OP3_PTEST_VdqWdq, vptest_rr);
vex38_rr!(0x18, vbroadcastss_rr);
vex38_rr!(0x78, vpbroadcastb_rr);
vex38_rr!(0x79, vpbroadcastw_rr);
vex38_rr!(0x58, vpbroadcastd_rr);
vex38_rr!(0x59, vpbroadcastq_rr);
vex38_rr!(0x13, vcvtph2ps_rr);

impl X86Assembler {
    fn vex2_rr(&mut self, prefix: u8, w1: bool, opcode: u8, dst: u8, src: Rm) {
        self.vex2op(prefix, w1, opcode, dst, 0, src);
    }

    pub fn vmovapd_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_66, false, OP2_MOVAPS_VpsWps, dst as u8, xr(src));
    }

    pub fn vmovaps_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_00, false, OP2_MOVAPS_VpsWps, dst as u8, xr(src));
    }

    pub fn vmovdqa_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_66, false, OP2_MOVDQA_VdqWdq, dst as u8, xr(src));
    }

    pub fn vmovaps_mr(&mut self, offset: i32, base: R, dst: X) {
        self.vex2_rr(PRE_SSE_00, false, OP2_MOVAPS_VpsWps, dst as u8, m(base, offset));
    }

    pub fn vmovaps_rm(&mut self, src: X, offset: i32, base: R) {
        self.vex2_rr(PRE_SSE_00, false, OP2_MOVAPS_WpsVps, src as u8, m(base, offset));
    }

    pub fn vmovups_mr(&mut self, offset: i32, base: R, dst: X) {
        self.vex2_rr(PRE_SSE_00, false, OP2_MOVSD_VsdWsd, dst as u8, m(base, offset));
    }

    pub fn vmovups_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: X) {
        self.vex2_rr(PRE_SSE_00, false, OP2_MOVSD_VsdWsd, dst as u8, bi(base, index, scale, offset));
    }

    pub fn vmovups_rm(&mut self, src: X, offset: i32, base: R) {
        self.vex2_rr(PRE_SSE_00, false, OP2_MOVSD_WsdVsd, src as u8, m(base, offset));
    }

    pub fn vmovups_rm_bi(&mut self, src: X, offset: i32, base: R, index: R, scale: i32) {
        self.vex2_rr(PRE_SSE_00, false, OP2_MOVSD_WsdVsd, src as u8, bi(base, index, scale, offset));
    }

    pub fn vmovsd_mr(&mut self, offset: i32, base: R, dst: X) {
        self.vex2_rr(PRE_SSE_F2, false, OP2_MOVSD_VsdWsd, dst as u8, m(base, offset));
    }

    pub fn vmovsd_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: X) {
        self.vex2_rr(PRE_SSE_F2, false, OP2_MOVSD_VsdWsd, dst as u8, bi(base, index, scale, offset));
    }

    pub fn vmovss_mr(&mut self, offset: i32, base: R, dst: X) {
        self.vex2_rr(PRE_SSE_F3, false, OP2_MOVSD_VsdWsd, dst as u8, m(base, offset));
    }

    pub fn vmovss_mr_bi(&mut self, offset: i32, base: R, index: R, scale: i32, dst: X) {
        self.vex2_rr(PRE_SSE_F3, false, OP2_MOVSD_VsdWsd, dst as u8, bi(base, index, scale, offset));
    }

    pub fn vmovsd_rm(&mut self, src: X, offset: i32, base: R) {
        self.vex2_rr(PRE_SSE_F2, false, OP2_MOVSD_WsdVsd, src as u8, m(base, offset));
    }

    pub fn vmovsd_rm_bi(&mut self, src: X, offset: i32, base: R, index: R, scale: i32) {
        self.vex2_rr(PRE_SSE_F2, false, OP2_MOVSD_WsdVsd, src as u8, bi(base, index, scale, offset));
    }

    pub fn vmovss_rm(&mut self, src: X, offset: i32, base: R) {
        self.vex2_rr(PRE_SSE_F3, false, OP2_MOVSD_WsdVsd, src as u8, m(base, offset));
    }

    pub fn vmovss_rm_bi(&mut self, src: X, offset: i32, base: R, index: R, scale: i32) {
        self.vex2_rr(PRE_SSE_F3, false, OP2_MOVSD_WsdVsd, src as u8, bi(base, index, scale, offset));
    }

    pub fn vmovddup_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_F2, false, OP2_MOVDDUP_VqWq, dst as u8, xr(src));
    }

    pub fn vmovddup_mr(&mut self, offset: i32, base: R, dst: X) {
        self.vex2_rr(PRE_SSE_F2, false, OP2_MOVDDUP_VqWq, dst as u8, m(base, offset));
    }

    pub fn vmovshdup_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_F3, false, OP2_MOVSHDUP_VqWq, dst as u8, xr(src));
    }

    pub fn vmovmskps_rr(&mut self, src: X, dst: R) {
        self.vex2_rr(PRE_SSE_00, false, OP2_MOVMSKPD_VdEd, dst as u8, xr(src));
    }

    pub fn vmovmskpd_rr(&mut self, src: X, dst: R) {
        self.vex2_rr(PRE_SSE_66, false, OP2_MOVMSKPD_VdEd, dst as u8, xr(src));
    }

    pub fn vpmovmskb_rr(&mut self, src: X, dst: R) {
        self.vex2_rr(PRE_SSE_66, false, OP2_PMOVMSKB_GdqpUdq, dst as u8, xr(src));
    }

    pub fn vmovd_rr_rx(&mut self, src: R, dst: X) {
        self.vex2_rr(PRE_SSE_66, false, OP2_MOVD_VdEd, dst as u8, rr(src));
    }

    pub fn vmovd_rr_xr(&mut self, src: X, dst: R) {
        self.vex2_rr(PRE_SSE_66, false, OP2_MOVD_EdVd, src as u8, rr(dst));
    }

    pub fn vmovq_rr_rx(&mut self, src: R, dst: X) {
        self.vex2_rr(PRE_SSE_66, true, OP2_MOVD_VdEd, dst as u8, rr(src));
    }

    pub fn vmovq_rr_xr(&mut self, src: X, dst: R) {
        self.vex2_rr(PRE_SSE_66, true, OP2_MOVD_EdVd, src as u8, rr(dst));
    }

    pub fn vucomisd_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_66, false, OP2_UCOMISD_VsdWsd, dst as u8, xr(src));
    }

    pub fn vucomisd_mr(&mut self, offset: i32, base: R, dst: X) {
        self.vex2_rr(PRE_SSE_66, false, OP2_UCOMISD_VsdWsd, dst as u8, m(base, offset));
    }

    pub fn vucomiss_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_00, false, OP2_UCOMISD_VsdWsd, dst as u8, xr(src));
    }

    pub fn vucomiss_mr(&mut self, offset: i32, base: R, dst: X) {
        self.vex2_rr(PRE_SSE_00, false, OP2_UCOMISD_VsdWsd, dst as u8, m(base, offset));
    }

    pub fn vcvttsd2si_rr(&mut self, src: X, dst: R) {
        self.vex2_rr(PRE_SSE_F2, false, OP2_CVTTSD2SI_GdWsd, dst as u8, xr(src));
    }

    pub fn vcvttss2si_rr(&mut self, src: X, dst: R) {
        self.vex2_rr(PRE_SSE_F3, false, OP2_CVTTSD2SI_GdWsd, dst as u8, xr(src));
    }

    pub fn vcvttsd2siq_rr(&mut self, src: X, dst: R) {
        self.vex2_rr(PRE_SSE_F2, true, OP2_CVTTSD2SI_GdWsd, dst as u8, xr(src));
    }

    pub fn vcvttss2siq_rr(&mut self, src: X, dst: R) {
        self.vex2_rr(PRE_SSE_F3, true, OP2_CVTTSD2SI_GdWsd, dst as u8, xr(src));
    }

    pub fn vcvtsi2sd_rrr(&mut self, src1: R, src2: X, dst: X) {
        self.vex2op(PRE_SSE_F2, false, OP2_CVTSI2SD_VsdEd, dst as u8, src2 as u8, rr(src1));
    }

    pub fn vcvtsi2sd_mrr(&mut self, offset: i32, base: R, src2: X, dst: X) {
        self.vex2op(PRE_SSE_F2, false, OP2_CVTSI2SD_VsdEd, dst as u8, src2 as u8, m(base, offset));
    }

    pub fn vcvtsi2ss_rrr(&mut self, src1: R, src2: X, dst: X) {
        self.vex2op(PRE_SSE_F3, false, OP2_CVTSI2SD_VsdEd, dst as u8, src2 as u8, rr(src1));
    }

    pub fn vcvtsi2ss_mrr(&mut self, offset: i32, base: R, src2: X, dst: X) {
        self.vex2op(PRE_SSE_F3, false, OP2_CVTSI2SD_VsdEd, dst as u8, src2 as u8, m(base, offset));
    }

    pub fn vcvtsi2sdq_rrr(&mut self, src1: R, src2: X, dst: X) {
        self.vex2op(PRE_SSE_F2, true, OP2_CVTSI2SD_VsdEd, dst as u8, src2 as u8, rr(src1));
    }

    pub fn vcvtsi2sdq_mrr(&mut self, offset: i32, base: R, src2: X, dst: X) {
        self.vex2op(PRE_SSE_F2, true, OP2_CVTSI2SD_VsdEd, dst as u8, src2 as u8, m(base, offset));
    }

    pub fn vcvtsi2ssq_rrr(&mut self, src1: R, src2: X, dst: X) {
        self.vex2op(PRE_SSE_F3, true, OP2_CVTSI2SD_VsdEd, dst as u8, src2 as u8, rr(src1));
    }

    pub fn vcvtsi2ssq_mrr(&mut self, offset: i32, base: R, src2: X, dst: X) {
        self.vex2op(PRE_SSE_F3, true, OP2_CVTSI2SD_VsdEd, dst as u8, src2 as u8, m(base, offset));
    }

    pub fn vcvttps2dq_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_F3, false, OP2_CVTDQ2PS_VsdWsd, dst as u8, xr(src));
    }

    pub fn vcvtdq2ps_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_00, false, OP2_CVTDQ2PS_VsdWsd, dst as u8, xr(src));
    }

    pub fn vcvtdq2pd_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_F3, false, OP2_CVTTPD2DQ_VdqWdq, dst as u8, xr(src));
    }

    pub fn vcvttpd2dq_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_66, false, OP2_CVTTPD2DQ_VdqWdq, dst as u8, xr(src));
    }

    pub fn vcvtpd2ps_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_66, false, 0x5A, dst as u8, xr(src));
    }

    pub fn vcvtps2pd_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_00, false, 0x5A, dst as u8, xr(src));
    }

    pub fn vsqrtps_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_00, false, 0x51, dst as u8, xr(src));
    }

    pub fn vsqrtpd_rr(&mut self, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_66, false, 0x51, dst as u8, xr(src));
    }

    pub fn vpshufd_i8rr(&mut self, control: u8, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_66, false, OP2_PSHUFD_VdqWdqIb, dst as u8, xr(src));
        self.imm8(control as i32);
    }

    pub fn vpshuflw_i8rr(&mut self, control: u8, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_F2, false, OP2_PSHUFD_VdqWdqIb, dst as u8, xr(src));
        self.imm8(control as i32);
    }

    pub fn vpshufhw_i8rr(&mut self, control: u8, src: X, dst: X) {
        self.vex2_rr(PRE_SSE_F3, false, OP2_PSHUFD_VdqWdqIb, dst as u8, xr(src));
        self.imm8(control as i32);
    }

    pub fn vshufps_i8rrr(&mut self, control: u8, xmm3: X, xmm2: X, xmm1: X) {
        self.vex2op(PRE_SSE_00, false, OP2_SHUFPS_VpdWpdIb, xmm1 as u8, xmm2 as u8, xr(xmm3));
        self.imm8(control as i32);
    }

    pub fn vshufpd_i8rrr(&mut self, control: u8, xmm3: X, xmm2: X, xmm1: X) {
        self.vex2op(PRE_SSE_66, false, OP2_SHUFPS_VpdWpdIb, xmm1 as u8, xmm2 as u8, xr(xmm3));
        self.imm8(control as i32);
    }

    fn vshift_imm(&mut self, opcode: u8, group: u8, shift: u8, src: X, dst: X) {
        self.vex2op(PRE_SSE_66, false, opcode, group, dst as u8, xr(src));
        self.imm8(shift as i32);
    }

    pub fn vpsllw_i8rr(&mut self, shift: u8, src: X, dst: X) {
        self.vshift_imm(OP2_PSLLW_UdqIb, GROUP14_OP_PSLLQ, shift, src, dst);
    }

    pub fn vpslld_i8rr(&mut self, shift: u8, src: X, dst: X) {
        self.vshift_imm(OP2_PSLLD_UdqIb, GROUP14_OP_PSLLQ, shift, src, dst);
    }

    pub fn vpsllq_i8rr(&mut self, shift: u8, src: X, dst: X) {
        self.vshift_imm(OP2_PSLLQ_UdqIb, GROUP14_OP_PSLLQ, shift, src, dst);
    }

    pub fn vpsrlw_i8rr(&mut self, shift: u8, src: X, dst: X) {
        self.vshift_imm(OP2_PSLLW_UdqIb, GROUP14_OP_PSRLQ, shift, src, dst);
    }

    pub fn vpsrld_i8rr(&mut self, shift: u8, src: X, dst: X) {
        self.vshift_imm(OP2_PSLLD_UdqIb, GROUP14_OP_PSRLQ, shift, src, dst);
    }

    pub fn vpsrlq_i8rr(&mut self, shift: u8, src: X, dst: X) {
        self.vshift_imm(OP2_PSLLQ_UdqIb, GROUP14_OP_PSRLQ, shift, src, dst);
    }

    pub fn vpsraw_i8rr(&mut self, shift: u8, src: X, dst: X) {
        self.vshift_imm(OP2_PSLLW_UdqIb, GROUP14_OP_PSRAQ, shift, src, dst);
    }

    pub fn vpsrad_i8rr(&mut self, shift: u8, src: X, dst: X) {
        self.vshift_imm(OP2_PSLLD_UdqIb, GROUP14_OP_PSRAQ, shift, src, dst);
    }

    pub fn vroundsd_i8rrr(&mut self, rounding: RoundingType, src1: X, src2: X, dest: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_ROUNDSD_VsdWsdIb, dest as u8, src2 as u8, xr(src1));
        self.imm8(rounding as i32);
    }

    pub fn vroundsd_i8mrr(&mut self, rounding: RoundingType, offset: i32, base: R, src2: X, dest: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_ROUNDSD_VsdWsdIb, dest as u8, src2 as u8, m(base, offset));
        self.imm8(rounding as i32);
    }

    pub fn vroundss_i8rrr(&mut self, rounding: RoundingType, src1: X, src2: X, dest: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_ROUNDSS_VssWssIb, dest as u8, src2 as u8, xr(src1));
        self.imm8(rounding as i32);
    }

    pub fn vroundss_i8mrr(&mut self, rounding: RoundingType, offset: i32, base: R, src2: X, dest: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_ROUNDSS_VssWssIb, dest as u8, src2 as u8, m(base, offset));
        self.imm8(rounding as i32);
    }

    pub fn vroundps_rr(&mut self, src: X, dest: X, rounding: RoundingType) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_ROUNDPS_VpsWpsIb, dest as u8, 0, xr(src));
        self.imm8(rounding as i32);
    }

    pub fn vroundpd_rr(&mut self, src: X, dest: X, rounding: RoundingType) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_ROUNDPD_VpdWpdIb, dest as u8, 0, xr(src));
        self.imm8(rounding as i32);
    }

    pub fn vblendvpd_rrrr(&mut self, xmm4: X, xmm3: X, xmm2: X, xmm1: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_BLENDVPD_VpdWpdXMM0, xmm1 as u8, xmm2 as u8, xr(xmm3));
        self.imm8((xmm4 as i32) << 4);
    }

    pub fn vpblendw_i8rrr(&mut self, imm: u8, xmm3: X, xmm2: X, xmm1: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_VPBLENDW_VxHxWxIb, xmm1 as u8, xmm2 as u8, xr(xmm3));
        self.imm8(imm as i32);
    }

    pub fn vpalignr_i8rrr(&mut self, imm: u8, xmm3: X, xmm2: X, xmm1: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PALIGNR_VdqWdqIb, xmm1 as u8, xmm2 as u8, xr(xmm3));
        self.imm8(imm as i32);
    }

    pub fn vinsertps_i8rrr(&mut self, imm: u8, xmm3: X, xmm2: X, xmm1: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_INSERTPS_VpsUpsIb, xmm1 as u8, xmm2 as u8, xr(xmm3));
        self.imm8(imm as i32);
    }

    pub fn vpinsrb_i8rrr(&mut self, lane: u8, rm: R, xmm2: X, xmm1: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PINSRB_VdqRdqpIb, xmm1 as u8, xmm2 as u8, rr(rm));
        self.imm8(lane as i32);
    }

    pub fn vpinsrw_i8rrr(&mut self, lane: u8, rm: R, xmm2: X, xmm1: X) {
        self.vex2op(PRE_SSE_66, false, OP2_PINSRW_VdqRdqp, xmm1 as u8, xmm2 as u8, rr(rm));
        self.imm8(lane as i32);
    }

    pub fn vpinsrd_i8rrr(&mut self, lane: u8, rm: R, xmm2: X, xmm1: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PINSRD_VdqEdIb, xmm1 as u8, xmm2 as u8, rr(rm));
        self.imm8(lane as i32);
    }

    pub fn vpinsrq_i8rrr(&mut self, lane: u8, rm: R, xmm2: X, xmm1: X) {
        self.vex3op(PRE_SSE_66, 3, true, OP3_PINSRD_VdqEdIb, xmm1 as u8, xmm2 as u8, rr(rm));
        self.imm8(lane as i32);
    }

    pub fn vpextrb_i8rr(&mut self, lane: u8, vn: X, rd: R) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PEXTRB_MbVdqIb, vn as u8, 0, rr(rd));
        self.imm8(lane as i32);
    }

    pub fn vpextrw_i8rr(&mut self, lane: u8, vn: X, rd: R) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PEXTRW_MwVdqIb, vn as u8, 0, rr(rd));
        self.imm8(lane as i32);
    }

    pub fn vpextrd_i8rr(&mut self, lane: u8, vn: X, rd: R) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PEXTRD_EyVdqIb, vn as u8, 0, rr(rd));
        self.imm8(lane as i32);
    }

    pub fn vpextrq_i8rr(&mut self, lane: u8, vn: X, rd: R) {
        self.vex3op(PRE_SSE_66, 3, true, OP3_PEXTRD_EyVdqIb, vn as u8, 0, rr(rd));
        self.imm8(lane as i32);
    }

    pub fn vcvtps2ph_i8rr(&mut self, rounding: u8, src: X, dst: X) {
        self.vex3op(PRE_SSE_66, 3, false, 0x1D, src as u8, 0, xr(dst));
        self.imm8(rounding as i32);
    }

    pub fn vbroadcastss_mr(&mut self, offset: i32, base: R, dst: X) {
        self.vex3op(PRE_SSE_66, 2, false, OP3_VBROADCASTSS_VxWd, dst as u8, 0, m(base, offset));
    }

    pub fn vcmpps_rrr(&mut self, cond: PackedCompareCondition, a: X, b: X, dest: X) {
        self.vex2op(PRE_SSE_00, false, OP2_CMPPS_VpsWpsIb, dest as u8, b as u8, xr(a));
        self.imm8(cond as i32);
    }

    pub fn vcmppd_rrr(&mut self, cond: PackedCompareCondition, a: X, b: X, dest: X) {
        self.vex2op(PRE_SSE_66, false, OP2_CMPPS_VpsWpsIb, dest as u8, b as u8, xr(a));
        self.imm8(cond as i32);
    }

    pub fn vcmpsd_rrr(&mut self, cond: PackedCompareCondition, a: X, b: X, dest: X) {
        self.vex2op(PRE_SSE_F2, false, OP2_CMPPS_VpsWpsIb, dest as u8, b as u8, xr(a));
        self.imm8(cond as i32);
    }

    pub fn vcmpss_rrr(&mut self, cond: PackedCompareCondition, a: X, b: X, dest: X) {
        self.vex2op(PRE_SSE_F3, false, OP2_CMPPS_VpsWpsIb, dest as u8, b as u8, xr(a));
        self.imm8(cond as i32);
    }

    pub fn vcmpps_mrr(&mut self, cond: PackedCompareCondition, offset: i32, base: R, b: X, dest: X) {
        self.vex2op(PRE_SSE_00, false, OP2_CMPPS_VpsWpsIb, dest as u8, b as u8, m(base, offset));
        self.imm8(cond as i32);
    }

    pub fn vcmppd_mrr(&mut self, cond: PackedCompareCondition, offset: i32, base: R, b: X, dest: X) {
        self.vex2op(PRE_SSE_66, false, OP2_CMPPS_VpsWpsIb, dest as u8, b as u8, m(base, offset));
        self.imm8(cond as i32);
    }

    pub fn vcmpunordps_rrr(&mut self, a: X, b: X, dest: X) {
        self.vcmpps_rrr(PackedCompareCondition::Unordered, a, b, dest);
    }

    pub fn vcmpleps_rrr(&mut self, a: X, b: X, dest: X) {
        self.vcmpps_rrr(PackedCompareCondition::LessThanOrEqualAndOrdered, a, b, dest);
    }

    pub fn vcmpltps_rrr(&mut self, a: X, b: X, dest: X) {
        self.vcmpps_rrr(PackedCompareCondition::LessThanAndOrdered, a, b, dest);
    }

    pub fn vcmpnltps_mrr(&mut self, offset: i32, base: R, b: X, dest: X) {
        self.vcmpps_mrr(PackedCompareCondition::GreaterThanOrEqualOrUnordered, offset, base, b, dest);
    }

    pub fn vpinsrb_i8mrr(&mut self, lane: u8, offset: i32, base: R, xmm2: X, xmm1: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PINSRB_VdqRdqpIb, xmm1 as u8, xmm2 as u8, m(base, offset));
        self.imm8(lane as i32);
    }

    pub fn vpinsrw_i8mrr(&mut self, lane: u8, offset: i32, base: R, xmm2: X, xmm1: X) {
        self.vex2op(PRE_SSE_66, false, OP2_PINSRW_VdqRdqp, xmm1 as u8, xmm2 as u8, m(base, offset));
        self.imm8(lane as i32);
    }

    pub fn vpinsrd_i8mrr(&mut self, lane: u8, offset: i32, base: R, xmm2: X, xmm1: X) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PINSRD_VdqEdIb, xmm1 as u8, xmm2 as u8, m(base, offset));
        self.imm8(lane as i32);
    }

    pub fn vpinsrq_i8mrr(&mut self, lane: u8, offset: i32, base: R, xmm2: X, xmm1: X) {
        self.vex3op(PRE_SSE_66, 3, true, OP3_PINSRD_VdqEdIb, xmm1 as u8, xmm2 as u8, m(base, offset));
        self.imm8(lane as i32);
    }

    pub fn vpextrb_i8rm(&mut self, lane: u8, vn: X, offset: i32, base: R) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PEXTRB_MbVdqIb, vn as u8, 0, m(base, offset));
        self.imm8(lane as i32);
    }

    pub fn vpextrw_i8rm(&mut self, lane: u8, vn: X, offset: i32, base: R) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PEXTRW_MwVdqIb, vn as u8, 0, m(base, offset));
        self.imm8(lane as i32);
    }

    pub fn vpextrd_i8rm(&mut self, lane: u8, vn: X, offset: i32, base: R) {
        self.vex3op(PRE_SSE_66, 3, false, OP3_PEXTRD_EyVdqIb, vn as u8, 0, m(base, offset));
        self.imm8(lane as i32);
    }

    pub fn vpextrq_i8rm(&mut self, lane: u8, vn: X, offset: i32, base: R) {
        self.vex3op(PRE_SSE_66, 3, true, OP3_PEXTRD_EyVdqIb, vn as u8, 0, m(base, offset));
        self.imm8(lane as i32);
    }
}

pub const MAX_JUMP_REPLACEMENT_SIZE: usize = 5;
pub const PATCHABLE_JUMP_SIZE: usize = 5;

impl X86Assembler {
    pub fn label_for_watchpoint(&mut self) -> AssemblerLabel {
        let mut result = self.buffer.label();
        if result.offset() as i32 != self.index_of_last_watchpoint {
            result = self.label();
        }
        self.index_of_last_watchpoint = result.offset() as i32;
        self.index_of_tail_of_last_watchpoint = result.offset() as i32 + MAX_JUMP_REPLACEMENT_SIZE as i32;
        result
    }

    pub fn label_ignoring_watchpoints(&self) -> AssemblerLabel {
        self.buffer.label()
    }

    pub fn label(&mut self) -> AssemblerLabel {
        let mut result = self.buffer.label();
        while (result.offset() as i32) < self.index_of_tail_of_last_watchpoint {
            self.nop();
            result = self.buffer.label();
        }
        result
    }

    pub fn align(&mut self, alignment: usize) -> AssemblerLabel {
        while !self.buffer.is_aligned(alignment) {
            self.put(OP_HLT);
        }
        self.label()
    }

    pub fn link_jump(&mut self, from: AssemblerLabel, to: AssemblerLabel) {
        debug_assert!(from.is_set() && to.is_set());
        let rel = to.offset() as i32 - from.offset() as i32;
        self.buffer.write_i32(from.offset() as usize - 4, rel);
        if from.offset() == to.offset() && self.records_jumps {
            self.jumps_to_next_instruction.push(from.offset());
        }
    }

    pub fn set_records_jumps(&mut self, records_jumps: bool) {
        assert!(self.code_size() == 0);
        self.records_jumps = records_jumps;
    }

    pub fn records_jumps(&self) -> bool {
        self.records_jumps
    }

    pub fn set_start_of_rare_code(&mut self, offset: u32) {
        self.start_of_rare_code = offset;
    }

    pub const MAX_SHORT_RETURN_LENGTH: u32 = X86JumpShortener::long_jump_length(X86JumpKind::Unconditional) as u32;

    pub fn note_short_return_ending_here(&mut self, length: u32) {
        assert!(length != 0 && length <= Self::MAX_SHORT_RETURN_LENGTH && length as usize <= self.code_size());
        let start = self.code_size() as u32 - length;
        assert!(self.short_returns.last().is_none_or(|last| last.start < start));
        self.short_returns.push(X86ShortReturn { start, length });
    }

    pub fn assign_jump_kinds(&mut self) {
        assert!(self.records_jumps);
        let size = self.code_size();
        collect_x86_linked_jumps(&self.buffer.data()[..size], &self.emitted_jumps, &mut self.jumps_to_next_instruction, &mut self.linked_jumps);
    }

    pub fn shorten_jumps(&mut self) -> Vec<X86JumpShift> {
        assert!(self.records_jumps);
        let mut shifts = Vec::new();
        let size = self.code_size();
        let short_returns = std::mem::take(&mut self.short_returns);
        let new_size = shorten_x86_jumps(&mut self.buffer.data_mut()[..size], &mut self.linked_jumps, &mut shifts, self.start_of_rare_code, &short_returns);
        self.buffer.set_code_size(new_size);
        self.index_of_last_watchpoint = i32::MIN;
        self.index_of_tail_of_last_watchpoint = i32::MIN;
        shifts
    }

    pub fn take_linked_jumps(&mut self) -> Vec<X86LinkedJump> {
        std::mem::take(&mut self.linked_jumps)
    }

    pub fn take_emitted_jumps(&mut self) -> Vec<X86EmittedJump> {
        std::mem::take(&mut self.emitted_jumps)
    }

    fn did_emit_jump(&mut self, end: AssemblerLabel, kind: X86JumpKind, condition: u8) -> AssemblerLabel {
        if self.records_jumps {
            self.emitted_jumps.push(X86EmittedJump { from: end.offset(), kind, condition });
        }
        end
    }

    pub fn read_rel32_target(code: &[u8], from: AssemblerLabel) -> u32 {
        let off = from.offset() as usize;
        let rel = i32::from_le_bytes(code[off - 4..off].try_into().unwrap());
        (off as i64 + rel as i64) as u32
    }

    pub unsafe fn link_jump_raw(code: *mut u8, from: AssemblerLabel, to: *const u8) {
        Self::set_rel32_raw(code.add(from.offset() as usize), to);
    }

    pub unsafe fn link_call_raw(code: *mut u8, from: AssemblerLabel, to: *const u8) {
        Self::set_rel32_raw(code.add(from.offset() as usize), to);
    }

    pub unsafe fn link_pointer_raw(code: *mut u8, where_: AssemblerLabel, value: usize) {
        let p = code.add(where_.offset() as usize).sub(8);
        std::ptr::write_unaligned(p as *mut usize, value);
    }

    pub unsafe fn set_rel32_raw(from: *mut u8, to: *const u8) {
        let offset = to as isize - from as isize;
        debug_assert!(offset == offset as i32 as isize);
        std::ptr::write_unaligned(from.sub(4) as *mut i32, offset as i32);
    }

    unsafe fn set_rel32(from: *mut u8, to: *const u8) {
        let offset = (to as isize - from as isize) as i32;
        perform_jit_memcpy(from.sub(4), &offset as *const i32 as *const u8, 4);
    }

    pub unsafe fn relink_jump(from: *mut u8, to: *const u8) {
        Self::set_rel32(from, to);
    }

    pub unsafe fn relink_call(from: *mut u8, to: *const u8) {
        Self::set_rel32(from, to);
    }

    pub unsafe fn relink_tail_call(from: *mut u8, to: *const u8) {
        Self::relink_jump(from, to);
    }

    pub unsafe fn repatch_pointer(where_: *mut u8, value: usize) {
        perform_jit_memcpy(where_.sub(8), &value as *const usize as *const u8, 8);
    }

    pub unsafe fn repatch_int32(where_: *mut u8, value: i32) {
        perform_jit_memcpy(where_.sub(4), &value as *const i32 as *const u8, 4);
    }

    pub unsafe fn repatch_int8(where_: *mut u8, value: i8) {
        perform_jit_memcpy(where_.sub(1), &value as *const i8 as *const u8, 1);
    }

    pub unsafe fn read_pointer(where_: *const u8) -> usize {
        std::ptr::read_unaligned(where_.sub(8) as *const usize)
    }

    pub unsafe fn read_call_target(from: *const u8) -> *const u8 {
        let rel = std::ptr::read_unaligned(from.sub(4) as *const i32);
        from.offset(rel as isize)
    }

    pub unsafe fn replace_with_hlt(instruction_start: *mut u8) {
        let op = OP_HLT;
        perform_jit_memcpy(instruction_start, &op, 1);
    }

    pub unsafe fn replace_with_jump(instruction_start: *mut u8, to: *const u8) {
        let distance = to as isize - (instruction_start as isize + 5);
        let mut buf = [0u8; 5];
        buf[0] = OP_JMP_rel32;
        buf[1..5].copy_from_slice(&(distance as i32).to_le_bytes());
        perform_jit_memcpy(instruction_start, buf.as_ptr(), 5);
    }

    pub unsafe fn replace_with_nops(instruction_start: *mut u8, size: usize) {
        let mut buf = vec![0u8; size];
        Self::fill_nops(&mut buf);
        perform_jit_memcpy(instruction_start, buf.as_ptr(), size);
    }

    pub const fn max_jump_replacement_size() -> usize {
        MAX_JUMP_REPLACEMENT_SIZE
    }

    pub const fn patchable_jump_size() -> usize {
        PATCHABLE_JUMP_SIZE
    }

    pub unsafe fn revert_jump_to_movq_i64r(instruction_start: *mut u8, imm: i64, dst: R) {
        let mut buf = [0u8; 10];
        buf[0] = PRE_REX | (1 << 3) | ((dst as u8) >> 3);
        buf[1] = OP_MOV_EAXIv | ((dst as u8) & 7);
        buf[2..10].copy_from_slice(&imm.to_le_bytes());
        perform_jit_memcpy(instruction_start, buf.as_ptr(), 10);
    }

    pub unsafe fn revert_jump_to_movl_i32r(instruction_start: *mut u8, imm: i32, dst: R) {
        let mut buf = [0u8; 6];
        buf[0] = PRE_REX | ((dst as u8) >> 3);
        buf[1] = OP_MOV_EAXIv | ((dst as u8) & 7);
        buf[2..6].copy_from_slice(&imm.to_le_bytes());
        perform_jit_memcpy(instruction_start, buf.as_ptr(), 6);
    }

    pub unsafe fn revert_jump_to_cmpl_ir_force32(instruction_start: *mut u8, imm: i32, dst: R) {
        let mut buf = [0u8; 5];
        buf[0] = OP_GROUP1_EvIz;
        buf[1] = ModRmRegister | (GROUP1_OP_CMP << 3) | dst as u8;
        buf[2..5].copy_from_slice(&imm.to_le_bytes()[0..3]);
        perform_jit_memcpy(instruction_start, buf.as_ptr(), 5);
    }

    pub unsafe fn revert_jump_to_cmpl_im_force32(instruction_start: *mut u8, imm: i32, _offset: i32, dst: R) {
        let mut buf = [0u8; 5];
        buf[0] = OP_GROUP1_EvIz;
        buf[1] = ModRmMemoryNoDisp | (GROUP1_OP_CMP << 3) | dst as u8;
        buf[2..5].copy_from_slice(&imm.to_le_bytes()[0..3]);
        perform_jit_memcpy(instruction_start, buf.as_ptr(), 5);
    }

    pub fn get_call_return_offset(call: AssemblerLabel) -> u32 {
        call.offset()
    }

    pub fn get_difference_between_labels(a: AssemblerLabel, b: AssemblerLabel) -> i32 {
        b.offset() as i32 - a.offset() as i32
    }

    pub fn debug_offset(&self) -> u32 {
        self.buffer.debug_offset()
    }

    pub fn fill_nops(dst: &mut [u8]) {
        const NOPS: [&[u8]; 10] = [
            &[0x90],
            &[0x66, 0x90],
            &[0x0f, 0x1f, 0x00],
            &[0x0f, 0x1f, 0x40, 0x08],
            &[0x0f, 0x1f, 0x44, 0x00, 0x08],
            &[0x66, 0x0f, 0x1f, 0x44, 0x00, 0x08],
            &[0x0f, 0x1f, 0x80, 0x00, 0x02, 0x00, 0x00],
            &[0x0f, 0x1f, 0x84, 0x00, 0x00, 0x02, 0x00, 0x00],
            &[0x66, 0x0f, 0x1f, 0x84, 0x00, 0x00, 0x02, 0x00, 0x00],
            &[0x66, 0x2e, 0x0f, 0x1f, 0x84, 0x00, 0x00, 0x02, 0x00, 0x00],
        ];
        let mut i = 0;
        let mut size = dst.len();
        while size > 0 {
            let nop_size = size.min(15);
            let num_prefixes = if nop_size <= 10 { 0 } else { nop_size - 10 };
            for _ in 0..num_prefixes {
                dst[i] = 0x66;
                i += 1;
            }
            let rest = nop_size - num_prefixes;
            dst[i..i + rest].copy_from_slice(NOPS[rest - 1]);
            i += rest;
            size -= nop_size;
        }
    }

    pub fn emit_nops(&mut self, size: usize) {
        let mut buf = vec![0u8; size];
        Self::fill_nops(&mut buf);
        for b in buf {
            self.put(b);
        }
    }

    pub fn cache_flush(_code: *const u8, _size: usize) {}
}
