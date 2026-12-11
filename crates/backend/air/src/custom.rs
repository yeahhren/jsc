// Ported from JavaScriptCore b3/air/AirCustom.h and AirCustom.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{cooled, is_late_def, is_late_use, Arg, ArgKind, Role};
use crate::ccall_special::CCallSpecial;
use crate::ccalling_convention::{c_call_argument_register_count, c_call_argument_register_width, c_call_result_count_of};
use crate::procedure::{bank_for_type, Type};
use crate::generation_context::GenerationContext;
use crate::inst::Inst;
use crate::masm::{Jump, MacroAssembler, RelationalCondition};
use crate::opcode::Opcode;
use crate::reg::{RegisterSet, IGNORE_VECTORS};
use crate::width::{conservative_width_without_vectors, pointer_width, Bank, Width, FP, GP};

pub struct PatchCustom;

impl PatchCustom {
    pub fn for_each_arg(inst: &Inst, f: &mut dyn FnMut(usize, Role, Bank, Width)) {
        f(0, Role::Use, GP, pointer_width());
        inst.args[0].special_ref().for_each_arg(inst, f);
    }

    pub fn is_valid_form_static(_kinds: &[ArgKind]) -> bool {
        false
    }

    pub fn is_valid_form(inst: &Inst) -> bool {
        if inst.args.is_empty() || !inst.args[0].is_special() {
            return false;
        }
        if !inst.args[0].special_ref().is_valid(inst) {
            return false;
        }
        let mut clobbered_early = inst.extra_early_clobbered_regs();
        clobbered_early.filter(&RegisterSet::all_scalar_registers());
        let mut clobbered_late = inst.extra_clobbered_regs();
        clobbered_late.filter(&RegisterSet::all_scalar_registers());
        let mut ok = true;
        inst.for_each_tmp_ref(|tmp, role, _, _| {
            if !tmp.is_reg() {
                return;
            }
            if is_late_def(role) || is_late_use(role) {
                ok &= !clobbered_late.contains(tmp.reg(), IGNORE_VECTORS);
            } else {
                ok &= !clobbered_early.contains(tmp.reg(), IGNORE_VECTORS);
            }
        });
        ok
    }

    pub fn admits_stack(inst: &Inst, arg_index: usize) -> bool {
        if arg_index == 0 {
            return false;
        }
        inst.args[0].special_ref().admits_stack(inst, arg_index)
    }

    pub fn admits_extended_offset_addr(inst: &Inst, arg_index: usize) -> bool {
        if arg_index == 0 {
            return false;
        }
        inst.args[0].special_ref().admits_extended_offset_addr(inst, arg_index)
    }

    pub fn should_try_aliasing_def(inst: &Inst) -> Option<usize> {
        inst.args[0].special_ref().should_try_aliasing_def(inst)
    }

    pub fn is_terminal(inst: &Inst) -> bool {
        inst.args[0].special_ref().is_terminal(inst)
    }

    pub fn needs_frame(inst: &Inst) -> bool {
        inst.args[0].special_ref().needs_frame(inst)
    }

    pub fn has_non_arg_effects(inst: &Inst) -> bool {
        inst.args[0].special_ref().has_non_arg_effects(inst)
    }

    pub fn has_non_arg_non_control_effects(inst: &Inst) -> bool {
        inst.args[0].special_ref().has_non_arg_non_control_effects(inst)
    }

    pub fn generate(inst: &Inst, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) -> Jump {
        inst.args[0].special_ref().generate(inst, jit, context)
    }
}

fn arg_can_represent(arg: &Arg, ty: Type) -> bool {
    arg.is_bank(bank_for_type(ty))
}

pub struct CCallCustom;

impl CCallCustom {
    fn special(inst: &Inst) -> &CCallSpecial {
        inst.args[0].special_ref().as_any().downcast_ref::<CCallSpecial>().expect("CCall needs CCallSpecial")
    }

    pub fn for_each_arg(inst: &Inst, f: &mut dyn FnMut(usize, Role, Bank, Width)) {
        let value = inst.origin;
        let proc = Self::special(inst).proc();
        let mut index = 1;
        let mut next = |role: Role, bank: Bank, width: Width| {
            f(index, role, bank, width);
            index += 1;
        };
        next(Role::Use, GP, pointer_width());
        let value_type = proc.value_type(value);
        let result_count = c_call_result_count_of(proc, value);
        for n in 0..result_count {
            let ty = if value_type.is_tuple() { proc.type_at_offset(value_type, n) } else { value_type };
            next(Role::Def, bank_for_type(ty), c_call_argument_register_width(ty));
        }
        for i in 1..proc.num_children(value) {
            let child_type = proc.child_type(value, i);
            for _ in 0..c_call_argument_register_count(child_type) {
                next(Role::Use, bank_for_type(child_type), c_call_argument_register_width(child_type));
            }
        }
        debug_assert_eq!(index, inst.args.len());
    }

    pub fn is_valid_form_static(_kinds: &[ArgKind]) -> bool {
        false
    }

    pub fn is_valid_form(inst: &Inst) -> bool {
        if inst.args.is_empty() || !inst.args[0].is_special() {
            return false;
        }
        let Some(special) = inst.args[0].special_ref().as_any().downcast_ref::<CCallSpecial>() else {
            return false;
        };
        let proc = special.proc();
        let value = inst.origin;
        if !proc.is_ccall_value(value) {
            return false;
        }

        let value_type = proc.value_type(value);
        let result_count = c_call_result_count_of(proc, value);
        let mut expected_arg_count = result_count + 1;
        for i in 0..proc.num_children(value) {
            let child_type = proc.child_type(value, i);
            debug_assert!(!child_type.is_tuple());
            expected_arg_count += c_call_argument_register_count(child_type);
        }

        if inst.args.len() != expected_arg_count {
            return false;
        }

        for i in (1..inst.args.len()).rev() {
            let arg = &inst.args[i];
            if !arg.is_tmp() && !arg.is_stack_memory() && !arg.is_some_imm() {
                return false;
            }
        }

        if !inst.args[1].is_gp() {
            return false;
        }

        let mut offset = 2;

        for i in 0..result_count {
            if inst.args[offset].is_some_imm() {
                return false;
            }
            let ty = if value_type.is_tuple() { proc.type_at_offset(value_type, i) } else { value_type };
            if !arg_can_represent(&inst.args[offset], ty) {
                return false;
            }
            offset += 1;
        }

        for i in 1..proc.num_children(value) {
            let child_type = proc.child_type(value, i);
            for _ in 0..c_call_argument_register_count(child_type) {
                if !arg_can_represent(&inst.args[offset], child_type) {
                    return false;
                }
                offset += 1;
            }
        }

        true
    }

    pub fn admits_stack(_inst: &Inst, _i: usize) -> bool {
        true
    }

    pub fn admits_extended_offset_addr(_inst: &Inst, _i: usize) -> bool {
        false
    }

    pub fn is_terminal(_inst: &Inst) -> bool {
        false
    }

    pub fn needs_frame(_inst: &Inst) -> bool {
        true
    }

    pub fn has_non_arg_non_control_effects(_inst: &Inst) -> bool {
        true
    }

    pub fn has_non_arg_effects(inst: &Inst) -> bool {
        Self::is_terminal(inst) || Self::has_non_arg_non_control_effects(inst)
    }

    pub fn generate(inst: &Inst, _jit: &mut dyn MacroAssembler, _context: &mut GenerationContext) -> Jump {
        panic!("FATAL: Unlowered C call: {inst:?}")
    }
}

pub struct ColdCCallCustom;

impl ColdCCallCustom {
    pub fn for_each_arg(inst: &Inst, f: &mut dyn FnMut(usize, Role, Bank, Width)) {
        CCallCustom::for_each_arg(inst, &mut |i, role, bank, width| f(i, cooled(role), bank, width));
    }

    pub fn is_valid_form_static(kinds: &[ArgKind]) -> bool {
        CCallCustom::is_valid_form_static(kinds)
    }

    pub fn is_valid_form(inst: &Inst) -> bool {
        CCallCustom::is_valid_form(inst)
    }

    pub fn admits_stack(inst: &Inst, i: usize) -> bool {
        CCallCustom::admits_stack(inst, i)
    }

    pub fn admits_extended_offset_addr(inst: &Inst, i: usize) -> bool {
        CCallCustom::admits_extended_offset_addr(inst, i)
    }

    pub fn is_terminal(inst: &Inst) -> bool {
        CCallCustom::is_terminal(inst)
    }

    pub fn needs_frame(inst: &Inst) -> bool {
        CCallCustom::needs_frame(inst)
    }

    pub fn has_non_arg_non_control_effects(inst: &Inst) -> bool {
        CCallCustom::has_non_arg_non_control_effects(inst)
    }

    pub fn has_non_arg_effects(inst: &Inst) -> bool {
        CCallCustom::has_non_arg_effects(inst)
    }

    pub fn generate(inst: &Inst, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) -> Jump {
        CCallCustom::generate(inst, jit, context)
    }
}

pub struct ShuffleCustom;

impl ShuffleCustom {
    pub fn for_each_arg(inst: &Inst, f: &mut dyn FnMut(usize, Role, Bank, Width)) {
        let limit = inst.args.len() / 3 * 3;
        let mut i = 0;
        while i < limit {
            let src = &inst.args[i];
            let dst = &inst.args[i + 1];
            let width = inst.args[i + 2].width();
            let bank = if src.is_gp() && dst.is_gp() { GP } else { FP };
            f(i, Role::Use, bank, width);
            f(i + 1, Role::Def, bank, width);
            f(i + 2, Role::Use, GP, Width::W8);
            i += 3;
        }
    }

    pub fn is_valid_form_static(_kinds: &[ArgKind]) -> bool {
        false
    }

    pub fn is_valid_form(inst: &Inst) -> bool {
        if inst.args.len() % 3 != 0 {
            return false;
        }
        let mut dsts: Vec<Arg> = Vec::with_capacity(inst.args.len() / 3);
        for i in 0..inst.args.len() {
            let arg = inst.args[i];
            let mode = i % 3;
            if mode == 2 {
                if !arg.is_width_arg() {
                    return false;
                }
                continue;
            }
            if mode == 0 {
                if arg.is_some_imm() {
                    continue;
                }
                if !arg.is_compatible_bank(&inst.args[i + 1]) {
                    return false;
                }
            } else {
                dsts.push(arg);
            }
            if arg.is_tmp() || arg.is_memory() {
                continue;
            }
            return false;
        }
        let key = |a: &Arg| a.sort_key();
        dsts.sort_unstable_by_key(key);
        if dsts.windows(2).any(|w| w[0] == w[1]) {
            return false;
        }
        for arg in &inst.args {
            if !arg.is_memory() {
                continue;
            }
            let mut ok = true;
            arg.for_each_tmp_fast_ref(|tmp| {
                let t = Arg::from(tmp);
                if dsts.binary_search_by_key(&key(&t), key).is_ok() {
                    ok = false;
                }
            });
            if !ok {
                return false;
            }
        }
        true
    }

    pub fn admits_stack(_inst: &Inst, index: usize) -> bool {
        matches!(index % 3, 0 | 1)
    }

    pub fn admits_extended_offset_addr(_inst: &Inst, _i: usize) -> bool {
        false
    }

    pub fn is_terminal(_inst: &Inst) -> bool {
        false
    }

    pub fn needs_frame(_inst: &Inst) -> bool {
        true
    }

    pub fn has_non_arg_non_control_effects(_inst: &Inst) -> bool {
        false
    }

    pub fn has_non_arg_effects(inst: &Inst) -> bool {
        Self::is_terminal(inst) || Self::has_non_arg_non_control_effects(inst)
    }

    pub fn generate(inst: &Inst, _jit: &mut dyn MacroAssembler, _context: &mut GenerationContext) -> Jump {
        panic!("FATAL: Unlowered shuffle: {inst:?}")
    }
}

pub struct EntrySwitchCustom;

impl EntrySwitchCustom {
    pub fn for_each_arg(_inst: &Inst, _f: &mut dyn FnMut(usize, Role, Bank, Width)) {}

    pub fn is_valid_form_static(kinds: &[ArgKind]) -> bool {
        kinds.is_empty()
    }

    pub fn is_valid_form(inst: &Inst) -> bool {
        inst.args.is_empty()
    }

    pub fn admits_stack(_inst: &Inst, _i: usize) -> bool {
        false
    }

    pub fn admits_extended_offset_addr(_inst: &Inst, _i: usize) -> bool {
        false
    }

    pub fn is_terminal(_inst: &Inst) -> bool {
        true
    }

    pub fn needs_frame(_inst: &Inst) -> bool {
        false
    }

    pub fn has_non_arg_non_control_effects(_inst: &Inst) -> bool {
        false
    }

    pub fn has_non_arg_effects(inst: &Inst) -> bool {
        Self::is_terminal(inst) || Self::has_non_arg_non_control_effects(inst)
    }

    pub fn generate(_inst: &Inst, _jit: &mut dyn MacroAssembler, _context: &mut GenerationContext) -> Jump {
        unreachable!("EntrySwitch must be lowered before generation")
    }
}

pub struct WasmBoundsCheckCustom;

impl WasmBoundsCheckCustom {
    pub fn for_each_arg(inst: &Inst, f: &mut dyn FnMut(usize, Role, Bank, Width)) {
        f(0, Role::Use, GP, pointer_width());
        f(1, Role::Use, GP, pointer_width());
        if inst.args.len() > 2 {
            f(2, Role::Use, GP, pointer_width());
        }
    }

    pub fn is_valid_form_static(_kinds: &[ArgKind]) -> bool {
        false
    }

    pub fn is_valid_form(inst: &Inst) -> bool {
        if inst.args.len() < 2 || inst.args.len() > 3 {
            return false;
        }
        if !inst.args[0].is_tmp() && !inst.args[0].is_some_imm() {
            return false;
        }
        if !(inst.args[1].is_reg() || inst.args[1].is_tmp() || inst.args[1].is_some_imm()) {
            return false;
        }
        if inst.args.len() == 3 {
            return inst.args[2].is_tmp() || inst.args[2].is_reg();
        }
        true
    }

    pub fn admits_stack(_inst: &Inst, _i: usize) -> bool {
        false
    }

    pub fn admits_extended_offset_addr(_inst: &Inst, _i: usize) -> bool {
        false
    }

    pub fn is_terminal(_inst: &Inst) -> bool {
        false
    }

    pub fn needs_frame(_inst: &Inst) -> bool {
        true
    }

    pub fn has_non_arg_non_control_effects(_inst: &Inst) -> bool {
        true
    }

    pub fn has_non_arg_effects(inst: &Inst) -> bool {
        Self::is_terminal(inst) || Self::has_non_arg_non_control_effects(inst)
    }

    pub fn generate(inst: &Inst, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) -> Jump {
        let origin = inst.origin;
        let mut overflow_oob = Jump::default();
        if inst.args.len() > 2 {
            overflow_oob = Inst::new(
                Opcode::Branch64,
                origin,
                &[Arg::rel_cond(RelationalCondition::Below), inst.args[0], inst.args[2]],
            )
            .generate(jit, context);
        }
        let out_of_bounds = Inst::new(
            Opcode::Branch64,
            origin,
            &[Arg::rel_cond(RelationalCondition::AboveOrEqual), inst.args[0], inst.args[1]],
        )
        .generate(jit, context);
        context.add_late_path(origin, move |jit, context| {
            if overflow_oob.is_set() {
                overflow_oob.link(jit);
            }
            out_of_bounds.link(jit);
            let generator = context.code().wasm_bounds_check_generator().expect("no wasm bounds check generator");
            generator(jit, origin);
        });
        Jump::default()
    }
}

pub struct EnterFrameCustom;

impl EnterFrameCustom {
    pub fn number_of_scratch_registers(inst: &Inst) -> usize {
        inst.args[0].value() as usize
    }

    pub fn for_each_arg(inst: &Inst, f: &mut dyn FnMut(usize, Role, Bank, Width)) {
        f(0, Role::Use, GP, Width::W32);
        let end_of_scratch = 1 + Self::number_of_scratch_registers(inst);
        for i in 1..inst.args.len() {
            let arg = &inst.args[i];
            if arg.is_imm() {
                f(i, Role::Use, GP, Width::W32);
                continue;
            }
            let bank = arg.tmp().bank();
            f(i, if i < end_of_scratch { Role::Scratch } else { Role::Use }, bank, conservative_width_without_vectors(bank));
        }
    }

    pub fn is_valid_form_static(_kinds: &[ArgKind]) -> bool {
        false
    }

    pub fn is_valid_form(inst: &Inst) -> bool {
        !inst.args.is_empty()
            && inst.args[0].is_imm()
            && inst.args[1..].iter().all(|a| a.is_imm() || a.is_reg())
    }

    pub fn admits_stack(_inst: &Inst, _i: usize) -> bool {
        false
    }

    pub fn admits_extended_offset_addr(_inst: &Inst, _i: usize) -> bool {
        false
    }

    pub fn is_terminal(_inst: &Inst) -> bool {
        false
    }

    pub fn needs_frame(_inst: &Inst) -> bool {
        false
    }

    pub fn has_non_arg_non_control_effects(_inst: &Inst) -> bool {
        true
    }

    pub fn has_non_arg_effects(inst: &Inst) -> bool {
        Self::is_terminal(inst) || Self::has_non_arg_non_control_effects(inst)
    }

    pub fn generate(inst: &Inst, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) -> Jump {
        crate::frame_emission::emit_frame_setup(jit, context, inst);
        context.set_frame_is_set_up(jit, true);
        Jump::default()
    }
}

pub struct LeaveFrameCustom;

impl LeaveFrameCustom {
    pub fn for_each_arg(inst: &Inst, f: &mut dyn FnMut(usize, Role, Bank, Width)) {
        for (i, arg) in inst.args.iter().enumerate() {
            if arg.is_imm() {
                f(i, Role::Use, GP, Width::W32);
                continue;
            }
            let bank = arg.tmp().bank();
            f(i, Role::Def, bank, conservative_width_without_vectors(bank));
        }
    }

    pub fn is_valid_form_static(_kinds: &[ArgKind]) -> bool {
        false
    }

    pub fn is_valid_form(inst: &Inst) -> bool {
        inst.args.iter().all(|a| a.is_imm() || a.is_reg())
    }

    pub fn admits_stack(_inst: &Inst, _i: usize) -> bool {
        false
    }

    pub fn admits_extended_offset_addr(_inst: &Inst, _i: usize) -> bool {
        false
    }

    pub fn is_terminal(_inst: &Inst) -> bool {
        false
    }

    pub fn needs_frame(_inst: &Inst) -> bool {
        false
    }

    pub fn has_non_arg_non_control_effects(_inst: &Inst) -> bool {
        true
    }

    pub fn has_non_arg_effects(inst: &Inst) -> bool {
        Self::is_terminal(inst) || Self::has_non_arg_non_control_effects(inst)
    }

    pub fn generate(inst: &Inst, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) -> Jump {
        context.set_frame_is_set_up(jit, false);
        let code = context.code();
        let dead_register = context.current_block.and_then(|block| crate::frame_emission::register_dead_behind_frame_teardown(code, block, context.index_in_block));
        let skip = code.callee_save_register_at_offset_list().register_count();
        crate::frame_emission::emit_frame_teardown(jit, code, dead_register, &inst.args[skip..]);
        Jump::default()
    }
}
