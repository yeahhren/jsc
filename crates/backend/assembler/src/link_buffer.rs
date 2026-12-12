// Ported from JavaScriptCore assembler/LinkBuffer.h and LinkBuffer.cpp, BSD-2-Clause, Copyright Apple Inc.

use std::marker::PhantomData;

use crate::abstract_masm::{Call, ConvertibleLoadLabel, DataLabel32, DataLabelCompact, DataLabelPtr, Jump, JumpList, Label, PatchableJump};
use crate::buffer::AssemblerLabel;
use crate::code_location::{
    CodeLocationCall, CodeLocationConvertibleLoad, CodeLocationDataLabel32, CodeLocationDataLabelCompact, CodeLocationDataLabelPtr,
    CodeLocationLabel, CodeLocationNearCall, CodePtr, MacroAssemblerCodeRef, NearCallMode,
};
use crate::executable::{flush_instruction_cache, ExecutableMemory};
use crate::relocation::{
    LinkFailure, LinkedSite, LocalFixup, ObjectRelocationKind, RelocatableCode, Relocation, RelocationKind, Symbol,
};

#[derive(Clone, Debug, Default)]
pub struct LinkedCode {
    pub bytes: Vec<u8>,
    pub shifts: Vec<(u32, u32)>,
    pub branch_out_of_reach: bool,
}

impl LinkedCode {
    pub fn apply_offset(&self, offset: u32) -> u32 {
        if self.shifts.is_empty() {
            return offset;
        }
        let idx = self.shifts.partition_point(|&(from, _)| from <= offset);
        if idx == 0 {
            offset
        } else {
            offset.wrapping_sub(self.shifts[idx - 1].1)
        }
    }
}

pub trait Linker {
    fn is_object(&self) -> bool;
    fn code_address(&self) -> usize;
    fn code_size(&self) -> usize;
    fn offset_of(&self, label: Label) -> u32;
    fn location_of(&self, label: Label) -> usize;
    fn link_call_to_address(&mut self, call: Call, target: usize);
    fn link_call_to_symbol(&mut self, call: Call, symbol: Symbol, addend: i64);
    fn link_jump_to_symbol(&mut self, jump: Jump, symbol: Symbol, addend: i64);
    fn patch(&mut self, label: DataLabelPtr, value: usize);
    fn patch_with_label(&mut self, label: DataLabelPtr, value: Label);
    fn patch_with_symbol(&mut self, label: DataLabelPtr, symbol: Symbol, addend: i64);
    fn link_relocation_to_symbol(&mut self, site: Label, kind: RelocationKind, symbol: Symbol, addend: i64);
    fn link_relocation(&mut self, site: Label, kind: RelocationKind, target: Label) -> bool;
}

pub type LinkTask = std::sync::Arc<dyn Fn(&mut dyn Linker) + Send + Sync>;

#[derive(Clone, Default)]
pub struct LinkTasks(pub Vec<LinkTask>);

impl std::fmt::Debug for LinkTasks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LinkTasks({})", self.0.len())
    }
}

pub trait LinkableMacroAssembler {
    fn take_linked_code(&mut self) -> LinkedCode;

    fn take_link_tasks(&mut self) -> Vec<LinkTask> {
        Vec::new()
    }

    unsafe fn link_jump_raw(code: *mut u8, jump: Jump, target: *const u8);

    unsafe fn link_call_raw(code: *mut u8, call: Call, target: *const u8);

    unsafe fn link_pointer_raw(code: *mut u8, label: AssemblerLabel, value: usize);

    fn call_object_relocations(call: Call, out: &mut Vec<(u32, ObjectRelocationKind)>);

    fn jump_object_relocations(jump: Jump, out: &mut Vec<(u32, ObjectRelocationKind)>);

    fn pointer_object_relocations(label: AssemblerLabel, out: &mut Vec<(u32, ObjectRelocationKind)>);

    fn prepare_jump_for_symbol(_code: &mut [u8], _jump: Jump) {}

    fn prepare_call_for_symbol(_code: &mut [u8], _call: Call) {}

    fn prepare_pointer_for_symbol(_code: &mut [u8], _label: AssemblerLabel) {}

    fn prepare_relocation_for_symbol(_kind: RelocationKind, _code: &mut [u8], _site: usize) {}

    fn relocation_size_of(kind: RelocationKind) -> u32;

    fn apply_relocation_in(kind: RelocationKind, code: &mut [u8], site: usize, target: usize) -> bool;

    fn relocation_object_kinds(kind: RelocationKind, site: u32, out: &mut Vec<(u32, ObjectRelocationKind)>);

    fn near_call_return_offset(call: Call) -> u32 {
        call.label.offset()
    }
}

enum Mode {
    Jit,
    Object { storage: Vec<u8>, records: ObjectRecords },
}

#[derive(Default)]
struct ObjectRecords {
    relocations: Vec<Relocation>,
    local_fixups: Vec<LocalFixup>,
    linked_sites: Vec<LinkedSite>,
}

pub struct LinkBuffer<M: LinkableMacroAssembler> {
    code: *mut u8,
    size: usize,
    shifts: LinkedCode,
    mode: Mode,
    did_finalize: bool,
    has_process_address: bool,
    has_branch_out_of_reach: bool,
    _marker: PhantomData<M>,
}

impl<M: LinkableMacroAssembler> LinkBuffer<M> {
    pub fn new_jit(masm: &mut M, memory: &mut ExecutableMemory, offset: usize) -> Result<Self, LinkFailure> {
        let linked = masm.take_linked_code();
        let writable = memory.writable().ok_or(LinkFailure::OutOfMemory)?;
        if offset + linked.bytes.len() > writable.len() {
            return Err(LinkFailure::OutOfMemory);
        }
        let dest = &mut writable[offset..offset + linked.bytes.len()];
        dest.copy_from_slice(&linked.bytes);
        let code = dest.as_mut_ptr();
        let tasks = masm.take_link_tasks();
        Ok(Self::from_parts(code, linked, Mode::Jit).run_link_tasks(tasks))
    }

    pub unsafe fn new_into(masm: &mut M, dest: *mut u8, capacity: usize) -> Result<Self, LinkFailure> {
        let linked = masm.take_linked_code();
        if linked.bytes.len() > capacity {
            return Err(LinkFailure::OutOfMemory);
        }
        std::ptr::copy_nonoverlapping(linked.bytes.as_ptr(), dest, linked.bytes.len());
        let tasks = masm.take_link_tasks();
        Ok(Self::from_parts(dest, linked, Mode::Jit).run_link_tasks(tasks))
    }

    fn run_link_tasks(mut self, tasks: Vec<LinkTask>) -> Self {
        for task in tasks {
            task(&mut self);
        }
        self
    }

    pub fn new_object(masm: &mut M) -> Self {
        let tasks = masm.take_link_tasks();
        Self::new_object_without_tasks(masm).run_link_tasks(tasks)
    }

    fn new_object_without_tasks(masm: &mut M) -> Self {
        let mut linked = masm.take_linked_code();
        let mut storage = std::mem::take(&mut linked.bytes);
        let code = storage.as_mut_ptr();
        let size = storage.len();
        let mut lb = Self::from_parts(code, linked, Mode::Object { storage: Vec::new(), records: ObjectRecords::default() });
        lb.size = size;
        if let Mode::Object { storage: s, .. } = &mut lb.mode {
            *s = storage;
            lb.code = s.as_mut_ptr();
        }
        lb
    }

    fn from_parts(code: *mut u8, linked: LinkedCode, mode: Mode) -> Self {
        let size = linked.bytes.len();
        LinkBuffer {
            code,
            size,
            shifts: LinkedCode { bytes: Vec::new(), shifts: linked.shifts, branch_out_of_reach: false },
            mode,
            did_finalize: false,
            has_process_address: false,
            has_branch_out_of_reach: linked.branch_out_of_reach,
            _marker: PhantomData,
        }
    }

    pub fn is_object(&self) -> bool {
        matches!(self.mode, Mode::Object { .. })
    }

    pub fn did_fail_to_allocate(&self) -> bool {
        self.code.is_null()
    }

    pub fn is_valid(&self) -> bool {
        !self.did_fail_to_allocate()
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn code(&self) -> *mut u8 {
        self.code
    }

    pub fn code_bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.code, self.size) }
    }

    fn code_bytes_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.code, self.size) }
    }

    pub fn has_process_address(&self) -> bool {
        self.has_process_address
    }

    pub fn has_branch_out_of_reach(&self) -> bool {
        self.has_branch_out_of_reach
    }

    fn apply_offset(&self, label: AssemblerLabel) -> AssemblerLabel {
        AssemblerLabel::new(self.shifts.apply_offset(label.offset()))
    }

    fn apply_jump(&self, mut jump: Jump) -> Jump {
        jump.label = self.apply_offset(jump.label);
        jump
    }

    fn apply_call(&self, mut call: Call) -> Call {
        call.label = self.apply_offset(call.label);
        call
    }

    fn note_process_address(&mut self) {
        self.has_process_address = true;
        assert!(!self.is_object(), "process address linked into relocatable code");
    }

    fn records(&mut self) -> &mut ObjectRecords {
        match &mut self.mode {
            Mode::Object { records, .. } => records,
            Mode::Jit => panic!("symbol links need an object-mode LinkBuffer"),
        }
    }

    pub fn link_call(&mut self, call: Call, function: CodePtr) {
        debug_assert!(call.is_flag_set(Call::LINKABLE));
        self.note_process_address();
        let call = self.apply_call(call);
        unsafe { M::link_call_raw(self.code, call, function.data_location()) }
    }

    pub fn link_call_to_label(&mut self, call: Call, label: CodeLocationLabel) {
        self.link_call(call, label.code_ptr());
    }

    pub fn link_jump(&mut self, jump: Jump, label: CodeLocationLabel) {
        self.note_process_address();
        let jump = self.apply_jump(jump);
        unsafe { M::link_jump_raw(self.code, jump, label.data_location()) }
    }

    pub fn link_jump_list(&mut self, list: &JumpList, label: CodeLocationLabel) {
        for j in list.jumps() {
            self.link_jump(*j, label);
        }
    }

    pub fn link_jump_to_local(&mut self, jump: Jump, label: Label) {
        let jump = self.apply_jump(jump);
        let target = self.apply_offset(label.label).offset() as usize;
        unsafe { M::link_jump_raw(self.code, jump, self.code.add(target)) }
    }

    pub fn link_call_to_local(&mut self, call: Call, label: Label) {
        let call = self.apply_call(call);
        let target = self.apply_offset(label.label).offset() as usize;
        unsafe { M::link_call_raw(self.code, call, self.code.add(target)) }
        if !call.is_flag_set(Call::NEAR) && self.is_object() {
            M::prepare_call_for_symbol(self.code_bytes_mut(), call);
            let mut sites = Vec::new();
            M::call_object_relocations(call, &mut sites);
            self.record_local_fixups(sites, target as u32);
        }
    }

    fn record_local_fixups(&mut self, sites: Vec<(u32, ObjectRelocationKind)>, target_offset: u32) {
        if let Mode::Object { records, .. } = &mut self.mode {
            for (offset, kind) in sites {
                records.local_fixups.push(LocalFixup { offset, kind, target_offset });
            }
        }
    }

    pub fn patch(&mut self, label: DataLabelPtr, value: usize) {
        self.note_process_address();
        let target = self.apply_offset(label.label);
        unsafe { M::link_pointer_raw(self.code, target, value) }
    }

    pub fn patch_with_label(&mut self, label: DataLabelPtr, value: Label) {
        let target = self.apply_offset(label.label);
        let to = self.apply_offset(value.label).offset();
        let address = self.code as usize + to as usize;
        unsafe { M::link_pointer_raw(self.code, target, address) }
        if self.is_object() {
            M::prepare_pointer_for_symbol(self.code_bytes_mut(), target);
            let mut sites = Vec::new();
            M::pointer_object_relocations(target, &mut sites);
            self.record_local_fixups(sites, to);
        }
    }

    pub fn link_call_to_symbol(&mut self, call: Call, symbol: Symbol, addend: i64) {
        let call = self.apply_call(call);
        M::prepare_call_for_symbol(self.code_bytes_mut(), call);
        let mut sites = Vec::new();
        M::call_object_relocations(call, &mut sites);
        let records = self.records();
        for (offset, kind) in sites {
            records.relocations.push(Relocation { offset, kind, symbol, addend });
        }
    }

    pub fn link_jump_to_symbol(&mut self, jump: Jump, symbol: Symbol, addend: i64) {
        let jump = self.apply_jump(jump);
        M::prepare_jump_for_symbol(self.code_bytes_mut(), jump);
        let mut sites = Vec::new();
        M::jump_object_relocations(jump, &mut sites);
        let records = self.records();
        for (offset, kind) in sites {
            records.relocations.push(Relocation { offset, kind, symbol, addend });
        }
    }

    pub fn patch_with_symbol(&mut self, label: DataLabelPtr, symbol: Symbol, addend: i64) {
        let target = self.apply_offset(label.label);
        M::prepare_pointer_for_symbol(self.code_bytes_mut(), target);
        let mut sites = Vec::new();
        M::pointer_object_relocations(target, &mut sites);
        let records = self.records();
        for (offset, kind) in sites {
            records.relocations.push(Relocation { offset, kind, symbol, addend });
        }
    }

    pub fn link_relocation_to_symbol(&mut self, site: Label, kind: RelocationKind, symbol: Symbol, addend: i64) {
        let site = self.apply_offset(site.label).offset();
        M::prepare_relocation_for_symbol(kind, self.code_bytes_mut(), site as usize);
        let mut sites = Vec::new();
        M::relocation_object_kinds(kind, site, &mut sites);
        let records = self.records();
        for (offset, kind) in sites {
            records.relocations.push(Relocation { offset, kind, symbol, addend });
        }
    }

    pub fn record_relocation(&mut self, offset: u32, kind: ObjectRelocationKind, symbol: Symbol, addend: i64) {
        self.records().relocations.push(Relocation { offset, kind, symbol, addend });
    }

    #[must_use]
    pub fn link(&mut self, site: Label, kind: RelocationKind, target: Label) -> bool {
        let site = self.apply_offset(site.label).offset() as usize;
        let target = self.apply_offset(target.label).offset() as usize;
        let ok = M::apply_relocation_in(kind, self.code_bytes_mut(), site, target);
        if !ok {
            self.has_branch_out_of_reach = true;
            return false;
        }
        if let Mode::Object { records, .. } = &mut self.mode {
            records.linked_sites.push(LinkedSite { offset: site as u32, target: target as u32, kind });
        }
        true
    }

    pub fn entrypoint(&self) -> CodeLocationLabel {
        CodeLocationLabel::new(self.code)
    }

    fn location(&self, label: AssemblerLabel) -> *const u8 {
        unsafe { self.code.add(self.apply_offset(label).offset() as usize) }
    }

    pub fn location_of_call(&self, call: Call) -> CodeLocationCall {
        CodeLocationCall::new(self.location(call.label))
    }

    pub fn location_of_near_call(&self, call: Call) -> (CodeLocationNearCall, NearCallMode) {
        let mode = if call.is_flag_set(Call::TAIL) { NearCallMode::Tail } else { NearCallMode::Regular };
        (CodeLocationNearCall::new(self.location(call.label)), mode)
    }

    pub fn location_of_patchable_jump(&self, jump: PatchableJump) -> CodeLocationLabel {
        CodeLocationLabel::new(self.location(jump.jump.label))
    }

    pub fn location_of(&self, label: Label) -> CodeLocationLabel {
        CodeLocationLabel::new(self.location(label.label))
    }

    pub fn location_of_data_label_ptr(&self, label: DataLabelPtr) -> CodeLocationDataLabelPtr {
        CodeLocationDataLabelPtr::new(self.location(label.label))
    }

    pub fn location_of_data_label32(&self, label: DataLabel32) -> CodeLocationDataLabel32 {
        CodeLocationDataLabel32::new(self.location(label.label))
    }

    pub fn location_of_data_label_compact(&self, label: DataLabelCompact) -> CodeLocationDataLabelCompact {
        CodeLocationDataLabelCompact::new(self.location(label.label))
    }

    pub fn location_of_convertible_load(&self, label: ConvertibleLoadLabel) -> CodeLocationConvertibleLoad {
        CodeLocationConvertibleLoad::new(self.location(label.label))
    }

    pub fn return_address_offset(&self, call: Call) -> u32 {
        M::near_call_return_offset(self.apply_call(call))
    }

    pub fn offset_of(&self, label: Label) -> u32 {
        self.apply_offset(label.label).offset()
    }

    pub fn offset_of_patchable_jump(&self, jump: PatchableJump) -> u32 {
        self.apply_offset(jump.jump.label).offset()
    }

    pub fn offset_of_assembler_label(&self, label: AssemblerLabel) -> u32 {
        self.apply_offset(label).offset()
    }

    pub fn trampoline_at(&self, label: Label) -> CodePtr {
        CodePtr::from_ptr(self.location(label.label))
    }

    pub fn finalize_code(mut self) -> MacroAssemblerCodeRef {
        assert!(!self.is_object());
        self.did_finalize = true;
        flush_instruction_cache(self.code, self.size);
        MacroAssemblerCodeRef { code: CodePtr::from_ptr(self.code), size: self.size }
    }

    pub fn finalize_code_without_disassembly(self, _name: &str) -> MacroAssemblerCodeRef {
        self.finalize_code()
    }

    pub fn finalize_object(mut self) -> RelocatableCode {
        self.did_finalize = true;
        let size = self.size;
        match std::mem::replace(&mut self.mode, Mode::Jit) {
            Mode::Object { mut storage, records } => {
                storage.truncate(size);
                RelocatableCode {
                    bytes: storage,
                    relocations: records.relocations,
                    local_fixups: records.local_fixups,
                    linked_sites: records.linked_sites,
                }
            }
            Mode::Jit => panic!("finalize_object on a JIT LinkBuffer"),
        }
    }
}

impl<M: LinkableMacroAssembler> Linker for LinkBuffer<M> {
    fn is_object(&self) -> bool {
        LinkBuffer::is_object(self)
    }

    fn code_address(&self) -> usize {
        self.code as usize
    }

    fn code_size(&self) -> usize {
        self.size
    }

    fn offset_of(&self, label: Label) -> u32 {
        LinkBuffer::offset_of(self, label)
    }

    fn location_of(&self, label: Label) -> usize {
        self.location(label.label) as usize
    }

    fn link_call_to_address(&mut self, call: Call, target: usize) {
        LinkBuffer::link_call(self, call, CodePtr::from_ptr(target as *const u8))
    }

    fn link_call_to_symbol(&mut self, call: Call, symbol: Symbol, addend: i64) {
        LinkBuffer::link_call_to_symbol(self, call, symbol, addend)
    }

    fn link_jump_to_symbol(&mut self, jump: Jump, symbol: Symbol, addend: i64) {
        LinkBuffer::link_jump_to_symbol(self, jump, symbol, addend)
    }

    fn patch(&mut self, label: DataLabelPtr, value: usize) {
        LinkBuffer::patch(self, label, value)
    }

    fn patch_with_label(&mut self, label: DataLabelPtr, value: Label) {
        LinkBuffer::patch_with_label(self, label, value)
    }

    fn patch_with_symbol(&mut self, label: DataLabelPtr, symbol: Symbol, addend: i64) {
        LinkBuffer::patch_with_symbol(self, label, symbol, addend)
    }

    fn link_relocation_to_symbol(&mut self, site: Label, kind: RelocationKind, symbol: Symbol, addend: i64) {
        LinkBuffer::link_relocation_to_symbol(self, site, kind, symbol, addend)
    }

    fn link_relocation(&mut self, site: Label, kind: RelocationKind, target: Label) -> bool {
        LinkBuffer::link(self, site, kind, target)
    }
}
