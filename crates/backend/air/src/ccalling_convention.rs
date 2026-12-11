// Ported from JavaScriptCore b3/air/AirCCallingConvention.h and AirCCallingConvention.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::Arg;
use crate::ccall_special::CCallSpecial;
use crate::code::{round_up_to_multiple_of, Code, STACK_ALIGNMENT_BYTES};
use crate::inst::{Inst, Origin};
use crate::opcode::Opcode;
use crate::procedure::{bank_for_type, pointer_type, register_type, sizeof_type, width_for_type, Procedure, Type, TypeKind};
use crate::reg::{FPRInfo, GPRInfo};
use crate::tmp::Tmp;
use crate::width::{bytes_for_width, Bank, Width, FP, GP};

const USES_POSITIONAL_ARGUMENT_REGISTERS: bool = cfg!(all(windows, target_arch = "x86_64"));
const STACK_ARGUMENTS_START: i64 = if USES_POSITIONAL_ARGUMENT_REGISTERS { 32 } else { 0 };
const PACKS_STACK_ARGUMENTS: bool = cfg!(all(target_arch = "aarch64", target_vendor = "apple"));

fn number_of_argument_registers(bank: Bank) -> usize {
    match bank {
        GP => GPRInfo::ARGUMENT_GPRS.len(),
        FP => FPRInfo::ARGUMENT_FPRS.len(),
    }
}

fn to_argument_register(bank: Bank, index: usize) -> Tmp {
    match bank {
        GP => Tmp::from(GPRInfo::ARGUMENT_GPRS[index]),
        FP => Tmp::from(FPRInfo::ARGUMENT_FPRS[index]),
    }
}

struct ArgumentCounts {
    gp: usize,
    fp: usize,
}

impl ArgumentCounts {
    fn new() -> Self {
        ArgumentCounts { gp: 0, fp: 0 }
    }

    fn of(&mut self, bank: Bank) -> &mut usize {
        if USES_POSITIONAL_ARGUMENT_REGISTERS {
            return &mut self.gp;
        }
        match bank {
            GP => &mut self.gp,
            FP => &mut self.fp,
        }
    }
}

fn marshall_ccall_argument_impl(result: &mut Vec<Arg>, bank: Bank, argument_count: &mut usize, stack_offset: &mut i64, child_type: Type) {
    let register_count = c_call_argument_register_count(child_type);

    if *argument_count < number_of_argument_registers(bank) {
        for _ in 0..register_count {
            result.push(Arg::from(to_argument_register(bank, *argument_count)));
            *argument_count += 1;
        }
        return;
    }

    let slot_size: i64;
    let slot_alignment: i64;
    if PACKS_STACK_ARGUMENTS {
        slot_size = bytes_for_width(c_call_argument_register_width(child_type)) as i64;
        slot_alignment = sizeof_type(child_type) as i64;
    } else {
        slot_size = 8;
        slot_alignment = slot_size;
    }

    *stack_offset = round_up_to_multiple_of(slot_alignment as u64, *stack_offset as u64) as i64;
    for _ in 0..register_count {
        result.push(Arg::call_arg(*stack_offset as i32));
        *stack_offset += slot_size;
    }
    if USES_POSITIONAL_ARGUMENT_REGISTERS {
        *argument_count += register_count;
    }
}

fn marshall_ccall_argument(result: &mut Vec<Arg>, counts: &mut ArgumentCounts, stack_offset: &mut i64, child_type: Type) {
    let bank = bank_for_type(child_type);
    let count = counts.of(bank);
    marshall_ccall_argument_impl(result, bank, count, stack_offset, child_type);
}

pub fn compute_ccalling_convention(code: &mut Code, value: Origin) -> Vec<Arg> {
    let mut result = Vec::new();
    result.push(Arg::from(Tmp::from(CCallSpecial::SCRATCH_REGISTER)));
    let mut counts = ArgumentCounts::new();
    let mut stack_offset: i64 = STACK_ARGUMENTS_START;
    let num_children = code.proc().num_children(value);
    for i in 1..num_children {
        let child_type = code.proc().child_type(value, i);
        marshall_ccall_argument(&mut result, &mut counts, &mut stack_offset, child_type);
    }
    code.request_call_arg_area_size_in_bytes(round_up_to_multiple_of(STACK_ALIGNMENT_BYTES as u64, stack_offset as u64) as u32);
    result
}

pub fn c_call_result_count(code: &Code, value: Origin) -> usize {
    c_call_result_count_of(code.proc(), value)
}

pub fn c_call_result_count_of(proc: &dyn Procedure, value: Origin) -> usize {
    let ty = proc.value_type(value);
    match ty.kind() {
        TypeKind::Void => 0,
        TypeKind::Tuple => {
            debug_assert!(proc.result_count(ty) == 2);
            debug_assert!(proc.type_at_offset(ty, 0).is_int());
            debug_assert!(proc.type_at_offset(ty, 1) == pointer_type());
            2
        }
        _ => 1,
    }
}

pub fn c_call_argument_register_count(ty: Type) -> usize {
    match ty.kind() {
        TypeKind::Void => 0,
        TypeKind::Tuple => unreachable!(),
        _ => 1,
    }
}

pub fn c_call_argument_register_width(ty: Type) -> Width {
    width_for_type(ty)
}

pub fn c_call_result(code: &Code, value: Origin, index: usize) -> Tmp {
    debug_assert!(index < 2);
    let ty = code.proc().value_type(value);
    match ty.kind() {
        TypeKind::Void => Tmp::none(),
        TypeKind::Int32 => Tmp::from(GPRInfo::RETURN_VALUE_GPR),
        TypeKind::Int64 => Tmp::from(GPRInfo::RETURN_VALUE_GPR),
        TypeKind::Float | TypeKind::Double => {
            debug_assert!(index == 0);
            Tmp::from(FPRInfo::RETURN_VALUE_FPR)
        }
        TypeKind::Tuple => {
            debug_assert!(code.proc().result_count(ty) == 2);
            debug_assert!(code.proc().type_at_offset(ty, 0).is_int());
            debug_assert!(code.proc().type_at_offset(ty, 1) == register_type());
            if index != 0 {
                Tmp::from(GPRInfo::RETURN_VALUE_GPR2)
            } else {
                Tmp::from(GPRInfo::RETURN_VALUE_GPR)
            }
        }
        TypeKind::V128 => unreachable!(),
    }
}

pub fn build_ccall(code: &mut Code, origin: Origin, arguments: &[Arg]) -> Inst {
    let mut args: Vec<Arg> = Vec::with_capacity(8);
    args.push(Arg::special(code.c_call_special()));
    args.push(arguments[0]);
    args.push(Arg::from(Tmp::from(GPRInfo::RETURN_VALUE_GPR)));
    args.push(Arg::from(Tmp::from(GPRInfo::RETURN_VALUE_GPR2)));
    args.push(Arg::from(Tmp::from(FPRInfo::RETURN_VALUE_FPR)));
    for arg in arguments.iter().skip(1) {
        if arg.is_tmp() {
            args.push(*arg);
        }
    }
    Inst::with_vec(Opcode::Patch, origin, args)
}

pub fn b3_integer_type(size: usize) -> Type {
    match size {
        4 => Type::INT32,
        8 => Type::INT64,
        _ => unreachable!(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct ArgumentValueList {
    pub types: Vec<Type>,
    pub underlying_args: Vec<Arg>,
    pub arg_underlying_counts: Vec<usize>,
}

impl ArgumentValueList {
    pub fn make_ccall_value_with_type(&self, ty: Type, arg: Arg) -> (Type, Arg) {
        assert!(arg.is_tmp() && arg.tmp().is_reg());
        (ty, arg)
    }

    pub fn make_ccall_value(&self, idx: usize) -> (Type, Arg) {
        let first_underlying_arg = self.arg_underlying_counts[idx];
        let arg_count = if idx + 1 < self.types.len() {
            self.arg_underlying_counts[idx + 1] - first_underlying_arg
        } else {
            self.underlying_args.len() - first_underlying_arg
        };
        assert!(first_underlying_arg < self.underlying_args.len());
        assert!(first_underlying_arg + arg_count <= self.underlying_args.len());

        match self.types[idx].kind() {
            TypeKind::Int32 | TypeKind::Float | TypeKind::Double => {
                assert!(arg_count == 1);
                self.make_ccall_value_with_type(self.types[idx], self.underlying_args[first_underlying_arg])
            }
            TypeKind::Int64 => {
                assert!(arg_count == std::mem::size_of::<u64>() / std::mem::size_of::<usize>());
                self.make_ccall_value_with_type(self.types[idx], self.underlying_args[first_underlying_arg])
            }
            _ => unreachable!(),
        }
    }

    pub fn eager(&self) -> Vec<(Type, Arg)> {
        (0..self.types.len()).map(|i| self.make_ccall_value(i)).collect()
    }
}

pub fn compute_ccall_arguments(types: &[Type]) -> ArgumentValueList {
    let mut underlying_args: Vec<Arg> = Vec::new();
    let mut arg_underlying_counts: Vec<usize> = Vec::new();
    let mut counts = ArgumentCounts::new();
    let mut stack_offset: i64 = STACK_ARGUMENTS_START;

    for &ty in types {
        arg_underlying_counts.push(underlying_args.len());
        marshall_ccall_argument(&mut underlying_args, &mut counts, &mut stack_offset, ty);
    }

    ArgumentValueList { types: types.to_vec(), underlying_args, arg_underlying_counts }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_arguments_fill_registers_then_stack() {
        let types = vec![Type::INT64; GPRInfo::ARGUMENT_GPRS.len() + 2];
        let list = compute_ccall_arguments(&types);
        for i in 0..GPRInfo::ARGUMENT_GPRS.len() {
            assert_eq!(list.underlying_args[i], Arg::from(Tmp::from(GPRInfo::ARGUMENT_GPRS[i])));
        }
        let first_stack = list.underlying_args[GPRInfo::ARGUMENT_GPRS.len()];
        assert!(first_stack.is_call_arg());
        assert_eq!(first_stack.offset() as i64, STACK_ARGUMENTS_START);
        assert_eq!(list.underlying_args[GPRInfo::ARGUMENT_GPRS.len() + 1].offset() as i64, STACK_ARGUMENTS_START + 8);
    }

    #[test]
    fn mixed_arguments() {
        let list = compute_ccall_arguments(&[Type::INT32, Type::DOUBLE, Type::INT64]);
        assert_eq!(list.underlying_args[0], Arg::from(Tmp::from(GPRInfo::ARGUMENT_GPRS[0])));
        if USES_POSITIONAL_ARGUMENT_REGISTERS {
            assert_eq!(list.underlying_args[1], Arg::from(Tmp::from(FPRInfo::ARGUMENT_FPRS[1])));
            assert_eq!(list.underlying_args[2], Arg::from(Tmp::from(GPRInfo::ARGUMENT_GPRS[2])));
        } else {
            assert_eq!(list.underlying_args[1], Arg::from(Tmp::from(FPRInfo::ARGUMENT_FPRS[0])));
            assert_eq!(list.underlying_args[2], Arg::from(Tmp::from(GPRInfo::ARGUMENT_GPRS[1])));
        }
        assert_eq!(list.make_ccall_value(1).0, Type::DOUBLE);
    }
}
