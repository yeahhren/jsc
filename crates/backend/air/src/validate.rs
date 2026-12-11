// Ported from JavaScriptCore b3/air/AirValidate.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_any_use, ArgKind, Role};
use crate::frame_states::find_frame_state_violation;
use crate::masm::SimdLane;
use crate::reuse_condition_flags::{is_flag_preserving_move, sets_flags_to_result};
use crate::basic_block::BlockId;
use crate::code::Code;
use crate::inst::Inst;
use crate::liveness::Liveness;
use crate::opcode::{defines_flags, preserves_flags, uses_flags, Opcode};
use crate::tmp::Tmp;
use crate::width::{Bank, Width};
use std::collections::HashSet;

pub struct ValidationFailure {
    pub message: String,
}

impl std::fmt::Debug for ValidationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AIR VALIDATION FAILURE\n    {}", self.message)
    }
}

struct Validater<'a> {
    code: &'a Code,
}

macro_rules! validate {
    ($self:ident, $cond:expr, $($msg:tt)*) => {
        if !$cond {
            return Err(ValidationFailure {
                message: format!("{} ({})\n    {}\n    After {}", stringify!($cond), line!(), format!($($msg)*), $self.code.last_phase_name()),
            });
        }
    };
}

impl Validater<'_> {
    fn run(&self) -> Result<(), ValidationFailure> {
        let code = self.code;
        let valid_blocks: HashSet<BlockId> = code.blocks().into_iter().collect();
        let valid_specials: HashSet<usize> =
            code.specials().map(|s| s as *const dyn crate::special::Special as *const () as usize).collect();
        for b in code.blocks() {
            let block = code.block(b);
            if code.is_entrypoint(b) {
                validate!(self, block.num_predecessors() == 0, "At entrypoint #{}", block.index());
            }
            for inst_index in 0..block.size() {
                let inst = block.at(inst_index);
                for arg in &inst.args {
                    match arg.kind() {
                        ArgKind::Stack => {
                            validate!(self, (arg.stack_slot().0 as usize) < code.stack_slots().len(), "At {inst:?} in #{}", block.index())
                        }
                        ArgKind::Special => {
                            let p = arg.special_ref() as *const dyn crate::special::Special as *const () as usize;
                            validate!(self, valid_specials.contains(&p), "At {inst:?} in #{}", block.index());
                        }
                        _ => {}
                    }
                }
                validate!(self, inst.is_valid_form(code.target_features()), "At {inst:?} in #{}", block.index());
                if inst.kind.opcode == Opcode::Patch {
                    validate!(self, has_current_forms(code, inst), "At {inst:?} in #{}", block.index());
                }
                if inst_index == block.size() - 1 {
                    validate!(self, inst.is_terminal(), "At {inst:?} in #{}", block.index());
                } else {
                    validate!(self, !inst.is_terminal(), "At {inst:?} in #{}", block.index());
                }
                let mut bad_width = false;
                inst.for_each_arg_ref(|_, role, _, width| {
                    if code.proc().policy().upstream.allows_simd || code.uses_simd() || !is_any_use(role) || width <= Width::W64 || inst.kind.opcode == Opcode::LoadPair64 {
                        return;
                    }
                    bad_width = true;
                });
                validate!(self, !bad_width, "At {inst:?} in #{}", block.index());
                match inst.kind.opcode {
                    Opcode::EntrySwitch => {
                        validate!(self, block.num_successors() == code.proc().num_entrypoints(), "At {inst:?} in #{}", block.index())
                    }
                    Opcode::VectorExtendLow | Opcode::VectorExtendHigh => {
                        let size = element_byte_size(inst.args[0].simd_info().lane);
                        validate!(self, size <= 8, "At {inst:?} in #{}", block.index());
                        validate!(self, size >= 2, "At {inst:?} in #{}", block.index());
                    }
                    Opcode::Shuffle => validate!(self, !inst.kind.effects, "At {inst:?} in #{}", block.index()),
                    Opcode::ExtractRegister64 => {
                        validate!(self, inst.args[2].is_imm(), "At {inst:?}");
                        validate!(self, inst.args[2].as_trusted_imm32().0 < 64, "At {inst:?}");
                    }
                    Opcode::ExtractRegister32 => {
                        validate!(self, inst.args[2].is_imm(), "At {inst:?}");
                        validate!(self, inst.args[2].as_trusted_imm32().0 < 32, "At {inst:?}");
                    }
                    Opcode::EnterFrame | Opcode::LeaveFrame => validate!(self, code.policy().frame.emits_frame, "At {inst:?}"),
                    _ => {}
                }
            }
            for s in block.successor_blocks() {
                validate!(self, valid_blocks.contains(&s), "In #{}", block.index());
            }
        }
        for b in code.blocks() {
            let block = code.block(b);
            let preds: HashSet<BlockId> = block.predecessors.iter().copied().collect();
            validate!(self, block.num_predecessors() == preds.len(), "At #{}", block.index());
        }
        if let Some(inst) = find_use_of_undefined_flags(code) {
            validate!(self, false, "Flags are not defined at {inst:?}");
        }
        if let Some(tmp) = find_undefined_tmp(code) {
            validate!(self, false, "A path from an entrypoint uses {tmp:?} before any definition");
        }
        if let Some(inst) = find_misplaced_block_entry_clobber(code) {
            validate!(self, false, "A clobber at block entry has to be the first instruction of a block that is not an entrypoint: {inst:?}");
        }
        if code.policy().frame.emits_frame && code.frame_layout().is_planned {
            if let Some(violation) = find_frame_state_violation(code) {
                validate!(self, false, "Frame state violation of kind {:?} at #{} index {}", violation.kind, code.block(violation.block).index(), violation.inst_index);
            }
        }
        Ok(())
    }
}

pub fn validate_result(code: &Code) -> Result<(), ValidationFailure> {
    Validater { code }.run()
}

pub fn validate(code: &Code) {
    if let Err(e) = validate_result(code) {
        panic!("{e:?}\nAt time of failure:\n{code:?}");
    }
}

fn element_byte_size(lane: SimdLane) -> u32 {
    match lane {
        SimdLane::I8x16 => 1,
        SimdLane::I16x8 => 2,
        SimdLane::I32x4 | SimdLane::F32x4 => 4,
        SimdLane::I64x2 | SimdLane::F64x2 => 8,
        SimdLane::V128 => 16,
    }
}

fn encode_form(role: Role, bank: Bank, width: Width) -> u8 {
    let width_code = match width {
        Width::W8 => 1,
        Width::W16 => 2,
        Width::W32 => 3,
        Width::W64 => 4,
        Width::W128 => 5,
    };
    role as u8 | (bank as u8) << 4 | width_code << 5
}

pub fn has_current_forms(code: &Code, inst: &Inst) -> bool {
    let Some(kept) = code.forms_of_patch(inst.origin) else {
        return true;
    };
    if !kept.are_fixed || kept.forms_after_special.is_empty() {
        return true;
    }
    let mut is_current = true;
    inst.for_each_arg_index(&mut |index, role, bank, width| {
        if index == 0 {
            return;
        }
        match kept.forms_after_special.get(index - 1) {
            Some(&form) => is_current &= form == encode_form(role, bank, width),
            None => is_current = false,
        }
    });
    is_current
}

fn flags_after(code: &Code, are_defined: bool, inst: &Inst) -> bool {
    let opcode = inst.kind.opcode;
    defines_flags(opcode) || sets_flags_to_result(code, inst) || (are_defined && (preserves_flags(opcode) || is_flag_preserving_move(inst)))
}

pub fn find_use_of_undefined_flags(code: &Code) -> Option<&Inst> {
    let blocks = code.blocks();
    if !blocks.iter().any(|&b| code.block(b).insts.iter().any(|i| uses_flags(i.kind.opcode))) {
        return None;
    }
    let mut defined_at_head: HashSet<BlockId> = HashSet::new();
    let mut worklist: Vec<BlockId> = Vec::new();
    for &b in &blocks {
        worklist.push(b);
        for s in code.block(b).successor_blocks() {
            defined_at_head.insert(s);
        }
    }
    for &b in &blocks {
        if code.is_entrypoint(b) {
            defined_at_head.remove(&b);
        }
    }
    while let Some(b) = worklist.pop() {
        let mut d = defined_at_head.contains(&b);
        for inst in &code.block(b).insts {
            d = flags_after(code, d, inst);
        }
        if d {
            continue;
        }
        for s in code.block(b).successor_blocks() {
            if defined_at_head.remove(&s) {
                worklist.push(s);
            }
        }
    }
    for &b in &blocks {
        let mut d = defined_at_head.contains(&b);
        for inst in &code.block(b).insts {
            if uses_flags(inst.kind.opcode) && !d {
                return Some(inst);
            }
            d = flags_after(code, d, inst);
        }
    }
    None
}

pub fn find_misplaced_block_entry_clobber(code: &Code) -> Option<&Inst> {
    for b in code.blocks() {
        let is_entrypoint = Some(b) == code.at(0) || code.is_entrypoint(b);
        for (i, inst) in code.block(b).insts.iter().enumerate() {
            if !inst.clobbers_at_block_entry() {
                continue;
            }
            if i != 0 || is_entrypoint {
                return Some(inst);
            }
        }
    }
    None
}

pub fn find_undefined_tmp(code: &Code) -> Option<Tmp> {
    let any = code.blocks().iter().any(|&b| {
        code.block(b).insts.iter().any(|inst| {
            let mut non_reg = false;
            inst.for_each_tmp_fast_ref(|t| non_reg |= !t.is_reg());
            non_reg
        })
    });
    if !any {
        return None;
    }
    let liveness = Liveness::unified_tmp(code);
    for b in code.blocks() {
        if !code.is_entrypoint(b) {
            continue;
        }
        for tmp in liveness.live_at_head_tmps(code, b) {
            if !tmp.is_reg() {
                return Some(tmp);
            }
        }
    }
    None
}
