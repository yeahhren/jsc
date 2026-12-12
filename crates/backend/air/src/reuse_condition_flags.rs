// Ported from JavaScriptCore b3/air/AirReuseConditionFlags.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_any_def, Arg};
use crate::basic_block::BlockId;
use crate::cfg::{append_nodes_in_order_from_roots, GraphOrder};
use crate::code::Code;
use crate::inst::Inst;
use crate::insertion_set::InsertionSet;
use crate::masm::{RelationalCondition, ResultCondition};
use crate::opcode::{preserves_flags, Opcode};
use crate::width::Width;

#[derive(Clone)]
struct Comparison {
    definer_opcode: Opcode,
    left: Arg,
    right: Arg,
    condition: RelationalCondition,
}

#[derive(Clone)]
struct AvailableFlags {
    definer_opcode: Opcode,
    left: Arg,
    right: Arg,
    definer_block: BlockId,
    definer_index: usize,
}

impl AvailableFlags {
    fn matches(&self, comparison: &Comparison) -> bool {
        self.definer_opcode == comparison.definer_opcode && self.left == comparison.left && self.right == comparison.right
    }
}

struct PendingDefiner {
    block: BlockId,
    block_index: u32,
    index: usize,
    definer: Inst,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlagsProducer {
    Compare,
    Test,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlagsConsumer {
    Branch,
    ConditionalMove,
}

#[derive(Clone, Copy)]
struct OpcodeParts {
    width: Width,
    producer: FlagsProducer,
    consumer: FlagsConsumer,
}

fn parts_of(opcode: Opcode) -> Option<OpcodeParts> {
    let (width, producer, consumer) = match opcode {
        Opcode::Branch32 => (Width::W32, FlagsProducer::Compare, FlagsConsumer::Branch),
        Opcode::Branch64 => (Width::W64, FlagsProducer::Compare, FlagsConsumer::Branch),
        Opcode::BranchTest32 => (Width::W32, FlagsProducer::Test, FlagsConsumer::Branch),
        Opcode::BranchTest64 => (Width::W64, FlagsProducer::Test, FlagsConsumer::Branch),
        Opcode::MoveConditionally32 => (Width::W32, FlagsProducer::Compare, FlagsConsumer::ConditionalMove),
        Opcode::MoveConditionally64 => (Width::W64, FlagsProducer::Compare, FlagsConsumer::ConditionalMove),
        Opcode::MoveConditionallyTest32 => (Width::W32, FlagsProducer::Test, FlagsConsumer::ConditionalMove),
        Opcode::MoveConditionallyTest64 => (Width::W64, FlagsProducer::Test, FlagsConsumer::ConditionalMove),
        _ => return None,
    };
    Some(OpcodeParts { width, producer, consumer })
}

fn compare_on_flags_opcode(width: Width) -> Opcode {
    if width == Width::W32 {
        Opcode::CompareOnFlags32
    } else {
        Opcode::CompareOnFlags64
    }
}

fn test_on_flags_opcode(width: Width) -> Opcode {
    if width == Width::W32 {
        Opcode::TestOnFlags32
    } else {
        Opcode::TestOnFlags64
    }
}

fn defines_flags_from_integers(opcode: Opcode) -> bool {
    matches!(opcode, Opcode::CompareOnFlags32 | Opcode::CompareOnFlags64 | Opcode::TestOnFlags32 | Opcode::TestOnFlags64)
}

fn condition_against_zero(condition: ResultCondition) -> Option<RelationalCondition> {
    match condition {
        ResultCondition::Zero => Some(RelationalCondition::Equal),
        ResultCondition::NonZero => Some(RelationalCondition::NotEqual),
        ResultCondition::Signed => Some(RelationalCondition::LessThan),
        ResultCondition::PositiveOrZero => Some(RelationalCondition::GreaterThanOrEqual),
        ResultCondition::Overflow => None,
    }
}

fn is_flagless_branch(parts: &OpcodeParts, comparison: &Comparison) -> bool {
    if !cfg!(target_arch = "aarch64") {
        return false;
    }
    if parts.consumer != FlagsConsumer::Branch || comparison.right.is_tmp() {
        return false;
    }
    let value = comparison.right.value();
    match parts.producer {
        FlagsProducer::Compare => value == 0 && matches!(comparison.condition, RelationalCondition::Equal | RelationalCondition::NotEqual),
        FlagsProducer::Test => {
            if comparison.condition != RelationalCondition::Equal && comparison.condition != RelationalCondition::NotEqual {
                return false;
            }
            let mask = if parts.width == Width::W32 { value as u32 as u64 } else { value as u64 };
            comparison.right.is_imm() || mask.count_ones() == 1
        }
    }
}

fn clobbers_operand(inst: &Inst, flags: &AvailableFlags) -> bool {
    let mut result = false;
    inst.for_each_tmp_ref(|tmp, role, _, _| {
        result |= is_any_def(role) && (flags.left.uses_tmp(tmp) || flags.right.uses_tmp(tmp));
    });
    if flags.left.is_memory() || flags.right.is_memory() {
        inst.for_each_arg_ref(|arg, role, _, _| {
            result |= is_any_def(role) && arg.is_memory();
        });
    }
    result
}

fn is_mask_that_is_no_and(mask: i64) -> bool {
    mask == 0 || mask == -1 || mask == 0xff || mask == 0xffff
}

fn result_in_flags_of(code: &Code, inst: &Inst) -> Option<(Arg, Width)> {
    if !cfg!(target_arch = "x86_64") {
        return None;
    }
    let args = &inst.args;
    if inst.kind.opcode == Opcode::Patch {
        if !inst.origin.is_set() || !code.proc().zero_flag_reflects_first_result(inst.origin) || args.len() < 2 || !args[1].is_reg() {
            return None;
        }
        return Some((args[1].clone(), Width::W32));
    }
    if args.len() < 2 || args.len() > 3 || !args.last().unwrap().is_tmp() || !args.last().unwrap().is_gp() {
        return None;
    }
    if args.iter().any(|arg| !arg.is_tmp() && !arg.is_imm() && !arg.is_bit_imm()) {
        return None;
    }
    match inst.kind.opcode {
        Opcode::Lshift32 | Opcode::Lshift64 => {
            let width = if inst.kind.opcode == Opcode::Lshift32 { Width::W32 } else { Width::W64 };
            let bits: i64 = if width == Width::W32 { 31 } else { 63 };
            if args.len() != 2 || !args[0].is_imm() || args[0].value() & bits == 0 {
                return None;
            }
            Some((args[1].clone(), width))
        }
        Opcode::And32 | Opcode::And64 => {
            let width = if inst.kind.opcode == Opcode::And32 { Width::W32 } else { Width::W64 };
            if !args[0].is_tmp() && is_mask_that_is_no_and(args[0].value()) {
                return None;
            }
            if args.len() == 3 && (!args[1].is_tmp() || args[0] == args[1]) {
                return None;
            }
            Some((args.last().unwrap().clone(), width))
        }
        _ => None,
    }
}

pub fn sets_flags_to_result(code: &Code, inst: &Inst) -> bool {
    result_in_flags_of(code, inst).is_some()
}

pub fn is_flag_preserving_move(inst: &Inst) -> bool {
    if !cfg!(target_arch = "x86_64") || (inst.kind.opcode != Opcode::Move && inst.kind.opcode != Opcode::Move32) {
        return false;
    }
    inst.args.len() == 2 && !inst.args[0].is_some_imm()
}

fn definer_for(user: &Inst, comparison: &Comparison) -> Inst {
    Inst::new(comparison.definer_opcode, user.origin, &[comparison.left.clone(), comparison.right.clone()])
}

fn on_flags_form_of(user: &Inst, comparison: &Comparison) -> Inst {
    let condition = Arg::rel_cond(comparison.condition);
    let args = &user.args;
    match args.len() {
        3 => Inst::new(Opcode::BranchOnFlags, user.origin, &[condition]),
        5 => Inst::new(Opcode::MoveConditionallyOnFlags64, user.origin, &[condition, args[3].clone(), args[4].clone()]),
        6 => Inst::new(Opcode::MoveConditionallyOnFlags64, user.origin, &[condition, args[3].clone(), args[4].clone(), args[5].clone()]),
        _ => unreachable!(),
    }
}

fn is_branch_on_integers(inst: &Inst) -> bool {
    parts_of(inst.kind.opcode).is_some_and(|parts| parts.consumer == FlagsConsumer::Branch)
}

fn overwrites_operand_of(mv: &Inst, branch: &Inst) -> bool {
    let mut result = false;
    branch.clone().for_each_tmp_fast(|tmp| {
        result |= mv.args[1] == Arg::from(*tmp);
    });
    result
}

struct ConditionFlagsReuse {
    flags_at_tail: Vec<Option<AvailableFlags>>,
    pending_definers: Vec<PendingDefiner>,
    changed: bool,
}

impl ConditionFlagsReuse {
    fn comparison_of(code: &Code, inst: &Inst) -> Option<Comparison> {
        if inst.kind.effects {
            return None;
        }
        let parts = parts_of(inst.kind.opcode)?;
        let args = &inst.args;
        let mut definer_opcode = compare_on_flags_opcode(parts.width);
        let mut right = args[2].clone();
        let condition;
        if parts.producer == FlagsProducer::Test {
            condition = condition_against_zero(args[0].as_result_condition())?;
            if right == args[1] {
                right = Arg::imm(0);
            } else {
                definer_opcode = test_on_flags_opcode(parts.width);
                if right.is_imm() {
                    right = Arg::bit_imm(right.value());
                }
            }
        } else {
            condition = args[0].as_relational_condition();
        }
        let comparison = Comparison { definer_opcode, left: args[1].clone(), right, condition };
        if is_flagless_branch(&parts, &comparison) {
            return None;
        }
        let features = code.target_features();
        if !definer_for(inst, &comparison).is_valid_form(features) || !on_flags_form_of(inst, &comparison).is_valid_form(features) {
            return None;
        }
        Some(comparison)
    }

    fn find_result_condition_before(code: &Code, block: BlockId, mut index: usize) -> Option<ResultCondition> {
        let b = code.block(block);
        let branch = b.at(index);
        while index > 0 {
            index -= 1;
            let inst = b.at(index);
            if let Some(condition) = Self::condition_on_result_of(code, inst, branch) {
                return Some(condition);
            }
            if !is_flag_preserving_move(inst) || overwrites_operand_of(inst, branch) {
                return None;
            }
        }
        None
    }

    fn condition_on_result_of(code: &Code, operation: &Inst, branch: &Inst) -> Option<ResultCondition> {
        let (result, width) = result_in_flags_of(code, operation)?;
        let parts = parts_of(branch.kind.opcode)?;
        if parts.consumer != FlagsConsumer::Branch || parts.width != width {
            return None;
        }
        let comparison = Self::comparison_of(code, branch)?;
        if comparison.left != result {
            return None;
        }
        let is_against_zero = if comparison.definer_opcode == compare_on_flags_opcode(parts.width) {
            comparison.right == Arg::imm(0)
        } else {
            comparison.right == Arg::bit_imm(-1)
        };
        if !is_against_zero {
            return None;
        }
        match comparison.condition {
            RelationalCondition::Equal => Some(ResultCondition::Zero),
            RelationalCondition::NotEqual => Some(ResultCondition::NonZero),
            RelationalCondition::LessThan => Some(ResultCondition::Signed),
            RelationalCondition::GreaterThanOrEqual => Some(ResultCondition::PositiveOrZero),
            _ => None,
        }
    }

    fn flags_at_head(&self, code: &Code, block: BlockId) -> Option<AvailableFlags> {
        let b = code.block(block);
        if b.num_predecessors() != 1 || b.predecessor(0) == block || code.is_entrypoint(block) {
            return None;
        }
        self.flags_at_tail[code.block(b.predecessor(0)).index() as usize].clone()
    }

    fn process_block(&mut self, code: &mut Code, block: BlockId) {
        let mut flags = self.flags_at_head(code, block);
        for index in 0..code.block(block).size() {
            let inst = code.block(block).at(index).clone();
            let result_condition = if is_branch_on_integers(&inst) { Self::find_result_condition_before(code, block, index) } else { None };
            if let Some(condition) = result_condition {
                code.block_mut(block).insts[index] = Inst::new(Opcode::BranchOnFlags, inst.origin, &[Arg::res_cond(condition)]);
                flags = None;
                self.changed = true;
                continue;
            }
            let mut current = inst.clone();
            if let Some(comparison) = Self::comparison_of(code, &inst) {
                match &flags {
                    Some(available) if available.matches(&comparison) => {
                        let available = available.clone();
                        self.make_explicit(code, &available);
                        current = on_flags_form_of(&inst, &comparison);
                        code.block_mut(block).insts[index] = current.clone();
                        self.changed = true;
                    }
                    _ => {
                        flags = Some(AvailableFlags {
                            definer_opcode: comparison.definer_opcode,
                            left: comparison.left,
                            right: comparison.right,
                            definer_block: block,
                            definer_index: index,
                        });
                    }
                }
            } else if defines_flags_from_integers(inst.kind.opcode) {
                flags = Some(AvailableFlags {
                    definer_opcode: inst.kind.opcode,
                    left: inst.args[0].clone(),
                    right: inst.args[1].clone(),
                    definer_block: block,
                    definer_index: index,
                });
            } else if !preserves_flags(inst.kind.opcode) {
                flags = None;
            }
            if flags.as_ref().is_some_and(|f| clobbers_operand(&current, f)) {
                flags = None;
            }
        }
        let block_index = code.block(block).index() as usize;
        self.flags_at_tail[block_index] = flags;
    }

    fn make_explicit(&mut self, code: &mut Code, flags: &AvailableFlags) {
        let definer = code.block(flags.definer_block).at(flags.definer_index).clone();
        let Some(comparison) = Self::comparison_of(code, &definer) else {
            return;
        };
        self.pending_definers.push(PendingDefiner {
            block: flags.definer_block,
            block_index: code.block(flags.definer_block).index(),
            index: flags.definer_index,
            definer: definer_for(&definer, &comparison),
        });
        code.block_mut(flags.definer_block).insts[flags.definer_index] = on_flags_form_of(&definer, &comparison);
    }

    fn insert_pending_definers(&mut self, code: &mut Code) {
        self.pending_definers.sort_by_key(|pending| (pending.block_index, pending.index));
        let mut insertion_set = InsertionSet::new();
        let mut current: Option<BlockId> = None;
        for pending in self.pending_definers.drain(..) {
            if let Some(block) = current {
                if block != pending.block {
                    insertion_set.execute(code, block);
                }
            }
            current = Some(pending.block);
            insertion_set.insert_inst(pending.index, pending.definer);
        }
        if let Some(block) = current {
            insertion_set.execute(code, block);
        }
    }

    fn run(code: &mut Code) -> bool {
        code.reset_reachability();
        let mut this = ConditionFlagsReuse { flags_at_tail: vec![None; code.size()], pending_definers: Vec::new(), changed: false };
        let mut roots: Vec<BlockId> = code.entrypoints().iter().map(|entry| entry.block).collect();
        if roots.is_empty() {
            roots.push(code.at(0).unwrap());
        }
        let mut blocks = Vec::new();
        append_nodes_in_order_from_roots(&code.cfg(), &roots, GraphOrder::PreOrder, &mut blocks);
        for block in blocks {
            this.process_block(code, block);
        }
        this.insert_pending_definers(code);
        this.changed
    }
}

pub fn reuse_condition_flags(code: &mut Code) -> bool {
    code.set_last_phase_name("reuseConditionFlags");
    ConditionFlagsReuse::run(code)
}
