// Ported from JavaScriptCore assembler/ARM64Assembler.h, BSD-2-Clause, Copyright Apple Inc.

use crate::arm64::assembler::*;
use crate::arm64::registers::RegisterID;
use crate::buffer::AssemblerLabel;
use crate::common::{is_int, is_uint12};

type R = RegisterID;

unsafe fn write_insn(address: *mut u8, insn: i32) {
    std::ptr::write_unaligned(address as *mut i32, insn);
}

unsafe fn insn_at(base: *const u8, index: isize) -> *const u8 {
    base.offset(index * 4)
}

unsafe fn insn_at_mut(base: *mut u8, index: isize) -> *mut u8 {
    base.offset(index * 4)
}

#[cfg(all(target_arch = "aarch64", target_os = "linux"))]
extern "C" {
    fn __clear_cache(begin: *mut std::ffi::c_char, end: *mut std::ffi::c_char);
}

#[cfg(all(target_arch = "aarch64", windows))]
extern "system" {
    fn FlushInstructionCache(process: isize, base: *const std::ffi::c_void, size: usize) -> i32;
    fn GetCurrentProcess() -> isize;
}

impl ARM64Assembler {
    pub fn label_ignoring_watchpoints(&self) -> AssemblerLabel {
        self.buffer.label()
    }

    pub fn label_for_watchpoint(&mut self) -> AssemblerLabel {
        let mut result = self.buffer.label();
        if result.offset() as i32 != self.index_of_last_watchpoint {
            result = self.label();
        }
        self.index_of_last_watchpoint = result.offset() as i32;
        self.index_of_tail_of_last_watchpoint = result.offset() as i32 + Self::max_jump_replacement_size() as i32;
        result
    }

    pub fn label(&mut self) -> AssemblerLabel {
        let mut result = self.buffer.label();
        while (result.offset() as i32) < self.index_of_tail_of_last_watchpoint {
            self.nop();
            result = self.buffer.label();
        }
        result
    }

    pub fn align(&mut self, alignment: i32) -> AssemblerLabel {
        debug_assert!(alignment & 3 == 0);
        while !self.buffer.is_aligned(alignment as usize) {
            self.brk(0);
        }
        self.label()
    }

    pub fn get_relocated_address(code: *mut u8, label: AssemblerLabel) -> *mut u8 {
        debug_assert!(label.is_set());
        code.wrapping_add(label.offset() as usize)
    }

    pub fn get_difference_between_labels(a: AssemblerLabel, b: AssemblerLabel) -> i32 {
        b.offset() as i32 - a.offset() as i32
    }

    pub fn code_size(&self) -> usize {
        self.buffer.code_size()
    }

    pub fn get_call_return_offset(call: AssemblerLabel) -> u32 {
        debug_assert!(call.is_set());
        call.offset()
    }

    pub fn debug_offset(&self) -> u32 {
        self.buffer.debug_offset()
    }

    pub fn link_jump(&mut self, from: AssemblerLabel, to: AssemblerLabel, jump_type: JumpType, condition: Condition) {
        debug_assert!(to.is_set() && from.is_set());
        self.jumps_to_link
            .push(LinkRecord::new(from.offset() as isize, to.offset() as isize, jump_type, condition, ThunkOrNot::NotThunk));
    }

    pub fn link_jump_compare(
        &mut self,
        from: AssemblerLabel,
        to: AssemblerLabel,
        jump_type: JumpType,
        condition: Condition,
        is_64bit: bool,
        compare_register: R,
    ) {
        debug_assert!(to.is_set() && from.is_set());
        self.jumps_to_link.push(LinkRecord::new_compare(
            from.offset() as isize,
            to.offset() as isize,
            jump_type,
            condition,
            is_64bit,
            compare_register,
            ThunkOrNot::NotThunk,
        ));
    }

    pub fn link_jump_test_bit(
        &mut self,
        from: AssemblerLabel,
        to: AssemblerLabel,
        jump_type: JumpType,
        condition: Condition,
        bit_number: u32,
        compare_register: R,
    ) {
        debug_assert!(to.is_set() && from.is_set());
        self.jumps_to_link.push(LinkRecord::new_test_bit(
            from.offset() as isize,
            to.offset() as isize,
            jump_type,
            condition,
            bit_number,
            compare_register,
            ThunkOrNot::NotThunk,
        ));
    }

    pub fn link_jump_thunk(&mut self, from: AssemblerLabel, to: *const u8, jump_type: JumpType, condition: Condition) {
        debug_assert!(!to.is_null() && from.is_set());
        self.jumps_to_link
            .push(LinkRecord::new(from.offset() as isize, to as isize, jump_type, condition, ThunkOrNot::Thunk));
    }

    pub fn link_jump_thunk_compare(
        &mut self,
        from: AssemblerLabel,
        to: *const u8,
        jump_type: JumpType,
        condition: Condition,
        is_64bit: bool,
        compare_register: R,
    ) {
        debug_assert!(!to.is_null() && from.is_set());
        self.jumps_to_link.push(LinkRecord::new_compare(
            from.offset() as isize,
            to as isize,
            jump_type,
            condition,
            is_64bit,
            compare_register,
            ThunkOrNot::Thunk,
        ));
    }

    pub fn link_jump_thunk_test_bit(
        &mut self,
        from: AssemblerLabel,
        to: *const u8,
        jump_type: JumpType,
        condition: Condition,
        bit_number: u32,
        compare_register: R,
    ) {
        debug_assert!(!to.is_null() && from.is_set());
        self.jumps_to_link.push(LinkRecord::new_test_bit(
            from.offset() as isize,
            to as isize,
            jump_type,
            condition,
            bit_number,
            compare_register,
            ThunkOrNot::Thunk,
        ));
    }

    pub fn link_near_call_thunk(&mut self, from: AssemblerLabel, to: *const u8) {
        debug_assert!(!to.is_null() && from.is_set());
        self.jumps_to_link
            .push(LinkRecord::new_call(from.offset() as isize - 4, to as isize, ThunkOrNot::Thunk));
    }

    pub fn link_near_call(&mut self, from: AssemblerLabel, to: AssemblerLabel) {
        debug_assert!(to.is_set() && from.is_set());
        self.jumps_to_link
            .push(LinkRecord::new_call(from.offset() as isize, to.offset() as isize, ThunkOrNot::NotThunk));
    }

    pub unsafe fn link_jump_raw_at(code: *mut u8, from: AssemblerLabel, to: *const u8) -> BranchEncoding {
        debug_assert!(from.is_set());
        let address = Self::address_of(code, from);
        Self::relink_jump_or_call(BranchType::JMP, address, address, to)
    }

    pub unsafe fn link_call_raw_at(code: *mut u8, from: AssemblerLabel, to: *const u8) {
        debug_assert!(from.is_set());
        let address = insn_at_mut(Self::address_of(code, from), -1);
        Self::link_jump_or_call(BranchType::CALL, address, address, to);
    }

    pub unsafe fn link_pointer_at(code: *mut u8, where_: AssemblerLabel, value: usize) {
        Self::link_pointer(Self::address_of(code, where_), value, false);
    }

    pub fn set_adr_distance(word: &mut [u8], distance: i64) -> bool {
        let [instruction] = Self::read_instructions::<1>(word);
        assert!(Self::is_pc_relative(instruction));
        if !is_int(21, distance) {
            return false;
        }
        Self::write_instructions::<1>(word, &[Self::pc_relative(false, distance as i32, Self::destination_register(instruction))]);
        true
    }

    pub fn set_adr_then_add_distance(two_words: &mut [u8], distance: i64) -> bool {
        let rd = Self::far_address_register(two_words);
        let pages = distance >> 12;
        if !is_uint12(pages.abs()) {
            return false;
        }
        Self::write_instructions::<2>(
            two_words,
            &[
                Self::pc_relative(false, (distance & 0xfff) as i32, rd),
                Self::add_subtract_immediate(DATASIZE_64, if pages < 0 { ADD_OP_SUB } else { ADD_OP_ADD }, false, 1, pages.abs() as i32, rd, rd),
            ],
        );
        true
    }

    pub fn set_adrp_then_add_target(two_words: &mut [u8], site: u64, target: u64) -> bool {
        let rd = Self::far_address_register(two_words);
        let pages = (target >> 12) as i64 - (site >> 12) as i64;
        if !is_int(21, pages) {
            return false;
        }
        Self::write_instructions::<2>(
            two_words,
            &[
                Self::pc_relative(true, pages as i32, rd),
                Self::add_subtract_immediate(DATASIZE_64, ADD_OP_ADD, false, 0, (target & 0xfff) as i32, rd, rd),
            ],
        );
        true
    }

    pub fn set_load_literal_distance(word: &mut [u8], distance: i64) -> bool {
        let [instruction] = Self::read_instructions::<1>(word);
        assert!(Self::is_load_register_literal(instruction));
        if distance & 3 != 0 || !is_int(21, distance) {
            return false;
        }
        Self::write_instructions::<1>(
            word,
            &[Self::load_register_literal_r(LDR_LITERAL_OP_64BIT, false, (distance >> 2) as i32, Self::destination_register(instruction))],
        );
        true
    }

    pub fn set_branch_distance(word: &mut [u8], branch_type: BranchType, distance: i64) -> bool {
        let [instruction] = Self::read_instructions::<1>(word);
        assert!(Self::is_unconditional_branch_immediate(instruction));
        assert!(branch_type != BranchType::RET);
        if distance & 3 != 0 || !is_int(28, distance) {
            return false;
        }
        Self::write_instructions::<1>(word, &[Self::unconditional_branch_immediate(branch_type == BranchType::CALL, (distance >> 2) as isize)]);
        true
    }

    pub fn set_conditional_branch_distance(word: &mut [u8], distance: i64) -> bool {
        const IMMEDIATE_MASK: i32 = 0x7ffff << 5;
        let [instruction] = Self::read_instructions::<1>(word);
        assert!(Self::is_conditional_branch_immediate(instruction) || Self::is_compare_and_branch_immediate(instruction));
        if distance & 3 != 0 || !is_int(21, distance) {
            return false;
        }
        Self::write_instructions::<1>(word, &[(instruction & !IMMEDIATE_MASK) | (((distance >> 2) as i32) << 5 & IMMEDIATE_MASK)]);
        true
    }

    pub fn set_test_bit_branch_distance(word: &mut [u8], distance: i64) -> bool {
        const IMMEDIATE_MASK: i32 = 0x3fff << 5;
        let [instruction] = Self::read_instructions::<1>(word);
        assert!(Self::is_test_and_branch_immediate(instruction));
        if distance & 3 != 0 || !is_int(16, distance) {
            return false;
        }
        Self::write_instructions::<1>(word, &[(instruction & !IMMEDIATE_MASK) | (((distance >> 2) as i32) << 5 & IMMEDIATE_MASK)]);
        true
    }

    pub fn set_move_wide_immediates(two_words: &mut [u8], value: u32) -> bool {
        const IMMEDIATE_MASK: i32 = 0xffff << 5;
        let [low, high] = Self::read_instructions::<2>(two_words);
        assert!(Self::is_move_wide_immediate(low) && Self::is_move_wide_immediate(high));
        Self::write_instructions::<2>(
            two_words,
            &[(low & !IMMEDIATE_MASK) | (((value & 0xffff) << 5) as i32), (high & !IMMEDIATE_MASK) | (((value >> 16) << 5) as i32)],
        );
        true
    }

    pub unsafe fn replace_with_vm_halt(where_: *mut u8) {
        assert!(where_ as usize & 3 == 0);
        write_insn(where_, Self::data_cache_zero_virtual_address(RegisterID::Zr));
        Self::cache_flush(where_, 4);
    }

    pub unsafe fn replace_with_jump(where_: *mut u8, to: *const u8) {
        assert!(Self::can_emit_jump(where_, to));
        assert!(where_ as usize & 3 == 0);
        write_insn(where_, Self::unconditional_branch_immediate(false, Self::branch_displacement(where_, to)));
        Self::cache_flush(where_, 4);
    }

    pub unsafe fn replace_with_nops(where_: *mut u8, memory_to_fill_with_nops_in_bytes: usize) {
        Self::fill_nops(where_, memory_to_fill_with_nops_in_bytes);
        Self::cache_flush(where_, memory_to_fill_with_nops_in_bytes);
    }

    pub unsafe fn fill_nops(base: *mut u8, size: usize) {
        assert!(size % 4 == 0);
        assert!(base as usize & 3 == 0);
        for n in 0..size / 4 {
            write_insn(base.add(n * 4), Self::nop_pseudo());
        }
    }

    pub unsafe fn fill_near_tail_call(from: *mut u8, to: *const u8) {
        assert!(from as usize & 3 == 0);
        let offset = Self::branch_displacement(from, to);
        write_insn(from, Self::unconditional_branch_immediate(false, offset));
        Self::cache_flush(from, 4);
    }

    pub const fn max_jump_replacement_size() -> isize {
        4
    }

    pub const fn patchable_jump_size() -> isize {
        4
    }

    pub unsafe fn repatch_pointer(where_: *mut u8, value: usize) {
        Self::link_pointer(where_, value, true);
    }

    pub unsafe fn set_pointer(address: *mut u8, value: usize, rd: R, flush: bool) {
        let value = value as u64;
        let count = Self::NUMBER_OF_ADDRESS_ENCODING_INSTRUCTIONS;
        write_insn(address, Self::move_wide_imediate(DATASIZE_64, MOVE_WIDE_OP_Z, 0, get_halfword(value, 0), rd));
        for hw in 1..count {
            write_insn(insn_at_mut(address, hw), Self::move_wide_imediate(DATASIZE_64, MOVE_WIDE_OP_K, hw as i32, get_halfword(value, hw as i32), rd));
        }
        assert!(address as usize & 3 == 0);
        if flush {
            Self::cache_flush(address, 4 * count as usize);
        }
    }

    pub unsafe fn read_pointer(where_: *const u8) -> usize {
        let mut sf: Datasize = 0;
        let mut opc: MoveWideOp = 0;
        let mut hw = 0;
        let mut imm16 = 0u16;
        let mut rd_first = RegisterID::Zr;
        let expected = Self::disassemble_move_wide_imediate(where_, &mut sf, &mut opc, &mut hw, &mut imm16, &mut rd_first);
        debug_assert!(expected && sf != 0 && opc == MOVE_WIDE_OP_Z && hw == 0);
        let mut result = imm16 as usize;
        for index in 1..Self::NUMBER_OF_ADDRESS_ENCODING_INSTRUCTIONS {
            let mut rd = RegisterID::Zr;
            let expected = Self::disassemble_move_wide_imediate(insn_at(where_, index), &mut sf, &mut opc, &mut hw, &mut imm16, &mut rd);
            debug_assert!(expected && sf != 0 && opc == MOVE_WIDE_OP_K && hw == index as i32 && rd == rd_first);
            result |= (imm16 as usize) << (16 * index);
        }
        result
    }

    pub unsafe fn read_call_target(from: *const u8) -> usize {
        Self::read_pointer(insn_at(from, -1 - Self::NUMBER_OF_ADDRESS_ENCODING_INSTRUCTIONS))
    }

    pub unsafe fn relink_jump(from: *mut u8, to: *const u8, flush: bool) {
        let may_rewrite_previous_instruction = Self::disassemble_nop(from);
        Self::relink_jump_or_call(BranchType::JMP, from, from, to);
        if flush {
            if may_rewrite_previous_instruction {
                Self::cache_flush(insn_at_mut(from, -1), 8);
            } else {
                Self::flush_jump(from);
            }
        }
    }

    pub unsafe fn relink_call(from: *mut u8, to: *const u8, flush: bool) {
        let address = insn_at_mut(from, -1);
        Self::relink_jump_or_call(BranchType::CALL, address, address, to);
        if flush {
            Self::flush_call(from);
        }
    }

    pub unsafe fn relink_tail_call(from: *mut u8, to: *const u8, flush: bool) {
        debug_assert!(!Self::disassemble_nop(from));
        Self::link_jump_or_call(BranchType::JMP, from, from, to);
        if flush {
            Self::flush_tail_call(from);
        }
    }

    pub unsafe fn flush_jump(from: *mut u8) {
        Self::cache_flush(from, 4);
    }

    pub unsafe fn flush_call(from: *mut u8) {
        Self::cache_flush(insn_at_mut(from, -1), 4);
    }

    pub unsafe fn flush_tail_call(from: *mut u8) {
        Self::flush_jump(from);
    }

    #[allow(unused_variables)]
    pub unsafe fn cache_flush(code: *mut u8, size: usize) {
        #[cfg(all(target_arch = "aarch64", windows))]
        {
            FlushInstructionCache(GetCurrentProcess(), code as *const std::ffi::c_void, size);
        }
        #[cfg(all(target_arch = "aarch64", not(windows)))]
        {
            let page = 4096usize;
            let mut current = code as usize;
            let end = current + size;
            let first_page_end = (current & !(page - 1)) + page;
            if end <= first_page_end {
                Self::page_flush(current, end);
                return;
            }
            Self::page_flush(current, first_page_end);
            current = first_page_end;
            while current + page < end {
                Self::page_flush(current, current + page);
                current += page;
            }
            Self::page_flush(current, end);
        }
    }

    #[cfg(all(target_arch = "aarch64", not(windows)))]
    unsafe fn page_flush(begin: usize, end: usize) {
        #[cfg(target_os = "linux")]
        __clear_cache(begin as *mut std::ffi::c_char, end as *mut std::ffi::c_char);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (begin, end);
            std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        }
    }

    pub fn jump_size_delta(jump_type: JumpType, jump_link_type: JumpLinkType) -> i32 {
        jump_type.size() as i32 - jump_link_type.size() as i32
    }

    pub fn can_compact(jump_type: JumpType) -> bool {
        matches!(jump_type, JumpType::JumpNoCondition | JumpType::JumpCondition | JumpType::JumpCompareAndBranch | JumpType::JumpTestBit)
    }

    pub fn compute_jump_type(record: &mut LinkRecord, from: isize, to: isize) -> JumpLinkType {
        let jump_type = record.jump_type();
        let direct = |direct: JumpLinkType, bits: u32| -> bool {
            debug_assert!(from & 3 == 0 && to & 3 == 0);
            let mut relative = (to - from) as i64;
            if record.is_thunk() {
                relative += Self::jump_size_delta(jump_type, direct) as i64;
            }
            is_int(bits, relative)
        };
        let link_type = match jump_type {
            JumpType::JumpFixed => JumpLinkType::LinkInvalid,
            JumpType::JumpNoConditionFixedSize => JumpLinkType::LinkJumpNoCondition,
            JumpType::JumpConditionFixedSize => JumpLinkType::LinkJumpCondition,
            JumpType::JumpCompareAndBranchFixedSize => JumpLinkType::LinkJumpCompareAndBranch,
            JumpType::JumpTestBitFixedSize => JumpLinkType::LinkJumpTestBit,
            JumpType::JumpNoCondition => JumpLinkType::LinkJumpNoCondition,
            JumpType::JumpCondition => {
                if direct(JumpLinkType::LinkJumpConditionDirect, 21) {
                    JumpLinkType::LinkJumpConditionDirect
                } else {
                    JumpLinkType::LinkJumpCondition
                }
            }
            JumpType::JumpCompareAndBranch => {
                if direct(JumpLinkType::LinkJumpCompareAndBranchDirect, 21) {
                    JumpLinkType::LinkJumpCompareAndBranchDirect
                } else {
                    JumpLinkType::LinkJumpCompareAndBranch
                }
            }
            JumpType::JumpTestBit => {
                if direct(JumpLinkType::LinkJumpTestBitDirect, 16) {
                    JumpLinkType::LinkJumpTestBitDirect
                } else {
                    JumpLinkType::LinkJumpTestBit
                }
            }
        };
        record.set_link_type(link_type);
        link_type
    }

    pub fn branch_islands(&self) -> Option<&ARM64BranchIslands> {
        self.branch_islands.as_deref()
    }

    pub fn set_branch_islands(&mut self, islands: Option<Box<ARM64BranchIslands>>) {
        self.branch_islands = islands;
    }

    pub fn plan_branch_islands(&mut self, reach: i64) -> ARM64BranchIslands {
        let mut plan = ARM64BranchIslands::default();
        let longest_hop = reach / 2;
        let spacing = longest_hop / 2;
        self.sort_jumps_to_link();
        let jumps = &self.jumps_to_link;
        let mut last_pool = 0i64;
        for jump in jumps.iter() {
            let is_unconditional_jump = matches!(jump.jump_type(), JumpType::JumpNoCondition | JumpType::JumpNoConditionFixedSize)
                && jump.branch_type() == BranchType::JMP;
            let offset = jump.from() as i64 + 4;
            if !is_unconditional_jump || offset - last_pool < spacing {
                continue;
            }
            plan.pools.push(BranchIslandPool { emitted_offset: offset as i32, ..Default::default() });
            last_pool = offset;
        }
        for (record, jump) in jumps.iter().enumerate() {
            if jump.is_thunk() {
                continue;
            }
            let target = jump.to() as i64;
            let mut position = jump.from() as i64;
            let first_island = plan.islands.len() as u32;
            while (target - position).abs() > longest_hop {
                let mut pool;
                if target > position {
                    pool = plan.pools.partition_point(|p| p.emitted_offset as i64 <= position + longest_hop);
                    if pool != 0 && plan.pools[pool - 1].emitted_offset as i64 > position {
                        pool -= 1;
                    } else if pool == plan.pools.len() || plan.pools[pool].emitted_offset as i64 >= target {
                        break;
                    }
                } else {
                    pool = plan.pools.partition_point(|p| (p.emitted_offset as i64) < position - longest_hop);
                    if pool == plan.pools.len() || plan.pools[pool].emitted_offset as i64 >= position {
                        if pool == 0 || plan.pools[pool - 1].emitted_offset as i64 <= target {
                            break;
                        }
                        pool -= 1;
                    }
                }
                let index = plan.pools[pool].number_of_islands;
                plan.pools[pool].number_of_islands += 1;
                plan.islands.push(BranchIsland { pool: pool as u32, index });
                position = plan.pools[pool].emitted_offset as i64;
            }
            if plan.islands.len() as u32 > first_island {
                plan.far_branches.push(FarBranch { record: record as u32, first_island });
            }
        }
        if plan.islands.is_empty() {
            plan.pools.clear();
        }
        plan
    }

    pub unsafe fn link_branch_island(island: *mut u8, island_instruction: *const u8, to: *const u8) {
        Self::link_jump_or_call(BranchType::JMP, island, island_instruction, to);
    }

    fn sort_jumps_to_link(&mut self) {
        if self.jumps_to_link.windows(2).all(|w| w[0].from() <= w[1].from()) {
            return;
        }
        self.jumps_to_link.sort_by_key(|record| record.from());
    }

    pub fn jumps_to_link(&mut self) -> &mut Vec<LinkRecord> {
        self.sort_jumps_to_link();
        &mut self.jumps_to_link
    }

    pub unsafe fn link(record: &LinkRecord, from: *mut u8, from_instruction: *const u8, to: *const u8) -> BranchEncoding {
        match record.link_type() {
            JumpLinkType::LinkJumpNoCondition => {
                match record.branch_type() {
                    BranchType::JMP => Self::link_jump_or_call(BranchType::JMP, from, from_instruction, to),
                    BranchType::CALL => Self::link_jump_or_call(BranchType::CALL, from, from_instruction, to),
                    BranchType::RET => unreachable!(),
                }
                BranchEncoding::Direct
            }
            JumpLinkType::LinkJumpConditionDirect => {
                Self::link_conditional_branch(BranchTargetType::DirectBranch, record.condition(), from, from_instruction, to)
            }
            JumpLinkType::LinkJumpCondition => Self::link_conditional_branch(
                BranchTargetType::IndirectBranch,
                record.condition(),
                insn_at_mut(from, -1),
                insn_at(from_instruction, -1),
                to,
            ),
            JumpLinkType::LinkJumpCompareAndBranchDirect => Self::link_compare_and_branch(
                BranchTargetType::DirectBranch,
                record.condition(),
                record.is_64bit(),
                record.compare_register(),
                from,
                from_instruction,
                to,
            ),
            JumpLinkType::LinkJumpCompareAndBranch => Self::link_compare_and_branch(
                BranchTargetType::IndirectBranch,
                record.condition(),
                record.is_64bit(),
                record.compare_register(),
                insn_at_mut(from, -1),
                insn_at(from_instruction, -1),
                to,
            ),
            JumpLinkType::LinkJumpTestBitDirect => Self::link_test_and_branch(
                BranchTargetType::DirectBranch,
                record.condition(),
                record.bit_number(),
                record.compare_register(),
                from,
                from_instruction,
                to,
            ),
            JumpLinkType::LinkJumpTestBit => Self::link_test_and_branch(
                BranchTargetType::IndirectBranch,
                record.condition(),
                record.bit_number(),
                record.compare_register(),
                insn_at_mut(from, -1),
                insn_at(from_instruction, -1),
                to,
            ),
            JumpLinkType::LinkInvalid => {
                debug_assert!(false);
                BranchEncoding::Direct
            }
        }
    }

    pub fn branch_displacement(from: *const u8, to: *const u8) -> isize {
        (to as isize - from as isize) >> 2
    }

    pub fn can_emit_jump(from: *const u8, to: *const u8) -> bool {
        is_int(26, Self::branch_displacement(from, to) as i64)
    }

    fn check_movk(insn: i32, expected_hw: i32, expected_rd: R) -> bool {
        let mut sf: Datasize = 0;
        let mut opc: MoveWideOp = 0;
        let mut hw = 0;
        let mut imm16 = 0u16;
        let mut rd = RegisterID::Zr;
        let bytes = insn.to_le_bytes();
        let expected = unsafe { Self::disassemble_move_wide_imediate(bytes.as_ptr(), &mut sf, &mut opc, &mut hw, &mut imm16, &mut rd) };
        expected && sf == DATASIZE_64 && opc == MOVE_WIDE_OP_K && hw == expected_hw && rd == expected_rd
    }

    pub unsafe fn link_pointer(address: *mut u8, value: usize, flush: bool) {
        let mut sf: Datasize = 0;
        let mut opc: MoveWideOp = 0;
        let mut hw = 0;
        let mut imm16 = 0u16;
        let mut rd = RegisterID::Zr;
        let expected = Self::disassemble_move_wide_imediate(address, &mut sf, &mut opc, &mut hw, &mut imm16, &mut rd);
        debug_assert!(expected && sf != 0 && opc == MOVE_WIDE_OP_Z && hw == 0);
        for index in 1..Self::NUMBER_OF_ADDRESS_ENCODING_INSTRUCTIONS {
            debug_assert!(Self::check_movk(Self::read_insn(insn_at(address, index)), index as i32, rd));
        }
        Self::set_pointer(address, value, rd, flush);
    }

    pub unsafe fn link_jump_or_call(branch_type: BranchType, from: *mut u8, from_instruction: *const u8, to: *const u8) {
        debug_assert!(branch_type == BranchType::JMP || branch_type == BranchType::CALL);
        let mut link = false;
        let mut imm26 = 0;
        let is_branch_or_nop = Self::disassemble_unconditional_branch_immediate(from, &mut link, &mut imm26) || Self::disassemble_nop(from);
        debug_assert!(is_branch_or_nop);
        let is_call = branch_type == BranchType::CALL;
        debug_assert!(link == is_call || Self::disassemble_nop(from));
        debug_assert!(from as usize & 3 == 0 && to as usize & 3 == 0);
        assert!(Self::can_emit_jump(from_instruction, to));
        write_insn(from, Self::unconditional_branch_immediate(is_call, Self::branch_displacement(from_instruction, to)));
    }

    pub unsafe fn link_compare_and_branch(
        target_type: BranchTargetType,
        condition: Condition,
        is_64bit: bool,
        rt: R,
        from: *mut u8,
        from_instruction: *const u8,
        to: *const u8,
    ) -> BranchEncoding {
        assert!(from as usize & 3 == 0);
        debug_assert!(to as usize & 3 == 0);
        let offset = Self::branch_displacement(from_instruction, to);
        let use_direct = is_int(19, offset as i64);
        debug_assert!(target_type == BranchTargetType::IndirectBranch || use_direct);
        let size = if is_64bit { DATASIZE_64 } else { DATASIZE_32 };
        if use_direct || target_type == BranchTargetType::DirectBranch {
            write_insn(from, Self::compare_and_branch_immediate(size, condition == Condition::NE, offset as i32, rt));
            if target_type == BranchTargetType::IndirectBranch {
                write_insn(insn_at_mut(from, 1), Self::nop_pseudo());
                return BranchEncoding::DirectThenNop;
            }
            BranchEncoding::Direct
        } else {
            write_insn(from, Self::compare_and_branch_immediate(size, Self::invert(condition) == Condition::NE, 2, rt));
            Self::link_jump_or_call(BranchType::JMP, insn_at_mut(from, 1), insn_at(from_instruction, 1), to);
            BranchEncoding::InvertedThenJump
        }
    }

    pub unsafe fn link_conditional_branch(
        target_type: BranchTargetType,
        condition: Condition,
        from: *mut u8,
        from_instruction: *const u8,
        to: *const u8,
    ) -> BranchEncoding {
        assert!(from as usize & 3 == 0);
        debug_assert!(to as usize & 3 == 0);
        let offset = Self::branch_displacement(from_instruction, to);
        let use_direct = is_int(19, offset as i64);
        debug_assert!(target_type == BranchTargetType::IndirectBranch || use_direct);
        if use_direct || target_type == BranchTargetType::DirectBranch {
            write_insn(from, Self::conditional_branch_immediate(offset as i32, condition));
            if target_type == BranchTargetType::IndirectBranch {
                write_insn(insn_at_mut(from, 1), Self::nop_pseudo());
                return BranchEncoding::DirectThenNop;
            }
            BranchEncoding::Direct
        } else {
            write_insn(from, Self::conditional_branch_immediate(2, Self::invert(condition)));
            Self::link_jump_or_call(BranchType::JMP, insn_at_mut(from, 1), insn_at(from_instruction, 1), to);
            BranchEncoding::InvertedThenJump
        }
    }

    pub unsafe fn link_test_and_branch(
        target_type: BranchTargetType,
        condition: Condition,
        bit_number: u32,
        rt: R,
        from: *mut u8,
        from_instruction: *const u8,
        to: *const u8,
    ) -> BranchEncoding {
        assert!(from as usize & 3 == 0);
        debug_assert!(to as usize & 3 == 0);
        let offset = Self::branch_displacement(from_instruction, to);
        let use_direct = is_int(14, offset as i64);
        debug_assert!(target_type == BranchTargetType::IndirectBranch || use_direct);
        if use_direct || target_type == BranchTargetType::DirectBranch {
            write_insn(from, Self::test_and_branch_immediate(condition == Condition::NE, bit_number as i32, offset as i32, rt));
            if target_type == BranchTargetType::IndirectBranch {
                write_insn(insn_at_mut(from, 1), Self::nop_pseudo());
                return BranchEncoding::DirectThenNop;
            }
            BranchEncoding::Direct
        } else {
            write_insn(from, Self::test_and_branch_immediate(Self::invert(condition) == Condition::NE, bit_number as i32, 2, rt));
            Self::link_jump_or_call(BranchType::JMP, insn_at_mut(from, 1), insn_at(from_instruction, 1), to);
            BranchEncoding::InvertedThenJump
        }
    }

    pub unsafe fn relink_jump_or_call(branch_type: BranchType, from: *mut u8, from_instruction: *const u8, to: *const u8) -> BranchEncoding {
        debug_assert!(branch_type == BranchType::JMP || branch_type == BranchType::CALL);
        if branch_type == BranchType::JMP && Self::disassemble_nop(from) {
            let previous = insn_at_mut(from, -1);
            let previous_instruction = insn_at(from_instruction, -1);
            let mut op01 = 0u32;
            let mut imm19 = 0;
            let mut condition = Condition::EQ;
            if Self::disassemble_conditional_branch_immediate(previous, &mut op01, &mut imm19, &mut condition) {
                debug_assert!(op01 == 0);
                return Self::link_conditional_branch(BranchTargetType::IndirectBranch, condition, previous, previous_instruction, to);
            }
            let mut op_size: Datasize = 0;
            let mut op = false;
            let mut rt = RegisterID::Zr;
            if Self::disassemble_compare_and_branch_immediate(previous, &mut op_size, &mut op, &mut imm19, &mut rt) {
                return Self::link_compare_and_branch(
                    BranchTargetType::IndirectBranch,
                    if op { Condition::NE } else { Condition::EQ },
                    op_size == DATASIZE_64,
                    rt,
                    previous,
                    previous_instruction,
                    to,
                );
            }
            let mut imm14 = 0;
            let mut bit_number = 0u32;
            if Self::disassemble_test_and_branch_immediate(previous, &mut op, &mut bit_number, &mut imm14, &mut rt) {
                return Self::link_test_and_branch(
                    BranchTargetType::IndirectBranch,
                    if op { Condition::NE } else { Condition::EQ },
                    bit_number,
                    rt,
                    previous,
                    previous_instruction,
                    to,
                );
            }
        }
        Self::link_jump_or_call(branch_type, from, from_instruction, to);
        BranchEncoding::Direct
    }

    pub unsafe fn address_of(code: *mut u8, label: AssemblerLabel) -> *mut u8 {
        code.add(label.offset() as usize)
    }
}
