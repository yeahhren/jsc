// Ported from JavaScriptCore b3/B3LowerToAir.cpp, BSD-2-Clause, Copyright Apple Inc.
use super::*;
use crate::opcode::Opcode::{self, AtomicStrongCAS, AtomicWeakCAS, AtomicXchg, AtomicXchgAdd, AtomicXchgAnd, AtomicXchgOr, AtomicXchgSub, AtomicXchgXor, Branch};
use crate::types::Width as B3Width;
use overture_air::arg::{Arg, ArgKind};
use overture_air::basic_block::{BlockId as AirBlockId, FrequentedBlock as AirFrequentedBlock};
use overture_air::masm::{RelationalCondition, ResultCondition, StatusCondition};
use overture_air::opcode::Opcode as A;
use overture_air::width::Bank as AirBank;

macro_rules! opcode_for_width {
    ($w:expr, $a8:ident, $a16:ident, $a32:ident, $a64:ident) => {
        match $w {
            B3Width::W8 => A::$a8,
            B3Width::W16 => A::$a16,
            B3Width::W32 => A::$a32,
            _ => A::$a64,
        }
    };
}

macro_rules! opcode_for_canonical_width {
    ($w:expr, $a32:ident, $a64:ident) => {
        if $w == B3Width::W64 { A::$a64 } else { A::$a32 }
    };
}

fn load_link_opcode(width: B3Width, fence: bool) -> A {
    if fence {
        opcode_for_width!(width, LoadLinkAcq8, LoadLinkAcq16, LoadLinkAcq32, LoadLinkAcq64)
    } else {
        opcode_for_width!(width, LoadLink8, LoadLink16, LoadLink32, LoadLink64)
    }
}

fn store_cond_opcode(width: B3Width, fence: bool) -> A {
    if fence {
        opcode_for_width!(width, StoreCondRel8, StoreCondRel16, StoreCondRel32, StoreCondRel64)
    } else {
        opcode_for_width!(width, StoreCond8, StoreCond16, StoreCond32, StoreCond64)
    }
}

impl<'a> LowerToAir<'a> {
    fn is_set_arg(arg: &Arg) -> bool {
        arg.kind() != ArgKind::Invalid
    }

    fn inst_at(&self, kind: A, value: ValueId, args: &[Arg]) -> Inst {
        let _ = value;
        Inst::new(kind, self.origin(), args)
    }

    fn block_append_trapping(&mut self, block: AirBlockId, kind: A, args: &[Arg]) {
        let inst = self.inst_at(kind, self.value, args);
        let inst = self.trapping_inst_for(self.value, inst);
        self.block_append_inst(block, inst);
    }

    pub(crate) fn is_canonical_width_atomic(&self, v: ValueId) -> bool {
        matches!(self.access_width(v), B3Width::W32 | B3Width::W64)
    }

    pub(crate) fn append_cas(&mut self, atomic: ValueId, invert: bool) {
        let me = self.value;
        let is_branch = self.op(me) == Branch;
        let is_strong = self.op(atomic) == AtomicStrongCAS;
        let returns_old_value = self.op(me) == AtomicStrongCAS;
        let has_fence = self.has_fence(atomic);
        let width = self.access_width(atomic);
        let address = self.addr(atomic, AddrRequestMode::PreferSimpleAddr);

        let (value_result_tmp, bool_result_tmp) = if returns_old_value {
            assert!(!invert);
            (self.tmp(me), self.code.new_tmp(AirBank::GP))
        } else if is_branch {
            (self.code.new_tmp(AirBank::GP), self.code.new_tmp(AirBank::GP))
        } else {
            (self.code.new_tmp(AirBank::GP), self.tmp(me))
        };
        let success_bool_result_tmp = if is_strong && !is_branch { self.code.new_tmp(AirBank::GP) } else { bool_result_tmp };

        let (c0, c1) = (self.ch(atomic, 0), self.ch(atomic, 1));
        let expected_value_tmp = self.tmp(c0);
        let new_value_tmp = self.tmp(c1);

        let current = self.air_block(self.block);
        let (mut success, mut failure) = (None, None);
        if is_branch {
            let block = self.code.block(current);
            success = Some(block.successor(invert as usize));
            failure = Some(block.successor(!invert as usize));
        }

        let access_type = self.access_type(atomic);
        if IS_X86 {
            let eax = self.eax;
            let src = self.imm_or_tmp_or_zero_reg(c0);
            self.move_to_tmp(relaxed_move_for_type(access_type), src, eax);
            if returns_old_value {
                let op = opcode_for_width!(width, AtomicStrongCAS8, AtomicStrongCAS16, AtomicStrongCAS32, AtomicStrongCAS64);
                self.append_trapping(op, &[eax.into(), new_value_tmp.into(), address]);
                self.append(relaxed_move_for_type(access_type), &[eax.into(), value_result_tmp.into()]);
            } else if is_branch {
                let op = opcode_for_width!(width, BranchAtomicStrongCAS8, BranchAtomicStrongCAS16, BranchAtomicStrongCAS32, BranchAtomicStrongCAS64);
                self.append_trapping(op, &[Arg::status_cond(StatusCondition::Success), eax.into(), new_value_tmp.into(), address]);
                self.set_successors(current, &[success.unwrap(), failure.unwrap()]);
            } else {
                let op = opcode_for_width!(width, AtomicStrongCAS8, AtomicStrongCAS16, AtomicStrongCAS32, AtomicStrongCAS64);
                let cond = if invert { StatusCondition::Failure } else { StatusCondition::Success };
                self.append_trapping(op, &[Arg::status_cond(cond), eax.into(), new_value_tmp.into(), address, bool_result_tmp.into()]);
            }
            return;
        }

        if self.proc.policy().supports_atomic_memory_operations {
            if is_branch {
                match width {
                    B3Width::W8 => self.append(A::ZeroExtend8To32, &[expected_value_tmp.into(), expected_value_tmp.into()]),
                    B3Width::W16 => self.append(A::ZeroExtend16To32, &[expected_value_tmp.into(), expected_value_tmp.into()]),
                    B3Width::W32 | B3Width::W64 => {}
                    B3Width::W128 => unreachable!(),
                }
            }
            self.append(relaxed_move_for_type(access_type), &[expected_value_tmp.into(), value_result_tmp.into()]);
            let op = opcode_for_width!(width, AtomicStrongCAS8, AtomicStrongCAS16, AtomicStrongCAS32, AtomicStrongCAS64);
            self.append_trapping(op, &[value_result_tmp.into(), new_value_tmp.into(), address]);
            if returns_old_value {
                return;
            }
            if is_branch {
                let op = if width == B3Width::W64 { A::Branch64 } else { A::Branch32 };
                self.append_trapping(op, &[Arg::rel_cond(RelationalCondition::Equal), value_result_tmp.into(), expected_value_tmp.into()]);
                self.set_successors(current, &[success.unwrap(), failure.unwrap()]);
                return;
            }
            let op = opcode_for_canonical_width!(width, Compare32, Compare64);
            let cond = if invert { RelationalCondition::NotEqual } else { RelationalCondition::Equal };
            self.append(op, &[Arg::rel_cond(cond), value_result_tmp.into(), expected_value_tmp.into(), bool_result_tmp.into()]);
            return;
        }

        assert!(!IS_X86);
        let reloop_block = self.new_block();
        let store_block = self.new_block();
        let success_block = if !is_branch && is_strong { Some(self.new_block()) } else { None };
        let fail_block = if !is_branch {
            let b = self.new_block();
            failure = Some(AirFrequentedBlock::from(b));
            Some(b)
        } else {
            None
        };
        let strong_fail_block = if is_strong && has_fence { Some(self.new_block()) } else { None };
        let failure = failure.unwrap();
        let comparison_fail = match strong_fail_block {
            Some(b) if is_strong => AirFrequentedBlock::from(b),
            _ => failure,
        };
        let weak_fail = if is_strong { AirFrequentedBlock::from(reloop_block) } else { failure };

        let (begin_block, done_block) = self.split_block();
        self.append(A::Jump, &[]);
        self.set_successors(begin_block, &[reloop_block.into()]);

        self.block_append_trapping(reloop_block, load_link_opcode(width, has_fence), &[address.clone(), value_result_tmp.into()]);
        let branch = opcode_for_canonical_width!(width, Branch32, Branch64);
        self.block_append(reloop_block, branch, &[Arg::rel_cond(RelationalCondition::NotEqual), value_result_tmp.into(), expected_value_tmp.into()]);
        self.set_successors(reloop_block, &[comparison_fail, store_block.into()]);

        self.block_append_trapping(store_block, store_cond_opcode(width, has_fence), &[new_value_tmp.into(), address.clone(), success_bool_result_tmp.into()]);
        if is_branch {
            self.block_append(store_block, A::BranchTest32, &[Arg::res_cond(ResultCondition::Zero), bool_result_tmp.into(), bool_result_tmp.into()]);
            self.set_successors(store_block, &[success.unwrap(), weak_fail]);
            self.code.block_mut(done_block).successors.clear();
            assert!(self.code.block(done_block).insts.is_empty());
            self.block_append(done_block, A::Oops, &[]);
        } else {
            if is_strong {
                let success_block = success_block.unwrap();
                self.block_append(store_block, A::BranchTest32, &[Arg::res_cond(ResultCondition::Zero), success_bool_result_tmp.into(), success_bool_result_tmp.into()]);
                self.set_successors(store_block, &[success_block.into(), reloop_block.into()]);
                self.block_append(success_block, A::Move, &[Arg::imm(!invert as i64), bool_result_tmp.into()]);
                self.block_append(success_block, A::Jump, &[]);
                self.set_successors(success_block, &[done_block.into()]);
            } else {
                if !invert {
                    self.block_append(store_block, A::Xor32, &[Arg::bit_imm(1), bool_result_tmp.into(), bool_result_tmp.into()]);
                }
                self.block_append(store_block, A::Jump, &[]);
                self.set_successors(store_block, &[done_block.into()]);
            }
            let fail_block = fail_block.unwrap();
            self.block_append(fail_block, A::Move, &[Arg::imm(invert as i64), bool_result_tmp.into()]);
            self.block_append(fail_block, A::Jump, &[]);
            self.set_successors(fail_block, &[done_block.into()]);
        }

        if let Some(strong_fail_block) = strong_fail_block {
            let tmp = self.code.new_tmp(AirBank::GP);
            self.block_append_trapping(strong_fail_block, store_cond_opcode(width, has_fence), &[value_result_tmp.into(), address, tmp.into()]);
            self.block_append(strong_fail_block, A::BranchTest32, &[Arg::res_cond(ResultCondition::Zero), tmp.into(), tmp.into()]);
            self.set_successors(strong_fail_block, &[failure, reloop_block.into()]);
        }
    }

    fn append_void_atomic(&mut self, atomic_opcode: A) -> bool {
        let me = self.value;
        if self.use_counts.num_uses(me) != 0 {
            return false;
        }
        let address = self.addr(me, AddrRequestMode::PreferSimpleAddr);
        let c0 = self.ch(me, 0);
        let imm = self.imm(c0);
        if Self::is_set_arg(&imm) && self.is_valid_form(atomic_opcode, &[ArgKind::Imm, address.kind()]) {
            self.append_trapping(atomic_opcode, &[imm, address]);
            return true;
        }
        if self.is_valid_form(atomic_opcode, &[ArgKind::Tmp, address.kind()]) {
            let t = self.ta(c0);
            self.append_trapping(atomic_opcode, &[t, address]);
            return true;
        }
        false
    }

    fn append_general_atomic(&mut self, opcode: A, commutative: bool) {
        let me = self.value;
        let address = self.addr(me, AddrRequestMode::PreferSimpleAddr);
        let c0 = self.ch(me, 0);
        let old_value = self.code.new_tmp(AirBank::GP);
        let new_value = if opcode == A::Nop { self.tmp(c0) } else { self.code.new_tmp(AirBank::GP) };
        let ty = self.ty(me);
        let width = self.access_width(me);
        let has_fence = self.has_fence(me);
        let me_tmp = self.ta(me);
        self.append(relaxed_move_for_type(ty), &[old_value.into(), me_tmp]);

        let reloop_block = self.new_block();
        let (begin_block, done_block) = self.split_block();
        self.append(A::Jump, &[]);
        self.set_successors(begin_block, &[reloop_block.into()]);

        let prepare_opcode = if IS_X86 {
            match width {
                B3Width::W8 => A::Load8SignedExtendTo32,
                B3Width::W16 => A::Load16SignedExtendTo32,
                B3Width::W32 => A::Move32,
                B3Width::W64 => A::Move,
                B3Width::W128 => unreachable!(),
            }
        } else {
            load_link_opcode(width, has_fence)
        };
        self.block_append_trapping(reloop_block, prepare_opcode, &[address.clone(), old_value.into()]);

        if opcode != A::Nop {
            let imm = self.imm(c0);
            let bit_imm = self.bit_imm(c0);
            if commutative && Self::is_set_arg(&imm) && self.is_valid_form(opcode, &[ArgKind::Imm, ArgKind::Tmp, ArgKind::Tmp]) {
                self.block_append(reloop_block, opcode, &[imm, old_value.into(), new_value.into()]);
            } else if Self::is_set_arg(&imm) && self.is_valid_form(opcode, &[ArgKind::Tmp, ArgKind::Imm, ArgKind::Tmp]) {
                self.block_append(reloop_block, opcode, &[old_value.into(), imm, new_value.into()]);
            } else if commutative && Self::is_set_arg(&bit_imm) && self.is_valid_form(opcode, &[ArgKind::BitImm, ArgKind::Tmp, ArgKind::Tmp]) {
                self.block_append(reloop_block, opcode, &[bit_imm, old_value.into(), new_value.into()]);
            } else if self.is_valid_form(opcode, &[ArgKind::Tmp, ArgKind::Tmp, ArgKind::Tmp]) {
                let t = self.ta(c0);
                self.block_append(reloop_block, opcode, &[old_value.into(), t, new_value.into()]);
            } else {
                self.block_append(reloop_block, relaxed_move_for_type(ty), &[old_value.into(), new_value.into()]);
                if Self::is_set_arg(&imm) && self.is_valid_form(opcode, &[ArgKind::Imm, ArgKind::Tmp]) {
                    self.block_append(reloop_block, opcode, &[imm, new_value.into()]);
                } else {
                    let t = self.ta(c0);
                    self.block_append(reloop_block, opcode, &[t, new_value.into()]);
                }
            }
        }

        if IS_X86 {
            let cas = opcode_for_width!(width, BranchAtomicStrongCAS8, BranchAtomicStrongCAS16, BranchAtomicStrongCAS32, BranchAtomicStrongCAS64);
            let eax = self.eax;
            self.block_append(reloop_block, relaxed_move_for_type(ty), &[old_value.into(), eax.into()]);
            self.block_append_trapping(reloop_block, cas, &[Arg::status_cond(StatusCondition::Success), eax.into(), new_value.into(), address]);
        } else {
            let bool_result = self.code.new_tmp(AirBank::GP);
            self.block_append_trapping(reloop_block, store_cond_opcode(width, has_fence), &[new_value.into(), address, bool_result.into()]);
            self.block_append(reloop_block, A::BranchTest32, &[Arg::res_cond(ResultCondition::Zero), bool_result.into(), bool_result.into()]);
        }
        self.set_successors(reloop_block, &[done_block.into(), reloop_block.into()]);
    }

    fn append_xchg_with_form(&mut self, opcode: A, allow_two_operand: bool) -> bool {
        let me = self.value;
        let address = self.addr(me, AddrRequestMode::PreferSimpleAddr);
        let c0 = self.ch(me, 0);
        if self.is_valid_form(opcode, &[ArgKind::Tmp, address.kind(), ArgKind::Tmp]) {
            let (t, d) = (self.ta(c0), self.ta(me));
            self.append_trapping(opcode, &[t, address, d]);
            return true;
        }
        if allow_two_operand && self.is_valid_form(opcode, &[ArgKind::Tmp, address.kind()]) {
            let ty = self.ty(me);
            let (t, d) = (self.ta(c0), self.ta(me));
            self.append(relaxed_move_for_type(ty), &[t, d.clone()]);
            self.append_trapping(opcode, &[d, address]);
            return true;
        }
        false
    }

    pub(crate) fn lower_atomic(&mut self, opcode: Opcode) {
        let me = self.value;
        let width = self.access_width(me);
        match opcode {
            AtomicWeakCAS | AtomicStrongCAS => self.append_cas(me, false),
            AtomicXchgAdd => {
                if self.append_void_atomic(opcode_for_width!(width, AtomicAdd8, AtomicAdd16, AtomicAdd32, AtomicAdd64)) {
                    return;
                }
                if self.append_xchg_with_form(opcode_for_width!(width, AtomicXchgAdd8, AtomicXchgAdd16, AtomicXchgAdd32, AtomicXchgAdd64), true) {
                    return;
                }
                self.append_general_atomic(opcode_for_canonical_width!(width, Add32, Add64), true);
            }
            AtomicXchgSub => {
                if self.append_void_atomic(opcode_for_width!(width, AtomicSub8, AtomicSub16, AtomicSub32, AtomicSub64)) {
                    return;
                }
                self.append_general_atomic(opcode_for_canonical_width!(width, Sub32, Sub64), false);
            }
            AtomicXchgAnd => {
                if self.append_void_atomic(opcode_for_width!(width, AtomicAnd8, AtomicAnd16, AtomicAnd32, AtomicAnd64)) {
                    return;
                }
                if self.proc.policy().supports_atomic_memory_operations {
                    let address = self.addr(me, AddrRequestMode::PreferSimpleAddr);
                    let op = opcode_for_width!(width, AtomicXchgClear8, AtomicXchgClear16, AtomicXchgClear32, AtomicXchgClear64);
                    if self.is_valid_form(op, &[ArgKind::Tmp, address.kind(), ArgKind::Tmp]) {
                        let c0 = self.ch(me, 0);
                        let (t, d) = (self.ta(c0), self.ta(me));
                        self.append(opcode_for_canonical_width!(width, Not32, Not64), &[t, d.clone()]);
                        self.append_trapping(op, &[d.clone(), address, d]);
                        return;
                    }
                }
                self.append_general_atomic(opcode_for_canonical_width!(width, And32, And64), true);
            }
            AtomicXchgOr => {
                if self.append_void_atomic(opcode_for_width!(width, AtomicOr8, AtomicOr16, AtomicOr32, AtomicOr64)) {
                    return;
                }
                if self.append_xchg_with_form(opcode_for_width!(width, AtomicXchgOr8, AtomicXchgOr16, AtomicXchgOr32, AtomicXchgOr64), false) {
                    return;
                }
                self.append_general_atomic(opcode_for_canonical_width!(width, Or32, Or64), true);
            }
            AtomicXchgXor => {
                if self.append_void_atomic(opcode_for_width!(width, AtomicXor8, AtomicXor16, AtomicXor32, AtomicXor64)) {
                    return;
                }
                if self.append_xchg_with_form(opcode_for_width!(width, AtomicXchgXor8, AtomicXchgXor16, AtomicXchgXor32, AtomicXchgXor64), false) {
                    return;
                }
                self.append_general_atomic(opcode_for_canonical_width!(width, Xor32, Xor64), true);
            }
            AtomicXchg => {
                if self.append_xchg_with_form(opcode_for_width!(width, AtomicXchg8, AtomicXchg16, AtomicXchg32, AtomicXchg64), true) {
                    return;
                }
                self.append_general_atomic(A::Nop, false);
            }
            _ => unreachable!(),
        }
    }
}
