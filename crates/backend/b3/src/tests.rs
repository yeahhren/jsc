// Ported from JavaScriptCore b3/testb3_1.cpp, testb3_2.cpp, testb3_8.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::int_range::{compute_division_magic_i32, IntRange};
use crate::opcode::*;
use crate::phases::*;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::validate::validate_result;
use crate::value::*;
use crate::value_rep::Reg;
use crate::Origin;

const O: Origin = Origin(0);

fn returned(proc: &Procedure) -> ValueId {
    for block in proc.block_ids() {
        let last = proc.block(block).last();
        if proc.opcode(last) == Return {
            return proc.child(last, 0);
        }
    }
    panic!("no return");
}

fn count(proc: &Procedure, opcode: Opcode) -> usize {
    proc.block_ids().iter().map(|&b| proc.block(b).values.iter().filter(|&&v| proc.opcode(v) == opcode).count()).sum()
}

fn single(build: impl FnOnce(&mut Procedure, BlockId, ValueId) -> ValueId) -> Procedure {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    let result = build(&mut proc, root, arg);
    proc.append_return(root, O, Some(result));
    validate_result(&proc).unwrap();
    proc
}

fn reduce(proc: &mut Procedure) {
    proc.reset_reachability();
    reduce_strength(proc);
    validate_result(proc).unwrap();
}

#[test]
fn return_const_add() {
    let mut proc = single(|p, b, _| {
        let a = p.append_const64(b, O, 1);
        let c = p.append_const64(b, O, 2);
        p.append_new(b, Add, O, &[a, c])
    });
    reduce(&mut proc);
    let r = returned(&proc);
    assert!(proc.value(r).is_int64(3));
}

#[test]
fn add_arg_zero() {
    let mut proc = single(|p, b, arg| {
        let zero = p.append_const64(b, O, 0);
        p.append_new(b, Add, O, &[arg, zero])
    });
    let arg = proc.block(proc.root()).at(0);
    reduce(&mut proc);
    assert_eq!(returned(&proc), arg);
}

#[test]
fn add_zero_arg_commutes() {
    let mut proc = single(|p, b, arg| {
        let zero = p.append_const64(b, O, 0);
        p.append_new(b, Add, O, &[zero, arg])
    });
    let arg = proc.block(proc.root()).at(0);
    reduce(&mut proc);
    assert_eq!(returned(&proc), arg);
}

#[test]
fn add_arg_to_itself_becomes_shift() {
    let mut proc = single(|p, b, arg| p.append_new(b, Add, O, &[arg, arg]));
    reduce(&mut proc);
    assert_eq!(proc.opcode(returned(&proc)), Shl);
}

#[test]
fn add_constant_chain_folds() {
    let mut proc = single(|p, b, arg| {
        let one = p.append_const64(b, O, 1);
        let two = p.append_const64(b, O, 2);
        let inner = p.append_new(b, Add, O, &[arg, one]);
        p.append_new(b, Add, O, &[inner, two])
    });
    reduce(&mut proc);
    let r = returned(&proc);
    assert_eq!(proc.opcode(r), Add);
    assert!(proc.value(proc.child(r, 1)).is_int64(3));
}

#[test]
fn sub_arg_from_itself() {
    let mut proc = single(|p, b, arg| p.append_new(b, Sub, O, &[arg, arg]));
    reduce(&mut proc);
    assert!(proc.value(returned(&proc)).is_int64(0));
}

#[test]
fn sub_constant_becomes_add() {
    let mut proc = single(|p, b, arg| {
        let five = p.append_const64(b, O, 5);
        p.append_new(b, Sub, O, &[arg, five])
    });
    reduce(&mut proc);
    let r = returned(&proc);
    assert_eq!(proc.opcode(r), Add);
    assert!(proc.value(proc.child(r, 1)).is_int64(-5));
}

#[test]
fn neg_neg() {
    let mut proc = single(|p, b, arg| {
        let n = p.append_new(b, Neg, O, &[arg]);
        p.append_new(b, Neg, O, &[n])
    });
    let arg = proc.block(proc.root()).at(0);
    reduce(&mut proc);
    assert_eq!(returned(&proc), arg);
}

#[test]
fn mul_power_of_two_becomes_shift() {
    let mut proc = single(|p, b, arg| {
        let eight = p.append_const64(b, O, 8);
        p.append_new(b, Mul, O, &[arg, eight])
    });
    reduce(&mut proc);
    let r = returned(&proc);
    assert_eq!(proc.opcode(r), Shl);
    assert!(proc.value(proc.child(r, 1)).is_int32(3));
}

#[test]
fn mul_by_one_and_zero() {
    let mut proc = single(|p, b, arg| {
        let one = p.append_const64(b, O, 1);
        p.append_new(b, Mul, O, &[arg, one])
    });
    let arg = proc.block(proc.root()).at(0);
    reduce(&mut proc);
    assert_eq!(returned(&proc), arg);
    let mut proc = single(|p, b, arg| {
        let zero = p.append_const64(b, O, 0);
        p.append_new(b, Mul, O, &[arg, zero])
    });
    reduce(&mut proc);
    assert!(proc.value(returned(&proc)).is_int64(0));
}

#[test]
fn bit_xor_self_and_bit_and_self() {
    let mut proc = single(|p, b, arg| p.append_new(b, BitXor, O, &[arg, arg]));
    reduce(&mut proc);
    assert!(proc.value(returned(&proc)).is_int64(0));
    let mut proc = single(|p, b, arg| p.append_new(b, BitAnd, O, &[arg, arg]));
    let arg = proc.block(proc.root()).at(0);
    reduce(&mut proc);
    assert_eq!(returned(&proc), arg);
}

#[test]
fn bit_and_constants_fold() {
    let mut proc = single(|p, b, arg| {
        let m1 = p.append_const64(b, O, 0xff);
        let m2 = p.append_const64(b, O, 0x0f);
        let inner = p.append_new(b, BitAnd, O, &[arg, m1]);
        p.append_new(b, BitAnd, O, &[inner, m2])
    });
    reduce(&mut proc);
    let r = returned(&proc);
    assert_eq!(proc.opcode(r), BitAnd);
    assert!(proc.value(proc.child(r, 1)).is_int64(0x0f));
}

#[test]
fn div_by_one_and_minus_one() {
    let mut proc = single(|p, b, arg| {
        let one = p.append_const64(b, O, 1);
        p.append_new(b, Div, O, &[arg, one])
    });
    let arg = proc.block(proc.root()).at(0);
    reduce(&mut proc);
    assert_eq!(returned(&proc), arg);
    let mut proc = single(|p, b, arg| {
        let m1 = p.append_const64(b, O, -1);
        p.append_new(b, Div, O, &[arg, m1])
    });
    reduce(&mut proc);
    assert_eq!(proc.opcode(returned(&proc)), Neg);
}

#[test]
fn div_int32_by_constant_uses_magic() {
    let mut proc = single(|p, b, arg| {
        let t = p.append_new(b, Trunc, O, &[arg]);
        let seven = p.append_const32(b, O, 7);
        let d = p.append_new(b, Div, O, &[t, seven]);
        p.append_new(b, SExt32, O, &[d])
    });
    reduce(&mut proc);
    assert_eq!(count(&proc, Div), 0);
}

#[test]
fn compare_constants_fold() {
    let mut proc = single(|p, b, _| {
        let a = p.append_const64(b, O, 3);
        let c = p.append_const64(b, O, 4);
        let lt = p.append_new(b, LessThan, O, &[a, c]);
        p.append_new(b, SExt32, O, &[lt])
    });
    reduce(&mut proc);
    assert!(proc.value(returned(&proc)).is_int64(1));
}

#[test]
fn branch_on_constant_folds_cfg() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let then_case = proc.add_block(1.0);
    let else_case = proc.add_block(1.0);
    let one = proc.append_const32(root, O, 1);
    proc.append_branch(root, O, one, then_case, else_case);
    let a = proc.append_const64(then_case, O, 42);
    proc.append_return(then_case, O, Some(a));
    let b = proc.append_const64(else_case, O, 13);
    proc.append_return(else_case, O, Some(b));
    proc.reset_reachability();
    validate_result(&proc).unwrap();
    reduce(&mut proc);
    assert_eq!(proc.block_ids().len(), 1);
    assert!(proc.value(returned(&proc)).is_int64(42));
}

#[test]
fn branch_on_equal_zero_swaps_successors() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let then_case = proc.add_block(1.0);
    let else_case = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    let zero = proc.append_const64(root, O, 0);
    let eq = proc.append_new(root, Equal, O, &[arg, zero]);
    proc.append_branch(root, O, eq, then_case, else_case);
    let a = proc.append_const64(then_case, O, 1);
    proc.append_return(then_case, O, Some(a));
    let b = proc.append_const64(else_case, O, 2);
    proc.append_return(else_case, O, Some(b));
    reduce(&mut proc);
    let branch = proc.block(proc.root()).last();
    assert_eq!(proc.child(branch, 0), arg);
    assert_eq!(proc.block(proc.root()).taken().block, else_case);
}

#[test]
fn check_on_zero_is_removed() {
    let mut proc = single(|p, b, arg| {
        let zero = p.append_const32(b, O, 0);
        let check = p.add_check(Check, O, &[zero]);
        p.append(b, check);
        arg
    });
    reduce(&mut proc);
    assert_eq!(count(&proc, Check), 0);
}

#[test]
fn check_add_with_small_ranges_becomes_add() {
    let mut proc = single(|p, b, arg| {
        let mask = p.append_const64(b, O, 0xff);
        let x = p.append_new(b, BitAnd, O, &[arg, mask]);
        let check = p.add_check(CheckAdd, O, &[x, x]);
        p.append(b, check)
    });
    reduce(&mut proc);
    assert_eq!(count(&proc, CheckAdd), 0);
}

#[test]
fn constants_are_hoisted_to_root() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let next = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    let zero = proc.append_const64(root, O, 0);
    let cmp = proc.append_new(root, NotEqual, O, &[arg, zero]);
    let exit = proc.add_block(1.0);
    proc.append_branch(root, O, cmp, next, exit);
    let k = proc.append_const64(next, O, 1234);
    let sum = proc.append_new(next, Add, O, &[arg, k]);
    proc.append_return(next, O, Some(sum));
    let k2 = proc.append_const64(exit, O, 1234);
    proc.append_return(exit, O, Some(k2));
    reduce(&mut proc);
    let owners: Vec<_> = proc.value_ids().into_iter().filter(|&v| proc.value(v).is_int64(1234)).collect();
    assert_eq!(owners.len(), 1);
    assert_eq!(proc.value(owners[0]).owner, Some(proc.root()));
}

#[test]
fn pure_cse_merges_duplicate_adds() {
    let mut proc = single(|p, b, arg| {
        let one = p.append_const64(b, O, 1);
        let a = p.append_new(b, Add, O, &[arg, one]);
        let c = p.append_new(b, Add, O, &[arg, one]);
        p.append_new(b, Mul, O, &[a, c])
    });
    proc.set_opt_level(2);
    pure_cse(&mut proc);
    eliminate_dead_code(&mut proc);
    validate_result(&proc).unwrap();
    let r = returned(&proc);
    assert_eq!(proc.child(r, 0), proc.child(r, 1));
    assert_eq!(count(&proc, Add), 1);
}

#[test]
fn eliminate_dead_code_removes_unused() {
    let mut proc = single(|p, b, arg| {
        let one = p.append_const64(b, O, 1);
        p.append_new(b, Add, O, &[arg, one]);
        arg
    });
    eliminate_dead_code(&mut proc);
    validate_result(&proc).unwrap();
    assert_eq!(count(&proc, Add), 0);
}

fn build_loop(proc: &mut Procedure) -> (BlockId, ValueId) {
    let root = proc.add_block(1.0);
    let header = proc.add_block(1.0);
    let exit = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    let five = proc.append_const64(root, O, 5);
    let hundred = proc.append_const64(root, O, 100);
    let zero = proc.append_const64(root, O, 0);
    let phi = proc.add_phi(Type::Int64, O);
    proc.append_upsilon(root, O, zero, phi);
    proc.append_jump(root, O, header);
    proc.append(header, phi);
    let invariant = proc.append_new(header, Add, O, &[arg, five]);
    let next = proc.append_new(header, Add, O, &[phi, invariant]);
    proc.append_upsilon(header, O, next, phi);
    let cmp = proc.append_new(header, LessThan, O, &[next, hundred]);
    proc.append_branch(header, O, cmp, header, exit);
    proc.append_return(exit, O, Some(next));
    proc.reset_reachability();
    validate_result(proc).unwrap();
    (header, invariant)
}

#[test]
fn hoist_loop_invariant_add() {
    let mut proc = Procedure::new();
    let (header, invariant) = build_loop(&mut proc);
    proc.set_opt_level(2);
    hoist_loop_invariant_values(&mut proc);
    validate_result(&proc).unwrap();
    assert_ne!(proc.value(invariant).owner, Some(header));
}

#[test]
fn natural_loops_find_self_loop() {
    let mut proc = Procedure::new();
    let (header, _) = build_loop(&mut proc);
    let loops = proc.natural_loops();
    assert_eq!(loops.num_loops(), 1);
    assert_eq!(loops.loop_at(0).header, header);
}

#[test]
fn dominators_of_diamond() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let left = proc.add_block(1.0);
    let right = proc.add_block(1.0);
    let join = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    proc.append_branch(root, O, arg, left, right);
    proc.append_jump(left, O, join);
    proc.append_jump(right, O, join);
    proc.append_return(join, O, Some(arg));
    proc.reset_reachability();
    validate_result(&proc).unwrap();
    let dominators = proc.dominators();
    assert!(dominators.dominates(root, join));
    assert!(!dominators.dominates(left, join));
    assert_eq!(dominators.idom(join), Some(root));
}

#[test]
fn fix_ssa_turns_variables_into_phis() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let left = proc.add_block(1.0);
    let right = proc.add_block(1.0);
    let join = proc.add_block(1.0);
    let var = proc.add_variable(Type::Int64);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    proc.append_branch(root, O, arg, left, right);
    let one = proc.append_const64(left, O, 1);
    let set = proc.add_set(O, var, one);
    proc.append(left, set);
    proc.append_jump(left, O, join);
    let two = proc.append_const64(right, O, 2);
    let set = proc.add_set(O, var, two);
    proc.append(right, set);
    proc.append_jump(right, O, join);
    let get = proc.add_get(O, var);
    proc.append(join, get);
    proc.append_return(join, O, Some(get));
    proc.reset_reachability();
    validate_result(&proc).unwrap();
    fix_ssa(&mut proc);
    validate_result(&proc).unwrap();
    assert_eq!(count(&proc, Get), 0);
    assert_eq!(count(&proc, Set), 0);
    assert_eq!(proc.opcode(returned(&proc)), Phi);
}

#[test]
fn validate_rejects_missing_terminal() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    proc.append_const64(root, O, 1);
    assert!(validate_result(&proc).is_err());
}

#[test]
fn validate_rejects_type_mismatch() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let a = proc.append_const64(root, O, 1);
    let b = proc.append_const32(root, O, 1);
    let bad = proc.append_typed(root, Add, Type::Int64, O, &[a, b]);
    proc.append_return(root, O, Some(bad));
    assert!(validate_result(&proc).is_err());
}

#[test]
fn optimize_pipeline_runs() {
    let mut proc = Procedure::new();
    build_loop(&mut proc);
    proc.set_opt_level(2);
    assert!(optimize(&mut proc));
    validate_result(&proc).unwrap();
}

#[test]
fn int_range_basics() {
    let r = IntRange::new(0, 10);
    assert_eq!(r.shl(2, Type::Int32), IntRange::new(0, 40));
    assert_eq!(IntRange::new(0, i32::MAX as i64).shl(1, Type::Int32), IntRange::top(Type::Int32));
    assert_eq!(IntRange::new(-4, 4).zshr(28, Type::Int32), IntRange::new(0, 15));
    assert_eq!(IntRange::range_for_mask(0xff, Type::Int64), IntRange::new(0, 0xff));
    assert!(IntRange::new(0, 0xff).could_overflow_add(&IntRange::new(0, i32::MAX as i64), Type::Int32));
    assert!(!IntRange::new(0, 0xff).could_overflow_add(&IntRange::new(0, 0xff), Type::Int32));
    assert_eq!(IntRange::new(-3, 2).mul(&IntRange::new(-1, 4), Type::Int64), IntRange::new(-12, 8));
    assert_eq!(IntRange::new(-300, 300).sext(8), IntRange::new(-128, 127));
}

#[test]
fn division_magic_matches_hackers_delight() {
    let m3 = compute_division_magic_i32(3);
    assert_eq!((m3.magic_multiplier as i32 as u32, m3.shift), (0x5555_5556, 0));
    let m7 = compute_division_magic_i32(7);
    assert_eq!((m7.magic_multiplier as i32 as u32, m7.shift), (0x9249_2493, 2));
    let m5 = compute_division_magic_i32(5);
    assert_eq!((m5.magic_multiplier as i32 as u32, m5.shift), (0x6666_6667, 1));
}

#[test]
fn infer_switches_merges_equal_chain() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let second = proc.add_block(1.0);
    let a = proc.add_block(1.0);
    let b = proc.add_block(1.0);
    let other = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    let one = proc.append_const64(root, O, 1);
    let eq1 = proc.append_new(root, Equal, O, &[arg, one]);
    proc.append_branch(root, O, eq1, a, second);
    let two = proc.append_const64(second, O, 2);
    let eq2 = proc.append_new(second, Equal, O, &[arg, two]);
    proc.append_branch(second, O, eq2, b, other);
    for (block, k) in [(a, 10), (b, 20), (other, 30)] {
        let v = proc.append_const64(block, O, k);
        proc.append_return(block, O, Some(v));
    }
    proc.reset_reachability();
    validate_result(&proc).unwrap();
    assert!(infer_switches(&mut proc));
    validate_result(&proc).unwrap();
    let last = proc.block(root).last();
    assert_eq!(proc.opcode(last), Switch);
    assert_eq!(proc.value(last).case_values().len(), 2);
}

#[test]
fn associative_tree_folds_constants() {
    let mut proc = single(|p, b, arg| {
        let one = p.append_const64(b, O, 1);
        let two = p.append_const64(b, O, 2);
        let three = p.append_const64(b, O, 3);
        let x = p.append_new(b, Add, O, &[arg, one]);
        let y = p.append_new(b, Add, O, &[x, two]);
        let z = p.append_new(b, Add, O, &[y, three]);
        p.append_new(b, Add, O, &[z, arg])
    });
    assert!(optimize_associative_expression_trees(&mut proc));
    eliminate_dead_code(&mut proc);
    validate_result(&proc).unwrap();
    assert!(count(&proc, Add) <= 2);
}

fn egraph(proc: &mut Procedure) -> bool {
    proc.reset_reachability();
    let changed = rewrite_with_egraph(proc);
    eliminate_dead_code(proc);
    validate_result(proc).unwrap();
    changed
}

fn int_arg(proc: &Procedure) -> ValueId {
    proc.block(proc.root()).at(0)
}

fn const_child(proc: &Procedure, v: ValueId, index: usize) -> i64 {
    let c = proc.child(v, index);
    assert!(proc.value(c).has_int(), "child {index} is not a constant");
    proc.value(c).as_int()
}

#[test]
fn egraph_rule_names_are_unique() {
    let mut names: Vec<_> = egraph_rule_names().collect();
    let total = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), total);
}

#[test]
fn egraph_sum_of_equal_products_becomes_one_shift() {
    let mut proc = single(|p, b, arg| {
        let eight = p.append_const64(b, O, 8);
        let left = p.append_new(b, Mul, O, &[arg, eight]);
        let right = p.append_new(b, Mul, O, &[arg, eight]);
        p.append_new(b, Add, O, &[left, right])
    });
    let arg = int_arg(&proc);
    assert!(egraph(&mut proc));
    let r = returned(&proc);
    assert_eq!(proc.opcode(r), Shl);
    assert_eq!(proc.child(r, 0), arg);
    assert_eq!(const_child(&proc, r, 1), 4);
    assert_eq!(count(&proc, Shl), 1);
    assert_eq!(count(&proc, Mul), 0);
    assert_eq!(count(&proc, Add), 0);
}

#[test]
fn egraph_add_then_sub_cancels() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let a = proc.append_argument_reg(root, O, Reg::gpr(0));
    let b = proc.append_argument_reg(root, O, Reg::gpr(1));
    let sum = proc.append_new(root, Add, O, &[a, b]);
    let diff = proc.append_new(root, Sub, O, &[sum, b]);
    proc.append_return(root, O, Some(diff));
    assert!(egraph(&mut proc));
    assert_eq!(returned(&proc), a);
    assert_eq!(count(&proc, Add) + count(&proc, Sub), 0);
}

#[test]
fn egraph_compare_chain_is_canonicalised() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let a = proc.append_argument_reg(root, O, Reg::gpr(0));
    let b = proc.append_argument_reg(root, O, Reg::gpr(1));
    let less = proc.append_new(root, LessThan, O, &[a, b]);
    let zero = proc.append_const32(root, O, 0);
    let not_less = proc.append_new(root, Equal, O, &[less, zero]);
    let again = proc.append_new(root, Equal, O, &[not_less, zero]);
    proc.append_return(root, O, Some(again));
    assert!(egraph(&mut proc));
    let r = returned(&proc);
    assert_eq!(r, less);
    assert_eq!(proc.child(r, 0), a);
    assert_eq!(proc.child(r, 1), b);
    assert_eq!(count(&proc, Equal), 0);
}

#[test]
fn egraph_constant_moves_to_the_right_of_compare() {
    let mut proc = single(|p, b, arg| {
        let five = p.append_const64(b, O, 5);
        p.append_new(b, LessThan, O, &[five, arg])
    });
    let arg = int_arg(&proc);
    assert!(egraph(&mut proc));
    let r = returned(&proc);
    assert_eq!(proc.opcode(r), GreaterThan);
    assert_eq!(proc.child(r, 0), arg);
    assert_eq!(const_child(&proc, r, 1), 5);
}

#[test]
fn egraph_select_of_same_value_folds() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let p = proc.append_argument_reg(root, O, Reg::gpr(0));
    let x = proc.append_argument_reg(root, O, Reg::gpr(1));
    let select = proc.append_new(root, Select, O, &[p, x, x]);
    proc.append_return(root, O, Some(select));
    assert!(egraph(&mut proc));
    assert_eq!(returned(&proc), x);
    assert_eq!(count(&proc, Select), 0);
}

#[test]
fn egraph_select_on_inverted_predicate_swaps_arms() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let p = proc.append_argument_reg(root, O, Reg::gpr(0));
    let x = proc.append_argument_reg(root, O, Reg::gpr(1));
    let y = proc.append_argument_reg(root, O, Reg::gpr(2));
    let zero = proc.append_const64(root, O, 0);
    let is_zero = proc.append_new(root, Equal, O, &[p, zero]);
    let select = proc.append_new(root, Select, O, &[is_zero, x, y]);
    proc.append_return(root, O, Some(select));
    assert!(egraph(&mut proc));
    let r = returned(&proc);
    assert_eq!(proc.opcode(r), Select);
    assert_eq!(proc.child(r, 0), p);
    assert_eq!(proc.child(r, 1), y);
    assert_eq!(proc.child(r, 2), x);
}

#[test]
fn egraph_reassociates_constants_with_int32_wrapping() {
    let mut proc = single(|p, b, arg| {
        let t = p.append_new(b, Trunc, O, &[arg]);
        let big = p.append_const32(b, O, i32::MAX);
        let one = p.append_const32(b, O, 1);
        let first = p.append_new(b, Add, O, &[t, big]);
        let second = p.append_new(b, Add, O, &[first, one]);
        p.append_new(b, ZExt32, O, &[second])
    });
    assert!(egraph(&mut proc));
    let r = proc.child(returned(&proc), 0);
    assert_eq!(proc.opcode(r), Add);
    assert_eq!(proc.opcode(proc.child(r, 0)), Trunc);
    assert_eq!(proc.ty(proc.child(r, 1)), Type::Int32);
    assert_eq!(const_child(&proc, r, 1), i32::MIN as i64);
    assert_eq!(count(&proc, Add), 1);
}

#[test]
fn egraph_int32_product_wraps_to_zero() {
    let mut proc = single(|p, b, arg| {
        let t = p.append_new(b, Trunc, O, &[arg]);
        let k = p.append_const32(b, O, 0x10000);
        let first = p.append_new(b, Mul, O, &[t, k]);
        let second = p.append_new(b, Mul, O, &[first, k]);
        p.append_new(b, ZExt32, O, &[second])
    });
    assert!(egraph(&mut proc));
    let r = returned(&proc);
    assert!(proc.value(r).is_int64(0) || proc.value(proc.child(r, 0)).is_int32(0));
    assert_eq!(count(&proc, Mul), 0);
}

#[test]
fn egraph_int64_product_becomes_wide_shift() {
    let mut proc = single(|p, b, arg| {
        let k = p.append_const64(b, O, 0x10000);
        let first = p.append_new(b, Mul, O, &[arg, k]);
        p.append_new(b, Mul, O, &[first, k])
    });
    let arg = int_arg(&proc);
    assert!(egraph(&mut proc));
    let r = returned(&proc);
    assert_eq!(proc.opcode(r), Shl);
    assert_eq!(proc.child(r, 0), arg);
    assert_eq!(const_child(&proc, r, 1), 32);
}

#[test]
fn egraph_multiply_by_nine_becomes_shift_and_add() {
    let mut proc = single(|p, b, arg| {
        let nine = p.append_const64(b, O, 9);
        p.append_new(b, Mul, O, &[arg, nine])
    });
    assert!(egraph(&mut proc));
    let r = returned(&proc);
    assert_eq!(proc.opcode(r), Add);
    assert_eq!(count(&proc, Mul), 0);
    assert_eq!(count(&proc, Shl), 1);
}

#[test]
fn egraph_shift_pair_becomes_sign_extension() {
    let mut proc = single(|p, b, arg| {
        let t = p.append_new(b, Trunc, O, &[arg]);
        let k = p.append_const32(b, O, 24);
        let up = p.append_new(b, Shl, O, &[t, k]);
        let down = p.append_new(b, SShr, O, &[up, k]);
        p.append_new(b, ZExt32, O, &[down])
    });
    assert!(egraph(&mut proc));
    let r = proc.child(returned(&proc), 0);
    assert_eq!(proc.opcode(r), SExt8);
    assert_eq!(count(&proc, Shl) + count(&proc, SShr), 0);
}

#[test]
fn egraph_redundant_mask_after_shift_is_dropped() {
    let mut proc = single(|p, b, arg| {
        let sixty = p.append_const32(b, O, 60);
        let fifteen = p.append_const64(b, O, 15);
        let shifted = p.append_new(b, ZShr, O, &[arg, sixty]);
        p.append_new(b, BitAnd, O, &[shifted, fifteen])
    });
    assert!(egraph(&mut proc));
    let r = returned(&proc);
    assert_eq!(proc.opcode(r), ZShr);
    assert_eq!(count(&proc, BitAnd), 0);
}

#[test]
fn egraph_reuses_dominating_equivalent_value() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let next = proc.add_block(1.0);
    let a = proc.append_argument_reg(root, O, Reg::gpr(0));
    let b = proc.append_argument_reg(root, O, Reg::gpr(1));
    let sum = proc.append_new(root, Add, O, &[a, b]);
    proc.append_jump(root, O, next);
    let swapped = proc.append_new(next, Add, O, &[b, a]);
    let total = proc.append_new(next, Mul, O, &[sum, swapped]);
    proc.append_return(next, O, Some(total));
    assert!(egraph(&mut proc));
    let r = returned(&proc);
    assert_eq!(proc.child(r, 0), sum);
    assert_eq!(proc.child(r, 1), sum);
    assert_eq!(count(&proc, Add), 1);
}

#[test]
fn egraph_leaves_effectful_values_alone() {
    let mut proc = single(|p, b, arg| {
        let load = p.append_load(b, Load, Type::Int64, O, arg, 0);
        let zero = p.append_const64(b, O, 0);
        p.append_new(b, Add, O, &[load, zero])
    });
    assert!(egraph(&mut proc));
    assert_eq!(proc.opcode(returned(&proc)), Load);
}

fn owners_of(proc: &Procedure, k: i64) -> Vec<BlockId> {
    let mut out: Vec<BlockId> = proc.block_ids().into_iter().filter(|&b| proc.block(b).values.iter().any(|&v| proc.value(v).is_int64(k))).collect();
    out.sort_by_key(|b| b.index());
    out
}

#[test]
fn wide_constants_are_materialized_per_branch() {
    const K: i64 = 0x1234_5678_9abc;
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let left = proc.add_block(1.0);
    let right = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    let k = proc.append_const64(root, O, K);
    proc.append_branch(root, O, arg, left, right);
    let a = proc.append_new(left, Add, O, &[arg, k]);
    proc.append_return(left, O, Some(a));
    let b = proc.append_new(right, Sub, O, &[arg, k]);
    proc.append_return(right, O, Some(b));
    proc.reset_reachability();
    validate_result(&proc).unwrap();
    crate::phases::move_constants::move_constants(&mut proc);
    validate_result(&proc).unwrap();
    assert_eq!(owners_of(&proc, K), vec![left, right]);
}

#[test]
fn wide_constants_used_in_loops_are_hoisted_out_of_the_loop() {
    const K: i64 = 0x7777_0000_1111;
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let header = proc.add_block(1.0);
    let body = proc.add_block(1.0);
    let exit = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    proc.append_jump(root, O, header);
    let k = proc.append_const64(header, O, K);
    let x = proc.append_new(header, Add, O, &[arg, k]);
    proc.append_branch(header, O, x, body, exit);
    let k2 = proc.append_const64(body, O, K);
    let y = proc.append_new(body, BitXor, O, &[arg, k2]);
    proc.append_store(body, Store, O, y, arg, 0);
    proc.append_jump(body, O, header);
    let k3 = proc.append_const64(exit, O, K);
    proc.append_return(exit, O, Some(k3));
    proc.reset_reachability();
    validate_result(&proc).unwrap();
    crate::phases::move_constants::move_constants(&mut proc);
    validate_result(&proc).unwrap();
    assert_eq!(owners_of(&proc, K), vec![root, exit]);
}

#[test]
fn small_constants_keep_dominator_placement() {
    let mut proc = Procedure::new();
    let root = proc.add_block(1.0);
    let left = proc.add_block(1.0);
    let right = proc.add_block(1.0);
    let arg = proc.append_argument_reg(root, O, Reg::gpr(0));
    proc.append_branch(root, O, arg, left, right);
    let k = proc.append_const64(left, O, 77);
    let a = proc.append_new(left, Add, O, &[arg, k]);
    proc.append_return(left, O, Some(a));
    let k2 = proc.append_const64(right, O, 77);
    let b = proc.append_new(right, Sub, O, &[arg, k2]);
    proc.append_return(right, O, Some(b));
    proc.reset_reachability();
    crate::phases::move_constants::move_constants(&mut proc);
    validate_result(&proc).unwrap();
    assert_eq!(owners_of(&proc, 77), vec![root]);
}
