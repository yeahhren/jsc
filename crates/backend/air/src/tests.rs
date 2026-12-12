use crate::allocate_registers_by_greedy::allocate_registers_by_greedy;
use crate::arg::{Arg, Role};
use crate::stack_slot::StackSlotKind;
use crate::basic_block::FrequentedBlock;
use crate::code::Code;
use crate::eliminate_dead_code::eliminate_dead_code;
use crate::inst::{Inst, Origin};
use crate::liveness::Liveness;
use crate::masm::RelationalCondition;
use crate::opcode::Opcode;
use crate::optimize_block_order::optimize_block_order;
use crate::reg::GPRInfo;
use crate::simplify_cfg::simplify_cfg;
use crate::tmp::Tmp;
use crate::validate::validate_result;
use crate::width::{Bank, GP};

fn inst(opcode: Opcode, args: &[Arg]) -> Inst {
    Inst::new(opcode, Origin(0), args)
}

fn ret_reg() -> Arg {
    Tmp::from(GPRInfo::RETURN_VALUE_GPR).into()
}

#[test]
fn simple_return_validates() {
    let mut code = Code::new(1);
    let root = code.add_block(1.0);
    let b = code.block_mut(root);
    b.append(inst(Opcode::Move, &[Arg::imm(42), ret_reg()]));
    b.append(inst(Opcode::Ret64, &[ret_reg()]));
    code.reset_reachability();
    assert!(validate_result(&code).is_ok());
}

#[test]
fn validate_rejects_missing_terminal() {
    let mut code = Code::new(1);
    let root = code.add_block(1.0);
    code.block_mut(root).append(inst(Opcode::Move, &[Arg::imm(1), ret_reg()]));
    code.reset_reachability();
    assert!(validate_result(&code).is_err());
}

#[test]
fn validate_rejects_undefined_tmp() {
    let mut code = Code::new(1);
    let root = code.add_block(1.0);
    let t = code.new_tmp(GP);
    let b = code.block_mut(root);
    b.append(inst(Opcode::Move, &[t.into(), ret_reg()]));
    b.append(inst(Opcode::Ret64, &[ret_reg()]));
    code.reset_reachability();
    assert!(validate_result(&code).is_err());
}

#[test]
fn eliminate_dead_code_removes_unused_def() {
    let mut code = Code::new(1);
    let root = code.add_block(1.0);
    let t = code.new_tmp(GP);
    let u = code.new_tmp(GP);
    let b = code.block_mut(root);
    b.append(inst(Opcode::Move, &[Arg::imm(1), t.into()]));
    b.append(inst(Opcode::Move, &[t.into(), u.into()]));
    b.append(inst(Opcode::Move, &[Arg::imm(2), ret_reg()]));
    b.append(inst(Opcode::Ret64, &[ret_reg()]));
    code.reset_reachability();
    assert!(eliminate_dead_code(&mut code));
    assert_eq!(code.block(root).size(), 2);
    assert!(validate_result(&code).is_ok());
}

#[test]
fn eliminate_dead_code_keeps_live_chain() {
    let mut code = Code::new(1);
    let root = code.add_block(1.0);
    let t = code.new_tmp(GP);
    let b = code.block_mut(root);
    b.append(inst(Opcode::Move, &[Arg::imm(1), t.into()]));
    b.append(inst(Opcode::Move, &[t.into(), ret_reg()]));
    b.append(inst(Opcode::Ret64, &[ret_reg()]));
    code.reset_reachability();
    assert!(!eliminate_dead_code(&mut code));
    assert_eq!(code.block(root).size(), 3);
}

#[test]
fn simplify_cfg_merges_jump_chain() {
    let mut code = Code::new(1);
    let a = code.add_block(1.0);
    let b = code.add_block(1.0);
    let c = code.add_block(1.0);
    code.block_mut(a).append(inst(Opcode::Jump, &[]));
    code.block_mut(a).set_successors(&[FrequentedBlock::new(b)]);
    code.block_mut(b).append(inst(Opcode::Jump, &[]));
    code.block_mut(b).set_successors(&[FrequentedBlock::new(c)]);
    code.block_mut(c).append(inst(Opcode::Move, &[Arg::imm(3), ret_reg()]));
    code.block_mut(c).append(inst(Opcode::Ret64, &[ret_reg()]));
    code.reset_reachability();
    assert!(simplify_cfg(&mut code));
    while simplify_cfg(&mut code) {}
    assert_eq!(code.blocks().len(), 1);
    let root = code.at(0).unwrap();
    assert_eq!(code.block(root).size(), 2);
    assert!(validate_result(&code).is_ok());
}

#[test]
fn simplify_cfg_folds_branch_with_same_targets() {
    let mut code = Code::new(1);
    let a = code.add_block(1.0);
    let b = code.add_block(1.0);
    let x = Tmp::from(GPRInfo::ARGUMENT_GPRS[0]);
    code.block_mut(a).append(inst(
        Opcode::Branch32,
        &[Arg::rel_cond(RelationalCondition::Equal), x.into(), Arg::imm(0)],
    ));
    code.block_mut(a).set_successors(&[FrequentedBlock::new(b), FrequentedBlock::new(b)]);
    code.block_mut(b).append(inst(Opcode::Ret64, &[x.into()]));
    code.reset_reachability();
    assert!(simplify_cfg(&mut code));
    while simplify_cfg(&mut code) {}
    assert_eq!(code.blocks().len(), 1);
}

#[test]
fn liveness_across_branch() {
    let mut code = Code::new(1);
    let a = code.add_block(1.0);
    let then_block = code.add_block(1.0);
    let else_block = code.add_block(1.0);
    let t = code.new_tmp(GP);
    let x = Tmp::from(GPRInfo::ARGUMENT_GPRS[0]);
    code.block_mut(a).append(inst(Opcode::Move, &[Arg::imm(7), t.into()]));
    code.block_mut(a).append(inst(
        Opcode::Branch32,
        &[Arg::rel_cond(RelationalCondition::Equal), x.into(), Arg::imm(0)],
    ));
    code.block_mut(a).set_successors(&[FrequentedBlock::new(then_block), FrequentedBlock::new(else_block)]);
    code.block_mut(then_block).append(inst(Opcode::Move, &[t.into(), ret_reg()]));
    code.block_mut(then_block).append(inst(Opcode::Ret64, &[ret_reg()]));
    code.block_mut(else_block).append(inst(Opcode::Move, &[Arg::imm(0), ret_reg()]));
    code.block_mut(else_block).append(inst(Opcode::Ret64, &[ret_reg()]));
    code.reset_reachability();
    let liveness = Liveness::tmp(&code, Bank::GP);
    assert!(liveness.live_at_tail_tmps(&code, a).contains(&t));
    assert!(liveness.live_at_head_tmps(&code, then_block).contains(&t));
    assert!(!liveness.live_at_head_tmps(&code, else_block).contains(&t));
    assert!(!liveness.live_at_head_tmps(&code, a).contains(&t));
    let mut local = liveness.local_calc(&code, a);
    local.execute(1);
    assert!(local.is_live_tmp(t));
    local.execute(0);
    assert!(!local.is_live_tmp(t));
}

#[test]
fn optimize_block_order_puts_rare_blocks_last() {
    use crate::basic_block::FrequencyClass;
    let mut code = Code::new(1);
    let a = code.add_block(1.0);
    let rare = code.add_block(0.0);
    let hot = code.add_block(1.0);
    let x = Tmp::from(GPRInfo::ARGUMENT_GPRS[0]);
    code.block_mut(a).append(inst(
        Opcode::Branch32,
        &[Arg::rel_cond(RelationalCondition::Equal), x.into(), Arg::imm(0)],
    ));
    code.block_mut(a).set_successors(&[
        FrequentedBlock::with_frequency(rare, FrequencyClass::Rare),
        FrequentedBlock::new(hot),
    ]);
    code.block_mut(rare).append(inst(Opcode::Ret64, &[x.into()]));
    code.block_mut(hot).append(inst(Opcode::Ret64, &[x.into()]));
    code.reset_reachability();
    code.set_entrypoints(vec![FrequentedBlock::new(a)]);
    optimize_block_order(&mut code);
    let order = code.blocks();
    assert_eq!(order, vec![a, hot, rare]);
}

#[test]
fn form_table_roles_for_add32() {
    let i = inst(Opcode::Add32, &[Arg::imm(1), Tmp::from(GPRInfo::ARGUMENT_GPRS[0]).into()]);
    let mut roles = Vec::new();
    i.for_each_arg_index(&mut |_, role, _, _| roles.push(role));
    assert_eq!(roles, vec![Role::Use, Role::UseZDef]);
}

fn count_spill_slot_args(code: &Code) -> usize {
    let mut count = 0;
    for b in code.blocks() {
        for inst in &code.block(b).insts {
            count += inst.args.iter().filter(|arg| arg.is_stack() && code.stack_slot(arg.stack_slot()).is_spill()).count();
        }
    }
    count
}

fn count_opcode(code: &Code, opcode: Opcode) -> usize {
    code.blocks().iter().map(|&b| code.block(b).insts.iter().filter(|inst| inst.kind.opcode == opcode).count()).sum()
}

fn build_pressure(code: &mut Code, define: impl Fn(&mut Code, usize, Tmp) -> Inst) -> usize {
    let root = code.add_block(1.0);
    let n = code.regs_in_priority_order(GP).len() + 4;
    let tmps: Vec<Tmp> = (0..n).map(|_| code.new_tmp(GP)).collect();
    let acc = code.new_tmp(GP);
    for (i, &t) in tmps.iter().enumerate() {
        let def = define(code, i, t);
        code.block_mut(root).append(def);
    }
    let b = code.block_mut(root);
    b.append(inst(Opcode::Move, &[Arg::imm(0), acc.into()]));
    for &t in &tmps {
        b.append(inst(Opcode::Add64, &[t.into(), acc.into()]));
    }
    b.append(inst(Opcode::Move, &[acc.into(), ret_reg()]));
    b.append(inst(Opcode::Ret64, &[ret_reg()]));
    code.reset_reachability();
    n
}

#[test]
fn greedy_rematerializes_constants_instead_of_spilling() {
    let mut code = Code::new(2);
    build_pressure(&mut code, |_, i, t| inst(Opcode::Move, &[Arg::imm(1000 + i as i64), t.into()]));
    allocate_registers_by_greedy(&mut code);
    assert!(validate_result(&code).is_ok());
    assert_eq!(count_spill_slot_args(&code), 0);
}

#[test]
fn greedy_rematerializes_frame_addresses_instead_of_spilling() {
    let mut code = Code::new(2);
    let n = build_pressure(&mut code, |code, _, t| {
        let slot = code.add_stack_slot(8, StackSlotKind::Locked);
        inst(Opcode::Lea64, &[Arg::stack_id(slot, false, 0), t.into()])
    });
    allocate_registers_by_greedy(&mut code);
    assert!(validate_result(&code).is_ok());
    assert_eq!(count_spill_slot_args(&code), 0);
    assert!(count_opcode(&code, Opcode::Lea64) >= n);
}

fn shuffle(code: &mut Code, triples: &[(Arg, Arg)]) -> Inst {
    let _ = code;
    let mut args = Vec::new();
    for (src, dst) in triples {
        args.push(*src);
        args.push(*dst);
        args.push(Arg::width_arg(crate::width::Width::W64));
    }
    Inst::with_vec(Opcode::Shuffle, Origin(0), args)
}

#[test]
fn shuffle_form_accepts_distinct_destinations() {
    let mut code = Code::new(1);
    let a = code.new_tmp(GP);
    let b = code.new_tmp(GP);
    let c = code.new_tmp(GP);
    let i = shuffle(&mut code, &[(a.into(), b.into()), (b.into(), c.into()), (Arg::imm(7), a.into())]);
    assert!(crate::custom::ShuffleCustom::is_valid_form(&i));
}

#[test]
fn shuffle_form_rejects_duplicate_destinations() {
    let mut code = Code::new(1);
    let a = code.new_tmp(GP);
    let b = code.new_tmp(GP);
    let c = code.new_tmp(GP);
    let i = shuffle(&mut code, &[(a.into(), c.into()), (b.into(), c.into())]);
    assert!(!crate::custom::ShuffleCustom::is_valid_form(&i));
}

#[test]
fn shuffle_form_rejects_address_based_on_destination() {
    let mut code = Code::new(1);
    let a = code.new_tmp(GP);
    let b = code.new_tmp(GP);
    let i = shuffle(&mut code, &[(Arg::addr(b, 8), a.into()), (a.into(), b.into())]);
    assert!(!crate::custom::ShuffleCustom::is_valid_form(&i));
}

#[test]
fn shuffle_form_rejects_many_duplicates_late_in_list() {
    let mut code = Code::new(1);
    let tmps: Vec<Tmp> = (0..64).map(|_| code.new_tmp(GP)).collect();
    let mut pairs: Vec<(Arg, Arg)> = (0..63).map(|k| (tmps[k].into(), tmps[k + 1].into())).collect();
    assert!(crate::custom::ShuffleCustom::is_valid_form(&shuffle(&mut code, &pairs)));
    pairs.push((Arg::imm(1), tmps[5].into()));
    assert!(!crate::custom::ShuffleCustom::is_valid_form(&shuffle(&mut code, &pairs)));
}
