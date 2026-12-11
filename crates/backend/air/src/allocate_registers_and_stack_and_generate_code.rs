// Ported from JavaScriptCore b3/air/AirAllocateRegistersAndStackAndGenerateCode.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{active_at, is_any_def, is_any_use, is_cold_use, Arg, Phase, Role};
use crate::basic_block::{BlockId, FrequentedBlock};
use crate::code::Code;
use crate::form_traits::admits_stack_only_in_extended_form;
use crate::generation_context::GenerationContext;
use crate::handle_callee_saves::handle_callee_saves_with;
use crate::insertion_set::BlockInsertionSet;
use crate::inst::Inst;
use crate::liveness::Liveness;
use crate::lower_stack_args::lower_stack_args;
use crate::masm::{Jump, Label, MacroAssembler, TrustedImmPtr};
use crate::opcode::{is_return, Opcode};
use crate::reg::{GPRInfo, GPRReg, Reg, RegisterSet, IGNORE_VECTORS, STACK_POINTER_REGISTER};
use crate::stack_allocation::{allocate_escaped_stack_slots, update_frame_size_based_on_stack_slots};
use crate::stack_slot::{StackSlotId, StackSlotKind};
use crate::tmp::Tmp;
use crate::tmp_map::TmpMap;
use crate::width::{
    bytes_for_width, conservative_register_bytes, conservative_register_bytes_without_vectors, conservative_width, conservative_width_without_vectors,
    for_each_bank, pointer_width, Bank, Width, FP, GP,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, Default)]
struct TmpData {
    spill_slot: Option<StackSlotId>,
    reg: Reg,
}

#[derive(Clone, Copy)]
struct TerminalDef {
    tmp: Tmp,
    arg_index: usize,
}

struct PatchSpillData {
    jump: Option<Jump>,
    continue_label: Label,
    terminal_block: BlockId,
    defs: Vec<TerminalDef>,
}

pub struct GenerateAndAllocateRegisters {
    map: TmpMap<TmpData>,
    registers: [Vec<Reg>; 2],
    available_regs: [RegisterSet; 2],
    global_inst_index: usize,
    current_allocation: Vec<Tmp>,
    live_range_end: TmpMap<usize>,
    tmps_to_release: HashMap<usize, Vec<Tmp>>,
    named_used_regs: RegisterSet,
    named_defd_regs: RegisterSet,
    early_clobber: RegisterSet,
    late_clobber: RegisterSet,
    clobbered_to_clear: RegisterSet,
    allowed_registers: RegisterSet,
    liveness: Option<Liveness>,
    blocks_after_terminal_patch_for_spilling: HashMap<BlockId, PatchSpillData>,
}

fn extended_offset_addr_register() -> GPRReg {
    panic!("extendedOffsetAddrRegister is only available on ARM64 and RISCV64")
}

fn bank_index(bank: Bank) -> usize {
    bank as usize
}

fn call_frame_addr(opcode: Opcode, jit: &mut dyn MacroAssembler, offset_from_fp: i32, frame_size: i32, width: Width) -> Arg {
    let addr = Arg::addr(Tmp::from(GPRInfo::CALL_FRAME_REGISTER), offset_from_fp);
    if cfg!(target_arch = "x86_64") {
        debug_assert!(addr.is_valid_form(opcode, Some(width)));
    }
    if addr.is_valid_form(opcode, Some(width)) {
        return addr;
    }
    let offset_from_sp = offset_from_fp + frame_size;
    let addr = Arg::addr(Tmp::from(STACK_POINTER_REGISTER), offset_from_sp);
    if addr.is_valid_form(opcode, Some(width)) {
        return addr;
    }
    let reg = extended_offset_addr_register();
    jit.move_imm_ptr(TrustedImmPtr(offset_from_fp as isize as usize), reg);
    let index = Arg::index(Tmp::from(GPRInfo::CALL_FRAME_REGISTER), Tmp::from(reg), 1, 0);
    if index.is_valid_form(opcode, Some(width)) {
        return index;
    }
    jit.add64_r_r(GPRInfo::CALL_FRAME_REGISTER, reg);
    Arg::addr(Tmp::from(reg), 0)
}

impl GenerateAndAllocateRegisters {
    pub fn new(code: &Code) -> Self {
        GenerateAndAllocateRegisters {
            map: TmpMap::with_default(code),
            registers: [Vec::new(), Vec::new()],
            available_regs: [RegisterSet::new(), RegisterSet::new()],
            global_inst_index: 0,
            current_allocation: Vec::new(),
            live_range_end: TmpMap::new(code, 0),
            tmps_to_release: HashMap::new(),
            named_used_regs: RegisterSet::new(),
            named_defd_regs: RegisterSet::new(),
            early_clobber: RegisterSet::new(),
            late_clobber: RegisterSet::new(),
            clobbered_to_clear: RegisterSet::new(),
            allowed_registers: RegisterSet::new(),
            liveness: None,
            blocks_after_terminal_patch_for_spilling: HashMap::new(),
        }
    }

    #[cfg(debug_assertions)]
    fn check_consistency(&self, code: &Code) {
        code.for_each_tmp(|tmp| {
            let reg = self.map.get(tmp).reg;
            if !reg.is_set() {
                return;
            }
            debug_assert!(!self.available_regs[bank_index(tmp.bank())].contains(reg, IGNORE_VECTORS));
            debug_assert!(self.current_allocation[reg.index() as usize] == tmp);
        });
        RegisterSet::all_registers().for_each(|reg| {
            if self.is_disallowed_register(reg) {
                return;
            }
            let tmp = self.current_allocation[reg.index() as usize];
            if !tmp.is_set() {
                debug_assert!(self.available_regs[bank_index(reg.bank())].contains(reg, IGNORE_VECTORS));
                return;
            }
            debug_assert!(!self.available_regs[bank_index(tmp.bank())].contains(reg, IGNORE_VECTORS));
            debug_assert!(self.map.get(tmp).reg == reg);
        });
    }

    #[cfg(not(debug_assertions))]
    fn check_consistency(&self, _code: &Code) {}

    fn build_live_ranges(&mut self, code: &Code) {
        let liveness = self.liveness.as_ref().unwrap();
        self.live_range_end = TmpMap::new(code, 0);
        self.global_inst_index = 1;
        for b in code.blocks() {
            for tmp in liveness.live_at_head_tmps(code, b) {
                if !tmp.is_reg() {
                    *self.live_range_end.get_mut(tmp) = self.global_inst_index;
                }
            }
            self.global_inst_index += 1;
            for inst in &code.block(b).insts {
                let index = self.global_inst_index;
                let live_range_end = &mut self.live_range_end;
                inst.for_each_tmp_fast_ref(|tmp| {
                    if !tmp.is_reg() {
                        *live_range_end.get_mut(tmp) = index;
                    }
                });
                self.global_inst_index += 1;
            }
            for tmp in liveness.live_at_tail_tmps(code, b) {
                if !tmp.is_reg() {
                    *self.live_range_end.get_mut(tmp) = self.global_inst_index;
                }
            }
            self.global_inst_index += 1;
        }
    }

    fn insert_blocks_for_flush_after_terminal_patchpoints(&mut self, code: &mut Code) {
        let mut block_insertion_set = BlockInsertionSet::new();
        for block in code.blocks() {
            let inst = code.block(block).last().clone();
            let mut need_to_def: Vec<TerminalDef> = Vec::new();
            inst.for_each_arg_index(&mut |index, role, _, _| {
                let arg = &inst.args[index];
                if !arg.is_tmp() {
                    return;
                }
                let tmp = arg.tmp();
                if is_any_def(role) && !tmp.is_reg() {
                    need_to_def.push(TerminalDef { tmp, arg_index: index });
                }
            });
            if need_to_def.is_empty() {
                continue;
            }
            for s in 0..code.block(block).num_successors() {
                let successor = code.block(block).successor_block(s);
                let frequency = code.block(successor).frequency();
                let new_block = block_insertion_set.insert_before(code, successor, frequency);
                if code.block(successor).at(0).clobbers_at_block_entry() {
                    let first = code.block(successor).at(0).clone();
                    code.block_mut(new_block).append(first);
                }
                code.block_mut(new_block).append(Inst::new(Opcode::Jump, inst.origin, &[]));
                code.block_mut(new_block).set_successors(&[FrequentedBlock::new(successor)]);
                code.block_mut(new_block).add_predecessor(block);
                code.block_mut(block).successors[s].block = new_block;
                code.block_mut(successor).replace_predecessor(block, new_block);
                self.blocks_after_terminal_patch_for_spilling.insert(
                    new_block,
                    PatchSpillData { jump: None, continue_label: Label::default(), terminal_block: block, defs: need_to_def.clone() },
                );
            }
        }
        block_insertion_set.execute(code);
    }

    fn release(&mut self, tmp: Tmp, reg: Reg) {
        debug_assert!(reg.is_set());
        debug_assert!(self.current_allocation[reg.index() as usize] == tmp);
        self.current_allocation[reg.index() as usize] = Tmp::default();
        debug_assert!(!self.available_regs[bank_index(tmp.bank())].contains(reg, IGNORE_VECTORS));
        self.available_regs[bank_index(tmp.bank())].add(reg, IGNORE_VECTORS);
        debug_assert!(self.map.get(tmp).reg == reg);
        self.map.get_mut(tmp).reg = Reg::default();
    }

    fn spill_slot_offset(&self, code: &Code, tmp: Tmp) -> i32 {
        i32::try_from(code.stack_slot(self.map.get(tmp).spill_slot.unwrap()).offset_from_fp()).unwrap()
    }

    fn spill_slot_size(&self, code: &Code, tmp: Tmp) -> u32 {
        code.stack_slot(self.map.get(tmp).spill_slot.unwrap()).byte_size()
    }

    fn flush(&mut self, code: &Code, jit: &mut dyn MacroAssembler, tmp: Tmp, reg: Reg) {
        debug_assert!(tmp.is_set());
        let offset = self.spill_slot_offset(code, tmp);
        let frame_size = code.frame_size() as i32;
        if tmp.is_gp() {
            let dest = call_frame_addr(Opcode::Move, jit, offset, frame_size, pointer_width());
            if dest.is_addr() {
                jit.store_width(pointer_width(), reg, dest.as_address());
            } else {
                jit.add64_r_r(dest.base().reg().gpr(), dest.index_tmp().reg().gpr());
                jit.store_width(pointer_width(), reg, Arg::addr(dest.index_tmp(), 0).as_address());
            }
        } else if conservative_register_bytes(FP) == 8 || !code.uses_simd() {
            debug_assert!(self.spill_slot_size(code, tmp) == bytes_for_width(Width::W64) as u32);
            let dest = call_frame_addr(Opcode::MoveDouble, jit, offset, frame_size, Width::W64);
            if dest.is_addr() {
                jit.store_double_f_a(reg.fpr(), dest.as_address());
            } else {
                jit.store_double_f_bi(reg.fpr(), dest.as_base_index());
            }
        } else {
            debug_assert!(self.spill_slot_size(code, tmp) == bytes_for_width(Width::W128) as u32);
            let dest = call_frame_addr(Opcode::MoveVector, jit, offset, frame_size, Width::W128);
            if dest.is_addr() {
                jit.store_vector_f_a(reg.fpr(), dest.as_address());
            } else {
                jit.store_vector_f_bi(reg.fpr(), dest.as_base_index());
            }
        }
    }

    fn spill(&mut self, code: &Code, jit: &mut dyn MacroAssembler, tmp: Tmp, reg: Reg) {
        debug_assert!(reg.is_set());
        debug_assert!(self.map.get(tmp).reg == reg);
        debug_assert!(tmp.is_reg() || *self.live_range_end.get(tmp) >= self.global_inst_index);
        self.flush(code, jit, tmp, reg);
        self.release(tmp, reg);
    }

    fn alloc(&mut self, code: &Code, jit: &mut dyn MacroAssembler, tmp: Tmp, reg: Reg, role: Role) {
        let occupying_tmp = self.current_allocation[reg.index() as usize];
        if occupying_tmp.is_set() {
            self.spill(code, jit, occupying_tmp, reg);
        } else {
            debug_assert!(self.available_regs[bank_index(tmp.bank())].contains(reg, IGNORE_VECTORS));
        }

        self.map.get_mut(tmp).reg = reg;
        self.available_regs[bank_index(tmp.bank())].remove(reg);
        self.current_allocation[reg.index() as usize] = tmp;

        if is_any_use(role) {
            let offset = self.spill_slot_offset(code, tmp);
            let frame_size = code.frame_size() as i32;
            if tmp.bank() == GP {
                let src = call_frame_addr(Opcode::Move, jit, offset, frame_size, pointer_width());
                if src.is_addr() {
                    jit.load_width(pointer_width(), src.as_address(), reg);
                } else {
                    jit.load64_bi_r(src.as_base_index(), reg.gpr());
                }
            } else if conservative_register_bytes(FP) == 8 || !code.uses_simd() {
                debug_assert!(self.spill_slot_size(code, tmp) == bytes_for_width(Width::W64) as u32);
                let src = call_frame_addr(Opcode::MoveDouble, jit, offset, frame_size, Width::W64);
                if src.is_addr() {
                    jit.load_double_a_f(src.as_address(), reg.fpr());
                } else {
                    jit.load_double_bi_f(src.as_base_index(), reg.fpr());
                }
            } else {
                debug_assert!(self.spill_slot_size(code, tmp) == bytes_for_width(Width::W128) as u32);
                let src = call_frame_addr(Opcode::MoveVector, jit, offset, frame_size, Width::W128);
                if src.is_addr() {
                    jit.load_vector_a_f(src.as_address(), reg.fpr());
                } else {
                    jit.load_vector_bi_f(src.as_base_index(), reg.fpr());
                }
            }
        }
    }

    fn free_dead_tmps_at_current_inst(&mut self) {
        let Some(tmps) = self.tmps_to_release.get(&self.global_inst_index) else {
            return;
        };
        let tmps = tmps.clone();
        for tmp in tmps {
            debug_assert!(*self.live_range_end.get(tmp) < self.global_inst_index);
            let reg = self.map.get(tmp).reg;
            if reg.is_set() {
                self.release(tmp, reg);
            }
        }
    }

    fn free_dead_tmps_at_current_block(&mut self) {
        for i in 0..self.current_allocation.len() {
            let tmp = self.current_allocation[i];
            if !tmp.is_set() {
                continue;
            }
            if tmp.is_reg() {
                continue;
            }
            if *self.live_range_end.get(tmp) >= self.global_inst_index {
                continue;
            }
            self.release(tmp, Reg::from_index(i as u32));
        }
    }

    fn interferes_with_clobber(&self, might_interfere: bool, role: Role, reg: Reg) -> bool {
        if !might_interfere {
            return false;
        }
        let early = self.early_clobber.include_whole_register_width();
        let late = self.late_clobber.include_whole_register_width();
        if is_any_use(role) && early.contains(reg, IGNORE_VECTORS) {
            return true;
        }
        if is_any_def(role) && late.contains(reg, IGNORE_VECTORS) {
            return true;
        }
        if active_at(role, Phase::Early) && early.contains(reg, IGNORE_VECTORS) {
            return true;
        }
        if active_at(role, Phase::Late) && late.contains(reg, IGNORE_VECTORS) {
            return true;
        }
        false
    }

    fn mark_register_as_used(&mut self, role: Role, reg: Reg) {
        if is_any_def(role) {
            self.clobbered_to_clear.remove(reg);
        }
        self.named_used_regs.add(reg, crate::reg::conservative_width_for_reg(reg));
    }

    fn assign_tmp(&mut self, code: &Code, jit: &mut dyn MacroAssembler, tmp: &mut Tmp, bank: Bank, role: Role) -> bool {
        debug_assert!(!tmp.is_reg());
        let might_interfere = self.early_clobber.number_of_set_registers() != 0 || self.late_clobber.number_of_set_registers() != 0;

        let reg = self.map.get(*tmp).reg;
        if reg.is_set() {
            if !self.interferes_with_clobber(might_interfere, role, reg) {
                debug_assert!(!self.named_defd_regs.contains(reg, IGNORE_VECTORS));
                *tmp = Tmp::from(reg);
                self.mark_register_as_used(role, reg);
                debug_assert!(!self.available_regs[bank_index(bank)].contains(reg, IGNORE_VECTORS));
                return true;
            }
            self.spill(code, jit, *tmp, reg);
        }

        let registers = self.registers[bank_index(bank)].clone();
        if self.available_regs[bank_index(bank)].number_of_set_registers() != 0 {
            for &reg in &registers {
                if self.interferes_with_clobber(might_interfere, role, reg)
                    || self.named_used_regs.contains(reg, IGNORE_VECTORS)
                    || self.named_defd_regs.contains(reg, IGNORE_VECTORS)
                {
                    continue;
                }
                if !self.available_regs[bank_index(bank)].contains(reg, IGNORE_VECTORS) {
                    continue;
                }
                self.mark_register_as_used(role, reg);
                self.alloc(code, jit, *tmp, reg, role);
                *tmp = Tmp::from(reg);
                return true;
            }
        }

        for &reg in &registers {
            if self.interferes_with_clobber(might_interfere, role, reg)
                || self.named_used_regs.contains(reg, IGNORE_VECTORS)
                || self.named_defd_regs.contains(reg, IGNORE_VECTORS)
            {
                continue;
            }
            self.mark_register_as_used(role, reg);
            self.alloc(code, jit, *tmp, reg, role);
            *tmp = Tmp::from(reg);
            return true;
        }

        false
    }

    fn is_disallowed_register(&self, reg: Reg) -> bool {
        !self.allowed_registers.contains(reg, IGNORE_VECTORS)
    }

    pub fn prepare_for_generation(&mut self, code: &mut Code) {
        let mut callee_saves = RegisterSet::callee_save_registers();
        callee_saves.merge(&code.policy().registers.saved_by_callee.clone());
        handle_callee_saves_with(code, callee_saves);

        allocate_escaped_stack_slots(code);

        self.insert_blocks_for_flush_after_terminal_patchpoints(code);

        self.map = TmpMap::with_default(code);
        self.liveness = Some(Liveness::unified_tmp(code));

        {
            self.build_live_ranges(code);

            let mut free_slots: Vec<StackSlotId> = Vec::new();
            let mut to_free: Vec<StackSlotId> = Vec::new();
            self.global_inst_index = 1;
            let blocks = code.blocks();
            for &block in &blocks {
                let assign_stack_slot_to_tmp = |this: &mut Self, code: &mut Code, tmp: Tmp, to_free: &mut Vec<StackSlotId>, free_slots: &mut Vec<StackSlotId>| {
                    if tmp.is_reg() {
                        return;
                    }
                    if let Some(slot) = this.map.get(tmp).spill_slot {
                        if *this.live_range_end.get(tmp) == this.global_inst_index {
                            to_free.push(slot);
                        }
                        return;
                    }
                    let mut slot_size = conservative_register_bytes(tmp.bank());
                    if !code.uses_simd() {
                        slot_size = conservative_register_bytes_without_vectors(tmp.bank());
                    }
                    let slot = if free_slots.last().is_some_and(|&s| code.stack_slot(s).byte_size() >= slot_size) {
                        free_slots.pop().unwrap()
                    } else {
                        code.add_stack_slot(slot_size as u64, StackSlotKind::Spill)
                    };
                    let data = this.map.get_mut(tmp);
                    data.spill_slot = Some(slot);
                    data.reg = Reg::default();
                };
                let flush_to_free_list = |to_free: &mut Vec<StackSlotId>, free_slots: &mut Vec<StackSlotId>| {
                    free_slots.append(to_free);
                };

                let live_at_head = self.liveness.as_ref().unwrap().live_at_head_tmps(code, block);
                for tmp in live_at_head {
                    assign_stack_slot_to_tmp(self, code, tmp, &mut to_free, &mut free_slots);
                }
                flush_to_free_list(&mut to_free, &mut free_slots);

                self.global_inst_index += 1;

                for inst_index in 0..code.block(block).size() {
                    let mut seen_tmps: Vec<Tmp> = Vec::new();
                    code.block(block).at(inst_index).for_each_tmp_fast_ref(|tmp| {
                        if !seen_tmps.contains(&tmp) {
                            seen_tmps.push(tmp);
                        }
                    });
                    for tmp in seen_tmps {
                        assign_stack_slot_to_tmp(self, code, tmp, &mut to_free, &mut free_slots);
                    }
                    flush_to_free_list(&mut to_free, &mut free_slots);
                    self.global_inst_index += 1;
                }

                let live_at_tail = self.liveness.as_ref().unwrap().live_at_tail_tmps(code, block);
                for tmp in live_at_tail {
                    assign_stack_slot_to_tmp(self, code, tmp, &mut to_free, &mut free_slots);
                }
                flush_to_free_list(&mut to_free, &mut free_slots);

                self.global_inst_index += 1;
            }
        }

        self.allowed_registers = RegisterSet::new();
        for_each_bank(|bank| {
            self.registers[bank_index(bank)] = code.regs_in_priority_order(bank).to_vec();
            for reg in self.registers[bank_index(bank)].clone() {
                self.allowed_registers.add(reg, IGNORE_VECTORS);
                let mut slot_size = conservative_register_bytes(bank);
                if !code.uses_simd() {
                    slot_size = conservative_register_bytes_without_vectors(bank);
                }
                let slot = code.add_stack_slot(slot_size as u64, StackSlotKind::Spill);
                let data = self.map.get_mut(Tmp::from(reg));
                data.spill_slot = Some(slot);
                data.reg = Reg::default();
            }
        });

        {
            let mut offset: isize = -(code.frame_size() as isize);
            let minimum = conservative_register_bytes_without_vectors(FP);
            for slot in code.stack_slots_mut().iter_mut() {
                if slot.is_locked() {
                    continue;
                }
                offset -= slot.byte_size().max(minimum) as isize;
                slot.set_offset_from_fp(offset);
            }
        }

        update_frame_size_based_on_stack_slots(code);
        code.set_stack_is_allocated(true);

        lower_stack_args(code);
    }

    pub fn generate(&mut self, code: &mut Code, jit: &mut dyn MacroAssembler) {
        let uses_extended_forms = code.proc().policy().selection.extends_instruction_selection;
        let admits_stack = |inst: &Inst, arg_index: usize| -> bool {
            if !inst.admits_stack(arg_index) {
                return false;
            }
            uses_extended_forms || !admits_stack_only_in_extended_form(inst, arg_index)
        };

        self.build_live_ranges(code);

        let mut to_release: Vec<(usize, Tmp)> = Vec::new();
        code.for_each_tmp(|tmp| {
            debug_assert!(!tmp.is_reg());
            let live_range_end = *self.live_range_end.get(tmp);
            if live_range_end != 0 {
                to_release.push((live_range_end + 1, tmp));
            }
        });
        for (index, tmp) in to_release {
            self.tmps_to_release.entry(index).or_default().push(tmp);
        }

        let number_of_regs = Reg::max_index() as usize + 1;
        let mut current_allocation_map: Vec<Vec<Tmp>> = vec![vec![Tmp::default(); number_of_regs]; code.size()];
        for i in (0..code.num_entrypoints()).rev() {
            let entrypoint = code.entrypoint(i).block;
            let entrypoint_index = code.block(entrypoint).index() as usize;
            for tmp in self.liveness.as_ref().unwrap().live_at_head_tmps(code, entrypoint) {
                if tmp.is_reg() {
                    current_allocation_map[entrypoint_index][tmp.reg().index() as usize] = tmp;
                }
            }
        }

        let mut context = GenerationContext::new(code);
        context.block_labels = (0..code.size()).map(|_| Some(Rc::new(Cell::new(Label::default())))).collect();
        let mut block_jumps: Vec<Vec<Jump>> = (0..code.size()).map(|_| Vec::new()).collect();

        let link = |jit: &mut dyn MacroAssembler, context: &GenerationContext, block_jumps: &mut Vec<Vec<Jump>>, jump: Jump, target_index: usize| {
            let label = context.block_labels[target_index].as_ref().unwrap().get();
            if label.is_set() {
                jit.link_jump_to(jump, label);
                return;
            }
            block_jumps[target_index].push(jump);
        };

        self.global_inst_index = 1;

        let blocks = code.blocks();
        for &block in &blocks {
            let block_index = code.block(block).index() as usize;
            context.current_block = Some(block);
            context.index_in_block = usize::MAX;
            let label = jit.label();
            for jump in std::mem::take(&mut block_jumps[block_index]) {
                jit.link_jump_to(jump, label);
            }
            context.block_labels[block_index].as_ref().unwrap().set(label);

            if let Some(entrypoint_index) = code.entrypoint_index(block) {
                debug_assert!(code.is_entrypoint(block));
                let generator = code.prologue_generator_for_entrypoint(entrypoint_index);
                generator(jit, &mut context);
            } else {
                debug_assert!(!code.is_entrypoint(block));
            }

            if let Some(data) = self.blocks_after_terminal_patch_for_spilling.get_mut(&block) {
                data.jump = Some(jit.jump());
                data.continue_label = jit.label();
            }

            for_each_bank(|bank| {
                let mut available_registers = RegisterSet::new();
                for &reg in &self.registers[bank_index(bank)] {
                    available_registers.add(reg, IGNORE_VECTORS);
                }
                self.available_regs[bank_index(bank)] = available_registers;
            });

            self.current_allocation = std::mem::take(&mut current_allocation_map[block_index]);
            for i in 0..self.current_allocation.len() {
                let tmp = self.current_allocation[i];
                if !tmp.is_set() {
                    continue;
                }
                let reg = Reg::from_index(i as u32);
                self.map.get_mut(tmp).reg = reg;
                self.available_regs[bank_index(tmp.bank())].remove(reg);
            }

            self.global_inst_index += 1;

            self.free_dead_tmps_at_current_block();

            let mut is_replaying_same_inst = false;
            let mut inst_index = 0usize;
            while inst_index < code.block(block).size() {
                self.check_consistency(code);

                context.index_in_block = inst_index;
                let mut inst = code.block(block).at(inst_index).clone();
                let inst_copy = inst.clone();
                self.named_used_regs = RegisterSet::new();
                self.named_defd_regs = RegisterSet::new();
                self.early_clobber = RegisterSet::new();
                self.late_clobber = RegisterSet::new();
                self.clobbered_to_clear = RegisterSet::new();

                let is_ordinary_move = inst.kind.opcode == Opcode::Move || inst.kind.opcode == Opcode::MoveDouble;

                let mut needs_to_generate = 'needs: {
                    if !is_ordinary_move {
                        break 'needs true;
                    }
                    debug_assert!(inst.args.len() >= 2);
                    let source = inst.args[0];
                    let dest = inst.args[1];
                    if !source.is_tmp() || !dest.is_tmp() {
                        break 'needs true;
                    }
                    let source_tmp = source.tmp();
                    let dest_tmp = dest.tmp();
                    debug_assert!(source_tmp.is_reg() || *self.live_range_end.get(source_tmp) >= self.global_inst_index);
                    if source_tmp.is_reg() {
                        break 'needs true;
                    }
                    let source_is_at_end_of_lifetime = *self.live_range_end.get(source_tmp) == self.global_inst_index;
                    if source == dest {
                        break 'needs false;
                    }
                    let source_reg = self.map.get(source_tmp).reg;
                    if !source_reg.is_set() {
                        break 'needs true;
                    }
                    debug_assert!(self.current_allocation[source_reg.index() as usize] == source_tmp);

                    if dest_tmp.is_reg() {
                        let dest_reg = dest_tmp.reg();
                        if dest_reg != source_reg {
                            break 'needs true;
                        }
                        if !source_is_at_end_of_lifetime {
                            self.spill(code, jit, source_tmp, source_reg);
                        } else {
                            self.release(source_tmp, source_reg);
                        }
                        self.alloc(code, jit, dest_tmp, dest_reg, Role::Def);
                        break 'needs false;
                    }

                    if !source_is_at_end_of_lifetime {
                        break 'needs true;
                    }

                    let old_reg = self.map.get(dest_tmp).reg;
                    if old_reg.is_set() {
                        self.release(dest_tmp, old_reg);
                    }
                    self.map.get_mut(dest_tmp).reg = source_reg;
                    self.current_allocation[source_reg.index() as usize] = dest_tmp;
                    self.map.get_mut(source_tmp).reg = Reg::default();
                    false
                };

                self.check_consistency(code);

                {
                    let allowed = self.allowed_registers;
                    let named_used = &mut self.named_used_regs;
                    let named_defd = &mut self.named_defd_regs;
                    inst.for_each_tmp_ref(|tmp, role, _, width| {
                        if tmp.is_reg() && !allowed.contains(tmp.reg(), IGNORE_VECTORS) {
                            return;
                        }
                        if tmp.is_reg() {
                            if is_any_use(role) {
                                named_used.add(tmp.reg(), width);
                            }
                            if is_any_def(role) {
                                named_defd.add(tmp.reg(), width);
                            }
                        }
                    });
                }

                let mut arg_forms: Vec<(usize, Role)> = Vec::new();
                inst.for_each_arg_index(&mut |index, role, _, _| arg_forms.push((index, role)));
                for &(index, role) in &arg_forms {
                    let arg = inst.args[index];
                    if !arg.is_tmp() {
                        continue;
                    }
                    let tmp = arg.tmp();
                    if !is_cold_use(role) {
                        continue;
                    }
                    if !admits_stack(&inst, index) {
                        continue;
                    }
                    let entry = *self.map.get(tmp);
                    if !entry.reg.is_set() {
                        debug_assert!(code.stack_slot(entry.spill_slot.unwrap()).byte_size() <= 8 || code.uses_simd());
                        let offset = i32::try_from(code.stack_slot(entry.spill_slot.unwrap()).offset_from_fp()).unwrap();
                        inst.args[index] = Arg::addr(Tmp::from(GPRInfo::CALL_FRAME_REGISTER), offset);
                    }
                }

                if inst.kind.opcode == Opcode::Patch {
                    let whole_allowed = self.allowed_registers.include_whole_register_width();
                    self.early_clobber.merge(&inst.extra_early_clobbered_regs().include_whole_register_width());
                    self.late_clobber.merge(&inst.extra_clobbered_regs().include_whole_register_width());
                    self.early_clobber.filter(&whole_allowed);
                    self.late_clobber.filter(&whole_allowed);
                    let early = self.early_clobber;
                    let late = self.late_clobber;
                    self.clobbered_to_clear.merge(&early);
                    self.clobbered_to_clear.merge(&late);
                    self.clobbered_to_clear.exclude(&self.named_defd_regs.include_whole_register_width());
                }

                self.free_dead_tmps_at_current_inst();

                let early = self.early_clobber.include_whole_register_width();
                let late = self.late_clobber.include_whole_register_width();
                for set in [early, late] {
                    set.for_each_with_width(|reg, _| {
                        let tmp = self.current_allocation[reg.index() as usize];
                        if tmp.is_set() {
                            self.spill(code, jit, tmp, reg);
                        }
                    });
                }

                for (named, role) in [(self.named_used_regs, Role::Use), (self.named_defd_regs, Role::Def)] {
                    named.for_each_with_width(|reg, _| {
                        let occupying_tmp = self.current_allocation[reg.index() as usize];
                        if occupying_tmp.is_set() && occupying_tmp == Tmp::from(reg) {
                            return;
                        }
                        self.alloc(code, jit, Tmp::from(reg), reg, role);
                    });
                }

                if needs_to_generate {
                    let mut uses_to_alloc: Vec<(usize, Tmp, Role)> = Vec::new();
                    let mut defs_to_alloc: Vec<(usize, Tmp, Role)> = Vec::new();
                    let mut mention = 0usize;
                    inst.for_each_tmp_ref(|tmp, role, _, _| {
                        let index = mention;
                        mention += 1;
                        if tmp.is_reg() {
                            return;
                        }
                        if is_any_use(role) {
                            uses_to_alloc.push((index, tmp, role));
                        } else if is_any_def(role) {
                            defs_to_alloc.push((index, tmp, role));
                        }
                    });
                    let mut assigned: HashMap<usize, Tmp> = HashMap::new();
                    let mut success = true;
                    for list in [&uses_to_alloc, &defs_to_alloc] {
                        let mut list_success = true;
                        for &(index, tmp, role) in list.iter() {
                            let mut tmp = tmp;
                            let bank = tmp.bank();
                            list_success &= self.assign_tmp(code, jit, &mut tmp, bank, role);
                            assigned.insert(index, tmp);
                        }
                        success &= list_success;
                    }
                    let mut mention = 0usize;
                    inst.for_each_tmp(|tmp, _, _, _| {
                        if let Some(&new_tmp) = assigned.get(&mention) {
                            *tmp = new_tmp;
                        }
                        mention += 1;
                    });

                    if !success {
                        assert!(!is_replaying_same_inst);
                        inst = inst_copy;
                        let mut arg_indices: Vec<(usize, Role)> = Vec::new();
                        inst.for_each_arg_index(&mut |index, role, _, _| arg_indices.push((index, role)));
                        for &(index, _) in &arg_indices {
                            let arg = inst.args[index];
                            if arg.is_tmp() && !arg.tmp().is_reg() && admits_stack(&inst, index) {
                                let tmp = arg.tmp();
                                let entry = *self.map.get(tmp);
                                if entry.reg.is_set() {
                                    self.spill(code, jit, tmp, entry.reg);
                                }
                                let offset = i32::try_from(code.stack_slot(entry.spill_slot.unwrap()).offset_from_fp()).unwrap();
                                inst.args[index] = Arg::addr(Tmp::from(GPRInfo::CALL_FRAME_REGISTER), offset);
                            }
                        }

                        let mut pinned_register_uses = 0;
                        for &(index, role) in &arg_indices {
                            let arg = inst.args[index];
                            if arg.is_addr() && is_any_use(role) && !arg.is_valid_form(inst.kind.opcode, None) {
                                let reg = extended_offset_addr_register();
                                jit.move_imm_ptr(TrustedImmPtr(arg.offset() as isize as usize), reg);
                                jit.add64_r_r(arg.base().reg().gpr(), reg);
                                inst.args[index] = Arg::addr(Tmp::from(reg), 0);
                                pinned_register_uses += 1;
                                assert!(pinned_register_uses < 2);
                                break;
                            }
                        }

                        code.block_mut(block).insts[inst_index] = inst;
                        is_replaying_same_inst = true;
                        continue;
                    }

                    is_replaying_same_inst = false;
                }

                if code.needs_used_registers() && inst.kind.opcode == Opcode::Patch {
                    let mut register_set_builder = RegisterSet::new();
                    for i in 0..self.current_allocation.len() {
                        if self.current_allocation[i].is_set() {
                            let reg = Reg::from_index(i as u32);
                            let width = if code.uses_simd() { conservative_width(reg.bank()) } else { conservative_width_without_vectors(reg.bank()) };
                            register_set_builder.add(reg, width);
                        }
                    }
                    inst.report_used_registers(&register_set_builder);
                }

                let handle_clobber = |this: &mut Self| {
                    this.clobbered_to_clear.include_whole_register_width().for_each(|reg| {
                        let tmp = this.current_allocation[reg.index() as usize];
                        if tmp.is_set() {
                            this.release(tmp, reg);
                        }
                    });
                };

                if !inst.is_terminal() {
                    if needs_to_generate {
                        let jump = inst.generate(jit, &mut context);
                        debug_assert!(!jump.is_set());
                    }
                    handle_clobber(self);
                } else {
                    debug_assert!(needs_to_generate);

                    handle_clobber(self);

                    let num_successors = code.block(block).num_successors();
                    if num_successors != 0 {
                        let mut every_successor_gets_our_register_state = true;
                        for i in 0..num_successors {
                            let successor = code.block(block).successor_block(i);
                            let successor_index = code.block(successor).index() as usize;
                            if code.block(successor).num_predecessors() == 1
                                && !context.block_labels[successor_index].as_ref().unwrap().get().is_set()
                                && !code.block(successor).at(0).clobbers_at_block_entry()
                            {
                                current_allocation_map[successor_index] = self.current_allocation.clone();
                            } else {
                                every_successor_gets_our_register_state = false;
                            }
                        }
                        if !every_successor_gets_our_register_state {
                            for tmp in self.liveness.as_ref().unwrap().live_at_tail_tmps(code, block) {
                                if tmp.is_reg() && self.is_disallowed_register(tmp.reg()) {
                                    continue;
                                }
                                let reg = self.map.get(tmp).reg;
                                if reg.is_set() {
                                    self.flush(code, jit, tmp, reg);
                                }
                            }
                        }
                    }

                    if inst.kind.opcode == Opcode::Jump && Some(code.block(block).successor_block(0)) == code.find_next_block(block) {
                        needs_to_generate = false;
                    }

                    if is_return(inst.kind.opcode) {
                        needs_to_generate = false;
                        code.emit_epilogue(jit);
                    }

                    if needs_to_generate {
                        let jump = inst.generate(jit, &mut context);
                        if jump.is_set() {
                            match num_successors {
                                1 => {
                                    let t = code.block(code.block(block).successor_block(0)).index() as usize;
                                    link(jit, &context, &mut block_jumps, jump, t);
                                }
                                2 => {
                                    let t = code.block(code.block(block).successor_block(0)).index() as usize;
                                    link(jit, &context, &mut block_jumps, jump, t);
                                    let s1 = code.block(block).successor_block(1);
                                    if Some(s1) != code.find_next_block(block) {
                                        let j = jit.jump();
                                        let t = code.block(s1).index() as usize;
                                        link(jit, &context, &mut block_jumps, j, t);
                                    }
                                }
                                _ => unreachable!(),
                            }
                        }
                    }
                }

                code.block_mut(block).insts[inst_index] = inst;
                self.global_inst_index += 1;
                inst_index += 1;
            }

            for i in 0..self.current_allocation.len() {
                let tmp = self.current_allocation[i];
                if tmp.is_set() {
                    self.map.get_mut(tmp).reg = Reg::default();
                }
            }

            self.global_inst_index += 1;
        }

        for &block in &blocks {
            let Some(data) = self.blocks_after_terminal_patch_for_spilling.get_mut(&block) else {
                continue;
            };
            let jump = data.jump.take().unwrap();
            let continue_label = data.continue_label;
            let terminal_block = data.terminal_block;
            let defs = data.defs.clone();
            let here = jit.label();
            jit.link_jump_to(jump, here);
            let args = code.block(terminal_block).last().args.clone();
            let live_at_head = self.liveness.as_ref().unwrap().live_at_head_tmps(code, block);
            for def in defs {
                let arg = args[def.arg_index];
                if !arg.is_tmp() {
                    continue;
                }
                if !live_at_head.contains(&def.tmp) {
                    continue;
                }
                let current_tmp = arg.tmp();
                assert!(current_tmp.is_reg());
                self.flush(code, jit, def.tmp, current_tmp.reg());
            }
            let j = jit.jump();
            jit.link_jump_to(j, continue_label);
        }

        context.current_block = None;
        context.index_in_block = usize::MAX;

        let entrypoint_labels: Vec<Label> = (0..code.num_entrypoints())
            .map(|i| context.block_labels[code.block(code.entrypoint(i).block).index() as usize].as_ref().unwrap().get())
            .collect();
        code.set_entrypoint_labels(entrypoint_labels);

        let mut i = 0;
        while i < context.late_paths.len() {
            if let Some(f) = context.late_paths[i].1.take() {
                f(jit, &mut context);
            }
            i += 1;
        }
    }
}
