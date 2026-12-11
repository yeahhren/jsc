// Ported from JavaScriptCore b3/air/AirLowerStackArgs.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_zdef, Arg, ArgKind, Role};
use crate::code::Code;
use crate::frame_layout::SlotArea;
use crate::insertion_set::InsertionSet;
use crate::inst::Inst;
use crate::opcode::Opcode;
use crate::reg::{GPRInfo, GPRReg, STACK_POINTER_REGISTER};
use crate::stack_slot::StackSlotKind;
use crate::tmp::Tmp;
use crate::width::{bytes_for_width, conservative_register_bytes, conservative_register_bytes_without_vectors, pointer_width, Bank, Width};

fn extended_offset_addr_register() -> GPRReg {
    panic!("extendedOffsetAddrRegister is only available on ARM64 and RISCV64")
}

struct StackAddr<'a> {
    code: &'a Code,
    bytes_below_frame_record: u32,
    has_frame_record: bool,
    extended_offset_addr_reg_in_use: bool,
}

impl StackAddr<'_> {
    fn get(&mut self, insertion_set: &mut InsertionSet, insertion_index: usize, inst: &Inst, arg_index: usize, width: Width, offset_from_fp: i64) -> Arg {
        let code = self.code;
        let offset_from_sp = (offset_from_fp + self.bytes_below_frame_record as i64) as i32;
        let offset_from_fp32 = offset_from_fp as i32;
        if inst.admits_extended_offset_addr(arg_index) {
            return Arg::extended_offset_addr(offset_from_fp32);
        }
        if !self.has_frame_record {
            return Arg::addr(Tmp::from(STACK_POINTER_REGISTER), offset_from_sp);
        }
        if code.policy().frame.prefers_stack_pointer_addresses
            && offset_from_fp < i8::MIN as i64
            && offset_from_sp >= 0
            && offset_from_sp <= i8::MAX as i32
        {
            return Arg::addr(Tmp::from(STACK_POINTER_REGISTER), offset_from_sp);
        }
        let result = Arg::addr(Tmp::from(GPRInfo::CALL_FRAME_REGISTER), offset_from_fp32);
        if result.is_valid_form(Opcode::Move, Some(width)) {
            return result;
        }
        if code.frame_layout().slot_area == SlotArea::AboveFrameRecord {
            if inst.kind.opcode == Opcode::Patch {
                return Arg::extended_offset_addr(offset_from_fp32);
            }
            assert!(!self.extended_offset_addr_reg_in_use && Arg::is_valid_imm_form(offset_from_fp));
            let tmp = Tmp::from(extended_offset_addr_register());
            self.extended_offset_addr_reg_in_use = true;
            insertion_set.insert(
                insertion_index,
                Inst::new(Opcode::Add64, inst.origin, &[Arg::imm(offset_from_fp), Tmp::from(GPRInfo::CALL_FRAME_REGISTER).into(), tmp.into()]),
            );
            return Arg::addr(tmp, 0);
        }
        let result = Arg::addr(Tmp::from(STACK_POINTER_REGISTER), offset_from_sp);
        if result.is_valid_form(Opcode::Move, Some(width)) {
            return result;
        }
        if inst.kind.opcode == Opcode::Patch {
            return Arg::extended_offset_addr(offset_from_fp32);
        }
        assert!(!self.extended_offset_addr_reg_in_use);
        let tmp = Tmp::from(extended_offset_addr_register());
        self.extended_offset_addr_reg_in_use = true;
        let large_offset = if Arg::is_valid_imm_form(offset_from_sp as i64) { Arg::imm(offset_from_sp as i64) } else { Arg::big_imm(offset_from_sp as i64) };
        insertion_set.insert(insertion_index, Inst::new(Opcode::Move, inst.origin, &[large_offset, tmp.into()]));
        insertion_set.insert(insertion_index, Inst::new(Opcode::Add64, inst.origin, &[Tmp::from(STACK_POINTER_REGISTER).into(), tmp.into()]));
        Arg::addr(tmp, 0)
    }
}

fn is_move(inst: &Inst) -> Option<Width> {
    match inst.kind.opcode {
        Opcode::Move => Some(pointer_width()),
        Opcode::Move32 | Opcode::MoveFloat => Some(Width::W32),
        Opcode::MoveDouble => Some(Width::W64),
        Opcode::MoveVector => Some(Width::W128),
        _ => None,
    }
}

pub fn lower_stack_args(code: &mut Code) {
    code.set_last_phase_name("lowerStackArgs");
    let conservative_call_arg_bytes =
        if code.uses_simd() { conservative_register_bytes(Bank::FP) } else { conservative_register_bytes_without_vectors(Bank::FP) } as i32;

    let is_arm64 = cfg!(target_arch = "aarch64");
    let mut sites: Vec<(crate::basic_block::BlockId, usize)> = Vec::new();
    let has_frame_record = code.frame_layout().has_frame_record;
    let frame_pointer = Tmp::from(GPRInfo::CALL_FRAME_REGISTER);
    for b in code.blocks() {
        for i in 0..code.block(b).size() {
            let inst = code.block(b).at(i);
            let mut is_site = is_arm64 && (inst.kind.opcode == Opcode::Lea32 || inst.kind.opcode == Opcode::Lea64);
            let mut requests: Vec<u32> = Vec::new();
            for arg in &inst.args {
                if arg.is_call_arg() {
                    debug_assert!(arg.offset() >= 0);
                    requests.push((arg.offset() + conservative_call_arg_bytes) as u32);
                    is_site = true;
                } else if arg.is_stack() || (!has_frame_record && arg.uses_tmp(frame_pointer)) {
                    is_site = true;
                }
            }
            for request in requests {
                code.request_call_arg_area_size_in_bytes(request);
            }
            if is_site {
                sites.push((b, i));
            }
        }
    }

    if !code.frame_layout().is_planned {
        let frame_size = code.frame_size() + code.call_arg_area_size_in_bytes();
        code.set_frame_size(frame_size);
    }
    let bytes_below_frame_record = code.bytes_below_frame_record();

    let mut site = 0;
    while site < sites.len() {
        let block = sites[site].0;
        let mut insertion_set = InsertionSet::new();
        while site < sites.len() && sites[site].0 == block {
            let inst_index = sites[site].1;
            site += 1;
            let mut inst = code.block(block).at(inst_index).clone();
            let mut stack_addr = StackAddr { code, bytes_below_frame_record, has_frame_record, extended_offset_addr_reg_in_use: false };

            if is_arm64 && (inst.kind.opcode == Opcode::Lea32 || inst.kind.opcode == Opcode::Lea64) {
                let add = if inst.kind.opcode == Opcode::Lea32 { Opcode::Add32 } else { Opcode::Add64 };
                let lower_arm_lea = |inst: &mut Inst, insertion_set: &mut InsertionSet, offset: i64, base: Tmp| {
                    debug_assert!(inst.args[1].is_tmp());
                    if Arg::is_valid_imm_form(offset) {
                        *inst = Inst::new(add, inst.origin, &[Arg::imm(offset), base.into(), inst.args[1]]);
                    } else {
                        let tmp = Tmp::from(extended_offset_addr_register());
                        insertion_set.insert(inst_index, Inst::new(Opcode::Move, inst.origin, &[Arg::big_imm(offset), tmp.into()]));
                        *inst = Inst::new(add, inst.origin, &[tmp.into(), base.into(), inst.args[1]]);
                    }
                };
                let arg0 = inst.args[0];
                match arg0.kind() {
                    ArgKind::Stack => {
                        let offset = arg0.offset() as i64 + code.stack_slot(arg0.stack_slot()).offset_from_fp() as i64;
                        lower_arm_lea(&mut inst, &mut insertion_set, offset, frame_pointer);
                    }
                    ArgKind::CallArg => {
                        lower_arm_lea(&mut inst, &mut insertion_set, arg0.offset() as i64 - bytes_below_frame_record as i64, frame_pointer);
                    }
                    ArgKind::Addr => {
                        lower_arm_lea(&mut inst, &mut insertion_set, arg0.offset() as i64, arg0.base());
                    }
                    _ => {}
                }
                *code.block_mut(block).at_mut(inst_index) = inst;
                continue;
            }

            if !has_frame_record && inst.kind.opcode != Opcode::Patch {
                if inst.kind.opcode == Opcode::Move && inst.args[0] == Arg::from(frame_pointer) {
                    inst = Inst::new(
                        Opcode::Lea64,
                        inst.origin,
                        &[Arg::addr(Tmp::from(STACK_POINTER_REGISTER), bytes_below_frame_record as i32), inst.args[1]],
                    );
                    *code.block_mut(block).at_mut(inst_index) = inst;
                    continue;
                }
                if inst.kind.opcode == Opcode::Add64 && inst.args.len() == 3 && inst.args[1] == Arg::from(frame_pointer) {
                    let offset = (inst.args[0].value() + bytes_below_frame_record as i64) as i32;
                    inst = Inst::new(Opcode::Lea64, inst.origin, &[Arg::addr(Tmp::from(STACK_POINTER_REGISTER), offset), inst.args[2]]);
                    *code.block_mut(block).at_mut(inst_index) = inst;
                    continue;
                }
                for arg in inst.args.iter_mut() {
                    if arg.is_addr() && arg.base() == frame_pointer {
                        *arg = Arg::addr(Tmp::from(STACK_POINTER_REGISTER), arg.offset() + bytes_below_frame_record as i32);
                    } else if arg.is_index() && arg.base() == frame_pointer {
                        *arg = Arg::index(Tmp::from(STACK_POINTER_REGISTER), arg.index_tmp(), arg.scale(), arg.offset() + bytes_below_frame_record as i32);
                    }
                }
            }

            let move_width = is_move(&inst);
            if is_arm64 && move_width.is_some() && inst.args.len() == 3 && inst.args[0].is_stack() {
                let src = inst.args[0];
                let offset = src.offset() as i64 + code.stack_slot(src.stack_slot()).offset_from_fp() as i64;
                let new_src = stack_addr.get(&mut insertion_set, inst_index, &inst, 0, move_width.unwrap(), offset);
                inst.args[0] = new_src;
                if stack_addr.extended_offset_addr_reg_in_use {
                    let scratch = inst.args[2];
                    debug_assert!(scratch.is_reg());
                    insertion_set.insert(inst_index, Inst::new(inst.kind.opcode, inst.origin, &[new_src, scratch]));
                    stack_addr.extended_offset_addr_reg_in_use = false;
                    inst.args = vec![scratch, inst.args[1]].into();
                }
            }

            let mut roles: Vec<(usize, Role, Width)> = Vec::new();
            inst.for_each_arg_index(&mut |i, role, _, width| roles.push((i, role, width)));
            for (i, role, width) in roles {
                let arg = inst.args[i];
                match arg.kind() {
                    ArgKind::Stack => {
                        let slot = code.stack_slot(arg.stack_slot());
                        let slot_kind = slot.kind();
                        let slot_offset = slot.offset_from_fp() as i64;
                        let slot_size = slot.byte_size();
                        if inst.kind.opcode == Opcode::Move && slot_kind == StackSlotKind::Spill {
                            inst.kind.spill = true;
                        }
                        if is_zdef(role) && slot_kind == StackSlotKind::Spill && slot_size > bytes_for_width(width) as u32 {
                            assert_eq!(slot_size, 8);
                            assert_eq!(width, Width::W32);
                            let operand = if is_arm64 { Arg::zero_reg() } else { Arg::imm(0) };
                            let addr = stack_addr.get(&mut insertion_set, inst_index + 1, &inst, i, width, arg.offset() as i64 + 4 + slot_offset);
                            insertion_set.insert(inst_index + 1, Inst::new(Opcode::Move32, inst.origin, &[operand, addr]));
                            stack_addr.extended_offset_addr_reg_in_use = false;
                        }
                        inst.args[i] = stack_addr.get(&mut insertion_set, inst_index, &inst, i, width, arg.offset() as i64 + slot_offset);
                    }
                    ArgKind::CallArg => {
                        inst.args[i] = stack_addr.get(&mut insertion_set, inst_index, &inst, i, width, arg.offset() as i64 - bytes_below_frame_record as i64);
                    }
                    _ => {}
                }
            }
            *code.block_mut(block).at_mut(inst_index) = inst;
        }
        insertion_set.execute(code, block);
    }
}
