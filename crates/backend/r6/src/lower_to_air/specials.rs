// Ported from JavaScriptCore b3/B3StackmapSpecial.cpp, B3PatchpointSpecial.cpp, B3CheckSpecial.cpp, B3StackmapGenerationParams.cpp and b3/air/AirBlockEntryClobberSpecial.cpp, BSD-2-Clause, Copyright Apple Inc. and Oven, Inc.

use crate::origin::Origin;
use crate::stackmap::{StackmapGenerationParams, StackmapGenerator};
use crate::types::{Type, Width as B3Width};
use crate::value::ValueId;
use crate::value_rep::{Reg as B3Reg, RegisterSet as B3RegisterSet, ValueRep, ValueRepKind};
use overture_air::arg::{is_any_def, is_late_use, is_warm_use, Arg, ArgKind, Role};
use overture_air::code::Code;
use overture_air::generation_context::GenerationContext;
use overture_air::inst::{Inst, Origin as AirOrigin};
use overture_air::masm::{Jump, MacroAssembler};
use overture_air::opcode::{Kind as AirKind, Opcode as A};
use overture_air::reg::{GPRInfo, GPRReg, RegisterSet, STACK_POINTER_REGISTER};
use overture_air::special::Special;
use overture_air::tmp::Tmp;
use overture_air::width::{conservative_width, conservative_width_without_vectors, Bank, Width, FP, GP};
use std::any::Any;
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RoleMode {
    SameAsRep,
    ForceLateUseUnlessRecoverable,
    ForceLateUse,
}

pub fn air_bank(ty: Type) -> Bank {
    if ty.is_float() || ty.is_vector() { FP } else { GP }
}

pub fn air_width(ty: Type) -> Width {
    match crate::types::width_for_type(ty) {
        B3Width::W8 => Width::W8,
        B3Width::W16 => Width::W16,
        B3Width::W32 => Width::W32,
        B3Width::W64 => Width::W64,
        B3Width::W128 => Width::W128,
    }
}

pub struct StackmapInfo {
    pub value: ValueId,
    pub origin: Origin,
    pub child_types: Vec<Type>,
    pub reps: Vec<ValueRep>,
    pub early_clobbered: RegisterSet,
    pub late_clobbered: RegisterSet,
    pub runs_without_frame: bool,
    pub generator: Option<StackmapGenerator>,
    pub used_registers: RefCell<RegisterSet>,
    pub is_terminal: bool,
}

impl StackmapInfo {
    fn num_children(&self) -> usize {
        self.child_types.len()
    }

    fn rep(&self, index: usize) -> ValueRep {
        self.reps.get(index).copied().unwrap_or_default()
    }

    fn for_each_arg_impl(
        &self,
        num_ignored_b3_args: usize,
        num_ignored_air_args: usize,
        inst: &Inst,
        role_mode: RoleMode,
        first_recoverable_index: Option<usize>,
        callback: &mut dyn FnMut(usize, Role, Bank, Width),
        optional_def_arg_width: Option<Width>,
    ) {
        for i in 0..self.num_children() - num_ignored_b3_args {
            let arg_index = i + num_ignored_air_args;
            let arg = inst.args[arg_index];
            let child_type = self.child_types[i + num_ignored_b3_args];
            let rep = self.rep(i + num_ignored_b3_args);
            let mut role;
            let mut mode = role_mode;
            if mode == RoleMode::ForceLateUseUnlessRecoverable {
                let first = first_recoverable_index.expect("no recoverable index");
                if arg != inst.args[first] && arg != inst.args[first + 1] {
                    callback(arg_index, Role::LateColdUse, air_bank(child_type), air_width(child_type));
                    continue;
                }
                mode = RoleMode::SameAsRep;
            }
            match mode {
                RoleMode::SameAsRep | RoleMode::ForceLateUseUnlessRecoverable => {
                    role = match rep.kind() {
                        ValueRepKind::WarmAny
                        | ValueRepKind::SomeRegister
                        | ValueRepKind::Register
                        | ValueRepKind::Stack
                        | ValueRepKind::StackArgument
                        | ValueRepKind::Constant => Role::Use,
                        ValueRepKind::SomeRegisterWithClobber => Role::UseDef,
                        ValueRepKind::SomeLateRegister | ValueRepKind::LateRegister => Role::LateUse,
                        ValueRepKind::ColdAny => Role::ColdUse,
                        ValueRepKind::LateColdAny => Role::LateColdUse,
                        ValueRepKind::SomeEarlyRegister => unreachable!("SomeEarlyRegister is not a valid input constraint"),
                    };
                    if let Some(def_width) = optional_def_arg_width {
                        if !is_late_use(role) && def_width < air_width(child_type) {
                            assert!(!is_any_def(role));
                            role = if is_warm_use(role) { Role::LateUse } else { Role::LateColdUse };
                        }
                    }
                }
                RoleMode::ForceLateUse => role = Role::LateColdUse,
            }
            callback(arg_index, role, air_bank(child_type), air_width(child_type));
        }
    }

    fn is_valid_impl(&self, code: &Code, num_ignored_b3_args: usize, num_ignored_air_args: usize, inst: &Inst) -> bool {
        if inst.args.len() < num_ignored_air_args || inst.args.len() - num_ignored_air_args < self.num_children() - num_ignored_b3_args {
            return false;
        }
        for i in 0..self.num_children() - num_ignored_b3_args {
            if !is_arg_valid_for_type(&inst.args[i + num_ignored_air_args], self.child_types[i + num_ignored_b3_args]) {
                return false;
            }
        }
        for i in num_ignored_b3_args..self.reps.len() {
            if !is_arg_valid_for_rep(code, &inst.args[i - num_ignored_b3_args + num_ignored_air_args], &self.reps[i]) {
                return false;
            }
        }
        true
    }

    fn admits_stack_impl(&self, num_ignored_b3_args: usize, num_ignored_air_args: usize, arg_index: usize) -> bool {
        if arg_index < num_ignored_air_args {
            return false;
        }
        let stackmap_arg_index = arg_index - num_ignored_air_args + num_ignored_b3_args;
        if stackmap_arg_index >= self.num_children() {
            return false;
        }
        if stackmap_arg_index >= self.reps.len() {
            return true;
        }
        self.reps[stackmap_arg_index].is_any()
    }

    fn reps_impl(&self, code: &Code, num_ignored_b3_args: usize, num_ignored_air_args: usize, inst: &Inst) -> Vec<ValueRep> {
        (0..self.num_children() - num_ignored_b3_args).map(|i| rep_for_arg(code, &inst.args[i + num_ignored_air_args])).collect()
    }

    fn params<'a>(&self, reps: Vec<ValueRep>, context: &'a mut GenerationContext) -> StackmapGenerationParams<'a> {
        StackmapGenerationParams {
            value: self.value,
            origin: self.origin,
            reps,
            gp_scratch: Vec::new(),
            fp_scratch: Vec::new(),
            used_registers: B3RegisterSet::from_air(&self.used_registers.borrow()),
            is_terminal: self.is_terminal,
            context,
        }
    }
}

pub fn is_arg_valid_for_type(arg: &Arg, ty: Type) -> bool {
    match arg.kind() {
        ArgKind::Tmp | ArgKind::Imm | ArgKind::BigImm => {}
        _ => {
            if !arg.is_stack_memory() {
                return false;
            }
        }
    }
    arg.is_bank(air_bank(ty))
}

pub fn is_arg_valid_for_rep(code: &Code, arg: &Arg, rep: &ValueRep) -> bool {
    match rep.kind() {
        ValueRepKind::WarmAny | ValueRepKind::ColdAny | ValueRepKind::LateColdAny => true,
        ValueRepKind::SomeRegister | ValueRepKind::SomeRegisterWithClobber | ValueRepKind::SomeEarlyRegister | ValueRepKind::SomeLateRegister => {
            arg.is_tmp()
        }
        ValueRepKind::LateRegister | ValueRepKind::Register => *arg == Arg::from(Tmp::from(rep.get_reg().to_air())),
        ValueRepKind::StackArgument => {
            if *arg == Arg::call_arg(rep.offset_from_sp() as i32) {
                return true;
            }
            if (arg.is_addr() || arg.is_extended_offset_addr()) && code.frame_size() != 0 {
                if arg.base() == Tmp::from(GPRInfo::CALL_FRAME_REGISTER) && arg.offset() as i64 == rep.offset_from_sp() - code.frame_size() as i64 {
                    return true;
                }
                if arg.base() == Tmp::from(STACK_POINTER_REGISTER) && arg.offset() as i64 == rep.offset_from_sp() {
                    return true;
                }
            }
            false
        }
        ValueRepKind::Stack | ValueRepKind::Constant => unreachable!("not a valid input constraint"),
    }
}

pub fn rep_for_arg(code: &Code, arg: &Arg) -> ValueRep {
    match arg.kind() {
        ArgKind::Tmp => ValueRep::reg(B3Reg::from_air(arg.reg())),
        ArgKind::Imm | ArgKind::BigImm => ValueRep::constant(arg.value()),
        ArgKind::ExtendedOffsetAddr | ArgKind::Addr => {
            if arg.base() == Tmp::from(GPRInfo::CALL_FRAME_REGISTER) {
                return ValueRep::stack(arg.offset() as i64);
            }
            debug_assert!(arg.base() == Tmp::from(STACK_POINTER_REGISTER));
            ValueRep::stack(arg.offset() as i64 - code.frame_size() as i64)
        }
        _ => ValueRep::default(),
    }
}

pub struct PatchpointSpecial {
    pub info: StackmapInfo,
    pub result_types: Vec<Type>,
    pub result_constraints: Vec<ValueRep>,
    pub num_gp_scratch_registers: usize,
    pub num_fp_scratch_registers: usize,
    pub uses_simd: bool,
}

impl Special for PatchpointSpecial {
    fn name(&self) -> String {
        "Patchpoint".to_string()
    }

    fn for_each_arg(&self, inst: &Inst, callback: &mut dyn FnMut(usize, Role, Bank, Width)) {
        let mut arg_index = 1;
        while arg_index <= self.result_types.len() {
            let role = if self.result_constraints[arg_index - 1].kind() == ValueRepKind::SomeEarlyRegister { Role::EarlyDef } else { Role::Def };
            let ty = self.result_types[arg_index - 1];
            callback(arg_index, role, air_bank(ty), air_width(ty));
            arg_index += 1;
        }
        self.info.for_each_arg_impl(0, arg_index, inst, RoleMode::SameAsRep, None, callback, None);
        arg_index += self.info.num_children();
        for _ in 0..self.num_gp_scratch_registers {
            callback(arg_index, Role::Scratch, GP, conservative_width(GP));
            arg_index += 1;
        }
        for _ in 0..self.num_fp_scratch_registers {
            let width = if self.uses_simd { conservative_width(FP) } else { conservative_width_without_vectors(FP) };
            callback(arg_index, Role::Scratch, FP, width);
            arg_index += 1;
        }
    }

    fn is_valid(&self, inst: &Inst) -> bool {
        let code = current_code(inst);
        let mut arg_index = 1;
        while arg_index <= self.result_types.len() {
            if arg_index >= inst.args.len() {
                return false;
            }
            if !is_arg_valid_for_type(&inst.args[arg_index], self.result_types[arg_index - 1]) {
                return false;
            }
            if let Some(code) = code {
                if !is_arg_valid_for_rep(code, &inst.args[arg_index], &self.result_constraints[arg_index - 1]) {
                    return false;
                }
            }
            arg_index += 1;
        }
        if let Some(code) = code {
            if !self.info.is_valid_impl(code, 0, arg_index, inst) {
                return false;
            }
        }
        arg_index += self.info.num_children();
        if arg_index + self.num_gp_scratch_registers + self.num_fp_scratch_registers != inst.args.len() {
            return false;
        }
        for _ in 0..self.num_gp_scratch_registers {
            if !inst.args[arg_index].is_gp_tmp() {
                return false;
            }
            arg_index += 1;
        }
        for _ in 0..self.num_fp_scratch_registers {
            if !inst.args[arg_index].is_fp_tmp() {
                return false;
            }
            arg_index += 1;
        }
        true
    }

    fn admits_stack(&self, _inst: &Inst, arg_index: usize) -> bool {
        let return_count = self.result_types.len();
        if arg_index >= 1 && arg_index <= return_count {
            return match self.result_constraints[arg_index - 1].kind() {
                ValueRepKind::WarmAny | ValueRepKind::ColdAny | ValueRepKind::LateColdAny | ValueRepKind::StackArgument => true,
                _ => false,
            };
        }
        self.info.admits_stack_impl(0, return_count + 1, arg_index)
    }

    fn admits_extended_offset_addr(&self, inst: &Inst, arg_index: usize) -> bool {
        self.admits_stack(inst, arg_index)
    }

    fn report_used_registers(&self, _inst: &Inst, used: &RegisterSet) {
        self.info.used_registers.borrow_mut().merge(used);
    }

    fn generate(&self, inst: &Inst, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) -> Jump {
        let code = context.code();
        let mut reps = Vec::with_capacity(self.result_types.len() + self.info.num_children());
        let mut offset = 1;
        while offset <= self.result_types.len() {
            reps.push(rep_for_arg(code, &inst.args[offset]));
            offset += 1;
        }
        for _ in 0..self.info.num_children() {
            reps.push(rep_for_arg(code, &inst.args[offset]));
            offset += 1;
        }
        let mut params = self.info.params(reps, context);
        for _ in 0..self.num_gp_scratch_registers {
            params.gp_scratch.push(B3Reg::from_air(inst.args[offset].reg()));
            offset += 1;
        }
        for _ in 0..self.num_fp_scratch_registers {
            params.fp_scratch.push(B3Reg::from_air(inst.args[offset].reg()));
            offset += 1;
        }
        if let Some(generator) = &self.info.generator {
            generator(jit, &mut params);
        }
        Jump::default()
    }

    fn extra_early_clobbered_regs(&self, _inst: &Inst) -> RegisterSet {
        self.info.early_clobbered
    }

    fn extra_clobbered_regs(&self, _inst: &Inst) -> RegisterSet {
        self.info.late_clobbered
    }

    fn is_terminal(&self, _inst: &Inst) -> bool {
        self.info.is_terminal
    }

    fn has_fixed_forms(&self, _inst: &Inst) -> bool {
        true
    }

    fn needs_frame(&self, _inst: &Inst) -> bool {
        !self.info.runs_without_frame
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub struct CheckSpecial {
    pub info: StackmapInfo,
    pub check_kind: AirKind,
    pub role_mode: RoleMode,
    pub num_check_args: usize,
    pub num_b3_args: usize,
}

impl CheckSpecial {
    fn hidden_branch(&self, inst: &Inst) -> Inst {
        let args: Vec<Arg> = (0..self.num_check_args).map(|i| inst.args[i + 1]).collect();
        Inst::with_vec(self.check_kind, inst.origin, args)
    }
}

impl Special for CheckSpecial {
    fn name(&self) -> String {
        format!("{:?}({},{:?})", self.check_kind, self.num_check_args, self.role_mode)
    }

    fn for_each_arg(&self, inst: &Inst, callback: &mut dyn FnMut(usize, Role, Bank, Width)) {
        let mut optional_def_arg_width = None;
        let hidden = self.hidden_branch(inst);
        hidden.for_each_arg_index(&mut |index, role, bank, width| {
            if is_any_def(role) && role != Role::Scratch {
                optional_def_arg_width = Some(width);
            }
            callback(1 + index, role, bank, width);
        });
        let first_recoverable_index = match self.check_kind.opcode {
            A::BranchAdd32 | A::BranchAdd64 => Some(1),
            _ => None,
        };
        self.info.for_each_arg_impl(
            self.num_b3_args,
            self.num_check_args + 1,
            inst,
            self.role_mode,
            first_recoverable_index,
            callback,
            optional_def_arg_width,
        );
    }

    fn is_valid(&self, inst: &Inst) -> bool {
        let Some(code) = current_code(inst) else {
            return inst.args.len() >= self.num_check_args + 1;
        };
        self.hidden_branch(inst).is_valid_form(code.target_features())
            && self.info.is_valid_impl(code, self.num_b3_args, self.num_check_args + 1, inst)
            && inst.args.len() - self.num_check_args - 1 == self.info.num_children() - self.num_b3_args
    }

    fn admits_stack(&self, inst: &Inst, arg_index: usize) -> bool {
        if arg_index >= 1 && arg_index < 1 + self.num_check_args {
            return self.hidden_branch(inst).admits_stack(arg_index - 1);
        }
        self.info.admits_stack_impl(self.num_b3_args, self.num_check_args + 1, arg_index)
    }

    fn admits_extended_offset_addr(&self, inst: &Inst, arg_index: usize) -> bool {
        if arg_index >= 1 && arg_index < 1 + self.num_check_args {
            return false;
        }
        self.admits_stack(inst, arg_index)
    }

    fn should_try_aliasing_def(&self, inst: &Inst) -> Option<usize> {
        let features = current_code(inst).map(|c| c.target_features()).unwrap_or_default();
        self.hidden_branch(inst).should_try_aliasing_def(features).map(|d| d + 1)
    }

    fn report_used_registers(&self, _inst: &Inst, used: &RegisterSet) {
        self.info.used_registers.borrow_mut().merge(used);
    }

    fn generate(&self, inst: &Inst, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) -> Jump {
        let fail = self.hidden_branch(inst).generate(jit, context);
        let reps = self.info.reps_impl(context.code(), self.num_b3_args, self.num_check_args + 1, inst);
        let args: Vec<Arg> = (0..self.num_check_args).map(|i| inst.args[1 + i]).collect();
        let check_opcode = self.check_kind.opcode;
        let num_check_args = self.num_check_args;
        let generator = self.info.generator.clone();
        let value = self.info.value;
        let origin = self.info.origin;
        let used_registers = B3RegisterSet::from_air(&self.info.used_registers.borrow());
        let is_terminal = self.info.is_terminal;
        context.add_late_path(inst.origin, move |jit: &mut dyn MacroAssembler, context: &mut GenerationContext| {
            fail.link(jit);
            undo_check_operation(check_opcode, num_check_args, &args, jit, context);
            if let Some(generator) = &generator {
                let mut params = StackmapGenerationParams {
                    value,
                    origin,
                    reps,
                    gp_scratch: Vec::new(),
                    fp_scratch: Vec::new(),
                    used_registers,
                    is_terminal,
                    context,
                };
                generator(jit, &mut params);
            }
        });
        Jump::default()
    }

    fn extra_early_clobbered_regs(&self, _inst: &Inst) -> RegisterSet {
        self.info.early_clobbered
    }

    fn extra_clobbered_regs(&self, _inst: &Inst) -> RegisterSet {
        self.info.late_clobbered
    }

    fn has_fixed_forms(&self, _inst: &Inst) -> bool {
        self.role_mode != RoleMode::ForceLateUseUnlessRecoverable
    }

    fn needs_frame(&self, _inst: &Inst) -> bool {
        !self.info.runs_without_frame
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn select_scratch_gpr(avoid: GPRReg) -> GPRReg {
    use overture_air::reg::x86;
    if avoid != x86::EAX { x86::EAX } else { x86::ECX }
}

fn recover_doubled(is64: bool, value: GPRReg, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) {
    let scratch = select_scratch_gpr(value);
    let (mov, not, ushr, shl, or) = if is64 {
        (A::Move, A::Not64, A::Urshift64, A::Lshift64, A::Or64)
    } else {
        (A::Move32, A::Not32, A::Urshift32, A::Lshift32, A::Or32)
    };
    let top = if is64 { 63 } else { 31 };
    let s = Arg::from(Tmp::from(scratch));
    let v = Arg::from(Tmp::from(value));
    jit.push_reg(scratch);
    Inst::new(mov, AirOrigin::default(), &[v, s]).generate(jit, context);
    Inst::new(not, AirOrigin::default(), &[s]).generate(jit, context);
    Inst::new(ushr, AirOrigin::default(), &[Arg::imm(top), s]).generate(jit, context);
    Inst::new(shl, AirOrigin::default(), &[Arg::imm(top), s]).generate(jit, context);
    Inst::new(ushr, AirOrigin::default(), &[Arg::imm(1), v]).generate(jit, context);
    Inst::new(or, AirOrigin::default(), &[s, v]).generate(jit, context);
    jit.pop_reg(scratch);
}

fn undo_check_operation(opcode: A, num_check_args: usize, args: &[Arg], jit: &mut dyn MacroAssembler, context: &mut GenerationContext) {
    let gen = |op: A, a: &[Arg], jit: &mut dyn MacroAssembler, context: &mut GenerationContext| {
        Inst::new(op, AirOrigin::default(), a).generate(jit, context);
    };
    match opcode {
        A::BranchAdd32 | A::BranchAdd64 => {
            let is64 = opcode == A::BranchAdd64;
            if (num_check_args == 4 && args[1] == args[2] && args[2] == args[3]) || (num_check_args == 3 && args[1] == args[2]) {
                recover_doubled(is64, args[1].gpr(), jit, context);
                return;
            }
            let sub = if is64 { A::Sub64 } else { A::Sub32 };
            if num_check_args == 4 {
                if args[1] == args[3] {
                    gen(sub, &[args[2], args[3]], jit, context);
                } else if args[2] == args[3] {
                    gen(sub, &[args[1], args[3]], jit, context);
                }
            } else if num_check_args == 3 {
                gen(sub, &[args[1], args[2]], jit, context);
            }
        }
        A::BranchSub32 => {
            if num_check_args == 3 {
                gen(A::Add32, &[args[1], args[2]], jit, context);
            }
        }
        A::BranchSub64 => {
            if num_check_args == 3 {
                gen(A::Add64, &[args[1], args[2]], jit, context);
            }
        }
        A::BranchNeg32 => gen(A::Neg32, &[args[1]], jit, context),
        A::BranchNeg64 => gen(A::Neg64, &[args[1]], jit, context),
        _ => {}
    }
}

pub struct BlockEntryClobberSpecial {
    pub clobbered_registers: RegisterSet,
}

impl Special for BlockEntryClobberSpecial {
    fn name(&self) -> String {
        "BlockEntryClobber".to_string()
    }
    fn for_each_arg(&self, _inst: &Inst, _f: &mut dyn FnMut(usize, Role, Bank, Width)) {}
    fn is_valid(&self, inst: &Inst) -> bool {
        inst.args.len() == 1
    }
    fn admits_stack(&self, _inst: &Inst, _arg_index: usize) -> bool {
        false
    }
    fn admits_extended_offset_addr(&self, _inst: &Inst, _arg_index: usize) -> bool {
        false
    }
    fn report_used_registers(&self, _inst: &Inst, _used: &RegisterSet) {}
    fn generate(&self, _inst: &Inst, _jit: &mut dyn MacroAssembler, _context: &mut GenerationContext) -> Jump {
        Jump::default()
    }
    fn extra_early_clobbered_regs(&self, _inst: &Inst) -> RegisterSet {
        self.clobbered_registers
    }
    fn extra_clobbered_regs(&self, _inst: &Inst) -> RegisterSet {
        RegisterSet::default()
    }
    fn has_fixed_forms(&self, _inst: &Inst) -> bool {
        true
    }
    fn clobbers_at_block_entry(&self, _inst: &Inst) -> bool {
        true
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

thread_local! {
    static CURRENT_CODE: std::cell::Cell<*const Code> = const { std::cell::Cell::new(std::ptr::null()) };
}

pub struct CurrentCodeScope {
    previous: *const Code,
}

impl CurrentCodeScope {
    pub fn new(code: &Code) -> CurrentCodeScope {
        let previous = CURRENT_CODE.with(|c| c.replace(code as *const Code));
        CurrentCodeScope { previous }
    }
}

impl Drop for CurrentCodeScope {
    fn drop(&mut self) {
        CURRENT_CODE.with(|c| c.set(self.previous));
    }
}

fn current_code<'a>(_inst: &Inst) -> Option<&'a Code> {
    let ptr = CURRENT_CODE.with(|c| c.get());
    if ptr.is_null() { None } else { Some(unsafe { &*ptr }) }
}

pub fn result_types_of(ty: Type, tuple: &[Type]) -> Vec<Type> {
    match ty {
        Type::Void => Vec::new(),
        Type::Tuple(_) => tuple.to_vec(),
        other => vec![other],
    }
}
