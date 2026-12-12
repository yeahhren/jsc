// Ported from JavaScriptCore b3/B3LegalizeMemoryOffsets.cpp, B3MemoryValue.cpp, B3MemoryValueInlines.h, BSD-2-Clause, Copyright Apple Inc.

use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::types::{pointer_type, Width};
use crate::value::ValueId;

pub fn is_x86() -> bool {
    cfg!(target_arch = "x86_64") || cfg!(target_arch = "x86")
}

pub fn is_legal_offset_for_width(offset: i64, width: Width) -> bool {
    if is_x86() {
        return offset >= i32::MIN as i64 && offset <= i32::MAX as i64;
    }
    let bytes = width.bytes() as i64;
    (-256..=255).contains(&offset) || (offset >= 0 && offset % bytes == 0 && offset / bytes < 4096)
}

pub fn requires_simple_addr(proc: &Procedure, value: ValueId) -> bool {
    let v = proc.value(value);
    !is_x86() && (is_atom(v.opcode()) || v.memory().is_some_and(|m| m.has_fence()))
}

pub fn is_legal_offset(proc: &Procedure, value: ValueId, offset: i64) -> bool {
    if offset < i32::MIN as i64 || offset > i32::MAX as i64 {
        return false;
    }
    if requires_simple_addr(proc, value) {
        return offset == 0;
    }
    is_legal_offset_for_width(offset, proc.value(value).memory().unwrap().access_width)
}

pub fn legalize_memory_offsets(proc: &mut Procedure) {
    if is_x86() {
        return;
    }
    proc.set_last_phase_name("legalizeMemoryOffsets");
    let mut insertion_set = InsertionSet::new();
    for block in proc.block_order().to_vec() {
        for index in 0..proc.block(block).size() {
            let memory_value = proc.block(block).at(index);
            let offset = match proc.value(memory_value).memory() {
                Some(m) => m.offset,
                None => continue,
            };
            if is_legal_offset(proc, memory_value, offset as i64) {
                continue;
            }
            let origin = proc.value(memory_value).origin;
            let base = proc.value(memory_value).last_child();
            let offset_value = insertion_set.insert_int_constant(proc, index, origin, pointer_type(), offset as i64);
            let resolved_address = proc.new_value(Add, origin, &[base, offset_value]);
            insertion_set.insert_value(index, resolved_address);
            let n = proc.value(memory_value).num_children();
            proc.value_mut(memory_value).set_child(n - 1, resolved_address);
            proc.value_mut(memory_value).memory_mut().unwrap().offset = 0;
        }
        insertion_set.execute(proc, block);
    }
}
