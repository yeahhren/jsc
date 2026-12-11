// Ported from JavaScriptCore b3/air/AirFoldTrapsIntoAccesses.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::{is_any_def, is_any_use, Arg, Role};
use crate::basic_block::BlockId;
use crate::code::Code;
use crate::inst::Inst;
use crate::opcode::{accesses_memory_first, may_fault, Opcode};
use crate::tmp::Tmp;
use crate::tmp_map::TmpMap;
use crate::width::{bytes_for_width, Width};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Reference {
    base: Tmp,
    index: Tmp,
    scale: u32,
}

impl Reference {
    fn of(arg: &Arg) -> Reference {
        if arg.is_index() {
            return Reference { base: arg.base(), index: arg.index_tmp(), scale: arg.scale() };
        }
        Reference { base: arg.base(), index: Tmp::default(), scale: 0 }
    }

    fn is_made_from(&self, arg: &Arg) -> bool {
        *arg == Arg::from(self.base) || (self.index.is_set() && *arg == Arg::from(self.index))
    }
}

#[derive(Default)]
struct ScanResult {
    access: Option<(BlockId, usize)>,
    reached_end: bool,
}

struct TrapFolder {
    reach: i64,
    number_of_mentions: Option<TmpMap<u8>>,
}

impl TrapFolder {
    fn new(code: &Code) -> Self {
        TrapFolder { reach: code.policy().peepholes.trap_reach as i64, number_of_mentions: None }
    }

    fn run(&mut self, code: &mut Code) -> bool {
        if !self.can_read_origins(code) || !self.has_trapping_load(code) {
            return false;
        }
        self.count_mentions(code);
        let mut changed = false;
        for block in code.blocks() {
            changed |= self.fold_traps_in(code, block);
        }
        changed
    }

    fn can_read_origins(&self, code: &Code) -> bool {
        code.should_preserve_b3_origins() || code.proc().policy().allocation.keeps_values_after_lowering
    }

    fn is_in_reach(&self, arg: &Arg, width: Width) -> bool {
        (arg.is_addr() || arg.is_index()) && arg.offset() >= 0 && arg.offset() as i64 + bytes_for_width(width) as i64 <= self.reach
    }

    fn is_trapping_load(&self, code: &Code, inst: &Inst) -> bool {
        if !inst.kind.effects || inst.origin.0 == 0 || !code.proc().traps(inst.origin) || inst.args.len() != 2 {
            return false;
        }
        let mut loads_into_tmp = true;
        inst.for_each_arg_ref(|arg, role, _, width| {
            if arg.is_memory() {
                loads_into_tmp &= role == Role::Use && self.is_in_reach(arg, width);
            } else {
                loads_into_tmp &= arg.is_tmp() && !arg.is_reg() && is_any_def(role) && !is_any_use(role);
            }
        });
        loads_into_tmp && inst.args[0].is_memory()
    }

    fn has_trapping_load(&self, code: &Code) -> bool {
        for block in code.blocks() {
            for inst in &code.block(block).insts {
                if self.is_trapping_load(code, inst) {
                    return true;
                }
            }
        }
        false
    }

    fn count_mentions(&mut self, code: &Code) {
        const SEVERAL: u8 = 2;
        let mut mentions = TmpMap::new(code, 0u8);
        for block in code.blocks() {
            for inst in &code.block(block).insts {
                inst.for_each_tmp_fast_ref(|tmp| {
                    let count = mentions.get_mut(tmp);
                    *count = (*count + 1).min(SEVERAL);
                });
            }
        }
        self.number_of_mentions = Some(mentions);
    }

    fn checks_address_only(&self, code: &Code, inst: &Inst) -> bool {
        self.is_trapping_load(code, inst) && *self.number_of_mentions.as_ref().unwrap().get(inst.args[1].tmp()) == 1
    }

    fn can_take_trap(&self, inst: &Inst, reference: &Reference) -> bool {
        if inst.kind.effects || !accesses_memory_first(inst.kind.opcode) {
            return false;
        }
        let mut number_of_memory_args = 0;
        let mut faults_with_trap = false;
        inst.for_each_arg_ref(|arg, role, _, width| {
            if !arg.is_memory() {
                return;
            }
            number_of_memory_args += 1;
            faults_with_trap = role != Role::UseAddr && self.is_in_reach(arg, width) && Reference::of(arg) == *reference;
        });
        number_of_memory_args == 1 && faults_with_trap
    }

    fn is_control_independent_load(&self, code: &Code, inst: &Inst) -> bool {
        inst.origin.0 != 0
            && code.proc().is_memory_value_load(inst.origin)
            && inst.args.len() == 2
            && !code.proc().effects_control_dependent(inst.origin)
    }

    fn can_run_before_trap(&self, code: &Code, inst: &Inst, reference: &Reference) -> bool {
        if inst.has_non_arg_effects() || may_fault(inst.kind.opcode) {
            return false;
        }
        let may_read_memory = self.is_control_independent_load(code, inst);
        let mut result = true;
        inst.for_each_arg_ref(|arg, role, _, _| {
            if arg.is_memory() && (!may_read_memory || role != Role::Use) {
                result = false;
            }
            if is_any_def(role) && reference.is_made_from(arg) {
                result = false;
            }
        });
        result
    }

    fn only_chooses_successor(&self, inst: &Inst, reference: &Reference) -> bool {
        if !inst.is_terminal() || inst.kind.effects || inst.kind.opcode == Opcode::Patch || may_fault(inst.kind.opcode) {
            return false;
        }
        let mut result = true;
        inst.for_each_arg_ref(|arg, role, _, _| {
            if arg.is_memory() || (is_any_def(role) && reference.is_made_from(arg)) {
                result = false;
            }
        });
        result
    }

    fn scan(&self, code: &Code, block: BlockId, begin: usize, reference: &Reference) -> ScanResult {
        let b = code.block(block);
        for index in begin..b.size() {
            let inst = b.at(index);
            if self.can_take_trap(inst, reference) {
                return ScanResult { access: Some((block, index)), reached_end: false };
            }
            if index + 1 == b.size() && self.only_chooses_successor(inst, reference) {
                return ScanResult { access: None, reached_end: true };
            }
            if !self.can_run_before_trap(code, inst, reference) {
                return ScanResult::default();
            }
        }
        ScanResult::default()
    }

    fn find_join_of_all_paths_from(&self, code: &Code, block: BlockId, reference: &Reference) -> Option<BlockId> {
        let mut join: Option<BlockId> = None;
        for successor in code.block(block).successor_blocks() {
            let mut target = successor;
            let s = code.block(successor);
            if s.num_predecessors() == 1 && s.num_successors() == 1 {
                let arm = self.scan(code, successor, 0, reference);
                if !arm.reached_end {
                    return None;
                }
                target = s.successor_block(0);
            }
            if join.is_some() && join != Some(target) {
                return None;
            }
            join = Some(target);
        }
        let join = join?;
        if join == block || code.block(join).num_predecessors() != code.block(block).num_successors() {
            return None;
        }
        Some(join)
    }

    fn find_access_taking_trap(&self, code: &Code, block: BlockId, trap_index: usize) -> Option<(BlockId, usize)> {
        const MAX_NUMBER_OF_JOINS: u32 = 4;
        let reference = Reference::of(&code.block(block).at(trap_index).args[0]);
        let mut begin = trap_index + 1;
        let mut block = Some(block);
        let mut number_of_joins = 0;
        while let Some(current) = block {
            if number_of_joins > MAX_NUMBER_OF_JOINS {
                break;
            }
            let result = self.scan(code, current, begin, &reference);
            if !result.reached_end {
                return result.access;
            }
            block = self.find_join_of_all_paths_from(code, current, &reference);
            begin = 0;
            number_of_joins += 1;
        }
        None
    }

    fn fold_traps_in(&mut self, code: &mut Code, block: BlockId) -> bool {
        let mut changed = false;
        for index in 0..code.block(block).size() {
            if !self.checks_address_only(code, code.block(block).at(index)) {
                continue;
            }
            let Some((access_block, access_index)) = self.find_access_taking_trap(code, block, index) else {
                continue;
            };
            let trap_origin = code.block(block).at(index).origin;
            if code.proc().policy().validation.keeps_origins_of_trapping_accesses {
                let access_origin = code.block(access_block).at(access_index).origin;
                code.keep_origin_of_access_that_takes_trap(trap_origin, access_origin);
            }
            let access = &mut code.block_mut(access_block).insts[access_index];
            access.kind.effects = true;
            access.origin = trap_origin;
            code.block_mut(block).insts[index] = Inst::default();
            code.proc_mut().count("TrapsFoldedIntoAccesses");
            changed = true;
        }
        if changed {
            code.block_mut(block).insts.retain(|inst| inst.is_set());
        }
        changed
    }
}

pub fn fold_traps_into_accesses(code: &mut Code) -> bool {
    TrapFolder::new(code).run(code)
}
