// Ported from JavaScriptCore b3/B3LowerToAir.cpp, BSD-2-Clause, Copyright Apple Inc. and the V8 project authors

use super::specials::{air_bank, air_width as type_width, CheckSpecial, PatchpointSpecial, RoleMode};
use super::{air_origin, move_for_type, relaxed_move_for_type, AddrRequestMode, LowerToAir, IS_X86};
use crate::opcode::*;
use crate::types::Type;
use crate::value::ValueId;
use crate::value_rep::ValueRepKind;
use overture_air::arg::{Arg, ArgKind};
use overture_air::inst::Inst;
use overture_air::masm::ResultCondition;
use overture_air::opcode::{Kind as AirKind, Opcode as A};
use overture_air::reg::{FPRInfo, GPRInfo};
use overture_air::tmp::Tmp;

impl<'a> LowerToAir<'a> {
    pub(crate) fn lower(&mut self) {
        let me = self.value;
        let opcode = self.op(me);
        let ty = self.ty(me);
        match opcode {
            Nop => {}
            Identity | Opaque | Trunc => {
                let _ = self.tmp(me);
            }
            Load => {
                let addr = self.addr(me, AddrRequestMode::NoRestriction);
                let r = self.ta(me);
                self.append_trapping(move_for_type(ty), &[addr, r]);
            }
            Load8S | Load8Z | Load16S | Load16Z => {
                let air = match opcode {
                    Load8S => A::Load8SignedExtendTo32,
                    Load8Z => A::Load8,
                    Load16S => A::Load16SignedExtendTo32,
                    _ => A::Load16,
                };
                let addr = self.addr(me, AddrRequestMode::NoRestriction);
                let r = self.ta(me);
                self.append_trapping(air, &[addr, r]);
            }
            Add => {
                let (l, r) = (self.ch(me, 0), self.ch(me, 1));
                self.append_bin_op(A::Add32, A::Add64, A::AddDouble, A::AddFloat, true, l, r);
            }
            Sub => {
                let (l, r) = (self.ch(me, 0), self.ch(me, 1));
                if ty.is_int() && self.is_int(l, 0) {
                    self.append_un_op_int(A::Neg32, A::Neg64, r);
                } else {
                    self.append_bin_op(A::Sub32, A::Sub64, A::SubDouble, A::SubFloat, false, l, r);
                }
            }
            Neg => {
                let c = self.ch(me, 0);
                self.append_un_op(A::Neg32, A::Neg64, A::NegateDouble, A::NegateFloat, c);
            }
            Mul => {
                let (l, r) = (self.ch(me, 0), self.ch(me, 1));
                self.append_bin_op(A::Mul32, A::Mul64, A::MulDouble, A::MulFloat, true, l, r);
            }
            MulHigh | UMulHigh => {
                let (l, r) = (self.ch(me, 0), self.ch(me, 1));
                if IS_X86 {
                    let air = match (opcode, ty) {
                        (MulHigh, Type::Int32) => A::X86MulHigh32,
                        (MulHigh, _) => A::X86MulHigh64,
                        (_, Type::Int32) => A::X86UMulHigh32,
                        _ => A::X86UMulHigh64,
                    };
                    let (eax, edx) = (Arg::from(self.eax), Arg::from(self.edx));
                    let rv = self.ta(r);
                    self.append(A::Move, &[rv, eax]);
                    let lv = self.ta(l);
                    self.append(air, &[lv, eax, edx]);
                    let d = self.ta(me);
                    self.append(A::Move, &[edx, d]);
                } else if opcode == MulHigh {
                    self.append_bin_op(A::MulHigh32, A::MulHigh64, A::Oops, A::Oops, true, l, r);
                } else {
                    self.append_bin_op(A::UMulHigh32, A::UMulHigh64, A::Oops, A::Oops, true, l, r);
                }
            }
            Div | UDiv | Mod | UMod if ty.is_int() && IS_X86 => self.lower_x86_div_mod(opcode),
            Div => {
                if self.proc.value(me).is_chill() {
                    assert!(!IS_X86);
                }
                let (l, r) = (self.ch(me, 0), self.ch(me, 1));
                self.append_bin_op(A::Div32, A::Div64, A::DivDouble, A::DivFloat, false, l, r);
            }
            UDiv => {
                let (l, r) = (self.ch(me, 0), self.ch(me, 1));
                self.append_bin_op(A::UDiv32, A::UDiv64, A::Oops, A::Oops, false, l, r);
            }
            FMin | FMax => {
                assert!(!IS_X86);
                let air = match (opcode, ty) {
                    (FMin, Type::Float) => A::FloatMin,
                    (FMin, _) => A::DoubleMin,
                    (_, Type::Float) => A::FloatMax,
                    _ => A::DoubleMax,
                };
                let (l, r) = (self.ch(me, 0), self.ch(me, 1));
                let (a, b, d) = (self.ta(l), self.ta(r), self.ta(me));
                self.append(air, &[a, b, d]);
            }
            Depend => {
                assert!(!IS_X86);
                let c = self.ch(me, 0);
                self.append_un_op_int(A::Depend32, A::Depend64, c);
            }
            PopCount => {
                let c = self.ch(me, 0);
                let air = if ty == Type::Int32 { A::CountPopulation32 } else { A::CountPopulation64 };
                if self.is_valid_form(air, &[ArgKind::Tmp, ArgKind::Tmp, ArgKind::Tmp]) {
                    let (s, d) = (self.ta(c), self.ta(me));
                    let scratch = self.code.new_tmp(overture_air::width::Bank::FP);
                    self.append(air, &[s, d, scratch.into()]);
                } else {
                    self.append_un_op_int(A::CountPopulation32, A::CountPopulation64, c);
                }
            }
            FTrunc => {
                let c = self.ch(me, 0);
                self.append_un_op(A::Oops, A::Oops, A::TruncDouble, A::TruncFloat, c);
            }
            SExt8To64 | SExt16To64 => {
                let c = self.ch(me, 0);
                let air = if opcode == SExt8To64 { A::SignExtend8To64 } else { A::SignExtend16To64 };
                let (s, d) = (self.ta(c), self.ta(me));
                self.append(air, &[s, d]);
            }
            Const128 => {
                let v = self.proc.value(me).as_v128();
                let d = self.ta(me);
                let v128 = overture_air::masm::V128 { u64x2: [v as u64, (v >> 64) as u64] };
                self.append(A::MoveVector, &[Arg::fp_imm128(v128), d]);
            }
            BottomTuple => {
                self.for_each_imm_or_tmp(me, |this, tmp, ty, _| match ty {
                    Type::Int32 | Type::Int64 => this.append(A::Move, &[Arg::imm(0), tmp]),
                    Type::Float => this.append(A::MoveFloat, &[Arg::fp_imm32(0), tmp]),
                    Type::Double => this.append(A::MoveDouble, &[Arg::fp_imm64(0), tmp]),
                    Type::V128 => this.append(A::MoveVector, &[Arg::fp_imm128(overture_air::masm::V128 { u64x2: [0, 0] }), tmp]),
                    _ => unreachable!(),
                });
            }
            BitAnd => {
                let (l, r) = (self.ch(me, 0), self.ch(me, 1));
                if self.is_int(r, 0xff) && ty.is_int() {
                    self.append_un_op_int(A::ZeroExtend8To32, A::ZeroExtend8To32, l);
                } else if self.is_int(r, 0xffff) && ty.is_int() {
                    self.append_un_op_int(A::ZeroExtend16To32, A::ZeroExtend16To32, l);
                } else if self.is_int(r, 0xffff_ffff) && ty == Type::Int64 {
                    let (s, d) = (self.ta(l), self.ta(me));
                    self.append(A::Move32, &[s, d]);
                } else {
                    self.append_bin_op(A::And32, A::And64, A::AndDouble, A::AndFloat, true, l, r);
                }
            }
            BitOr => {
                let (l, r) = (self.ch(me, 0), self.ch(me, 1));
                self.append_bin_op(A::Or32, A::Or64, A::OrDouble, A::OrFloat, true, l, r);
            }
            BitXor => {
                let (l, r) = (self.ch(me, 0), self.ch(me, 1));
                if self.is_int(r, 1) && self.op(l) == AtomicWeakCAS && self.can_be_internal(l) && !self.crosses_interference(l) {
                    self.commit_internal(Some(l));
                    self.append_cas(l, true);
                    return;
                }
                if ty.is_int() && self.is_int(r, -1) {
                    self.append_un_op_int(A::Not32, A::Not64, l);
                } else {
                    self.append_bin_op(A::Xor32, A::Xor64, A::XorDouble, A::XorFloat, true, l, r);
                }
            }
            Shl | SShr | ZShr | RotR | RotL => {
                let (op32, op64) = match opcode {
                    Shl => (A::Lshift32, A::Lshift64),
                    SShr => (A::Rshift32, A::Rshift64),
                    ZShr => (A::Urshift32, A::Urshift64),
                    RotR => (A::RotateRight32, A::RotateRight64),
                    _ => (A::RotateLeft32, A::RotateLeft64),
                };
                let (v, amount) = (self.ch(me, 0), self.ch(me, 1));
                if opcode == Shl && self.is_int(amount, 1) {
                    self.append_bin_op(A::Add32, A::Add64, A::Oops, A::Oops, true, v, v);
                } else {
                    self.append_shift(op32, op64, v, amount);
                }
            }
            Clz => {
                let c = self.ch(me, 0);
                self.append_un_op_int(A::CountLeadingZeros32, A::CountLeadingZeros64, c);
            }
            Abs => {
                let c = self.ch(me, 0);
                self.append_un_op(A::Oops, A::Oops, A::AbsDouble, A::AbsFloat, c);
            }
            Ceil => {
                let c = self.ch(me, 0);
                self.append_un_op(A::Oops, A::Oops, A::CeilDouble, A::CeilFloat, c);
            }
            Floor => {
                let c = self.ch(me, 0);
                self.append_un_op(A::Oops, A::Oops, A::FloorDouble, A::FloorFloat, c);
            }
            Sqrt => {
                let c = self.ch(me, 0);
                self.append_un_op(A::Oops, A::Oops, A::SqrtDouble, A::SqrtFloat, c);
            }
            BitwiseCast => {
                let c = self.ch(me, 0);
                let air = match self.ty(c) {
                    Type::Int32 => A::Move32ToFloat,
                    Type::Int64 => A::Move64ToDouble,
                    Type::Float => A::MoveFloatTo32,
                    _ => A::MoveDoubleTo64,
                };
                self.append_un_op(air, air, air, air, c);
            }
            IToD | IToF => {
                let c = self.ch(me, 0);
                let air = match (opcode, self.ty(c)) {
                    (IToD, Type::Int32) => A::ConvertInt32ToDouble,
                    (IToD, _) => A::ConvertInt64ToDouble,
                    (_, Type::Int32) => A::ConvertInt32ToFloat,
                    _ => A::ConvertInt64ToFloat,
                };
                let (s, d) = (self.ta(c), self.ta(me));
                self.append(air, &[s, d]);
            }
            FloatToDouble => {
                let c = self.ch(me, 0);
                self.append_un_op(A::Oops, A::Oops, A::Oops, A::ConvertFloatToDouble, c);
            }
            DoubleToFloat => {
                let c = self.ch(me, 0);
                self.append_un_op(A::Oops, A::Oops, A::ConvertDoubleToFloat, A::Oops, c);
            }
            SExt8 | SExt16 => {
                let c = self.ch(me, 0);
                let air = if opcode == SExt8 { A::SignExtend8To32 } else { A::SignExtend16To32 };
                let (s, d) = (self.ta(c), self.ta(me));
                self.append(air, &[s, d]);
            }
            SExt32 => {
                let c = self.ch(me, 0);
                self.append_un_op_int(A::SignExtend32To64, A::SignExtend32To64, c);
            }
            ZExt32 => {
                let c = self.ch(me, 0);
                if self.op(c) == Phi && self.phi_kept_zero_extended(c) {
                    let (s, d) = (self.ta(c), self.ta(me));
                    self.append(A::Move, &[s, d]);
                } else {
                    let (s, d) = (self.ta(c), self.ta(me));
                    self.append(A::Move32, &[s, d]);
                }
            }
            Store | Store8 | Store16 => self.lower_store(opcode),
            Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual | Above | Below | AboveEqual | BelowEqual | EqualOrUnordered => {
                if matches!(opcode, Equal | NotEqual) {
                    let (c0, c1) = (self.ch(me, 0), self.ch(me, 1));
                    if self.op(c0) == AtomicStrongCAS
                        && self.is_canonical_width_atomic(c0)
                        && self.ch(c0, 0) == c1
                        && self.can_be_internal(c0)
                        && !self.crosses_interference(c0)
                    {
                        self.commit_internal(Some(c0));
                        self.append_cas(c0, opcode == NotEqual);
                        return;
                    }
                }
                let inst = self.create_compare(me);
                self.push(inst);
            }
            Select => {
                let config = if self.ty(me).is_int() { super::compare::select_config() } else { super::compare::double_select_config() };
                let inst = self.create_select(config);
                self.push(inst);
            }
            Const32 | Const64 => {
                let value = self.as_int(me);
                let d = self.ta(me);
                let src = if Arg::is_valid_imm_form(value) { Arg::imm(value) } else { Arg::big_imm(value) };
                self.append(A::Move, &[src, d]);
            }
            ConstDouble => {
                let bits = self.proc.value(me).as_double().to_bits() as i64;
                let d = self.ta(me);
                self.append(A::MoveDouble, &[Arg::fp_imm64(bits), d]);
            }
            ConstFloat => {
                let bits = self.proc.value(me).as_float().to_bits() as i64;
                if Arg::is_valid_fp_imm32_form(bits) {
                    let d = self.ta(me);
                    self.append(A::MoveFloat, &[Arg::fp_imm32(bits), d]);
                } else {
                    let scratch = self.code.new_tmp(overture_air::width::Bank::GP);
                    let src = if Arg::is_valid_imm_form(bits) { Arg::imm(bits) } else { Arg::big_imm(bits) };
                    self.append(A::Move, &[src, scratch.into()]);
                    let d = self.ta(me);
                    self.append(A::Move32ToFloat, &[scratch.into(), d]);
                }
            }
            FramePointer => {
                let d = self.ta(me);
                self.append(A::Move, &[Tmp::from(GPRInfo::CALL_FRAME_REGISTER).into(), d]);
            }
            SlotBase => {
                let slot = self.air_slot(self.proc.value(me).slot());
                let address = Arg::stack_id(slot, false, 0);
                let d = self.ta(me);
                self.append(A::Lea64, &[address, d]);
            }
            ArgumentReg => {
                let reg = self.proc.value(me).argument_reg().to_air();
                let d = self.tmp(me);
                if d != Tmp::from(reg) {
                    let inst = Inst::new(relaxed_move_for_type(ty), air_origin(me), &[Tmp::from(reg).into(), d.into()]);
                    self.prologue.push(inst);
                }
            }
            WasmAddress => {
                let c = self.ch(me, 0);
                let pinned = match self.proc.value(me).data {
                    crate::value::ValueData::WasmAddress(reg) => reg.to_air(),
                    _ => unreachable!(),
                };
                let (s, d) = (self.ta(c), self.ta(me));
                self.append(A::Add64, &[s, Tmp::from(pinned).into(), d]);
            }
            Upsilon => self.lower_upsilon(),
            Phi => {
                if ty.is_tuple() {
                    let phi_tmps = self.tuple_phi_to_tmps[&me].clone();
                    let value_tmps = self.tuple_value_to_tmps[&me].clone();
                    let tuple = self.proc.tuple_for_type(ty).to_vec();
                    for (i, t) in tuple.into_iter().enumerate() {
                        self.append(relaxed_move_for_type(t), &[phi_tmps[i].into(), value_tmps[i].into()]);
                    }
                } else {
                    let phi_tmp = self.phi_to_tmp[me.index()];
                    let d = self.ta(me);
                    self.append(relaxed_move_for_type(ty), &[phi_tmp.into(), d]);
                }
            }
            Extract => {
                let tuple = self.ch(me, 0);
                let index = self.proc.value(me).extract_index() as usize;
                let tmps = self.tmps_for_tuple(tuple);
                let d = self.ta(me);
                self.append(relaxed_move_for_type(ty), &[tmps[index].into(), d]);
            }
            Fence => {
                if IS_X86 {
                    self.append(A::MemoryFence, &[]);
                } else {
                    self.append(A::MemoryFence, &[]);
                }
            }
            Return => self.lower_return(),
            Jump => self.append(A::Jump, &[]),
            Branch => {
                if self.try_append_branch_on_int32_overflow_in_memory() || self.try_append_branch_on_int32_overflow() {
                    return;
                }
                let c = self.ch(me, 0);
                if self.can_be_internal(c) && !self.crosses_interference(c) {
                    match self.op(c) {
                        AtomicWeakCAS => {
                            self.commit_internal(Some(c));
                            self.append_cas(c, false);
                            return;
                        }
                        AtomicStrongCAS if self.is_int(self.ch(c, 0), 0) && self.is_canonical_width_atomic(c) => {
                            self.commit_internal(Some(c));
                            self.append_cas(c, true);
                            return;
                        }
                        _ => {}
                    }
                }
                let inst = self.create_branch(c);
                self.push(inst);
            }
            Oops => self.append(A::Oops, &[]),
            EntrySwitch => self.append(A::EntrySwitch, &[]),
            Patchpoint => self.lower_patchpoint(),
            Check => self.lower_check(),
            CheckAdd | CheckSub | CheckMul => self.lower_check_arith(opcode),
            CCall => self.lower_ccall(),
            AtomicWeakCAS | AtomicStrongCAS | AtomicXchgAdd | AtomicXchgSub | AtomicXchgAnd | AtomicXchgOr | AtomicXchgXor | AtomicXchg => {
                self.lower_atomic(opcode)
            }
            _ => panic!("lowerToAir: unsupported opcode {:?}", opcode),
        }
    }

    fn phi_kept_zero_extended(&self, phi: ValueId) -> bool {
        self.phis_kept_zero_extended.contains(&phi)
    }

    fn lower_x86_div_mod(&mut self, opcode: Opcode) {
        let me = self.value;
        let is64 = self.ty(me) == Type::Int64;
        let (l, r) = (self.ch(me, 0), self.ch(me, 1));
        let (eax, edx) = (Arg::from(self.eax), Arg::from(self.edx));
        let move_op = if is64 { A::Move } else { A::Move32 };
        let lv = self.ta(l);
        self.append(move_op, &[lv, eax]);
        let signed = matches!(opcode, Div | Mod);
        if signed {
            let convert = if is64 { A::X86ConvertToQuadWord64 } else { A::X86ConvertToDoubleWord32 };
            self.append(convert, &[eax, edx]);
            let div = if is64 { A::X86Div64 } else { A::X86Div32 };
            let rv = self.ta(r);
            self.append(div, &[eax, edx, rv]);
        } else {
            self.append(A::Xor64, &[edx, edx]);
            let div = if is64 { A::X86UDiv64 } else { A::X86UDiv32 };
            let rv = self.ta(r);
            self.append(div, &[eax, edx, rv]);
        }
        let result = if matches!(opcode, Div | UDiv) { eax } else { edx };
        let d = self.ta(me);
        self.append(move_op, &[result, d]);
    }

    fn lower_store(&mut self, opcode: Opcode) {
        let me = self.value;
        let value = self.ch(me, 0);
        if self.can_be_internal(value) {
            let (op32, op64, commutative): (A, A, bool) = match self.op(value) {
                Add => (A::Add32, A::Add64, true),
                Sub => (A::Sub32, A::Sub64, false),
                BitAnd => (A::And32, A::And64, true),
                BitOr => (A::Or32, A::Or64, true),
                BitXor => (A::Xor32, A::Xor64, true),
                _ => (A::Oops, A::Oops, false),
            };
            let fused = if opcode == Store && op32 != A::Oops {
                let (l, r) = (self.ch(value, 0), self.ch(value, 1));
                self.try_append_store_bin_op(op32, op64, commutative, l, r)
            } else if opcode == Store && self.op(value) == Neg && self.ty(value).is_int() {
                let c = self.ch(value, 0);
                self.try_append_store_un_op(A::Neg32, A::Neg64, c)
            } else {
                false
            };
            if fused {
                self.commit(value);
                return;
            }
        }
        let dest = self.addr(me, AddrRequestMode::NoRestriction);
        self.append_store(me, dest);
    }

    fn lower_upsilon(&mut self) {
        let me = self.value;
        let value = self.ch(me, 0);
        let phi = self.proc.value(me).phi().expect("upsilon without phi");
        let ty = self.ty(value);
        if ty.is_tuple() {
            let src = self.tmps_for_tuple(value);
            let dst = self.tuple_phi_to_tmps[&phi].clone();
            let tuple = self.proc.tuple_for_type(ty).to_vec();
            for (i, t) in tuple.into_iter().enumerate() {
                self.append(relaxed_move_for_type(t), &[src[i].into(), dst[i].into()]);
            }
            return;
        }
        let dst = self.phi_to_tmp[phi.index()];
        let src = self.imm_or_tmp_or_zero_reg(value);
        if ty == Type::Int32 && self.phis_kept_zero_extended.contains(&phi) {
            self.append(A::Move32, &[src, dst.into()]);
            return;
        }
        self.move_to_tmp(relaxed_move_for_type(ty), src, dst);
    }

    fn lower_return(&mut self) {
        let me = self.value;
        if self.num_children(me) == 0 {
            self.append(A::RetVoid, &[]);
            return;
        }
        let value = self.ch(me, 0);
        let gpr = Arg::from(Tmp::from(GPRInfo::RETURN_VALUE_GPR));
        let fpr = Arg::from(Tmp::from(FPRInfo::RETURN_VALUE_FPR));
        match self.ty(value) {
            Type::Int32 => {
                let s = self.imm_or_tmp_or_zero_reg(value);
                self.append(A::Move, &[s, gpr]);
                self.append(A::Ret32, &[gpr]);
            }
            Type::Int64 => {
                let s = self.imm_or_tmp_or_zero_reg(value);
                self.append(A::Move, &[s, gpr]);
                self.append(A::Ret64, &[gpr]);
            }
            Type::Float => {
                let s = self.ta(value);
                self.append(A::MoveFloat, &[s, fpr]);
                self.append(A::RetFloat, &[fpr]);
            }
            Type::Double => {
                let s = self.ta(value);
                self.append(A::MoveDouble, &[s, fpr]);
                self.append(A::RetDouble, &[fpr]);
            }
            other => panic!("cannot return {other}"),
        }
    }

    fn is_terminal_stackmap(&self, value: ValueId) -> bool {
        let data = self.proc.value(value).stackmap().unwrap();
        data.patchpoint.as_ref().is_some_and(|p| p.effects.terminal)
    }

    fn lower_patchpoint(&mut self) {
        let me = self.value;
        let ty = self.ty(me);
        let is_terminal = self.is_terminal_stackmap(me);
        {
            let data = self.proc.value_mut(me).stackmap_mut().unwrap();
            let result_regs: Vec<_> = data.patchpoint.as_ref().unwrap().result_constraints.iter().filter(|r| r.is_reg()).map(|r| r.get_reg()).collect();
            for reg in result_regs {
                data.late_clobbered.remove(reg);
            }
        }
        let data = self.proc.value(me).stackmap().unwrap();
        let patchpoint = data.patchpoint.clone().expect("not a patchpoint");
        let result_types = if ty == Type::Void {
            Vec::new()
        } else if ty.is_tuple() {
            self.proc.tuple_for_type(ty).to_vec()
        } else {
            vec![ty]
        };
        let info = self.stackmap_info(me, is_terminal);
        let special = PatchpointSpecial {
            info,
            result_types: result_types.clone(),
            result_constraints: patchpoint.result_constraints.clone(),
            num_gp_scratch_registers: patchpoint.num_gp_scratch_registers as usize,
            num_fp_scratch_registers: patchpoint.num_fp_scratch_registers as usize,
            uses_simd: self.proc.policy().allows_simd,
        };
        let special_arg = self.add_special(Box::new(special));
        let mut args = vec![special_arg];
        let mut after: Vec<Inst> = Vec::new();
        let result_tmps: Vec<Tmp> = if ty == Type::Void {
            Vec::new()
        } else if ty.is_tuple() {
            self.tmps_for_tuple(me)
        } else {
            vec![self.tmp(me)]
        };
        for (i, &t) in result_types.iter().enumerate() {
            let constraint = patchpoint.result_constraints[i];
            let result = result_tmps[i];
            match constraint.kind() {
                ValueRepKind::Register => {
                    let reg = Tmp::from(constraint.get_reg().to_air());
                    args.push(reg.into());
                    after.push(Inst::new(relaxed_move_for_type(t), self.origin(), &[reg.into(), result.into()]));
                }
                ValueRepKind::StackArgument => {
                    let arg = Arg::call_arg(constraint.offset_from_sp() as i32);
                    args.push(arg);
                    after.push(Inst::new(move_for_type(t), self.origin(), &[arg, result.into()]));
                }
                _ => args.push(result.into()),
            }
        }
        self.fill_stackmap(&mut args, me, 0);
        for _ in 0..patchpoint.num_gp_scratch_registers {
            args.push(self.code.new_tmp(overture_air::width::Bank::GP).into());
        }
        for _ in 0..patchpoint.num_fp_scratch_registers {
            args.push(self.code.new_tmp(overture_air::width::Bank::FP).into());
        }
        self.append_patch(me, args);
        for inst in after {
            self.push(inst);
        }
    }

    fn check_special(&mut self, value: ValueId, check_kind: AirKind, num_check_args: usize, role_mode: RoleMode, num_b3_args: usize) -> Arg {
        let info = self.stackmap_info(value, false);
        self.add_special(Box::new(CheckSpecial { info, check_kind, role_mode, num_check_args, num_b3_args }))
    }

    fn lower_check(&mut self) {
        let me = self.value;
        let c = self.ch(me, 0);
        if self.is_int(c, 0) {
            self.commit(c);
            return;
        }
        let branch = self.create_branch(c);
        let special = self.check_special(me, branch.kind, branch.args.len(), RoleMode::SameAsRep, 1);
        let mut args = vec![special];
        args.extend(branch.args);
        self.fill_stackmap(&mut args, me, 1);
        self.append_patch(me, args);
    }

    fn lower_check_arith(&mut self, opcode: Opcode) {
        let me = self.value;
        let is64 = self.ty(me) == Type::Int64;
        let (left, right) = (self.ch(me, 0), self.ch(me, 1));
        let result = self.tmp(me);
        let air = match (opcode, is64) {
            (CheckAdd, false) => A::BranchAdd32,
            (CheckAdd, true) => A::BranchAdd64,
            (CheckSub, false) => A::BranchSub32,
            (CheckSub, true) => A::BranchSub64,
            (_, false) => A::BranchMul32,
            (_, true) => A::BranchMul64,
        };
        if opcode == CheckSub && self.is_int(left, 0) {
            let neg = if is64 { A::BranchNeg64 } else { A::BranchNeg32 };
            let r = self.ta(right);
            self.append(relaxed_move_for_type(self.ty(me)), &[r, result.into()]);
            let special = self.check_special(me, AirKind::new(neg), 2, RoleMode::ForceLateUse, 2);
            let mut args = vec![special, Arg::res_cond(ResultCondition::Overflow), result.into()];
            self.fill_stackmap(&mut args, me, 2);
            self.append_patch(me, args);
            return;
        }
        let role_mode = if opcode == CheckAdd { RoleMode::ForceLateUseUnlessRecoverable } else { RoleMode::ForceLateUse };
        let overflow = Arg::res_cond(ResultCondition::Overflow);
        let right_imm = self.imm(right);
        let mut args;
        if right_imm.is_set() && self.is_valid_form(air, &[ArgKind::ResCond, ArgKind::Tmp, ArgKind::Imm, ArgKind::Tmp]) {
            let l = self.ta(left);
            let special = self.check_special(me, AirKind::new(air), 4, role_mode, 2);
            args = vec![special, overflow, l, right_imm, result.into()];
        } else if self.is_valid_form(air, &[ArgKind::ResCond, ArgKind::Tmp, ArgKind::Tmp, ArgKind::Tmp]) {
            let (l, r) = (self.ta(left), self.ta(right));
            let special = self.check_special(me, AirKind::new(air), 4, role_mode, 2);
            args = vec![special, overflow, l, r, result.into()];
        } else {
            let l = self.ta(left);
            self.append(relaxed_move_for_type(self.ty(me)), &[l, result.into()]);
            let r = if right_imm.is_set() && self.is_valid_form(air, &[ArgKind::ResCond, ArgKind::Imm, ArgKind::Tmp]) {
                right_imm
            } else {
                self.ta(right)
            };
            let special = self.check_special(me, AirKind::new(air), 3, role_mode, 2);
            args = vec![special, overflow, r, result.into()];
        }
        self.fill_stackmap(&mut args, me, 2);
        self.append_patch(me, args);
    }

    fn lower_ccall(&mut self) {
        use overture_air::ccalling_convention::{build_ccall, c_call_argument_register_count, c_call_argument_register_width, c_call_result, c_call_result_count, compute_ccalling_convention};
        use overture_air::emit_shuffle::{create_shuffle, ShufflePair};
        let me = self.value;
        let origin = air_origin(me);
        let direct_callee = self.proc.direct_callee(me);
        let defer_to_after_reg_alloc = self.is_rare && self.code.opt_level() >= 2 && direct_callee.is_none();
        if defer_to_after_reg_alloc {
            let mut args = vec![Arg::special(self.code.c_call_special())];
            let callee = self.ch(me, 0);
            let callee_tmp = self.tmp(callee);
            args.push(callee_tmp.into());
            if self.ty(me) != Type::Void {
                self.for_each_imm_or_tmp(me, |_, arg, _, _| args.push(arg));
            }
            for i in 1..self.num_children(me) {
                let child = self.ch(me, i);
                args.push(self.imm_or_tmp(child));
            }
            self.push(Inst::with_vec(AirKind::new(A::ColdCCall), origin, args));
            return;
        }
        let mut destinations = compute_ccalling_convention(self.code, origin);
        let result_count = c_call_result_count(self.code, origin);
        let mut result_dsts: Vec<Arg> = Vec::new();
        if self.ty(me) != Type::Void {
            self.for_each_imm_or_tmp(me, |_, arg, _, _| result_dsts.push(arg));
        }
        let mut shuffle_pairs = Vec::new();
        let mut has_register_source = false;
        let mut destination_index = 1;
        for i in 1..self.num_children(me) {
            let child = self.ch(me, i);
            let src = self.imm_or_tmp(child);
            let child_ty = super::air_procedure_type(self.ty(child));
            let width = c_call_argument_register_width(child_ty);
            for _ in 0..c_call_argument_register_count(child_ty) {
                let pair = ShufflePair::new(src.clone(), destinations[destination_index].clone(), width);
                destination_index += 1;
                has_register_source |= pair.src().is_reg();
                shuffle_pairs.push(pair);
            }
        }
        if has_register_source {
            self.code.proc_mut().set_uses_shuffle(true);
            self.push(create_shuffle(origin, &shuffle_pairs));
        } else {
            for pair in &shuffle_pairs {
                if pair.dst().is_memory() {
                    for inst in pair.insts(self.code, origin) {
                        self.push(inst);
                    }
                }
            }
            for pair in &shuffle_pairs {
                if !pair.dst().is_memory() {
                    for inst in pair.insts(self.code, origin) {
                        self.push(inst);
                    }
                }
            }
        }
        destinations[0] = match direct_callee {
            Some(_) => {
                let placeholder = self.ch(me, 0);
                if self.can_be_internal(placeholder) {
                    self.commit_internal(Some(placeholder));
                }
                Arg::big_imm(0)
            }
            None => {
                let callee = self.ch(me, 0);
                self.tmp(callee).into()
            }
        };
        let result_dst0 = if result_count >= 1 { result_dsts[0].clone() } else { Arg::default() };
        let result_dst1 = if result_count >= 2 { result_dsts[1].clone() } else { Arg::default() };
        let mut call = build_ccall(self.code, origin, &destinations);
        if let Some(direct) = direct_callee {
            call.args[0] = Arg::special(self.code.direct_c_call_special(direct.symbol, direct.addend));
        }
        self.push(call);
        match self.ty(me) {
            Type::Void => {}
            Type::Tuple(_) => {
                let r0 = c_call_result(self.code, origin, 0);
                let r1 = c_call_result(self.code, origin, 1);
                self.append(A::Move, &[r0.into(), result_dst0]);
                self.append(A::Move, &[r1.into(), result_dst1]);
            }
            Type::Float => {
                let r = c_call_result(self.code, origin, 0);
                self.append(A::MoveFloat, &[r.into(), result_dst0]);
            }
            Type::Double => {
                let r = c_call_result(self.code, origin, 0);
                self.append(A::MoveDouble, &[r.into(), result_dst0]);
            }
            Type::Int32 => {
                let mut r = c_call_result(self.code, origin, 0);
                if self.code.policy().registers.zero_extended.contains(r.reg(), overture_air::reg::IGNORE_VECTORS) {
                    let wide = self.code.new_tmp(overture_air::width::GP);
                    self.append(A::Move, &[r.into(), wide.into()]);
                    r = wide;
                }
                self.append(A::Move32, &[r.into(), result_dst0]);
            }
            Type::Int64 => {
                let r = c_call_result(self.code, origin, 0);
                self.append(A::Move, &[r.into(), result_dst0]);
            }
            Type::V128 => {
                let r = c_call_result(self.code, origin, 0);
                self.append(A::MoveVector, &[r.into(), result_dst0]);
            }
        }
    }
}
