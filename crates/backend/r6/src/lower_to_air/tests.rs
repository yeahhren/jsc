use super::lower_to_air;
use super::specials::CurrentCodeScope;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::validate::validate_result;
use crate::value::{BlockId, ValueId};
use crate::value_rep::Reg;
use crate::Origin;
use overture_air::arg::ArgKind;
use overture_air::code::Code;
use overture_air::inst::Inst;
use overture_air::masm::{DoubleCondition as D, RelationalCondition as R, ResultCondition};
use overture_air::opcode::Opcode as A;

const O: Origin = Origin(0);

fn lower_insts(proc: &mut Procedure) -> Vec<Inst> {
    proc.reset_reachability();
    validate_result(proc).unwrap();
    let mut code = Code::with_procedure(1, Default::default(), Default::default(), Box::new(crate::air_procedure::B3AirProcedure::new(proc)));
    {
        let _scope = CurrentCodeScope::new(&code);
        lower_to_air(proc, &mut code);
    }
    code.blocks().into_iter().flat_map(|b| code.block(b).insts.clone()).collect()
}

fn find_air(insts: &[Inst], opcode: A) -> Vec<Inst> {
    insts.iter().filter(|i| i.kind.opcode == opcode).cloned().collect()
}

fn kinds(inst: &Inst) -> Vec<ArgKind> {
    inst.args.iter().map(|a| a.kind()).collect()
}

fn single(build: impl FnOnce(&mut Procedure, BlockId, ValueId) -> ValueId) -> Procedure {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    let result = build(&mut proc, root, arg);
    proc.append_return(root, O, Some(result));
    proc
}

fn branch_proc(arg_reg: Reg, build: impl FnOnce(&mut Procedure, BlockId, ValueId) -> ValueId) -> Procedure {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let then_case = proc.add_block(1.0);
    let else_case = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, arg_reg);
    let predicate = build(&mut proc, root, arg);
    proc.append_branch(root, O, predicate, then_case, else_case);
    let a = proc.append_const64(then_case, O, 1);
    proc.append_return(then_case, O, Some(a));
    let b = proc.append_const64(else_case, O, 2);
    proc.append_return(else_case, O, Some(b));
    proc
}

#[cfg(target_arch = "x86_64")]
#[test]
fn branch_fuses_narrow_load_and_immediate() {
    let mut proc = branch_proc(Reg::gpr(0), |p, b, arg| {
        let load = p.append_load(b, Load8S, Type::Int32, O, arg, 4);
        let five = p.append_const32(b, O, 5);
        p.append_new(b, LessThan, O, &[load, five])
    });
    let insts = lower_insts(&mut proc);
    let branches = find_air(&insts, A::Branch8);
    assert_eq!(branches.len(), 1);
    assert_eq!(kinds(&branches[0]), vec![ArgKind::RelCond, ArgKind::Addr, ArgKind::Imm]);
    assert!(find_air(&insts, A::Load8SignedExtendTo32).is_empty());
}

#[cfg(target_arch = "x86_64")]
#[test]
fn branch_fuses_full_width_load_operand() {
    let mut proc = branch_proc(Reg::gpr(0), |p, b, arg| {
        let load = p.append_load(b, Load, Type::Int64, O, arg, 8);
        p.append_new(b, Above, O, &[arg, load])
    });
    let insts = lower_insts(&mut proc);
    let branches = find_air(&insts, A::Branch64);
    assert_eq!(branches.len(), 1);
    assert_eq!(kinds(&branches[0]), vec![ArgKind::RelCond, ArgKind::Tmp, ArgKind::Addr]);
    assert_eq!(branches[0].args[0].as_relational_condition(), R::Above);
}

#[test]
fn branch_uses_right_immediate() {
    let mut proc = branch_proc(Reg::gpr(0), |p, b, arg| {
        let x = p.append_new(b, Trunc, O, &[arg]);
        let seven = p.append_const32(b, O, 7);
        p.append_new(b, LessThan, O, &[x, seven])
    });
    let insts = lower_insts(&mut proc);
    let branches = find_air(&insts, A::Branch32);
    assert_eq!(branches.len(), 1);
    assert_eq!(branches[0].args[0].as_relational_condition(), R::LessThan);
    assert_eq!(kinds(&branches[0]), vec![ArgKind::RelCond, ArgKind::Tmp, ArgKind::Imm]);
}

#[test]
fn branch_chews_negation() {
    let mut proc = branch_proc(Reg::gpr(0), |p, b, arg| {
        let x = p.append_new(b, Trunc, O, &[arg]);
        let y = p.append_const32(b, O, 100);
        let lt = p.append_new(b, LessThan, O, &[x, y]);
        let zero = p.append_const32(b, O, 0);
        p.append_new(b, Equal, O, &[lt, zero])
    });
    let insts = lower_insts(&mut proc);
    let branches = find_air(&insts, A::Branch32);
    assert_eq!(branches.len(), 1);
    assert_eq!(branches[0].args[0].as_relational_condition(), R::GreaterThanOrEqual);
    assert!(find_air(&insts, A::Compare32).is_empty());
}

#[test]
fn root_compare_does_not_test_itself() {
    let mut proc = single(|p, b, arg| {
        let x = p.append_new(b, Trunc, O, &[arg]);
        let three = p.append_const32(b, O, 3);
        let z = p.append_new(b, Add, O, &[x, three]);
        let eq = p.append_new(b, Equal, O, &[x, z]);
        p.append_new(b, ZExt32, O, &[eq])
    });
    let insts = lower_insts(&mut proc);
    let compares = find_air(&insts, A::Compare32);
    assert_eq!(compares.len(), 1);
    assert_eq!(kinds(&compares[0]), vec![ArgKind::RelCond, ArgKind::Tmp, ArgKind::Tmp, ArgKind::Tmp]);
    assert_ne!(compares[0].args[1], compares[0].args[3]);
    assert_ne!(compares[0].args[2], compares[0].args[3]);
    assert!(find_air(&insts, A::Test32).is_empty());
}

#[test]
fn root_equal_zero_becomes_test() {
    let mut proc = single(|p, b, arg| {
        let zero = p.append_const64(b, O, 0);
        let eq = p.append_new(b, Equal, O, &[arg, zero]);
        p.append_new(b, ZExt32, O, &[eq])
    });
    let insts = lower_insts(&mut proc);
    let tests = find_air(&insts, A::Test64);
    assert_eq!(tests.len(), 1);
    assert_eq!(tests[0].args[0].as_result_condition(), ResultCondition::Zero);
    assert!(find_air(&insts, A::Compare64).is_empty());
}

#[cfg(target_arch = "x86_64")]
#[test]
fn branch_bit_and_load_uses_memory_test() {
    let mut proc = branch_proc(Reg::gpr(0), |p, b, arg| {
        let load = p.append_load(b, Load, Type::Int32, O, arg, 0);
        let mask = p.append_const32(b, O, 0x40);
        p.append_new(b, BitAnd, O, &[load, mask])
    });
    let insts = lower_insts(&mut proc);
    let tests: Vec<&Inst> = insts.iter().filter(|i| matches!(i.kind.opcode, A::BranchTest8 | A::BranchTest32)).collect();
    assert_eq!(tests.len(), 1);
    assert_eq!(kinds(tests[0]), vec![ArgKind::ResCond, ArgKind::Addr, ArgKind::BitImm]);
}

#[test]
fn branch_bit_and_all_ones_tests_self() {
    let mut proc = branch_proc(Reg::gpr(0), |p, b, arg| {
        let mask = p.append_const64(b, O, -1);
        p.append_new(b, BitAnd, O, &[arg, mask])
    });
    let insts = lower_insts(&mut proc);
    let tests = find_air(&insts, A::BranchTest64);
    assert_eq!(tests.len(), 1);
    assert_eq!(tests[0].args[1], tests[0].args[2]);
}

#[test]
fn branch_on_plain_value_tests_all_bits() {
    let mut proc = branch_proc(Reg::gpr(0), |_, _, arg| arg);
    let insts = lower_insts(&mut proc);
    let tests = find_air(&insts, A::BranchTest64);
    assert_eq!(tests.len(), 1);
    assert_eq!(tests[0].args[0].as_result_condition(), ResultCondition::NonZero);
    assert_eq!(kinds(&tests[0]), vec![ArgKind::ResCond, ArgKind::Tmp, ArgKind::BitImm]);
}

#[test]
fn select_uses_fused_compare() {
    let mut proc = single(|p, b, arg| {
        let x = p.append_new(b, Trunc, O, &[arg]);
        let ten = p.append_const32(b, O, 10);
        let below = p.append_new(b, Below, O, &[x, ten]);
        let one = p.append_const64(b, O, 1);
        let other = p.append_new(b, Add, O, &[arg, one]);
        p.append_new(b, Select, O, &[below, arg, other])
    });
    let insts = lower_insts(&mut proc);
    let selects = find_air(&insts, A::MoveConditionally32);
    assert_eq!(selects.len(), 1);
    assert_eq!(selects[0].args[0].as_relational_condition(), R::Below);
    assert!(find_air(&insts, A::Compare32).is_empty());
}

#[test]
fn double_compare_branch() {
    let mut proc = branch_proc(Reg::fpr(0), |p, b, d| {
        let zero = p.append_const_double(b, O, 0.0);
        p.append_new(b, LessThan, O, &[d, zero])
    });
    let insts = lower_insts(&mut proc);
    let branch = insts.iter().find(|i| matches!(i.kind.opcode, A::BranchDouble | A::BranchDoubleWithZero)).expect("double branch");
    assert_eq!(branch.args[0].as_double_condition(), D::DoubleLessThanAndOrdered);
    if cfg!(target_arch = "aarch64") {
        assert_eq!(branch.kind.opcode, A::BranchDoubleWithZero);
    }
}

#[test]
fn double_select_uses_double_moves() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let a = proc.append_argument_reg(root, O, Reg::fpr(0));
    let b = proc.append_argument_reg(root, O, Reg::fpr(1));
    let ne = proc.append_new(root, NotEqual, O, &[a, b]);
    let select = proc.append_new(root, Select, O, &[ne, a, b]);
    proc.append_return(root, O, Some(select));
    let insts = lower_insts(&mut proc);
    let selects = find_air(&insts, A::MoveDoubleConditionallyDouble);
    assert_eq!(selects.len(), 1);
    assert_eq!(selects[0].args[0].as_double_condition(), D::DoubleNotEqualOrUnordered);
}

#[test]
fn check_wraps_fused_branch() {
    let mut proc = single(|p, b, arg| {
        let x = p.append_new(b, Trunc, O, &[arg]);
        let ten = p.append_const32(b, O, 10);
        let gt = p.append_new(b, GreaterThan, O, &[x, ten]);
        let check = p.add_check(Check, O, &[gt]);
        p.append(b, check);
        arg
    });
    let insts = lower_insts(&mut proc);
    let patches = find_air(&insts, A::Patch);
    assert_eq!(patches.len(), 1);
    assert_eq!(&kinds(&patches[0])[..4], &[ArgKind::Special, ArgKind::RelCond, ArgKind::Tmp, ArgKind::Imm]);
    assert!(find_air(&insts, A::Compare32).is_empty());
}

struct DirectLowering;

impl crate::relocatable::RelocationLowering for DirectLowering {
    fn lower(&self, proc: &mut Procedure, insertion_set: &mut crate::insertion_set::InsertionSet, index: usize, relocatable: ValueId) -> Option<ValueId> {
        let origin = proc.value(relocatable).origin;
        Some(insertion_set.insert_int_constant(proc, index, origin, Type::Int64, 0x1000))
    }
    fn direct_callee(&self, proc: &Procedure, relocatable: ValueId) -> Option<crate::relocatable::DirectCallee> {
        let (symbol, addend) = proc.value(relocatable).relocation();
        (symbol.space == 7).then_some(crate::relocatable::DirectCallee { symbol: overture_assembler::relocation::Symbol(symbol.index), addend })
    }
}

fn call_proc(space: u32) -> Procedure {
    let mut policy = crate::procedure::Policy::default();
    policy.addressing.relocation_lowering = Some(std::sync::Arc::new(DirectLowering));
    let mut proc = Procedure::with_policy(policy);
    let root = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    let callee = proc.add_relocatable(O, crate::relocatable::RelocationSymbol { space, index: 42 }, 0);
    let callee = proc.append(root, callee);
    let call = proc.add_ccall(Type::Int64, O, crate::effects::Effects::for_call(), &[callee, arg]);
    let call = proc.append(root, call);
    proc.append_return(root, O, Some(call));
    proc
}

fn calls_named<'a>(insts: &'a [Inst], name: &str) -> Vec<&'a Inst> {
    insts.iter().filter(|i| i.kind.opcode == A::Patch && i.args[0].special_ref().name() == name).collect()
}

#[test]
fn ccall_to_symbol_uses_direct_callee_form() {
    let mut proc = call_proc(7);
    crate::phases::lower_relocatable_values(&mut proc);
    let insts = lower_insts(&mut proc);
    let calls = calls_named(&insts, "DirectCCall");
    assert_eq!(calls.len(), 1);
    assert!(calls[0].args[1].is_big_imm());
    assert!(calls_named(&insts, "CCall").is_empty());
}

#[test]
fn ccall_without_direct_target_keeps_register_callee() {
    let mut proc = call_proc(8);
    crate::phases::lower_relocatable_values(&mut proc);
    let insts = lower_insts(&mut proc);
    let calls = calls_named(&insts, "CCall");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].args[1].kind(), ArgKind::Tmp);
}
