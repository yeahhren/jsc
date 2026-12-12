// Ported from JavaScriptCore b3/air/AirFrameEmission.h and AirFrameEmission.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::arg::Arg;
use crate::basic_block::BlockId;
use crate::code::{Code, FrameSave, FrameSetupMarks, StackCheckSite};
use crate::frame_layout::{CalleeSaveForm, SlotArea};
use crate::generation_context::GenerationContext;
use crate::inst::Inst;
use crate::limits::MAX_FRAME_SIZE_WITH_PUSHED_REGISTERS;
use crate::masm::{Address, MacroAssembler, TrustedImm32};
use crate::opcode::{is_return, Opcode};
use crate::reg::{x86, GPRInfo, GPRReg, RegisterAtOffsetList, FRAME_POINTER_REGISTER, IGNORE_VECTORS, STACK_POINTER_REGISTER};

const CPU_REGISTER_BYTES: u32 = 8;

pub fn register_dead_at_returns() -> GPRReg {
    GPRInfo::ARGUMENT_GPRS[3]
}

const SCRATCH_REGISTER: GPRReg = x86::R11;

fn emit_stack_check(jit: &mut dyn MacroAssembler, context: &mut GenerationContext, bytes_allocated: u32, bytes_below: u32) {
    if let Some(generator) = context.code().stack_check_generator() {
        generator(
            jit,
            context,
            &StackCheckSite {
                bytes_allocated_below_frame_record: bytes_allocated,
                bytes_below_frame_record: bytes_below,
                bytes_allocated_below_return_address: 0,
                bytes_left_to_allocate: 0,
            },
        );
    }
}

fn number_of_scratch_registers(enter_frame: &Inst) -> usize {
    enter_frame.args[0].value() as usize
}

fn push_callee_saves(jit: &mut dyn MacroAssembler, list: &RegisterAtOffsetList) {
    let entries: Vec<_> = list.iter().copied().collect();
    for entry in entries.iter().rev() {
        jit.push_reg(entry.reg().gpr());
    }
}

fn push_callee_saves_marked(jit: &mut dyn MacroAssembler, list: &RegisterAtOffsetList, marks: &mut FrameSetupMarks) {
    let entries: Vec<_> = list.iter().copied().collect();
    for entry in entries.iter().rev() {
        jit.push_reg(entry.reg().gpr());
        marks.saves.push(FrameSave { save: *entry, pushed: true, end: jit.label_ignoring_watchpoints() });
    }
}

fn pop_callee_saves(jit: &mut dyn MacroAssembler, list: &RegisterAtOffsetList) {
    for entry in list.iter() {
        jit.pop_reg(entry.reg().gpr());
    }
}

fn bytes_below_return_address(code: &Code) -> u32 {
    code.frame_size() + CPU_REGISTER_BYTES
}

fn allocate_on_stack(jit: &mut dyn MacroAssembler, bytes: u32) {
    if bytes == CPU_REGISTER_BYTES {
        jit.push_reg(crate::reg::FRAME_POINTER_REGISTER);
    } else if bytes != 0 {
        jit.sub_ptr_imm(TrustedImm32(bytes as i32), STACK_POINTER_REGISTER);
    }
}

fn release_on_stack(jit: &mut dyn MacroAssembler, bytes: u32, dead_register: Option<GPRReg>) {
    if bytes == CPU_REGISTER_BYTES && dead_register.is_some() {
        jit.pop_reg(dead_register.unwrap());
    } else if bytes != 0 {
        jit.add_ptr_imm(TrustedImm32(bytes as i32), STACK_POINTER_REGISTER);
    }
}

const MAX_WORDS_WALKED: usize = MAX_FRAME_SIZE_WITH_PUSHED_REGISTERS as usize / CPU_REGISTER_BYTES as usize + 1;

fn registers_by_word(operands: &[Arg], number_of_words: u32) -> [Option<GPRReg>; MAX_WORDS_WALKED] {
    assert!(operands.len() % 2 == 0 && number_of_words as usize <= MAX_WORDS_WALKED);
    let mut result = [None; MAX_WORDS_WALKED];
    for pair in operands.chunks(2) {
        let word = pair[1].value() as u32;
        assert!(word < number_of_words && result[word as usize].is_none());
        result[word as usize] = Some(pair[0].tmp().reg().gpr());
    }
    result
}

fn store_callee_saves(jit: &mut dyn MacroAssembler, code: &Code, saves: &RegisterAtOffsetList) {
    for entry in saves.iter() {
        let address = code.address_in_frame(entry.offset());
        if entry.reg().is_gpr() {
            jit.store_ptr(entry.reg().gpr(), address);
        } else {
            jit.store_double_f_a(entry.reg().fpr(), address);
        }
    }
}

fn emit_frame_setup_with_pushes(jit: &mut dyn MacroAssembler, context: &mut GenerationContext, pushed_spills: &[Arg]) {
    let code = context.code();
    let layout = code.frame_layout().clone();
    assert!(layout.slot_area == SlotArea::BelowFrameRecord);
    let saves = code.callee_save_register_at_offset_list();
    let number_of_saves = saves.register_count() as u32;
    let number_of_words = number_of_words_allocated_at_frame_setup(code);
    let sources = registers_by_word(pushed_spills, number_of_words);

    if layout.has_frame_record {
        jit.emit_function_prologue();
    }

    let mut word = 0u32;
    let mut end = number_of_words;
    if layout.callee_save_form == CalleeSaveForm::PushedBelowFrameRecord {
        push_callee_saves(jit, &saves);
        word = number_of_saves;
    } else if layout.callee_save_form == CalleeSaveForm::PushedAtFrameBottom {
        end -= number_of_saves;
    }

    let mut words_to_allocate = 0u32;
    while word < end {
        let Some(source) = sources[word as usize] else {
            words_to_allocate += 1;
            word += 1;
            continue;
        };
        allocate_on_stack(jit, words_to_allocate * CPU_REGISTER_BYTES);
        words_to_allocate = 0;
        jit.push_reg(source);
        word += 1;
    }
    allocate_on_stack(jit, words_to_allocate * CPU_REGISTER_BYTES);

    if layout.callee_save_form == CalleeSaveForm::PushedAtFrameBottom {
        push_callee_saves(jit, &saves);
    }

    let frame_size = code.frame_size();
    if let Some(generator) = code.stack_check_generator() {
        let site = if layout.has_frame_record {
            StackCheckSite {
                bytes_allocated_below_frame_record: frame_size,
                bytes_below_frame_record: frame_size,
                bytes_allocated_below_return_address: 0,
                bytes_left_to_allocate: 0,
            }
        } else {
            StackCheckSite {
                bytes_allocated_below_frame_record: 0,
                bytes_below_frame_record: frame_size,
                bytes_allocated_below_return_address: bytes_below_return_address(code),
                bytes_left_to_allocate: 0,
            }
        };
        generator(jit, context, &site);
    }

    if layout.callee_save_form == CalleeSaveForm::Stored {
        store_callee_saves(jit, code, &saves);
    }
}

fn load_callee_saves(jit: &mut dyn MacroAssembler, code: &Code, saves: &RegisterAtOffsetList) {
    for entry in saves.iter() {
        let address = code.address_in_frame(entry.offset());
        if entry.reg().is_gpr() {
            jit.load_ptr(address, entry.reg().gpr());
        } else {
            jit.load_double_a_f(address, entry.reg().fpr());
        }
    }
}

fn emit_frame_teardown_with_pops(jit: &mut dyn MacroAssembler, code: &Code, dead_register: Option<GPRReg>, popped_reloads: &[Arg]) {
    let layout = code.frame_layout();
    assert!(layout.slot_area == SlotArea::BelowFrameRecord);
    let saves = code.callee_save_register_at_offset_list();
    let number_of_saves = saves.register_count() as u32;
    let number_of_words = number_of_words_allocated_at_frame_setup(code);
    let destinations = registers_by_word(popped_reloads, number_of_words);

    let mut word = 0u32;
    let mut end = number_of_words;
    match layout.callee_save_form {
        CalleeSaveForm::PushedAtFrameBottom => {
            pop_callee_saves(jit, &saves);
            word = number_of_saves;
        }
        CalleeSaveForm::PushedBelowFrameRecord => {
            end -= number_of_saves;
        }
        CalleeSaveForm::Stored => {
            load_callee_saves(jit, code, &saves);
        }
    }

    let mut words_to_release = 0u32;
    while word < end {
        let Some(destination) = destinations[word as usize] else {
            words_to_release += 1;
            word += 1;
            continue;
        };
        release_on_stack(jit, words_to_release * CPU_REGISTER_BYTES, dead_register);
        words_to_release = 0;
        jit.pop_reg(destination);
        word += 1;
    }
    release_on_stack(jit, words_to_release * CPU_REGISTER_BYTES, dead_register);

    if layout.callee_save_form == CalleeSaveForm::PushedBelowFrameRecord {
        pop_callee_saves(jit, &saves);
    }
    if layout.has_frame_record {
        jit.emit_function_epilogue_with_empty_frame();
    }
}

fn emit_frame_setup_without_record(jit: &mut dyn MacroAssembler, context: &mut GenerationContext) {
    let code = context.code();
    let layout = code.frame_layout().clone();
    assert!(layout.slot_area == SlotArea::BelowFrameRecord);
    let saves = code.callee_save_register_at_offset_list();
    let frame_size = code.frame_size();
    let bytes_to_allocate = bytes_below_return_address(code);
    let bytes_of_saves = saves.register_count() as u32 * CPU_REGISTER_BYTES;
    let generator = code.stack_check_generator();
    let check_stack = |jit: &mut dyn MacroAssembler, context: &mut GenerationContext, bytes_allocated: u32| {
        if let Some(generator) = &generator {
            generator(
                jit,
                context,
                &StackCheckSite {
                    bytes_allocated_below_frame_record: 0,
                    bytes_below_frame_record: frame_size,
                    bytes_allocated_below_return_address: bytes_allocated,
                    bytes_left_to_allocate: bytes_to_allocate - bytes_allocated,
                },
            );
        }
    };

    if layout.callee_save_form == CalleeSaveForm::PushedAtFrameBottom {
        allocate_on_stack(jit, bytes_to_allocate - bytes_of_saves);
        push_callee_saves(jit, &saves);
        check_stack(jit, context, bytes_to_allocate);
        return;
    }

    let mut pushed_bytes = 0u32;
    if layout.callee_save_form == CalleeSaveForm::PushedBelowFrameRecord {
        push_callee_saves(jit, &saves);
        pushed_bytes = bytes_of_saves;
    }

    let checks_before_allocating = frame_size > code.policy().frame.max_bytes_allocated_before_stack_check;
    if checks_before_allocating {
        check_stack(jit, context, pushed_bytes);
    }
    allocate_on_stack(jit, bytes_to_allocate - pushed_bytes);
    if !checks_before_allocating {
        check_stack(jit, context, bytes_to_allocate);
    }

    if layout.callee_save_form == CalleeSaveForm::Stored {
        store_callee_saves(jit, code, &saves);
    }
}

fn emit_frame_teardown_without_record(jit: &mut dyn MacroAssembler, code: &Code, dead_register: Option<GPRReg>) {
    let saves = code.callee_save_register_at_offset_list();
    let bytes_to_release = bytes_below_return_address(code);
    let bytes_of_saves = saves.register_count() as u32 * CPU_REGISTER_BYTES;
    match code.frame_layout().callee_save_form {
        CalleeSaveForm::PushedAtFrameBottom => {
            pop_callee_saves(jit, &saves);
            release_on_stack(jit, bytes_to_release - bytes_of_saves, dead_register);
        }
        CalleeSaveForm::PushedBelowFrameRecord => {
            release_on_stack(jit, bytes_to_release - bytes_of_saves, dead_register);
            pop_callee_saves(jit, &saves);
        }
        CalleeSaveForm::Stored => {
            load_callee_saves(jit, code, &saves);
            release_on_stack(jit, bytes_to_release, dead_register);
        }
    }
}

pub fn emit_frame_setup(jit: &mut dyn MacroAssembler, context: &mut GenerationContext, enter_frame: &Inst) {
    let code = context.code();
    let layout = code.frame_layout().clone();
    debug_assert!(layout.is_planned && layout.has_frame && !context.frame_is_set_up);

    let saves = code.callee_save_register_at_offset_list();
    let pushed_spills = &enter_frame.args[1 + number_of_scratch_registers(enter_frame) + saves.register_count()..];
    if !pushed_spills.is_empty() {
        code.note_frame_setup(None);
        emit_frame_setup_with_pushes(jit, context, pushed_spills);
        return;
    }

    if !layout.has_frame_record {
        code.note_frame_setup(None);
        emit_frame_setup_without_record(jit, context);
        return;
    }

    let frame_size = code.frame_size();

    if layout.slot_area == SlotArea::AboveFrameRecord {
        unreachable!("frames with slots above the frame record are only planned on ARM64");
    }

    assert!(layout.slot_area == SlotArea::BelowFrameRecord);
    let begin = jit.label_ignoring_watchpoints();
    jit.push_frame_record();
    let push = jit.label_ignoring_watchpoints();
    jit.move_reg(STACK_POINTER_REGISTER, FRAME_POINTER_REGISTER);
    let set = jit.label_ignoring_watchpoints();
    let mut marks = FrameSetupMarks { begin, push, set, alloc: set, saves: Vec::new() };

    let mut pushed_bytes = 0u32;
    let bytes_of_saves = saves.register_count() as u32 * CPU_REGISTER_BYTES;
    if layout.callee_save_form == CalleeSaveForm::PushedAtFrameBottom {
        allocate_on_stack(jit, frame_size - bytes_of_saves);
        marks.alloc = jit.label_ignoring_watchpoints();
        push_callee_saves_marked(jit, &saves, &mut marks);
        code.note_frame_setup(Some(marks));
        emit_stack_check(jit, context, frame_size, frame_size);
        return;
    }
    if layout.callee_save_form == CalleeSaveForm::PushedBelowFrameRecord {
        push_callee_saves_marked(jit, &saves, &mut marks);
        pushed_bytes = bytes_of_saves;
    }

    let allocate = |jit: &mut dyn MacroAssembler| {
        if frame_size != pushed_bytes {
            jit.lea64(Address::new(GPRInfo::CALL_FRAME_REGISTER, -(frame_size as i32)), STACK_POINTER_REGISTER);
        }
    };
    if frame_size <= code.policy().frame.max_bytes_allocated_before_stack_check {
        allocate(jit);
        marks.alloc = jit.label_ignoring_watchpoints();
        emit_stack_check(jit, context, frame_size, frame_size);
    } else {
        emit_stack_check(jit, context, pushed_bytes, frame_size);
        allocate(jit);
        marks.alloc = jit.label_ignoring_watchpoints();
    }

    if layout.callee_save_form == CalleeSaveForm::Stored {
        for entry in saves.iter() {
            let mut one = RegisterAtOffsetList::new();
            one.append(*entry);
            jit.emit_save(&one);
            marks.saves.push(FrameSave { save: *entry, pushed: false, end: jit.label_ignoring_watchpoints() });
        }
    } else {
        assert!(cfg!(target_arch = "x86_64") && layout.callee_save_form == CalleeSaveForm::PushedBelowFrameRecord);
    }
    code.note_frame_setup(Some(marks));
}

pub fn emit_callee_save_restore(jit: &mut dyn MacroAssembler, code: &Code) {
    let layout = code.frame_layout();
    assert!(layout.is_planned && layout.has_frame && layout.slot_area == SlotArea::BelowFrameRecord);
    if !layout.has_frame_record {
        load_callee_saves(jit, code, &code.callee_save_register_at_offset_list());
        return;
    }
    jit.emit_restore(&code.callee_save_register_at_offset_list());
}

pub fn register_dead_behind_frame_teardown(code: &Code, block: BlockId, index_of_leave_frame: usize) -> Option<GPRReg> {
    let block = code.block(block);
    if index_of_leave_frame + 1 >= block.size() {
        return None;
    }
    let next = block.at(index_of_leave_frame + 1);
    if is_return(next.kind.opcode) && !code.policy().registers.saved_by_callee.contains(register_dead_at_returns().into(), IGNORE_VECTORS) {
        return Some(register_dead_at_returns());
    }
    if next.kind.opcode == Opcode::Patch && next.extra_early_clobbered_regs().contains(SCRATCH_REGISTER.into(), IGNORE_VECTORS) {
        return Some(SCRATCH_REGISTER);
    }
    None
}

pub fn number_of_words_allocated_at_frame_setup(code: &Code) -> u32 {
    code.frame_size() / CPU_REGISTER_BYTES + !code.frame_layout().has_frame_record as u32
}

pub fn emit_frame_teardown(jit: &mut dyn MacroAssembler, code: &Code, dead_register: Option<GPRReg>, popped_reloads: &[Arg]) {
    emit_frame_teardown_body(jit, code, dead_register, popped_reloads);
    if code.frame_layout().has_frame_record {
        code.note_epilogue(jit.label_ignoring_watchpoints(), None);
    }
}

fn emit_frame_teardown_body(jit: &mut dyn MacroAssembler, code: &Code, dead_register: Option<GPRReg>, popped_reloads: &[Arg]) {
    let layout = code.frame_layout();
    debug_assert!(layout.is_planned && layout.has_frame);

    if !popped_reloads.is_empty() {
        emit_frame_teardown_with_pops(jit, code, dead_register, popped_reloads);
        return;
    }

    if !layout.has_frame_record {
        emit_frame_teardown_without_record(jit, code, dead_register);
        return;
    }

    let saves = code.callee_save_register_at_offset_list();

    if layout.slot_area == SlotArea::AboveFrameRecord {
        unreachable!("frames with slots above the frame record are only planned on ARM64");
    }

    if layout.callee_save_form == CalleeSaveForm::PushedAtFrameBottom {
        pop_callee_saves(jit, &saves);
        if code.frame_size() as usize == saves.register_count() * CPU_REGISTER_BYTES as usize {
            jit.emit_function_epilogue_with_empty_frame();
        } else {
            jit.emit_function_epilogue();
        }
        return;
    }

    jit.emit_restore(&saves);
    if code.frame_size() == 0 {
        jit.emit_function_epilogue_with_empty_frame();
        return;
    }
    jit.emit_function_epilogue();
}

pub fn max_bytes_of_frame_teardown(code: &Code) -> u32 {
    let layout = code.frame_layout();
    debug_assert!(layout.is_planned);
    if !layout.has_frame {
        return 0;
    }
    let number_of_saves = code.callee_save_registers().number_of_set_registers();
    const MAX_BYTES_OF_POP: u32 = 2;
    const MAX_BYTES_OF_LOAD: u32 = 9;
    const BYTES_OF_LEAVE: u32 = 1;
    if !layout.has_frame_record {
        const MAX_BYTES_OF_LOAD_OFF_STACK_POINTER: u32 = MAX_BYTES_OF_LOAD + 1;
        const MAX_BYTES_OF_ADD: u32 = 7;
        let bytes_of_pop_into_dead_register: u32 = if register_dead_at_returns().0 < x86::R8.0 { 1 } else { 2 };
        let bytes_released_at_once = code.frame_size() + CPU_REGISTER_BYTES
            - if layout.callee_save_form == CalleeSaveForm::Stored { 0 } else { number_of_saves * CPU_REGISTER_BYTES };
        let bytes_of_release = if bytes_released_at_once == 0 {
            0
        } else if bytes_released_at_once == CPU_REGISTER_BYTES {
            bytes_of_pop_into_dead_register
        } else {
            MAX_BYTES_OF_ADD
        };
        let per_save = if layout.callee_save_form == CalleeSaveForm::Stored { MAX_BYTES_OF_LOAD_OFF_STACK_POINTER } else { MAX_BYTES_OF_POP };
        return number_of_saves * per_save + bytes_of_release;
    }
    let per_save = if layout.callee_save_form == CalleeSaveForm::PushedAtFrameBottom { MAX_BYTES_OF_POP } else { MAX_BYTES_OF_LOAD };
    number_of_saves * per_save + BYTES_OF_LEAVE
}
