// Ported from JavaScriptCore b3/air/AirCode.h and AirCode.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::{BasicBlock, BlockId, FrequentedBlock};
use crate::ccall_special::CCallSpecial;
use crate::generation_context::GenerationContext;
use crate::inst::Origin;
use crate::masm::{CpuFeatureSet, Label, MacroAssembler, TrustedImm32};
use crate::reg::{Reg, RegisterAtOffsetList, RegisterSet, FRAME_POINTER_REGISTER, IGNORE_VECTORS, STACK_POINTER_REGISTER};
use crate::special::Special;
use crate::stack_slot::{StackSlot, StackSlotId, StackSlotKind};
use crate::tmp::Tmp;
use crate::width::{conservative_width, conservative_width_without_vectors, for_each_bank, Bank, FP, GP};

use crate::frame_layout::FrameLayout;
use crate::inst::Inst;
use crate::masm::Address;
use crate::procedure::{DefaultProcedure, Procedure};
use crate::fx::HashMap;
use std::rc::Rc;

struct WeakRandom {
    low: u64,
    high: u64,
}

impl WeakRandom {
    fn new(seed: u32) -> Self {
        let mut low = seed as u64 ^ 0x49616E42;
        let mut high = low;
        low = Self::advance(&mut high, &mut low);
        WeakRandom { low, high }
    }

    fn advance(high: &mut u64, low: &mut u64) -> u64 {
        let mut x = *low;
        let y = *high;
        *low = y;
        x ^= x << 23;
        x ^= x >> 17;
        x ^= y ^ (y >> 26);
        *high = x;
        x.wrapping_add(y)
    }

    fn get_u32_below(&mut self, limit: u32) -> u32 {
        let v = Self::advance(&mut self.high, &mut self.low) as u32;
        if limit == 0 {
            return 0;
        }
        v % limit
    }
}

pub type PrologueGenerator = Rc<dyn Fn(&mut dyn MacroAssembler, &mut GenerationContext)>;
pub type WasmBoundsCheckGenerator = Rc<dyn Fn(&mut dyn MacroAssembler, Origin)>;

pub const STACK_ALIGNMENT_BYTES: u32 = 16;
pub const CALLER_FRAME_AND_PC_SIZE: u32 = 16;

pub fn stack_adjustment_for_alignment() -> u32 {
    let space_for_callee_saves = CALLER_FRAME_AND_PC_SIZE % STACK_ALIGNMENT_BYTES;
    if space_for_callee_saves != 0 {
        STACK_ALIGNMENT_BYTES - space_for_callee_saves
    } else {
        0
    }
}

pub fn round_up_to_multiple_of(divisor: u64, x: u64) -> u64 {
    x.div_ceil(divisor) * divisor
}

pub use crate::policy::Policy;

#[derive(Clone, Copy, Debug, Default)]
pub struct StackCheckSite {
    pub bytes_allocated_below_frame_record: u32,
    pub bytes_below_frame_record: u32,
    pub bytes_allocated_below_return_address: u32,
    pub bytes_left_to_allocate: u32,
}

pub type StackCheckGenerator = Rc<dyn Fn(&mut dyn MacroAssembler, &mut GenerationContext, &StackCheckSite)>;

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameRange {
    pub begin: Label,
    pub end: Label,
}

#[derive(Clone, Copy, Debug)]
pub struct FrameSave {
    pub save: crate::reg::RegisterAtOffset,
    pub pushed: bool,
    pub end: Label,
}

#[derive(Clone, Debug, Default)]
pub struct FrameSetupMarks {
    pub begin: Label,
    pub push: Label,
    pub set: Label,
    pub alloc: Label,
    pub saves: Vec<FrameSave>,
}

#[derive(Clone, Debug, Default)]
pub struct FrameMarks {
    pub setups: Vec<Option<FrameSetupMarks>>,
    pub epilogues: Vec<(Label, Option<Label>)>,
}

#[derive(Clone, Debug, Default)]
pub struct FormsOfPatch {
    pub special: Option<*const Box<dyn Special>>,
    pub forms_after_special: Vec<u8>,
    pub are_fixed: bool,
}

pub trait InstObserver {
    fn will_generate(&mut self, _block: &BasicBlock) {}
    fn did_generate(&mut self, inst: &Inst, begin: Label, end: Label);
}

pub struct Code {
    block_storage: Vec<BasicBlock>,
    blocks: Vec<Option<BlockId>>,
    stack_slots: Vec<StackSlot>,
    specials: Vec<Box<Box<dyn Special>>>,
    c_call_special: Option<*const Box<dyn Special>>,
    direct_c_call_specials: std::collections::HashMap<(u32, i64), *const Box<dyn Special>>,
    num_gp_tmps: u32,
    num_fp_tmps: u32,
    frame_size: u32,
    call_arg_area_size: u32,
    stack_is_allocated: bool,
    entrypoints: Vec<FrequentedBlock>,
    entrypoint_labels: Vec<Label>,
    prologue_generators: Vec<PrologueGenerator>,
    default_prologue_generator: PrologueGenerator,
    uncorrected_callee_save_register_at_offset_list: RegisterAtOffsetList,
    callee_save_registers: RegisterSet,
    callee_save_stack_slot: Option<StackSlotId>,
    gp_regs_in_priority_order: Vec<Reg>,
    fp_regs_in_priority_order: Vec<Reg>,
    mutable_regs: RegisterSet,
    pinned_regs: RegisterSet,
    fast_tmps: Vec<Tmp>,
    opt_level: u32,
    needs_used_registers: bool,
    uses_simd: bool,
    policy: Policy,
    target_features: CpuFeatureSet,
    last_phase_name: &'static str,
    wasm_bounds_check_generator: Option<WasmBoundsCheckGenerator>,
    preserve_b3_origins: bool,
    proc: Box<dyn Procedure>,
    frame_layout: FrameLayout,
    frame_ranges: Vec<FrameRange>,
    frame_marks: std::cell::RefCell<FrameMarks>,
    stack_check_generator: Option<StackCheckGenerator>,
    forms_of_patches: HashMap<Origin, FormsOfPatch>,
    origins_of_accesses_that_took_traps: HashMap<Origin, Origin>,
    inst_observer: Option<Box<dyn InstObserver>>,
    number_of_blocks_in_chains: u32,
    rare_code_start: Label,
    pub(crate) generate_and_allocate_registers: Option<Box<crate::allocate_registers_and_stack_and_generate_code::GenerateAndAllocateRegisters>>,
}

fn default_prologue_generator(jit: &mut dyn MacroAssembler, context: &mut GenerationContext) {
    let code = context.code();
    if code.policy().frame.emits_frame {
        return;
    }
    jit.emit_function_prologue();
    if code.frame_size() != 0 {
        jit.sub_ptr_imm(TrustedImm32(code.frame_size() as i32), STACK_POINTER_REGISTER);
    }
    jit.emit_save(&code.callee_save_register_at_offset_list());
}

impl Code {
    pub fn new(opt_level: u32) -> Code {
        Self::with_policy(opt_level, Policy::default(), CpuFeatureSet::default())
    }

    pub fn with_policy(opt_level: u32, policy: Policy, target_features: CpuFeatureSet) -> Code {
        Self::with_procedure(opt_level, policy, target_features, Box::new(DefaultProcedure::default()))
    }

    pub fn with_procedure(opt_level: u32, policy: Policy, target_features: CpuFeatureSet, proc: Box<dyn Procedure>) -> Code {
        let mut code = Code {
            block_storage: Vec::new(),
            blocks: Vec::new(),
            stack_slots: Vec::new(),
            specials: Vec::new(),
            c_call_special: None,
            direct_c_call_specials: std::collections::HashMap::default(),
            num_gp_tmps: 0,
            num_fp_tmps: 0,
            frame_size: 0,
            call_arg_area_size: 0,
            stack_is_allocated: false,
            entrypoints: Vec::new(),
            entrypoint_labels: Vec::new(),
            prologue_generators: Vec::new(),
            default_prologue_generator: Rc::new(default_prologue_generator),
            uncorrected_callee_save_register_at_offset_list: RegisterAtOffsetList::new(),
            callee_save_registers: RegisterSet::default(),
            callee_save_stack_slot: None,
            gp_regs_in_priority_order: Vec::new(),
            fp_regs_in_priority_order: Vec::new(),
            mutable_regs: RegisterSet::default(),
            pinned_regs: RegisterSet::default(),
            fast_tmps: Vec::new(),
            opt_level,
            needs_used_registers: false,
            uses_simd: false,
            policy,
            target_features,
            last_phase_name: "initial",
            wasm_bounds_check_generator: None,
            preserve_b3_origins: false,
            proc,
            frame_layout: FrameLayout::default(),
            frame_ranges: Vec::new(),
            frame_marks: std::cell::RefCell::new(FrameMarks::default()),
            stack_check_generator: None,
            forms_of_patches: HashMap::default(),
            origins_of_accesses_that_took_traps: HashMap::default(),
            inst_observer: None,
            number_of_blocks_in_chains: u32::MAX,
            rare_code_start: Label::default(),
            generate_and_allocate_registers: None,
        };
        let mut weak_random = if code.policy.registers.randomizes_register_order {
            Some(WeakRandom::new(code.policy.registers.register_order_seed.unwrap_or(0x9e3779b9)))
        } else {
            None
        };
        for_each_bank(|bank| {
            let mut volatile_regs = Vec::new();
            let mut full_callee_save_regs = Vec::new();
            let mut callee_save_regs = Vec::new();
            let mut all = if bank == GP { RegisterSet::all_gprs() } else { RegisterSet::all_fprs() };
            all.exclude(&RegisterSet::stack_registers());
            all.exclude(&RegisterSet::reserved_hardware_registers());
            let mut callee_save = RegisterSet::callee_save_registers();
            callee_save.exclude(&code.policy.registers.unsaved_callee_saves);
            callee_save.merge(&code.policy.registers.saved_by_callee);
            all.for_each(|reg| {
                if !callee_save.contains(reg, IGNORE_VECTORS) {
                    volatile_regs.push(reg);
                }
                if callee_save.contains(reg, conservative_width(reg.bank())) {
                    full_callee_save_regs.push(reg);
                } else if callee_save.contains(reg, conservative_width_without_vectors(reg.bank())) {
                    callee_save_regs.push(reg);
                }
            });
            let mut result = volatile_regs;
            result.extend(full_callee_save_regs);
            result.extend(callee_save_regs);
            if let Some(random) = weak_random.as_mut() {
                let mut i = result.len();
                while i > 1 {
                    let j = random.get_u32_below(i as u32) as usize;
                    i -= 1;
                    result.swap(i, j);
                }
            }
            code.set_regs_in_priority_order(bank, result);
        });
        code.pinned_regs.add(FRAME_POINTER_REGISTER.into(), IGNORE_VECTORS);
        code.order_registers_clobbered_at_suspensions_last();
        let num_entrypoints = code.proc.num_entrypoints();
        code.set_num_entrypoints(num_entrypoints);
        code
    }

    pub fn regs_in_priority_order(&self, bank: Bank) -> &[Reg] {
        match bank {
            GP => &self.gp_regs_in_priority_order,
            FP => &self.fp_regs_in_priority_order,
        }
    }

    pub fn set_regs_in_priority_order(&mut self, bank: Bank, regs: Vec<Reg>) {
        match bank {
            GP => self.gp_regs_in_priority_order = regs,
            FP => self.fp_regs_in_priority_order = regs,
        }
        self.mutable_regs = RegisterSet::default();
        for r in self.gp_regs_in_priority_order.iter().chain(self.fp_regs_in_priority_order.iter()) {
            self.mutable_regs.add(*r, IGNORE_VECTORS);
        }
    }

    fn order_registers_clobbered_at_suspensions_last(&mut self) {
        let registers = self.policy.registers.callee_saves_clobbered_at_suspensions;
        if registers.is_empty() {
            return;
        }
        let mut order = Vec::new();
        let mut clobbered = Vec::new();
        for &reg in &self.gp_regs_in_priority_order {
            if registers.contains(reg, IGNORE_VECTORS) {
                clobbered.push(reg);
            } else {
                order.push(reg);
            }
        }
        clobbered.sort_by(|a, b| b.index().cmp(&a.index()));
        order.extend(clobbered);
        self.set_regs_in_priority_order(GP, order);
    }

    pub fn mutable_regs(&self) -> RegisterSet {
        self.mutable_regs.include_whole_register_width()
    }

    pub fn mutable_gprs(&self) -> RegisterSet {
        let mut r = self.mutable_regs;
        r.filter(&RegisterSet::all_gprs());
        r
    }

    pub fn is_pinned(&self, reg: Reg) -> bool {
        self.pinned_regs.contains(reg, IGNORE_VECTORS)
    }

    pub fn pinned_registers(&self) -> RegisterSet {
        self.pinned_regs
    }

    pub fn pin_register(&mut self, reg: Reg) {
        let bank = reg.bank();
        let mut regs = self.regs_in_priority_order(bank).to_vec();
        regs.retain(|&r| r != reg);
        self.set_regs_in_priority_order(bank, regs);
        self.pinned_regs.add(reg, IGNORE_VECTORS);
    }

    pub fn set_opt_level(&mut self, level: u32) {
        self.opt_level = level;
    }

    pub fn opt_level(&self) -> u32 {
        self.opt_level
    }

    pub fn needs_used_registers(&self) -> bool {
        self.needs_used_registers
    }

    pub fn set_needs_used_registers(&mut self, value: bool) {
        self.needs_used_registers = value;
    }

    pub fn uses_simd(&self) -> bool {
        self.uses_simd
    }

    pub fn set_uses_simd(&mut self, value: bool) {
        self.uses_simd = value;
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    pub fn target_features(&self) -> CpuFeatureSet {
        self.target_features
    }

    pub fn add_block(&mut self, frequency: f64) -> BlockId {
        let id = BlockId(self.block_storage.len() as u32);
        let index = self.blocks.len() as u32;
        self.block_storage.push(BasicBlock::new(id, index, frequency));
        self.blocks.push(Some(id));
        id
    }

    pub fn block(&self, id: BlockId) -> &BasicBlock {
        &self.block_storage[id.0 as usize]
    }

    pub fn block_mut(&mut self, id: BlockId) -> &mut BasicBlock {
        &mut self.block_storage[id.0 as usize]
    }

    pub fn block_storage_size(&self) -> usize {
        self.block_storage.len()
    }

    pub fn size(&self) -> usize {
        self.blocks.len()
    }

    pub fn at(&self, index: usize) -> Option<BlockId> {
        self.blocks[index]
    }

    pub fn block_list(&mut self) -> &mut Vec<Option<BlockId>> {
        &mut self.blocks
    }

    pub fn blocks(&self) -> Vec<BlockId> {
        self.blocks.iter().flatten().copied().collect()
    }

    pub fn adopt_block_order(&mut self, order: &[BlockId]) {
        self.blocks.clear();
        for (i, &b) in order.iter().enumerate() {
            self.block_storage[b.0 as usize].index = i as u32;
            self.blocks.push(Some(b));
        }
    }

    pub fn find_first_block_index(&self, mut index: usize) -> usize {
        while index < self.size() && self.blocks[index].is_none() {
            index += 1;
        }
        index
    }

    pub fn find_next_block_index(&self, index: usize) -> usize {
        self.find_first_block_index(index + 1)
    }

    pub fn find_next_block(&self, block: BlockId) -> Option<BlockId> {
        let index = self.find_next_block_index(self.block(block).index as usize);
        if index < self.size() {
            self.blocks[index]
        } else {
            None
        }
    }

    pub fn add_stack_slot(&mut self, byte_size: u64, kind: StackSlotKind) -> StackSlotId {
        let index = self.stack_slots.len() as u32;
        self.stack_slots.push(StackSlot::new(byte_size, kind, index));
        if self.stack_is_allocated {
            let alignment = self.stack_slots[index as usize].alignment() as u64;
            let extent = round_up_to_multiple_of(alignment, (self.frame_size - stack_adjustment_for_alignment()) as u64 + byte_size);
            self.stack_slots[index as usize].set_offset_from_fp(-(extent as isize));
            self.set_frame_size(round_up_to_multiple_of(STACK_ALIGNMENT_BYTES as u64, extent) as u32 + stack_adjustment_for_alignment());
        }
        StackSlotId(index)
    }

    pub fn stack_slot(&self, id: StackSlotId) -> &StackSlot {
        &self.stack_slots[id.0 as usize]
    }

    pub fn stack_slot_mut(&mut self, id: StackSlotId) -> &mut StackSlot {
        &mut self.stack_slots[id.0 as usize]
    }

    pub fn stack_slots(&self) -> &[StackSlot] {
        &self.stack_slots
    }

    pub fn stack_slots_mut(&mut self) -> &mut Vec<StackSlot> {
        &mut self.stack_slots
    }

    pub fn add_special(&mut self, special: Box<dyn Special>) -> *const Box<dyn Special> {
        let boxed = Box::new(special);
        let ptr: *const Box<dyn Special> = &*boxed;
        self.specials.push(boxed);
        ptr
    }

    pub fn specials(&self) -> impl Iterator<Item = &dyn Special> {
        self.specials.iter().map(|b| &***b)
    }

    pub fn c_call_special(&mut self) -> *const Box<dyn Special> {
        if let Some(p) = self.c_call_special {
            return p;
        }
        let proc: *const dyn Procedure = &*self.proc;
        let p = self.add_special(Box::new(CCallSpecial::with_procedure(self.uses_simd, proc)));
        self.c_call_special = Some(p);
        p
    }

    pub fn direct_c_call_special(&mut self, symbol: crate::masm::Symbol, addend: i64) -> *const Box<dyn Special> {
        if let Some(&p) = self.direct_c_call_specials.get(&(symbol.0, addend)) {
            return p;
        }
        let proc: *const dyn Procedure = &*self.proc;
        let p = self.add_special(Box::new(CCallSpecial::with_procedure(self.uses_simd, proc).with_direct_callee(symbol, addend)));
        self.direct_c_call_specials.insert((symbol.0, addend), p);
        p
    }

    pub fn new_tmp(&mut self, bank: Bank) -> Tmp {
        match bank {
            GP => {
                self.num_gp_tmps += 1;
                Tmp::gp_tmp_for_index(self.num_gp_tmps - 1)
            }
            FP => {
                self.num_fp_tmps += 1;
                Tmp::fp_tmp_for_index(self.num_fp_tmps - 1)
            }
        }
    }

    pub fn num_tmps(&self, bank: Bank) -> u32 {
        match bank {
            GP => self.num_gp_tmps,
            FP => self.num_fp_tmps,
        }
    }

    pub fn for_each_tmp(&self, mut f: impl FnMut(Tmp)) {
        for_each_bank(|bank| {
            for i in 0..self.num_tmps(bank) {
                f(Tmp::tmp_for_index(bank, i));
            }
        });
    }

    pub fn absolute_index_end(&self, bank: Bank) -> u32 {
        Tmp::absolute_index_end(self.num_tmps(bank), bank)
    }

    pub fn call_arg_area_size_in_bytes(&self) -> u32 {
        self.call_arg_area_size
    }

    pub fn request_call_arg_area_size_in_bytes(&mut self, size: u32) {
        self.call_arg_area_size =
            self.call_arg_area_size.max(round_up_to_multiple_of(STACK_ALIGNMENT_BYTES as u64, size as u64) as u32);
    }

    pub fn frame_size(&self) -> u32 {
        self.frame_size
    }

    pub fn set_frame_size(&mut self, frame_size: u32) {
        debug_assert!((frame_size + CALLER_FRAME_AND_PC_SIZE) % STACK_ALIGNMENT_BYTES == 0);
        self.frame_size = frame_size;
    }

    pub fn num_entrypoints(&self) -> usize {
        self.entrypoints.len()
    }

    pub fn entrypoints(&self) -> &[FrequentedBlock] {
        &self.entrypoints
    }

    pub fn entrypoint(&self, index: usize) -> FrequentedBlock {
        self.entrypoints[index]
    }

    pub fn is_entrypoint(&self, block: BlockId) -> bool {
        if self.entrypoints.is_empty() {
            return self.block(block).index == 0;
        }
        self.entrypoints.iter().any(|e| e.block == block)
    }

    pub fn entrypoint_index(&self, block: BlockId) -> Option<usize> {
        assert!(!self.entrypoints.is_empty());
        self.entrypoints.iter().position(|e| e.block == block)
    }

    pub fn set_prologue_for_entrypoint(&mut self, index: usize, generator: PrologueGenerator) {
        self.prologue_generators[index] = generator;
    }

    pub fn prologue_generator_for_entrypoint(&self, index: usize) -> PrologueGenerator {
        self.prologue_generators[index].clone()
    }

    pub fn set_num_entrypoints(&mut self, num: usize) {
        self.prologue_generators = vec![self.default_prologue_generator.clone(); num];
    }

    pub fn num_prologue_generators(&self) -> usize {
        self.prologue_generators.len()
    }

    pub fn set_entrypoints(&mut self, entrypoints: Vec<FrequentedBlock>) {
        self.entrypoints = entrypoints;
        assert_eq!(self.entrypoints.len(), self.prologue_generators.len());
    }

    pub fn entrypoint_label(&self, index: usize) -> Label {
        self.entrypoint_labels[index]
    }

    pub fn set_entrypoint_labels(&mut self, labels: Vec<Label>) {
        self.entrypoint_labels = labels;
        assert_eq!(self.entrypoint_labels.len(), self.prologue_generators.len());
    }

    pub fn set_stack_is_allocated(&mut self, value: bool) {
        self.stack_is_allocated = value;
    }

    pub fn stack_is_allocated(&self) -> bool {
        self.stack_is_allocated
    }

    pub fn set_callee_save_register_at_offset_list(&mut self, list: RegisterAtOffsetList, slot: Option<StackSlotId>) {
        for r in list.iter() {
            self.callee_save_registers.add(r.reg(), r.width());
        }
        self.uncorrected_callee_save_register_at_offset_list = list;
        self.callee_save_stack_slot = slot;
    }

    pub fn callee_save_register_at_offset_list(&self) -> RegisterAtOffsetList {
        let mut result = self.uncorrected_callee_save_register_at_offset_list.clone();
        if let Some(slot) = self.callee_save_stack_slot {
            let slot = self.stack_slot(slot);
            result.adjust_offsets(slot.byte_size() as isize + slot.offset_from_fp());
        }
        result
    }

    pub fn callee_save_registers(&self) -> RegisterSet {
        self.callee_save_registers
    }

    pub fn callee_save_stack_slot(&self) -> Option<StackSlotId> {
        self.callee_save_stack_slot
    }

    pub fn reset_reachability(&mut self) {
        let mut roots: Vec<BlockId> = Vec::new();
        if self.entrypoints.is_empty() {
            if let Some(Some(b)) = self.blocks.first() {
                roots.push(*b);
            }
        } else {
            roots.extend(self.entrypoints.iter().map(|e| e.block));
        }
        for b in self.blocks.iter().flatten() {
            self.block_storage[b.0 as usize].predecessors.clear();
        }
        let mut reachable = vec![false; self.block_storage.len()];
        let mut worklist = roots.clone();
        for r in &roots {
            reachable[r.0 as usize] = true;
        }
        while let Some(b) = worklist.pop() {
            let succs: Vec<BlockId> = self.block(b).successor_blocks().collect();
            for s in succs {
                self.block_mut(s).add_predecessor(b);
                if !reachable[s.0 as usize] {
                    reachable[s.0 as usize] = true;
                    worklist.push(s);
                }
            }
        }
        for i in 0..self.blocks.len() {
            if let Some(b) = self.blocks[i] {
                if !reachable[b.0 as usize] && !self.is_entrypoint(b) {
                    self.blocks[i] = None;
                }
            }
        }
    }

    pub fn add_fast_tmp(&mut self, tmp: Tmp) {
        if !self.fast_tmps.contains(&tmp) {
            self.fast_tmps.push(tmp);
        }
    }

    pub fn for_each_fast_tmp(&self, mut f: impl FnMut(Tmp)) {
        for &t in &self.fast_tmps {
            f(t);
        }
    }

    pub fn set_generate_and_allocate_registers(
        &mut self,
        g: Box<crate::allocate_registers_and_stack_and_generate_code::GenerateAndAllocateRegisters>,
    ) {
        self.generate_and_allocate_registers = Some(g);
    }

    pub fn take_generate_and_allocate_registers(
        &mut self,
    ) -> Option<Box<crate::allocate_registers_and_stack_and_generate_code::GenerateAndAllocateRegisters>> {
        self.generate_and_allocate_registers.take()
    }

    pub fn set_last_phase_name(&mut self, name: &'static str) {
        self.last_phase_name = name;
    }

    pub fn last_phase_name(&self) -> &'static str {
        self.last_phase_name
    }

    pub fn set_wasm_bounds_check_generator(&mut self, generator: Option<WasmBoundsCheckGenerator>) {
        self.wasm_bounds_check_generator = generator;
    }

    pub fn wasm_bounds_check_generator(&self) -> Option<WasmBoundsCheckGenerator> {
        self.wasm_bounds_check_generator.clone()
    }

    pub fn should_preserve_b3_origins(&self) -> bool {
        self.preserve_b3_origins
    }

    pub fn force_preservation_of_b3_origins(&mut self) {
        self.preserve_b3_origins = true;
    }

    pub fn emit_default_prologue(&self, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) {
        default_prologue_generator(jit, context)
    }

    pub fn proc(&self) -> &dyn Procedure {
        &*self.proc
    }

    pub fn proc_mut(&mut self) -> &mut dyn Procedure {
        &mut *self.proc
    }

    pub fn unsaved_callee_saves(&self) -> &RegisterSet {
        &self.policy.registers.unsaved_callee_saves
    }

    pub fn callee_saves_clobbered_at_suspensions(&self) -> &RegisterSet {
        &self.policy.registers.callee_saves_clobbered_at_suspensions
    }

    pub fn frame_layout(&self) -> &FrameLayout {
        &self.frame_layout
    }

    pub fn set_frame_layout(&mut self, layout: FrameLayout) {
        self.frame_layout = layout;
    }

    pub fn bytes_below_frame_record(&self) -> u32 {
        self.frame_size() - self.frame_layout.bytes_above_frame_record
    }

    pub fn address_in_frame(&self, offset_from_fp: isize) -> Address {
        if self.frame_layout.has_frame_record {
            return Address::new(FRAME_POINTER_REGISTER, i32::try_from(offset_from_fp).unwrap());
        }
        Address::new(STACK_POINTER_REGISTER, i32::try_from(offset_from_fp + self.bytes_below_frame_record() as isize).unwrap())
    }

    pub fn frame_ranges(&self) -> &[FrameRange] {
        &self.frame_ranges
    }

    pub fn set_frame_ranges(&mut self, ranges: Vec<FrameRange>) {
        self.frame_ranges = ranges;
    }

    pub fn frame_marks(&self) -> FrameMarks {
        self.frame_marks.borrow().clone()
    }

    pub fn note_frame_setup(&self, marks: Option<FrameSetupMarks>) {
        self.frame_marks.borrow_mut().setups.push(marks);
    }

    pub fn note_epilogue(&self, popped: Label, end: Option<Label>) {
        self.frame_marks.borrow_mut().epilogues.push((popped, end));
    }

    pub fn set_stack_check_generator(&mut self, generator: Option<StackCheckGenerator>) {
        self.stack_check_generator = generator;
    }

    pub fn stack_check_generator(&self) -> Option<StackCheckGenerator> {
        self.stack_check_generator.clone()
    }

    pub fn forms_of_patch(&self, origin: Origin) -> Option<&FormsOfPatch> {
        self.forms_of_patches.get(&origin)
    }

    pub fn forms_of_patches(&mut self) -> &mut HashMap<Origin, FormsOfPatch> {
        &mut self.forms_of_patches
    }

    pub fn keep_origin_of_access_that_takes_trap(&mut self, trap: Origin, access: Origin) {
        let entry = self.origins_of_accesses_that_took_traps.entry(trap).or_insert(access);
        if *entry != access {
            *entry = Origin::default();
        }
    }

    pub fn origin_of_access_that_took_trap(&self, trap: Origin) -> Origin {
        self.origins_of_accesses_that_took_traps.get(&trap).copied().unwrap_or_default()
    }

    pub fn set_inst_observer(&mut self, observer: Option<Box<dyn InstObserver>>) {
        self.inst_observer = observer;
    }

    pub fn inst_observer(&mut self) -> Option<&mut (dyn InstObserver + 'static)> {
        self.inst_observer.as_deref_mut()
    }

    pub fn set_number_of_blocks_in_chains(&mut self, number: u32) {
        self.number_of_blocks_in_chains = number;
    }

    pub fn number_of_blocks_in_chains(&self) -> u32 {
        self.number_of_blocks_in_chains
    }

    pub fn record_rare_code_start(&mut self, label: Label) {
        self.rare_code_start = label;
    }

    pub fn rare_code_start(&self) -> Label {
        self.rare_code_start
    }

    pub fn emit_epilogue(&self, jit: &mut dyn MacroAssembler) {
        assert!(!self.policy.frame.emits_frame);
        if self.frame_size() != 0 {
            jit.emit_restore(&self.callee_save_register_at_offset_list());
            jit.emit_function_epilogue();
        } else {
            jit.emit_function_epilogue_with_empty_frame();
        }
        let popped = jit.label_ignoring_watchpoints();
        jit.ret();
        self.note_epilogue(popped, Some(jit.label_ignoring_watchpoints()));
    }

    pub fn js_hash(&self) -> u32 {
        let mut result: u32 = 0;
        for b in self.blocks() {
            result = result.wrapping_mul(1000001);
            for inst in &self.block(b).insts {
                result = result.wrapping_mul(97).wrapping_add(inst.js_hash());
            }
            for s in self.block(b).successor_blocks() {
                result = result.wrapping_mul(7).wrapping_add(self.block(s).index);
            }
        }
        for slot in &self.stack_slots {
            result = result.wrapping_mul(101).wrapping_add(slot.js_hash());
        }
        result
    }
}

impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.entrypoints.is_empty() {
            let e: Vec<u32> = self.entrypoints.iter().map(|e| self.block(e.block).index).collect();
            writeln!(f, "Air Entrypoints: {e:?}")?;
        }
        for b in self.blocks() {
            let block = self.block(b);
            write!(f, "BB#{}: ; frequency = {}", block.index, block.frequency)?;
            if !block.predecessors.is_empty() {
                let p: Vec<String> = block.predecessors.iter().map(|p| format!("#{}", self.block(*p).index)).collect();
                write!(f, "\n  Predecessors: {}", p.join(", "))?;
            }
            writeln!(f)?;
            for inst in &block.insts {
                writeln!(f, "    {inst:?}")?;
            }
            if !block.successors.is_empty() {
                let s: Vec<String> = block
                    .successors
                    .iter()
                    .map(|s| format!("#{}{}", self.block(s.block).index, if s.is_rare() { "/Rare" } else { "" }))
                    .collect();
                writeln!(f, "  Successors: {}", s.join(", "))?;
            }
        }
        if !self.stack_slots.is_empty() {
            writeln!(f, "Air Stack slots:")?;
            for slot in &self.stack_slots {
                writeln!(f, "    {slot}")?;
            }
        }
        if self.frame_size != 0 || self.stack_is_allocated {
            writeln!(f, "Air Frame size: {}{}", self.frame_size, if self.stack_is_allocated { " (Allocated)" } else { "" })?;
        }
        if self.call_arg_area_size != 0 {
            writeln!(f, "Air Call arg area size: {}", self.call_arg_area_size)?;
        }
        Ok(())
    }
}
