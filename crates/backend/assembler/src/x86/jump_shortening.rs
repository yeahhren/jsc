// Ported from JavaScriptCore assembler/X86JumpShortening.h, BSD-2-Clause, Copyright Oven, Inc.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum X86JumpKind {
    Unconditional,
    Conditional,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X86EmittedJump {
    pub from: u32,
    pub kind: X86JumpKind,
    pub condition: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X86LinkedJump {
    pub from: u32,
    pub to: u32,
    pub kind: X86JumpKind,
    pub condition: u8,
    pub savings: u8,
    pub length_of_return: u8,
}

impl X86LinkedJump {
    pub fn new(from: u32, to: u32, kind: X86JumpKind, condition: u8) -> Self {
        X86LinkedJump { from, to, kind, condition, savings: 0, length_of_return: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X86ShortReturn {
    pub start: u32,
    pub length: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X86JumpShift {
    pub from: u32,
    pub shift: u32,
}

pub const X86_JUMP_SHIFT_STRETCH_SHIFT: u32 = 5;

pub fn find_emitted_jump(emitted_jumps: &[X86EmittedJump], from: u32) -> &X86EmittedJump {
    let found = emitted_jumps.partition_point(|j| j.from < from);
    assert!(found < emitted_jumps.len() && emitted_jumps[found].from == from);
    &emitted_jumps[found]
}

pub fn collect_x86_linked_jumps(
    code: &[u8],
    emitted_jumps: &[X86EmittedJump],
    jumps_to_next_instruction: &mut [u32],
    linked_jumps: &mut Vec<X86LinkedJump>,
) {
    debug_assert!(linked_jumps.is_empty());
    if !jumps_to_next_instruction.is_sorted() {
        jumps_to_next_instruction.sort_unstable();
    }
    linked_jumps.reserve(emitted_jumps.len());
    let mut next_listed = 0usize;
    let end_listed = jumps_to_next_instruction.len();
    for jump in emitted_jumps {
        debug_assert!(jump.from >= 4 && jump.from as usize <= code.len());
        let at = jump.from as usize - 4;
        let distance = u32::from_le_bytes([code[at], code[at + 1], code[at + 2], code[at + 3]]);
        if distance == 0 {
            if next_listed == end_listed || jumps_to_next_instruction[next_listed] != jump.from {
                continue;
            }
            next_listed += 1;
        }
        linked_jumps.push(X86LinkedJump::new(jump.from, jump.from.wrapping_add(distance), jump.kind, jump.condition));
    }
    assert!(next_listed == end_listed);
}

pub fn index_x86_jump_shifts(shifts: &[X86JumpShift], first_shift_by_stretch: &mut Vec<u32>) {
    debug_assert!(first_shift_by_stretch.is_empty());
    let Some(last_entry) = shifts.last() else {
        return;
    };
    first_shift_by_stretch.resize(((last_entry.from >> X86_JUMP_SHIFT_STRETCH_SHIFT) + 1) as usize, 0);
    let mut stretch = 0u32;
    for (i, entry) in shifts.iter().enumerate() {
        let last = entry.from >> X86_JUMP_SHIFT_STRETCH_SHIFT;
        while stretch <= last {
            first_shift_by_stretch[stretch as usize] = i as u32;
            stretch += 1;
        }
    }
}

pub fn shortened_jump_shift_at(shifts: &[X86JumpShift], first_shift_by_stretch: &[u32], offset: u32) -> u32 {
    let stretch = (offset >> X86_JUMP_SHIFT_STRETCH_SHIFT) as usize;
    if stretch >= first_shift_by_stretch.len() {
        return shifts.last().map_or(0, |s| s.shift);
    }
    let mut index = first_shift_by_stretch[stretch] as usize;
    while index < shifts.len() && shifts[index].from <= offset {
        index += 1;
    }
    if index != 0 {
        shifts[index - 1].shift
    } else {
        0
    }
}

#[derive(Clone, Copy, Default)]
struct UndecidedJump {
    index: u32,
    target_index: u32,
    distance: i16,
    savings: u16,
}

pub struct X86JumpShortener<'a> {
    code: &'a mut [u8],
    size: usize,
    jumps: &'a mut Vec<X86LinkedJump>,
    shifts: &'a mut Vec<X86JumpShift>,
    start_of_rare_code: u32,
    short_returns: &'a [X86ShortReturn],
    count: u32,
    undecided_count: u32,
    first_chained_jump: u32,
    first_copied_return: u32,
    first_jump_by_stretch: Vec<u32>,
    target_index: Vec<u32>,
    shift_before: Vec<u32>,
    applied_savings: Vec<u8>,
    undecided: Vec<UndecidedJump>,
    jumps_to_short_returns: Vec<(u32, u8)>,
    chain_keys: Vec<u64>,
}

impl<'a> X86JumpShortener<'a> {
    pub const SHORT_JUMP_OPCODE: u8 = 0xeb;
    pub const SHORT_CONDITIONAL_JUMP_OPCODE: u8 = 0x70;
    pub const SHORT_JUMP_LENGTH: u8 = 2;
    pub const SHORT_JUMP_REACH: i64 = 128;
    pub const MAX_SHRINK_FACTOR: i64 = 3;
    pub const MAX_CANDIDATE_DISTANCE: i64 = Self::MAX_SHRINK_FACTOR * Self::SHORT_JUMP_REACH;
    pub const MAX_SAVINGS: i64 = 4;
    pub const STRETCH_SHIFT: u32 = 4;
    pub const CHAIN_INDEX_BITS: u32 = 27;
    pub const CHAIN_RANK_BITS: u32 = 5;
    pub const NO_JUMP: u32 = u32::MAX;

    pub const fn long_jump_length(kind: X86JumpKind) -> u8 {
        match kind {
            X86JumpKind::Conditional => 6,
            X86JumpKind::Unconditional => 5,
        }
    }

    pub const fn savings_of(kind: X86JumpKind) -> u8 {
        Self::long_jump_length(kind) - Self::SHORT_JUMP_LENGTH
    }

    pub const fn savings_of_return(length_of_return: u8) -> u8 {
        Self::long_jump_length(X86JumpKind::Unconditional) - length_of_return
    }

    pub const fn fits_short_jump(distance: i64) -> bool {
        distance >= -Self::SHORT_JUMP_REACH && distance < Self::SHORT_JUMP_REACH
    }

    pub fn new(
        code: &'a mut [u8],
        jumps: &'a mut Vec<X86LinkedJump>,
        shifts: &'a mut Vec<X86JumpShift>,
        start_of_rare_code: u32,
        short_returns: &'a [X86ShortReturn],
    ) -> Self {
        let size = code.len();
        X86JumpShortener {
            code,
            size,
            jumps,
            shifts,
            start_of_rare_code,
            short_returns,
            count: 0,
            undecided_count: 0,
            first_chained_jump: u32::MAX,
            first_copied_return: u32::MAX,
            first_jump_by_stretch: Vec::new(),
            target_index: Vec::new(),
            shift_before: Vec::new(),
            applied_savings: Vec::new(),
            undecided: Vec::new(),
            jumps_to_short_returns: Vec::new(),
            chain_keys: Vec::new(),
        }
    }

    pub fn run(&mut self) -> usize {
        debug_assert!(self.shifts.is_empty());
        self.count = self.jumps.len() as u32;
        if self.count == 0 {
            return self.size;
        }
        let count = self.count as usize;
        self.first_jump_by_stretch.resize((self.size >> Self::STRETCH_SHIFT) + 1, 0);
        self.target_index.resize(count, 0);
        self.shift_before.resize(count + 1, 0);
        self.applied_savings.resize(count, 0);
        self.undecided.resize(count, UndecidedJump::default());
        if !self.index_jumps() {
            self.jumps.sort_by_key(|j| j.from);
            assert!(self.index_jumps());
        }
        if self.short_returns.is_empty() {
            self.classify_jumps::<false>();
        } else {
            self.classify_jumps::<true>();
        }
        self.find_short_jumps();
        if self.replace_long_jumps_with_returns() {
            self.drop_decided_jumps();
            self.sum_up_from(self.first_copied_return);
            self.find_short_jumps();
        }
        if self.chain_jumps_into_rare_code() {
            self.drop_decided_jumps();
            self.sum_up_from(self.first_chained_jump);
            self.find_short_jumps();
        }
        if self.shift_before[count] == 0 && self.first_copied_return == u32::MAX {
            for jump in self.jumps.iter_mut() {
                jump.savings = 0;
            }
            return self.size;
        }
        if self.first_copied_return == u32::MAX {
            self.compact_code::<false>()
        } else {
            self.compact_code::<true>()
        }
    }

    fn start_of(jump: &X86LinkedJump) -> u32 {
        jump.from - Self::long_jump_length(jump.kind) as u32
    }

    fn stays_long(&self, i: u32) -> bool {
        self.applied_savings[i as usize] == 0 && self.jumps[i as usize].length_of_return == 0
    }

    fn return_length_at(&self, to: u32) -> u8 {
        let found = self.short_returns.partition_point(|r| r.start < to);
        if found < self.short_returns.len() && self.short_returns[found].start == to {
            self.short_returns[found].length as u8
        } else {
            0
        }
    }

    fn replace_jump_with_return(&mut self, index: u32, length_of_return: u8) {
        self.jumps[index as usize].length_of_return = length_of_return;
        self.applied_savings[index as usize] = Self::savings_of_return(length_of_return);
        self.first_copied_return = self.first_copied_return.min(index);
    }

    fn replace_long_jumps_with_returns(&mut self) -> bool {
        let mut has_copied = false;
        let list = std::mem::take(&mut self.jumps_to_short_returns);
        for &(index, length_of_return) in &list {
            if !self.stays_long(index) {
                continue;
            }
            self.replace_jump_with_return(index, length_of_return);
            has_copied = true;
        }
        self.jumps_to_short_returns = list;
        has_copied
    }

    fn reaches_start_of(jump: &X86LinkedJump, other: &X86LinkedJump) -> bool {
        let target = Self::start_of(other) as i64;
        if target >= jump.from as i64 {
            return target - (jump.from as i64) < Self::SHORT_JUMP_REACH;
        }
        Self::start_of(jump) as i64 + Self::SHORT_JUMP_LENGTH as i64 - target <= Self::SHORT_JUMP_REACH
    }

    fn retarget_to_jump(&mut self, index: u32, relay: u32) {
        let relay_start = Self::start_of(&self.jumps[relay as usize]);
        let jump = &mut self.jumps[index as usize];
        jump.to = relay_start;
        let kind = jump.kind;
        self.target_index[index as usize] = relay;
        self.applied_savings[index as usize] = Self::savings_of(kind);
        self.first_chained_jump = self.first_chained_jump.min(index);
    }

    fn chain_key_of(jump: &X86LinkedJump, index: u32) -> u64 {
        debug_assert!((jump.condition as u32) + 1 < 1 << Self::CHAIN_RANK_BITS);
        let rank: u64 = if jump.kind == X86JumpKind::Conditional { jump.condition as u64 + 1 } else { 0 };
        ((jump.to as u64) << (Self::CHAIN_RANK_BITS + Self::CHAIN_INDEX_BITS)) | (rank << Self::CHAIN_INDEX_BITS) | index as u64
    }

    fn chain_index_of(key: u64) -> u32 {
        (key as u32) & ((1u32 << Self::CHAIN_INDEX_BITS) - 1)
    }

    fn chain_jumps_into_rare_code(&mut self) -> bool {
        if self.start_of_rare_code as usize >= self.size {
            return false;
        }
        assert!(self.count <= 1u32 << Self::CHAIN_INDEX_BITS);
        let mut keys = std::mem::take(&mut self.chain_keys);
        keys.clear();
        let rare_code = self.start_of_rare_code;
        let mut previous_key = 0u64;
        let mut some_stay_long = false;
        let mut is_ascending = true;
        for i in 0..self.count {
            let jump = &self.jumps[i as usize];
            if jump.to < rare_code {
                continue;
            }
            let key = Self::chain_key_of(jump, i);
            is_ascending &= previous_key <= key;
            previous_key = key;
            keys.push(key);
            some_stay_long |= self.applied_savings[i as usize] == 0;
        }
        if !some_stay_long {
            self.chain_keys = keys;
            return false;
        }
        if !is_ascending {
            keys.sort_unstable();
        }
        let mut has_chained = false;
        let all = &keys[..];
        let mut begin = 0usize;
        let target_shift = Self::CHAIN_RANK_BITS + Self::CHAIN_INDEX_BITS;
        while begin < all.len() {
            let target = all[begin] >> target_shift;
            let mut unconditional_jumps: &[u64] = &[];
            while begin < all.len() && all[begin] >> target_shift == target {
                let target_and_rank = all[begin] >> Self::CHAIN_INDEX_BITS;
                let mut end = begin + 1;
                while end < all.len() && all[end] >> Self::CHAIN_INDEX_BITS == target_and_rank {
                    end += 1;
                }
                let same_condition = &all[begin..end];
                if same_condition.len() > 1 || !unconditional_jumps.is_empty() {
                    has_chained |= self.chain_jumps_with_same_condition(same_condition, target as u32, unconditional_jumps);
                }
                let is_conditional = target_and_rank & ((1u64 << Self::CHAIN_RANK_BITS) - 1) != 0;
                if !is_conditional {
                    unconditional_jumps = same_condition;
                }
                begin = end;
            }
        }
        self.chain_keys = keys;
        has_chained
    }

    fn find_jump_to_chain_through(&self, ascending: &[u64], target: u32, index: u32) -> u32 {
        if ascending.is_empty() {
            return Self::NO_JUMP;
        }
        let data = &self.jumps[..];
        let jump = &data[index as usize];
        let ahead = ascending.partition_point(|&k| Self::chain_index_of(k) < index);
        let mut candidate = ahead;
        while candidate < ascending.len() && Self::reaches_start_of(jump, &data[Self::chain_index_of(ascending[candidate]) as usize]) {
            if data[Self::chain_index_of(ascending[candidate]) as usize].to == target {
                return Self::chain_index_of(ascending[candidate]);
            }
            candidate += 1;
        }
        let mut candidate = ahead;
        while candidate != 0 && Self::reaches_start_of(jump, &data[Self::chain_index_of(ascending[candidate - 1]) as usize]) {
            if data[Self::chain_index_of(ascending[candidate - 1]) as usize].to == target {
                return Self::chain_index_of(ascending[candidate - 1]);
            }
            candidate -= 1;
        }
        Self::NO_JUMP
    }

    fn chain_jumps_with_same_condition(&mut self, same_condition: &[u64], target: u32, unconditional_jumps: &[u64]) -> bool {
        let mut has_chained = false;
        let mut relay = same_condition.len();
        for place in 0..same_condition.len() {
            let index = Self::chain_index_of(same_condition[place]);
            if place == relay {
                continue;
            }
            if !self.stays_long(index) {
                if relay == same_condition.len() || relay < place {
                    relay = place;
                }
                continue;
            }
            let found = self.find_jump_to_chain_through(unconditional_jumps, target, index);
            if found != Self::NO_JUMP {
                self.retarget_to_jump(index, found);
                has_chained = true;
                continue;
            }
            let jump = self.jumps[index as usize];
            if relay == same_condition.len()
                || !Self::reaches_start_of(&jump, &self.jumps[Self::chain_index_of(same_condition[relay]) as usize])
            {
                relay = place;
                let mut ahead = place + 1;
                while ahead < same_condition.len()
                    && Self::reaches_start_of(&jump, &self.jumps[Self::chain_index_of(same_condition[ahead]) as usize])
                {
                    relay = ahead;
                    ahead += 1;
                }
                if relay == place {
                    continue;
                }
            }
            self.retarget_to_jump(index, Self::chain_index_of(same_condition[relay]));
            has_chained = true;
        }
        has_chained
    }

    fn index_jumps(&mut self) -> bool {
        let code_size = self.size;
        let mut stretch = 0usize;
        let mut end = 0u32;
        for i in 0..self.count as usize {
            let jump = self.jumps[i];
            let from = jump.from;
            if from < end {
                return false;
            }
            assert!(
                from - end >= Self::long_jump_length(jump.kind) as u32 && from as usize <= code_size && jump.to as usize <= code_size
            );
            end = from;
            let last = (from >> Self::STRETCH_SHIFT) as usize;
            while stretch <= last {
                self.first_jump_by_stretch[stretch] = i as u32;
                stretch += 1;
            }
        }
        let last = code_size >> Self::STRETCH_SHIFT;
        while stretch <= last {
            self.first_jump_by_stretch[stretch] = self.count;
            stretch += 1;
        }
        true
    }

    fn short_return_filter(&self) -> u64 {
        let mut filter = 0u64;
        for short_return in self.short_returns {
            filter |= 1u64 << (short_return.start % 64);
        }
        filter
    }

    fn classify_jumps<const HAS_SHORT_RETURNS: bool>(&mut self) {
        let jump_count = self.count;
        let filter = if HAS_SHORT_RETURNS { self.short_return_filter() } else { 0 };
        let mut next_undecided = 0usize;
        let mut sum = 0u32;
        for i in 0..jump_count {
            let iu = i as usize;
            let jump = self.jumps[iu];
            let to = jump.to;
            let savings = Self::savings_of(jump.kind);
            let mut distance = to as i64 - jump.from as i64;
            let mut target = self.first_jump_by_stretch[(to >> Self::STRETCH_SHIFT) as usize];
            while target < jump_count && self.jumps[target as usize].from <= to {
                target += 1;
            }
            self.target_index[iu] = target;
            self.shift_before[iu] = sum;
            if HAS_SHORT_RETURNS && (filter >> (to % 64)) & 1 != 0 && jump.kind == X86JumpKind::Unconditional {
                let length_of_return = self.return_length_at(to);
                if length_of_return != 0 && length_of_return <= Self::SHORT_JUMP_LENGTH {
                    self.replace_jump_with_return(i, length_of_return);
                    sum += self.applied_savings[iu] as u32;
                    continue;
                }
                if length_of_return != 0 {
                    self.jumps_to_short_returns.push((i, length_of_return));
                }
            }
            if distance >= 0 {
                if distance < Self::SHORT_JUMP_REACH {
                    self.applied_savings[iu] = savings;
                    sum += savings as u32;
                    continue;
                }
                self.applied_savings[iu] = 0;
                if distance > Self::MAX_CANDIDATE_DISTANCE
                    || distance - Self::MAX_SAVINGS * (target as i64 - i as i64 - 1) >= Self::SHORT_JUMP_REACH
                {
                    continue;
                }
            } else {
                let is_candidate = distance >= -Self::MAX_CANDIDATE_DISTANCE;
                distance += savings as i64;
                if distance >= -Self::SHORT_JUMP_REACH {
                    self.applied_savings[iu] = savings;
                    sum += savings as u32;
                    continue;
                }
                self.applied_savings[iu] = 0;
                if !is_candidate || distance + Self::MAX_SAVINGS * (i as i64 - target as i64) < -Self::SHORT_JUMP_REACH {
                    continue;
                }
            }
            self.undecided[next_undecided] = UndecidedJump { index: i, target_index: target, distance: distance as i16, savings: savings as u16 };
            next_undecided += 1;
        }
        self.shift_before[jump_count as usize] = sum;
        self.undecided_count = next_undecided as u32;
    }

    fn sum_up_from(&mut self, first: u32) {
        let mut sum = self.shift_before[first as usize];
        for i in first as usize..self.count as usize {
            sum += self.applied_savings[i] as u32;
            self.shift_before[i + 1] = sum;
        }
    }

    fn drop_decided_jumps(&mut self) {
        let mut kept = 0usize;
        for k in 0..self.undecided_count as usize {
            let entry = self.undecided[k];
            if self.applied_savings[entry.index as usize] == 0 && self.jumps[entry.index as usize].length_of_return == 0 {
                self.undecided[kept] = entry;
                kept += 1;
            }
        }
        self.undecided_count = kept as u32;
    }

    fn find_short_jumps(&mut self) {
        let mut left = self.undecided_count as usize;
        while left != 0 {
            let mut kept = 0usize;
            let mut first_changed = self.count;
            for k in 0..left {
                let jump = self.undecided[k];
                let distance =
                    jump.distance as i64 + self.shift_before[jump.index as usize] as i64 - self.shift_before[jump.target_index as usize] as i64;
                if !Self::fits_short_jump(distance) {
                    self.undecided[kept] = jump;
                    kept += 1;
                    continue;
                }
                self.applied_savings[jump.index as usize] = jump.savings as u8;
                first_changed = first_changed.min(jump.index);
            }
            if kept == left {
                break;
            }
            left = kept;
            self.sum_up_from(first_changed);
        }
        self.undecided_count = left as u32;
    }

    fn compact_code<const HAS_COPIED_RETURNS: bool>(&mut self) -> usize {
        let jump_count = self.count as usize;
        self.shifts.clear();
        self.shifts.reserve(jump_count);
        let mut input = 0usize;
        let mut out = 0usize;
        for i in 0..jump_count {
            let jump = self.jumps[i];
            let shift = self.shift_before[i + 1];
            let from = jump.from - shift;
            let to = jump.to.wrapping_sub(self.shift_before[self.target_index[i] as usize]);
            let distance = to.wrapping_sub(from);
            let savings = self.applied_savings[i];
            let length_of_return = if HAS_COPIED_RETURNS { jump.length_of_return } else { 0 };
            self.jumps[i] = X86LinkedJump { from, to, kind: jump.kind, condition: jump.condition, savings, length_of_return };
            if savings == 0 && length_of_return == 0 {
                let at = jump.from as usize - 4;
                self.code[at..at + 4].copy_from_slice(&distance.to_le_bytes());
                continue;
            }
            let start = jump.from as usize - Self::long_jump_length(jump.kind) as usize;
            if out != input {
                self.code.copy_within(input..start, out);
            }
            out += start - input;
            input = jump.from as usize;
            if savings != 0 || !HAS_COPIED_RETURNS {
                self.shifts.push(X86JumpShift { from: jump.from, shift });
            }
            if length_of_return != 0 {
                let source = if jump.to < jump.from { to } else { jump.to } as usize;
                self.code.copy_within(source..source + length_of_return as usize, out);
                out += length_of_return as usize;
                continue;
            }
            self.code[out] = if jump.kind == X86JumpKind::Conditional {
                Self::SHORT_CONDITIONAL_JUMP_OPCODE | jump.condition
            } else {
                Self::SHORT_JUMP_OPCODE
            };
            self.code[out + 1] = distance as u8;
            out += Self::SHORT_JUMP_LENGTH as usize;
        }
        self.code.copy_within(input..self.size, out);
        out + self.size - input
    }
}

pub fn shorten_x86_jumps(
    code: &mut [u8],
    jumps: &mut Vec<X86LinkedJump>,
    shifts: &mut Vec<X86JumpShift>,
    start_of_rare_code: u32,
    short_returns: &[X86ShortReturn],
) -> usize {
    X86JumpShortener::new(code, jumps, shifts, start_of_rare_code, short_returns).run()
}
