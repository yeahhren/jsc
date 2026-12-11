// Ported from JavaScriptCore assembler/MacroAssemblerARM64.h, MacroAssemblerARM64.cpp and LinkBuffer.cpp, BSD-2-Clause, Copyright Apple Inc.
use super::assembler::{ARM64Assembler, ARM64BranchIslands, Condition, JumpType, ADD_OP_ADD, DATASIZE_32, DATASIZE_64};
use super::macro_assembler::{Address, MacroAssemblerARM64, REPATCH_OFFSET_CALL_TO_POINTER};
use super::registers::RegisterID;
use crate::abstract_masm::{Call, Jump};
use crate::buffer::AssemblerLabel;
use crate::cpu::CpuFeatures;
use crate::link_buffer::{LinkableMacroAssembler, LinkedCode};
use crate::relocation::{ObjectRelocationKind, RelocationKind};

type R = RegisterID;
type M = MacroAssemblerARM64;

const INSN: usize = ARM64Assembler::INSTRUCTION_SIZE;
const XPACLRI: i32 = 7;
const PACIB1716: i32 = 10;
const AUTIB1716: i32 = 14;
const PACIBZ: i32 = 26;
const PACIBSP: i32 = 27;
const AUTIBZ: i32 = 30;
const AUTIBSP: i32 = 31;

impl MacroAssemblerARM64 {
    pub fn tag_return_address(&mut self) {
        if self.return_address_signing {
            self.assembler.hint(PACIBSP);
        }
    }

    pub fn untag_return_address(&mut self) {
        if self.return_address_signing {
            self.assembler.hint(AUTIBSP);
            self.validate_untagged_ptr(R::Lr);
        }
    }

    pub fn tag_ptr_with_constant(&mut self, tag: usize, target: R) {
        if !self.return_address_signing || tag != 0 {
            return;
        }
        assert!(target == R::Lr);
        self.assembler.hint(PACIBZ);
    }

    pub fn untag_ptr_with_constant(&mut self, tag: usize, target: R) {
        if !self.return_address_signing || tag != 0 {
            return;
        }
        assert!(target == R::Lr);
        self.assembler.hint(AUTIBZ);
    }

    pub fn tag_ptr_rr(&mut self, tag: R, target: R) {
        if self.return_address_signing {
            self.sign_or_authenticate_with_registers(tag, target, PACIB1716);
        }
    }

    pub fn untag_ptr_rr(&mut self, tag: R, target: R) {
        if self.return_address_signing {
            self.sign_or_authenticate_with_registers(tag, target, AUTIB1716);
        }
    }

    pub fn sign_or_authenticate_with_registers(&mut self, modifier: R, pointer: R, hint: i32) {
        assert!(M::dataTempRegister == R::X16 && M::memoryTempRegister == R::X17);
        assert!(modifier != M::memoryTempRegister && pointer != M::dataTempRegister);
        if self.assembler.signs_link_register() {
            return;
        }
        let d = self.get_cached_data_temp_register_id_and_invalidate();
        self.move_rr(modifier, d);
        let m = self.get_cached_memory_temp_register_id_and_invalidate();
        self.move_rr(pointer, m);
        self.assembler.hint(hint);
        self.move_rr(M::memoryTempRegister, pointer);
    }

    pub fn remove_ptr_tag(&mut self, target: R) {
        if !self.return_address_signing {
            return;
        }
        assert!(target != M::memoryTempRegister && target != R::Lr);
        if self.assembler.signs_link_register() {
            return;
        }
        let saved_link_register = self.get_cached_memory_temp_register_id_and_invalidate();
        self.move_rr(R::Lr, saved_link_register);
        self.move_rr(target, R::Lr);
        self.assembler.hint(XPACLRI);
        self.move_rr(R::Lr, target);
        self.move_rr(saved_link_register, R::Lr);
    }

    pub fn validate_untagged_ptr(&mut self, target: R) {
        if self.return_address_signing {
            self.assembler.ldrb_pimm(R::Zr, target, 0);
        }
    }

    pub fn collect_cpu_features() -> CpuFeatures {
        let mut features = CpuFeatures::default();
        collect_host_features(&mut features);
        features
    }

    pub unsafe fn link_jump(code: *mut u8, jump: Jump, target: *const u8) {
        ARM64Assembler::link_jump_raw_at(code, jump.label, target);
    }

    pub unsafe fn link_call(code: *mut u8, call: Call, function: *const u8) {
        if !call.is_flag_set(Call::NEAR) {
            ARM64Assembler::link_pointer_at(
                code,
                call.label.label_at_offset(REPATCH_OFFSET_CALL_TO_POINTER as i32),
                function as usize,
            );
        } else if call.is_flag_set(Call::TAIL) {
            ARM64Assembler::link_jump_raw_at(code, call.label, function);
        } else {
            ARM64Assembler::link_call_raw_at(code, call.label, function);
        }
    }

    pub unsafe fn link_pointer(code: *mut u8, label: AssemblerLabel, value: usize) {
        ARM64Assembler::link_pointer_at(code, label, value);
    }

    pub fn get_linker_call_return_offset(call: Call) -> u32 {
        ARM64Assembler::get_call_return_offset(call.label)
    }

    pub fn far_call_pointer_label(call: Call) -> AssemblerLabel {
        call.label.label_at_offset(REPATCH_OFFSET_CALL_TO_POINTER as i32)
    }

    pub unsafe fn read_call_target(call: *const u8) -> *const u8 {
        ARM64Assembler::read_call_target(call) as *const u8
    }

    pub unsafe fn repatch_call(call: *mut u8, destination: *const u8) {
        ARM64Assembler::repatch_pointer(call.offset(REPATCH_OFFSET_CALL_TO_POINTER), destination as usize);
    }

    pub unsafe fn repatch_near_call(call: *mut u8, tail: bool, destination: *const u8) {
        if tail {
            ARM64Assembler::relink_tail_call(call, destination, true);
        } else {
            ARM64Assembler::relink_call(call, destination, true);
        }
    }

    pub unsafe fn repatch_jump(jump: *mut u8, destination: *const u8) {
        ARM64Assembler::relink_jump(jump, destination, true);
    }

    pub unsafe fn repatch_pointer(where_: *mut u8, value: usize) {
        ARM64Assembler::repatch_pointer(where_, value);
    }

    pub unsafe fn read_pointer(where_: *const u8) -> usize {
        ARM64Assembler::read_pointer(where_)
    }

    pub unsafe fn replace_with_vm_halt(instruction_start: *mut u8) {
        ARM64Assembler::replace_with_vm_halt(instruction_start);
    }

    pub unsafe fn replace_with_jump(instruction_start: *mut u8, destination: *const u8) {
        ARM64Assembler::replace_with_jump(instruction_start, destination);
    }

    pub unsafe fn replace_with_nops(instruction_start: *mut u8, memory_to_fill_with_nops_in_bytes: usize) {
        ARM64Assembler::replace_with_nops(instruction_start, memory_to_fill_with_nops_in_bytes);
    }

    pub const fn max_jump_replacement_size() -> isize {
        ARM64Assembler::max_jump_replacement_size()
    }

    pub const fn patchable_jump_size() -> isize {
        ARM64Assembler::patchable_jump_size()
    }

    pub fn scratch_register_for_blinding(&mut self) -> R {
        unreachable!("ARM64 has no scratch register for blinding")
    }

    pub fn can_jump_replace_patchable_branch_ptr_with_patch() -> bool {
        false
    }

    pub fn can_jump_replace_patchable_branch32_with_patch() -> bool {
        false
    }

    pub fn start_of_branch_ptr_with_patch_on_register(label: *const u8) -> *const u8 {
        label
    }

    pub fn start_of_patchable_branch_ptr_with_patch_on_address(_label: *const u8) -> *const u8 {
        unreachable!("not supported on ARM64")
    }

    pub fn start_of_patchable_branch32_with_patch_on_address(_label: *const u8) -> *const u8 {
        unreachable!("not supported on ARM64")
    }

    pub unsafe fn revert_jump_replacement_to_branch_ptr_with_patch(instruction_start: *mut u8, _reg: R, initial_value: usize) {
        Self::reemit_initial_move_with_patch(instruction_start, initial_value);
    }

    pub unsafe fn revert_jump_replacement_to_patchable_branch_ptr_with_patch(_instruction_start: *mut u8, _address: Address, _initial_value: usize) {
        unreachable!("not supported on ARM64")
    }

    pub unsafe fn revert_jump_replacement_to_patchable_branch32_with_patch(_instruction_start: *mut u8, _address: Address, _initial_value: i32) {
        unreachable!("not supported on ARM64")
    }

    pub fn add_link_task(&mut self, task: crate::link_buffer::LinkTask) {
        self.link_tasks.0.push(task);
    }

    pub fn emit_nops(&mut self, bytes: usize) {
        assert!(bytes % INSN == 0);
        for _ in 0..bytes / INSN {
            self.assembler.nop();
        }
    }

    pub fn plan_branch_islands(&mut self, reach: u32) -> usize {
        if self.assembler.code_size() <= (reach / 2) as usize {
            return 0;
        }
        let plan = self.assembler.plan_branch_islands(reach as i64);
        if plan.islands.is_empty() {
            return 0;
        }
        let size = plan.size();
        self.assembler.set_branch_islands(Some(Box::new(plan)));
        size
    }

    pub fn copy_compact_and_link_code(&mut self) -> LinkedCode {
        self.label();
        let islands_size = self.assembler.branch_islands().map_or(0, |i| i.size());
        self.emit_nops(islands_size);
        let initial_size = self.assembler.code_size();
        let mut jumps = std::mem::take(self.assembler.jumps_to_link());
        let mut islands = self.assembler.branch_islands.take();
        let input = self.assembler.buffer.take();
        assert!(input.len() >= initial_size);
        let mut c = Compaction {
            input: &input[..initial_size],
            out: vec![0u8; initial_size],
            offsets: vec![0i32; initial_size / INSN],
            read_ptr: 0,
            write_ptr: 0,
            next_island_pool: 0,
        };
        let base = c.out.as_mut_ptr() as isize;

        for record in jumps.iter_mut() {
            assert!(!record.is_thunk(), "a thunk link record needs the final code address");
            if let Some(islands) = islands.as_deref_mut() {
                c.reserve_island_pools_up_to(islands, record.from() as i64);
            }
            let offset = c.read_ptr as i32 - c.write_ptr as i32;
            debug_assert!(offset & 1 == 0);
            let from = record.from() as usize;
            let begin = c.read_ptr;
            c.copy_to(from);
            c.record(begin, from, offset);
            let to = record.to();
            let target = if to >= record.from() {
                let pools = islands.as_deref().map_or(0, |i| i.size_of_pools_between(c.next_island_pool, to as i64));
                base + to - offset as isize + pools as isize
            } else {
                base + to - c.executable_offset_for(to as usize) as isize
            };
            let link_type = ARM64Assembler::compute_jump_type(record, base + c.write_ptr as isize, target);
            if ARM64Assembler::can_compact(record.jump_type()) {
                let delta = ARM64Assembler::jump_size_delta(record.jump_type(), link_type);
                if delta != 0 {
                    c.write_ptr -= delta as usize;
                    let shift = c.read_ptr as i32 - c.write_ptr as i32;
                    c.record(from - delta as usize, c.read_ptr, shift);
                }
            }
            record.set_from(c.write_ptr as isize);
        }

        if let Some(islands) = islands.as_deref_mut() {
            c.reserve_island_pools_up_to(islands, initial_size as i64);
        }

        let tail_end = initial_size - islands_size;
        let tail = tail_end - c.read_ptr;
        c.out[c.write_ptr..c.write_ptr + tail].copy_from_slice(&c.input[c.read_ptr..tail_end]);
        let shift = c.read_ptr as i32 - c.write_ptr as i32;
        c.record(c.read_ptr, initial_size, shift);

        let mut branch_out_of_reach = false;
        let mut next_far_branch = 0usize;
        for (index, record) in jumps.iter().enumerate() {
            let from = record.from() as usize;
            let location = (base as usize + from) as *mut u8;
            let to = record.to();
            let mut target = (base + to - c.executable_offset_for(to as usize) as isize) as *const u8;
            if let Some(islands) = islands.as_deref() {
                if next_far_branch < islands.far_branches.len() && islands.far_branches[next_far_branch].record as usize == index {
                    let chain = islands.islands_of(next_far_branch);
                    next_far_branch += 1;
                    for island in chain.iter().rev() {
                        let offset = islands.pools[island.pool as usize].linked_offset as usize + island.index as usize * INSN;
                        let island_address = (base as usize + offset) as *mut u8;
                        if !ARM64Assembler::can_emit_jump(island_address, target) {
                            branch_out_of_reach = true;
                            break;
                        }
                        unsafe { ARM64Assembler::link_branch_island(island_address, island_address, target) };
                        target = island_address;
                    }
                }
            }
            if self.records_process_addresses && !ARM64Assembler::can_emit_jump(location, target) {
                branch_out_of_reach = true;
            }
            if branch_out_of_reach {
                continue;
            }
            unsafe { ARM64Assembler::link(record, location, location, target) };
        }

        let compact_size = c.write_ptr + tail;
        let shifts = c.shifts();
        let mut bytes = c.out;
        bytes.truncate(compact_size);
        LinkedCode { bytes, shifts, branch_out_of_reach }
    }

    pub unsafe fn prepare_jump_for_symbol(code: &mut [u8], jump: Jump) {
        let label = jump.label.offset() as usize;
        let jump_type = JumpType::from_u8(jump.jump_type);
        let inverted = ARM64Assembler::invert(Condition::from_u8(jump.condition));
        let first = match jump_type {
            JumpType::JumpNoCondition | JumpType::JumpNoConditionFixedSize => None,
            JumpType::JumpCondition | JumpType::JumpConditionFixedSize => {
                Some(ARM64Assembler::conditional_branch_immediate(2, inverted))
            }
            JumpType::JumpCompareAndBranch | JumpType::JumpCompareAndBranchFixedSize => Some(ARM64Assembler::compare_and_branch_immediate(
                if jump.is_64bit { DATASIZE_64 } else { DATASIZE_32 },
                inverted == Condition::NE,
                2,
                R::from_index(jump.compare_register),
            )),
            JumpType::JumpTestBit | JumpType::JumpTestBitFixedSize => Some(ARM64Assembler::test_and_branch_immediate(
                inverted == Condition::NE,
                jump.bit_number as i32,
                2,
                R::from_index(jump.compare_register),
            )),
            JumpType::JumpFixed => panic!("a fixed jump has no symbol form"),
        };
        if let Some(first) = first {
            ARM64Assembler::write_instructions::<1>(&mut code[label - INSN..label], &[first]);
        }
        ARM64Assembler::write_instructions::<1>(&mut code[label..label + INSN], &[ARM64Assembler::unconditional_branch_immediate(false, 0)]);
    }
}

struct Compaction<'a> {
    input: &'a [u8],
    out: Vec<u8>,
    offsets: Vec<i32>,
    read_ptr: usize,
    write_ptr: usize,
    next_island_pool: usize,
}

impl Compaction<'_> {
    fn record(&mut self, region_start: usize, region_end: usize, offset: i32) {
        for slot in &mut self.offsets[region_start / INSN..region_end / INSN] {
            *slot = offset;
        }
    }

    fn executable_offset_for(&self, location: usize) -> i32 {
        if location == 0 {
            return 0;
        }
        self.offsets[location / INSN - 1]
    }

    fn copy_to(&mut self, end: usize) {
        let size = end - self.read_ptr;
        debug_assert!(size % 2 == 0 && self.read_ptr % 2 == 0 && self.write_ptr % 2 == 0);
        self.out[self.write_ptr..self.write_ptr + size].copy_from_slice(&self.input[self.read_ptr..end]);
        self.write_ptr += size;
        self.read_ptr = end;
    }

    fn reserve_island_pools_up_to(&mut self, islands: &mut ARM64BranchIslands, emitted_offset: i64) {
        while self.next_island_pool < islands.pools.len() && islands.pools[self.next_island_pool].emitted_offset as i64 <= emitted_offset {
            let pool = &mut islands.pools[self.next_island_pool];
            let begin = self.read_ptr;
            let offset = self.read_ptr as i32 - self.write_ptr as i32;
            let end = pool.emitted_offset as usize;
            self.copy_to(end);
            self.record(begin, end, offset);
            pool.linked_offset = self.write_ptr as i32;
            let size = pool.number_of_islands as usize * INSN;
            unsafe { ARM64Assembler::fill_nops(self.out.as_mut_ptr().add(self.write_ptr), size) };
            self.write_ptr += size;
            let shift = self.read_ptr as i32 - self.write_ptr as i32;
            self.record(self.read_ptr - INSN, self.read_ptr, shift);
            self.next_island_pool += 1;
        }
    }

    fn shifts(&self) -> Vec<(u32, u32)> {
        let mut shifts = Vec::new();
        let mut previous = 0i32;
        for (word, &offset) in self.offsets.iter().enumerate() {
            if offset != previous {
                shifts.push((((word + 1) * INSN) as u32, offset as u32));
                previous = offset;
            }
        }
        shifts
    }
}

#[cfg(all(target_arch = "aarch64", target_os = "linux"))]
fn collect_host_features(features: &mut CpuFeatures) {
    extern "C" {
        fn getauxval(kind: std::ffi::c_ulong) -> std::ffi::c_ulong;
    }
    const AT_HWCAP: std::ffi::c_ulong = 16;
    const AT_HWCAP2: std::ffi::c_ulong = 26;
    const HWCAP_ATOMICS: u64 = 1 << 8;
    const HWCAP_FPHP: u64 = 1 << 9;
    const HWCAP_ASIMDHP: u64 = 1 << 10;
    const HWCAP_JSCVT: u64 = 1 << 13;
    const HWCAP_SHA3: u64 = 1 << 17;
    const HWCAP_ASIMDDP: u64 = 1 << 20;
    const HWCAP2_FRINT: u64 = 1 << 8;
    let hwcaps = unsafe { getauxval(AT_HWCAP) } as u64;
    let hwcaps2 = unsafe { getauxval(AT_HWCAP2) } as u64;
    features.lse = hwcaps & HWCAP_ATOMICS != 0;
    features.jscvt = hwcaps & HWCAP_JSCVT != 0;
    features.fp16 = hwcaps & HWCAP_FPHP != 0 && hwcaps & HWCAP_ASIMDHP != 0;
    features.frint = hwcaps2 & HWCAP2_FRINT != 0;
    features.sha3 = hwcaps & HWCAP_SHA3 != 0;
    features.dotprod = hwcaps & HWCAP_ASIMDDP != 0;
}

#[cfg(all(target_arch = "aarch64", target_vendor = "apple"))]
fn collect_host_features(features: &mut CpuFeatures) {
    extern "C" {
        fn sysctlbyname(
            name: *const std::ffi::c_char,
            oldp: *mut std::ffi::c_void,
            oldlenp: *mut usize,
            newp: *mut std::ffi::c_void,
            newlen: usize,
        ) -> std::ffi::c_int;
    }
    let check = |name: &std::ffi::CStr| -> bool {
        let mut value: u32 = 0;
        let mut size = std::mem::size_of::<u32>();
        let rc = unsafe {
            sysctlbyname(name.as_ptr(), &mut value as *mut u32 as *mut std::ffi::c_void, &mut size, std::ptr::null_mut(), 0)
        };
        rc >= 0 && value != 0
    };
    features.lse = check(c"hw.optional.arm.FEAT_LSE");
    features.jscvt = check(c"hw.optional.arm.FEAT_JSCVT");
    features.fp16 = check(c"hw.optional.arm.FEAT_FP16");
    features.frint = check(c"hw.optional.arm.FEAT_FRINTTS");
    features.sha3 = check(c"hw.optional.arm.FEAT_SHA3");
    features.dotprod = check(c"hw.optional.arm.FEAT_DotProd");
}

#[cfg(all(target_arch = "aarch64", windows))]
fn collect_host_features(features: &mut CpuFeatures) {
    extern "system" {
        fn IsProcessorFeaturePresent(feature: u32) -> i32;
    }
    const PF_ARM_V81_ATOMIC_INSTRUCTIONS_AVAILABLE: u32 = 34;
    const PF_ARM_V82_DP_INSTRUCTIONS_AVAILABLE: u32 = 43;
    const PF_ARM_V83_JSCVT_INSTRUCTIONS_AVAILABLE: u32 = 44;
    const PF_ARM_SHA3_INSTRUCTIONS_AVAILABLE: u32 = 64;
    const PF_ARM_V82_FP16_INSTRUCTIONS_AVAILABLE: u32 = 67;
    let present = |feature| unsafe { IsProcessorFeaturePresent(feature) != 0 };
    features.lse = present(PF_ARM_V81_ATOMIC_INSTRUCTIONS_AVAILABLE);
    features.jscvt = present(PF_ARM_V83_JSCVT_INSTRUCTIONS_AVAILABLE);
    features.fp16 = present(PF_ARM_V82_FP16_INSTRUCTIONS_AVAILABLE);
    features.sha3 = present(PF_ARM_SHA3_INSTRUCTIONS_AVAILABLE);
    features.dotprod = present(PF_ARM_V82_DP_INSTRUCTIONS_AVAILABLE);
}

#[cfg(not(all(target_arch = "aarch64", any(target_os = "linux", target_vendor = "apple", windows))))]
fn collect_host_features(_features: &mut CpuFeatures) {}

fn push_address(site: u32, out: &mut Vec<(u32, ObjectRelocationKind)>) {
    out.push((site, ObjectRelocationKind::Arm64AdrpPage21));
    out.push((site + INSN as u32, ObjectRelocationKind::Arm64AddLo12));
}

fn read_word(code: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(code[at..at + INSN].try_into().unwrap())
}

fn write_word(code: &mut [u8], at: usize, word: u32) {
    code[at..at + INSN].copy_from_slice(&word.to_le_bytes());
}

fn materialize_address(code: &mut [u8], site: usize, words: usize) {
    let rd = R::from_index((read_word(code, site) & 0x1f) as u8);
    write_word(code, site, ARM64Assembler::pc_relative(true, 0, rd) as u32);
    write_word(code, site + INSN, ARM64Assembler::add_subtract_immediate(DATASIZE_64, ADD_OP_ADD, false, 0, 0, rd, rd) as u32);
    for i in 2..words {
        write_word(code, site + i * INSN, ARM64Assembler::nop_pseudo() as u32);
    }
}

fn branch_around(word: u32) -> u32 {
    let skip = 2u32 << 5;
    if word & 0xff00_0010 == 0x5400_0000 {
        (word & !0x00ff_ffe0) ^ 1 | skip
    } else if word & 0x7e00_0000 == 0x3400_0000 {
        (word & !0x00ff_ffe0) ^ (1 << 24) | skip
    } else if word & 0x7e00_0000 == 0x3600_0000 {
        (word & !0x0007_ffe0) ^ (1 << 24) | skip
    } else {
        panic!("no conditional branch to invert at a symbol site")
    }
}

const POINTER_WORDS: usize = ARM64Assembler::NUMBER_OF_ADDRESS_ENCODING_INSTRUCTIONS as usize;

impl LinkableMacroAssembler for MacroAssemblerARM64 {
    fn take_linked_code(&mut self) -> LinkedCode {
        self.copy_compact_and_link_code()
    }

    fn take_link_tasks(&mut self) -> Vec<crate::link_buffer::LinkTask> {
        std::mem::take(&mut self.link_tasks.0)
    }

    unsafe fn link_jump_raw(code: *mut u8, jump: Jump, target: *const u8) {
        Self::link_jump(code, jump, target);
    }

    unsafe fn link_call_raw(code: *mut u8, call: Call, target: *const u8) {
        Self::link_call(code, call, target);
    }

    unsafe fn link_pointer_raw(code: *mut u8, label: AssemblerLabel, value: usize) {
        Self::link_pointer(code, label, value);
    }

    fn call_object_relocations(call: Call, out: &mut Vec<(u32, ObjectRelocationKind)>) {
        if !call.is_flag_set(Call::NEAR) {
            push_address(Self::far_call_pointer_label(call).offset(), out);
        } else if call.is_flag_set(Call::TAIL) {
            out.push((call.label.offset(), ObjectRelocationKind::Arm64Branch26));
        } else {
            out.push((call.label.offset() - INSN as u32, ObjectRelocationKind::Arm64Branch26));
        }
    }

    fn jump_object_relocations(jump: Jump, out: &mut Vec<(u32, ObjectRelocationKind)>) {
        out.push((jump.label.offset(), ObjectRelocationKind::Arm64Branch26));
    }

    fn pointer_object_relocations(label: AssemblerLabel, out: &mut Vec<(u32, ObjectRelocationKind)>) {
        push_address(label.offset(), out);
    }

    fn prepare_jump_for_symbol(code: &mut [u8], jump: Jump) {
        unsafe { Self::prepare_jump_for_symbol(code, jump) }
    }

    fn prepare_call_for_symbol(code: &mut [u8], call: Call) {
        if !call.is_flag_set(Call::NEAR) {
            materialize_address(code, Self::far_call_pointer_label(call).offset() as usize, POINTER_WORDS);
        }
    }

    fn prepare_pointer_for_symbol(code: &mut [u8], label: AssemblerLabel) {
        materialize_address(code, label.offset() as usize, POINTER_WORDS);
    }

    fn prepare_relocation_for_symbol(kind: RelocationKind, code: &mut [u8], site: usize) {
        match kind {
            RelocationKind::Number32 => materialize_address(code, site, 2),
            RelocationKind::ConditionalJumpThenNop | RelocationKind::TestBitJumpThenNop => {
                let first = branch_around(read_word(code, site));
                write_word(code, site, first);
                write_word(code, site + INSN, ARM64Assembler::unconditional_branch_immediate(false, 0) as u32);
            }
            _ => {}
        }
    }

    fn relocation_size_of(kind: RelocationKind) -> u32 {
        Self::relocation_size(kind)
    }

    fn apply_relocation_in(kind: RelocationKind, code: &mut [u8], site: usize, target: usize) -> bool {
        Self::apply_relocation(kind, code, site, target)
    }

    fn relocation_object_kinds(kind: RelocationKind, site: u32, out: &mut Vec<(u32, ObjectRelocationKind)>) {
        let word = INSN as u32;
        match kind {
            RelocationKind::Call | RelocationKind::Jump => out.push((site, ObjectRelocationKind::Arm64Branch26)),
            RelocationKind::ConditionalJump => out.push((site, ObjectRelocationKind::Arm64CondBranch19)),
            RelocationKind::ConditionalJumpThenNop
            | RelocationKind::TestBitJumpThenNop
            | RelocationKind::InvertedJumpThenJump => out.push((site + word, ObjectRelocationKind::Arm64Branch26)),
            RelocationKind::AddressFar | RelocationKind::Number32 => push_address(site, out),
            RelocationKind::NumberWord => out.push((site, ObjectRelocationKind::Abs32)),
            _ => panic!("relocation kind cannot reference a symbol on ARM64"),
        }
    }
}
