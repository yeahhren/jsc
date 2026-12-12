// Ported from JavaScriptCore b3/air/AirInst.h, AirInstInlines.h and AirInst.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_early_def, is_early_use, is_late_def, is_late_use, Arg, ArgKind, Role};
use crate::custom::*;
use crate::generation_context::GenerationContext;
use crate::masm::*;
use crate::opcode::{is_custom, Kind, Opcode, FORM_TABLE_WIDTH, G_FORM_TABLE};
use crate::reg::{x86, Reg, RegisterSet, PreservedWidth};
use crate::stack_slot::StackSlotId;
use crate::tmp::Tmp;
use crate::width::{pointer_width, Bank, Width};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Origin(pub usize);

impl Origin {
    pub fn is_set(&self) -> bool {
        self.0 != 0
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Inst {
    pub kind: Kind,
    pub origin: Origin,
    pub args: Vec<Arg>,
}

pub fn decode_form_role(v: u8) -> Role {
    Role::from_u8(v & 0b1111)
}

pub fn decode_form_bank(v: u8) -> Bank {
    Bank::from_u8((v >> 4) & 1)
}

pub fn decode_form_width(v: u8) -> Width {
    match (v >> 5) & 0b111 {
        1 => Width::W8,
        2 => Width::W16,
        3 => Width::W32,
        4 => Width::W64,
        5 => Width::W128,
        _ => panic!("invalid form"),
    }
}

impl Inst {
    pub fn new(kind: impl Into<Kind>, origin: Origin, args: &[Arg]) -> Inst {
        Inst { kind: kind.into(), origin, args: args.to_vec() }
    }

    pub fn with_vec(kind: impl Into<Kind>, origin: Origin, args: Vec<Arg>) -> Inst {
        Inst { kind: kind.into(), origin, args }
    }

    pub fn is_set(&self) -> bool {
        self.origin.is_set() || self.kind.is_set() || !self.args.is_empty()
    }

    pub fn is_move_between_registers(&self) -> bool {
        matches!(self.kind.opcode, Opcode::Move | Opcode::Move32)
            && self.args.len() == 2
            && self.args[0].is_reg()
            && self.args[1].is_reg()
    }

    pub fn for_each_arg_index(&self, f: &mut dyn FnMut(usize, Role, Bank, Width)) {
        if is_custom(self.kind.opcode) {
            self.for_each_arg_custom(f);
            return;
        }
        let n = self.args.len();
        if n == 0 {
            return;
        }
        let base = self.kind.opcode as usize * FORM_TABLE_WIDTH + (n - 1) * n / 2;
        for i in 0..n {
            let form = G_FORM_TABLE[base + i];
            f(i, decode_form_role(form), decode_form_bank(form), decode_form_width(form));
        }
    }

    pub fn for_each_arg(&mut self, mut f: impl FnMut(&mut Arg, Role, Bank, Width)) {
        if !is_custom(self.kind.opcode) {
            let n = self.args.len();
            if n == 0 {
                return;
            }
            let base = self.kind.opcode as usize * FORM_TABLE_WIDTH + (n - 1) * n / 2;
            for i in 0..n {
                let form = G_FORM_TABLE[base + i];
                f(&mut self.args[i], decode_form_role(form), decode_form_bank(form), decode_form_width(form));
            }
            return;
        }
        let mut forms: Vec<(usize, Role, Bank, Width)> = Vec::with_capacity(self.args.len());
        self.for_each_arg_custom(&mut |i, r, b, w| forms.push((i, r, b, w)));
        for (i, r, b, w) in forms {
            f(&mut self.args[i], r, b, w);
        }
    }

    pub fn for_each_arg_ref(&self, mut f: impl FnMut(&Arg, Role, Bank, Width)) {
        self.for_each_arg_index(&mut |i, r, b, w| f(&self.args[i], r, b, w));
    }

    pub fn for_each_tmp_fast(&mut self, mut f: impl FnMut(&mut Tmp)) {
        for arg in &mut self.args {
            arg.for_each_tmp_fast(&mut f);
        }
    }

    pub fn for_each_tmp_fast_ref(&self, mut f: impl FnMut(Tmp)) {
        for arg in &self.args {
            arg.for_each_tmp_fast_ref(&mut f);
        }
    }

    pub fn for_each_tmp(&mut self, mut f: impl FnMut(&mut Tmp, Role, Bank, Width)) {
        self.for_each_arg(|arg, role, bank, width| arg.for_each_tmp(role, bank, width, &mut f));
    }

    pub fn for_each_tmp_ref(&self, mut f: impl FnMut(Tmp, Role, Bank, Width)) {
        self.for_each_arg_ref(|arg, role, bank, width| {
            let mut copy = *arg;
            copy.for_each_tmp(role, bank, width, |t, r, b, w| f(*t, r, b, w));
        });
    }

    pub fn for_each_reg_ref(&self, mut f: impl FnMut(Reg, Role, Bank, Width)) {
        self.for_each_tmp_ref(|t, r, b, w| {
            if t.is_reg() {
                f(t.reg(), r, b, w);
            }
        });
    }

    pub fn for_each_stack_slot(&mut self, mut f: impl FnMut(StackSlotId, Role, Bank, Width)) {
        self.for_each_arg(|arg, role, bank, width| {
            if arg.is_stack() {
                f(arg.stack_slot(), role, bank, width);
            }
        });
    }

    pub fn for_each_stack_slot_ref(&self, mut f: impl FnMut(StackSlotId, Role, Bank, Width)) {
        self.for_each_arg_ref(|arg, role, bank, width| {
            if arg.is_stack() {
                f(arg.stack_slot(), role, bank, width);
            }
        });
    }

    pub fn extra_clobbered_regs(&self) -> RegisterSet {
        debug_assert!(self.kind.opcode == Opcode::Patch);
        self.args[0].special_ref().extra_clobbered_regs(self)
    }

    pub fn extra_early_clobbered_regs(&self) -> RegisterSet {
        debug_assert!(self.kind.opcode == Opcode::Patch);
        self.args[0].special_ref().extra_early_clobbered_regs(self)
    }

    pub fn for_each_use_tmp(prev: Option<&Inst>, next: Option<&Inst>, mut f: impl FnMut(Tmp, Role, Bank, Width)) {
        if let Some(prev) = prev {
            prev.for_each_tmp_ref(|t, r, b, w| {
                if is_late_use(r) {
                    f(t, r, b, w)
                }
            });
        }
        if let Some(next) = next {
            next.for_each_tmp_ref(|t, r, b, w| {
                if is_early_use(r) {
                    f(t, r, b, w)
                }
            });
        }
    }

    pub fn for_each_def_tmp(prev: Option<&Inst>, next: Option<&Inst>, mut f: impl FnMut(Tmp, Role, Bank, Width)) {
        if let Some(prev) = prev {
            prev.for_each_tmp_ref(|t, r, b, w| {
                if is_late_def(r) {
                    f(t, r, b, w)
                }
            });
        }
        if let Some(next) = next {
            next.for_each_tmp_ref(|t, r, b, w| {
                if is_early_def(r) {
                    f(t, r, b, w)
                }
            });
        }
    }

    pub fn for_each_def_arg(prev: Option<&Inst>, next: Option<&Inst>, mut f: impl FnMut(&Arg, Role, Bank, Width)) {
        if let Some(prev) = prev {
            prev.for_each_arg_ref(|a, r, b, w| {
                if is_late_def(r) {
                    f(a, r, b, w)
                }
            });
        }
        if let Some(next) = next {
            next.for_each_arg_ref(|a, r, b, w| {
                if is_early_def(r) {
                    f(a, r, b, w)
                }
            });
        }
    }

    pub fn for_each_def_with_extra_clobbered_regs(
        prev: Option<&Inst>,
        next: Option<&Inst>,
        mut f: impl FnMut(Tmp, Role, Bank, Width, PreservedWidth),
    ) {
        Self::for_each_def_tmp(prev, next, |t, r, b, w| f(t, r, b, w, PreservedWidth::PreservesNothing));
        if let Some(prev) = prev.filter(|p| p.kind.opcode == Opcode::Patch) {
            prev.extra_clobbered_regs().for_each_with_width_and_preserved(|reg, width, pw| {
                f(Tmp::from(reg), Role::Def, reg.bank(), width, pw)
            });
        }
        if let Some(next) = next.filter(|n| n.kind.opcode == Opcode::Patch) {
            next.extra_early_clobbered_regs().for_each_with_width_and_preserved(|reg, width, pw| {
                f(Tmp::from(reg), Role::EarlyDef, reg.bank(), width, pw)
            });
        }
    }

    pub fn report_used_registers(&self, used: &RegisterSet) {
        debug_assert!(self.kind.opcode == Opcode::Patch);
        self.args[0].special_ref().report_used_registers(self, used);
    }

    pub fn admits_stack_arg(&self, index: usize) -> bool {
        self.admits_stack(index)
    }

    pub fn clobbers_at_block_entry(&self) -> bool {
        self.kind.opcode == Opcode::Patch && self.args[0].special_ref().clobbers_at_block_entry(self)
    }

    pub fn has_arg_effects(&self) -> bool {
        let mut result = false;
        self.for_each_arg_ref(|_, role, _, _| {
            if crate::arg::is_any_def(role) {
                result = true;
            }
        });
        result
    }

    pub fn has_non_control_effects(&self) -> bool {
        self.has_non_arg_non_control_effects() || self.has_arg_effects()
    }

    pub fn padding_summary(&self) -> (bool, bool) {
        let mut has_early_def = false;
        let mut has_late_use_or_def = false;
        if self.kind.opcode == Opcode::Patch {
            has_early_def = !self.extra_early_clobbered_regs().is_empty();
            has_late_use_or_def = !self.extra_clobbered_regs().is_empty();
            if has_early_def && has_late_use_or_def {
                return (true, true);
            }
        }
        self.for_each_arg_ref(|_, role, _, _| {
            has_early_def |= is_early_def(role);
            has_late_use_or_def |= is_late_use(role) || is_late_def(role);
        });
        (has_early_def, has_late_use_or_def)
    }

    pub fn has_early_def(&self) -> bool {
        self.padding_summary().0
    }

    pub fn has_late_use_or_def(&self) -> bool {
        self.padding_summary().1
    }

    pub fn should_try_aliasing_def(&self, features: CpuFeatureSet) -> Option<usize> {
        use Opcode::*;
        match self.kind.opcode {
            Add32 | Add64 | And32 | And64 | Mul32 | Mul64 | Or32 | Or64 | Xor32 | Xor64 | AndFloat | AndDouble | OrFloat
            | OrDouble | XorDouble | XorFloat => {
                if self.args.len() == 3 {
                    return Some(2);
                }
            }
            AddDouble | AddFloat | MulDouble | MulFloat => {
                if features.supports_avx() {
                    return None;
                }
                if self.args.len() == 3 {
                    return Some(2);
                }
            }
            BranchAdd32 | BranchAdd64 => {
                if self.args.len() == 4 {
                    return Some(3);
                }
            }
            MoveConditionally32 | MoveConditionally64 | MoveConditionallyTest32 | MoveConditionallyTest64
            | MoveConditionallyDouble | MoveConditionallyFloat | MoveDoubleConditionally32 | MoveDoubleConditionally64
            | MoveDoubleConditionallyTest32 | MoveDoubleConditionallyTest64 | MoveDoubleConditionallyDouble
            | MoveDoubleConditionallyFloat => {
                if self.args.len() == 6 {
                    return Some(5);
                }
            }
            Patch => return PatchCustom::should_try_aliasing_def(self),
            _ => {}
        }
        None
    }

    pub fn js_hash(&self) -> u32 {
        let mut result = self.kind.opcode as u32;
        for arg in &self.args {
            result = result.wrapping_mul(1000003).wrapping_add(arg.js_hash());
        }
        result
    }
}

impl std::fmt::Debug for Inst {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.kind)?;
        for (i, arg) in self.args.iter().enumerate() {
            write!(f, "{}{:?}", if i == 0 { " " } else { ", " }, arg)?;
        }
        Ok(())
    }
}

fn is_shift_valid(inst: &Inst) -> bool {
    inst.args[0] == Arg::from(Tmp::from(x86::ECX))
}

pub fn is_add_zero_extend64_valid(_inst: &Inst) -> bool {
    true
}
pub fn is_add_sign_extend64_valid(_inst: &Inst) -> bool {
    true
}
pub fn is_lshift32_valid(inst: &Inst) -> bool {
    is_shift_valid(inst)
}
pub fn is_lshift64_valid(inst: &Inst) -> bool {
    is_shift_valid(inst)
}
pub fn is_rshift32_valid(inst: &Inst) -> bool {
    is_shift_valid(inst)
}
pub fn is_rshift64_valid(inst: &Inst) -> bool {
    is_shift_valid(inst)
}
pub fn is_urshift32_valid(inst: &Inst) -> bool {
    is_shift_valid(inst)
}
pub fn is_urshift64_valid(inst: &Inst) -> bool {
    is_shift_valid(inst)
}
pub fn is_rotate_right32_valid(inst: &Inst) -> bool {
    is_shift_valid(inst)
}
pub fn is_rotate_left32_valid(inst: &Inst) -> bool {
    is_shift_valid(inst)
}
pub fn is_rotate_right64_valid(inst: &Inst) -> bool {
    is_shift_valid(inst)
}
pub fn is_rotate_left64_valid(inst: &Inst) -> bool {
    is_shift_valid(inst)
}

fn is_x86_div_helper_valid(inst: &Inst) -> bool {
    inst.args[0] == Arg::from(Tmp::from(x86::EAX)) && inst.args[1] == Arg::from(Tmp::from(x86::EDX))
}

pub fn is_x86_convert_to_double_word32_valid(inst: &Inst) -> bool {
    is_x86_div_helper_valid(inst)
}
pub fn is_x86_convert_to_quad_word64_valid(inst: &Inst) -> bool {
    is_x86_div_helper_valid(inst)
}
pub fn is_x86_div32_valid(inst: &Inst) -> bool {
    is_x86_div_helper_valid(inst)
}
pub fn is_x86_u_div32_valid(inst: &Inst) -> bool {
    is_x86_div_helper_valid(inst)
}
pub fn is_x86_div64_valid(inst: &Inst) -> bool {
    is_x86_div_helper_valid(inst)
}
pub fn is_x86_u_div64_valid(inst: &Inst) -> bool {
    is_x86_div_helper_valid(inst)
}

fn is_x86_mul_high_helper_valid(inst: &Inst) -> bool {
    inst.args[1] == Arg::from(Tmp::from(x86::EAX)) && inst.args[2] == Arg::from(Tmp::from(x86::EDX))
}

pub fn is_x86_mul_high32_valid(inst: &Inst) -> bool {
    is_x86_mul_high_helper_valid(inst)
}
pub fn is_x86_mul_high64_valid(inst: &Inst) -> bool {
    is_x86_mul_high_helper_valid(inst)
}
pub fn is_x86_u_mul_high32_valid(inst: &Inst) -> bool {
    is_x86_mul_high_helper_valid(inst)
}
pub fn is_x86_u_mul_high64_valid(inst: &Inst) -> bool {
    is_x86_mul_high_helper_valid(inst)
}

pub fn is_atomic_strong_cas_valid(inst: &Inst) -> bool {
    match inst.args.len() {
        3 => inst.args[0] == Arg::from(Tmp::from(x86::EAX)),
        5 => inst.args[1] == Arg::from(Tmp::from(x86::EAX)),
        _ => false,
    }
}

pub fn is_branch_atomic_strong_cas_valid(inst: &Inst) -> bool {
    inst.args[1] == Arg::from(Tmp::from(x86::EAX))
}

pub fn is_atomic_strong_cas8_valid(inst: &Inst) -> bool {
    is_atomic_strong_cas_valid(inst)
}
pub fn is_atomic_strong_cas16_valid(inst: &Inst) -> bool {
    is_atomic_strong_cas_valid(inst)
}
pub fn is_atomic_strong_cas32_valid(inst: &Inst) -> bool {
    is_atomic_strong_cas_valid(inst)
}
pub fn is_atomic_strong_cas64_valid(inst: &Inst) -> bool {
    is_atomic_strong_cas_valid(inst)
}
pub fn is_branch_atomic_strong_cas8_valid(inst: &Inst) -> bool {
    is_branch_atomic_strong_cas_valid(inst)
}
pub fn is_branch_atomic_strong_cas16_valid(inst: &Inst) -> bool {
    is_branch_atomic_strong_cas_valid(inst)
}
pub fn is_branch_atomic_strong_cas32_valid(inst: &Inst) -> bool {
    is_branch_atomic_strong_cas_valid(inst)
}
pub fn is_branch_atomic_strong_cas64_valid(inst: &Inst) -> bool {
    is_branch_atomic_strong_cas_valid(inst)
}
pub fn is_vector_swizzle2_valid(_inst: &Inst) -> bool {
    true
}

include!(concat!(env!("OUT_DIR"), "/air_opcode_generated.rs"));

#[allow(dead_code)]
fn _kind_is_used(_: ArgKind) {}
