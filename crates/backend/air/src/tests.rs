use crate::arg::{Arg, Role};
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
