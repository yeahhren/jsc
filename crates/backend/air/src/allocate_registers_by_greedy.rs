// Ported from JavaScriptCore b3/air/AirAllocateRegistersByGreedy.cpp and AirAllocateRegistersByGreedy.h, BSD-2-Clause, Copyright Apple Inc.

use crate::code::Code;

pub fn allocate_registers_by_greedy(code: &mut Code) {
    greedy::allocate_registers_by_greedy(code)
}

mod greedy {
    use crate::arg::{is_any_def, is_any_use, is_cold_use, is_early_def, is_early_use, is_late_def, is_late_use, is_zdef, Arg, Role};
    use crate::basic_block::BlockId;
    use crate::code::Code;
    use crate::inst::{Inst, Origin};
    use crate::limits::*;
    use crate::opcode::Opcode;
    use crate::reg::{Reg, RegisterSet, IGNORE_VECTORS};
    use crate::stack_slot::{StackSlotId, StackSlotKind};
    use crate::tmp::Tmp;
    use crate::width::{bytes_for_width, conservative_width, for_each_bank, Bank, Width, FP, GP, NUM_BANKS};
    use std::cmp::Ordering;
    use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};

    macro_rules! cost_type {
        ($name:ident) => {
            #[derive(Clone, Copy, Default, PartialEq, PartialOrd, Debug)]
            pub(super) struct $name(f32);

            impl $name {
                pub(super) const fn new(value: f32) -> Self {
                    $name(value)
                }

                pub(super) fn value(self) -> f32 {
                    self.0
                }

                pub(super) fn subtract_saturating(&mut self, other: $name) {
                    if self.0.is_finite() {
                        self.0 -= other.0;
                        self.0 = self.0.max(0.0);
                    }
                }
            }

            impl std::ops::AddAssign for $name {
                fn add_assign(&mut self, other: $name) {
                    self.0 += other.0;
                }
            }

            impl std::ops::SubAssign for $name {
                fn sub_assign(&mut self, other: $name) {
                    self.0 -= other.0;
                }
            }

            impl std::ops::MulAssign<f32> for $name {
                fn mul_assign(&mut self, scalar: f32) {
                    self.0 *= scalar;
                }
            }

            impl std::ops::Mul<f32> for $name {
                type Output = $name;
                fn mul(self, scalar: f32) -> $name {
                    $name(self.0 * scalar)
                }
            }

            impl std::ops::Div<f32> for $name {
                type Output = $name;
                fn div(self, scalar: f32) -> $name {
                    $name(self.0 / scalar)
                }
            }
        };
    }

    cost_type!(UseDefCost);
    cost_type!(SpillCost);

    fn min_by_lt<T: PartialOrd>(a: T, b: T) -> T {
        if b < a {
            b
        } else {
            a
        }
    }

    fn max_by_lt<T: PartialOrd>(a: T, b: T) -> T {
        if a < b {
            b
        } else {
            a
        }
    }

    const UNSPILLABLE_COST: SpillCost = SpillCost::new(f32::INFINITY);
    const FAST_TMP_SPILL_COST: SpillCost = SpillCost::new(f32::MAX);
    const MAX_SPILLABLE_SPILL_COST: SpillCost = SpillCost::new(f32::MAX);

    const MAX_LOOP_SPLIT_DEPTH: u32 = 32;
    const ZERO_COST_EPSILON: UseDefCost = UseDefCost::new(1e-6);

    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
    #[repr(u32)]
    enum InsertionPhase {
        SpillMoveTo,
        AroundLoopExitFixup,
        ClobberMoveTo,
        IntraBlockMoveTo,
        IntraBlockMoveFrom,
        ClobberMoveFrom,
        AroundLoopEntryFixup,
        SpillMoveFrom,
    }

    fn verbose() -> bool {
        std::env::var_os("JSC_airGreedyRegAllocVerbose").is_some()
    }

    type Point = u32;

    #[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
    struct Interval {
        begin: Point,
        end: Point,
    }

    impl Interval {
        fn new(begin: Point, end: Point) -> Interval {
            Interval { begin, end }
        }

        fn point(point: Point) -> Interval {
            Interval { begin: point, end: point + 1 }
        }

        fn begin(&self) -> Point {
            self.begin
        }

        fn end(&self) -> Point {
            self.end
        }

        fn distance(&self) -> usize {
            (self.end - self.begin) as usize
        }

        fn is_set(&self) -> bool {
            *self != Interval::default()
        }

        fn contains(&self, point: Point) -> bool {
            self.begin <= point && point < self.end
        }

        fn overlaps(&self, other: &Interval) -> bool {
            self.begin < other.end && other.begin < self.end
        }

        fn union_with(&mut self, other: Interval) {
            self.begin = self.begin.min(other.begin);
            self.end = self.end.max(other.end);
        }
    }

    impl std::fmt::Display for Interval {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "[{}, {})", self.begin, self.end)
        }
    }

    const PRE: u32 = 0;
    const EARLY: u32 = 1;
    const LATE: u32 = 2;
    const POST: u32 = 3;
    const POINTS_PER_INST: u32 = 4;

    const SPLIT_MIN_RANGE_SIZE: usize = 4 * POINTS_PER_INST as usize;

    const SPILL_COST_SIZE_BIAS: u32 = 25000 * POINTS_PER_INST;

    #[derive(Default)]
    struct IntervalSet {
        map: BTreeMap<Point, (Point, Tmp)>,
    }

    impl IntervalSet {
        fn from_span(intervals: &[Interval], tmp: Tmp) -> IntervalSet {
            let mut map = BTreeMap::new();
            for interval in intervals {
                map.insert(interval.begin, (interval.end, tmp));
            }
            IntervalSet { map }
        }

        fn is_empty(&self) -> bool {
            self.map.is_empty()
        }

        fn insert(&mut self, interval: Interval, tmp: Tmp) {
            debug_assert!(!self.has_overlap(interval));
            self.map.insert(interval.begin, (interval.end, tmp));
        }

        fn erase(&mut self, interval: Interval) {
            let removed = self.map.remove(&interval.begin);
            debug_assert!(removed.map(|(end, _)| end) == Some(interval.end));
        }

        fn find(&self, interval: Interval) -> Option<(Interval, Tmp)> {
            if let Some((&begin, &(end, tmp))) = self.map.range(..interval.begin).next_back() {
                if end > interval.begin {
                    return Some((Interval::new(begin, end), tmp));
                }
            }
            if let Some((&begin, &(end, tmp))) = self.map.range(interval.begin..).next() {
                if begin < interval.end {
                    return Some((Interval::new(begin, end), tmp));
                }
            }
            None
        }

        fn has_overlap(&self, interval: Interval) -> bool {
            self.find(interval).is_some()
        }

        fn iter(&self) -> impl Iterator<Item = (Interval, Tmp)> + '_ {
            self.map.iter().map(|(&begin, &(end, tmp))| (Interval::new(begin, end), tmp))
        }
    }

    #[derive(Default)]
    struct LiveRange {
        intervals: Vec<Interval>,
        size: usize,
    }

    impl LiveRange {
        fn from_parts(intervals: Vec<Interval>, size: usize) -> LiveRange {
            let result = LiveRange { intervals, size };
            result.validate();
            result
        }

        fn validate(&self) {
            if cfg!(debug_assertions) {
                let mut size = 0;
                let mut prev: Option<&Interval> = None;
                for interval in &self.intervals {
                    debug_assert!(interval.begin() < interval.end());
                    if let Some(prev) = prev {
                        debug_assert!(prev.end() < interval.begin());
                    }
                    size += interval.distance();
                    prev = Some(interval);
                }
                debug_assert!(size == self.size);
            }
        }

        fn take(&mut self) -> LiveRange {
            std::mem::take(self)
        }

        fn union_of(left: &LiveRange, right: &LiveRange) -> LiveRange {
            let a_all = &left.intervals;
            let b_all = &right.intervals;
            let capacity = a_all.len() + b_all.len();
            if capacity == 0 {
                return LiveRange::default();
            }
            let mut a = 0usize;
            let mut b = 0usize;
            let mut next: Vec<Interval> = Vec::with_capacity(capacity);
            let mut size = 0usize;
            let mut take = |a: &mut usize, b: &mut usize| -> Interval {
                if *b == b_all.len() || (*a != a_all.len() && a_all[*a].begin() <= b_all[*b].begin()) {
                    *a += 1;
                    a_all[*a - 1]
                } else {
                    *b += 1;
                    b_all[*b - 1]
                }
            };
            let mut current = take(&mut a, &mut b);
            while a != a_all.len() || b != b_all.len() {
                let interval = take(&mut a, &mut b);
                if interval.begin() <= current.end() {
                    current.union_with(interval);
                } else {
                    next.push(current);
                    size += current.distance();
                    current = interval;
                }
            }
            next.push(current);
            size += current.distance();
            LiveRange::from_parts(next, size)
        }

        fn append(&mut self, interval: Interval) {
            debug_assert!(interval.is_set());
            if self.intervals.is_empty() || self.intervals.last().unwrap().end() < interval.begin() {
                self.intervals.push(interval);
            } else {
                debug_assert!(self.intervals.last().unwrap().end() == interval.begin());
                self.intervals.last_mut().unwrap().union_with(interval);
            }
            self.size += interval.distance();
            self.validate();
        }

        fn intervals(&self) -> &[Interval] {
            &self.intervals
        }

        fn size(&self) -> usize {
            self.size
        }

        fn contains(&self, point: Point) -> bool {
            for interval in &self.intervals {
                if interval.end() <= point {
                    continue;
                }
                return interval.begin() <= point;
            }
            false
        }

        fn overlaps(&self, other: &LiveRange) -> bool {
            let mine = &self.intervals;
            let theirs = &other.intervals;
            if mine.is_empty()
                || theirs.is_empty()
                || mine.last().unwrap().end() <= theirs[0].begin()
                || theirs.last().unwrap().end() <= mine[0].begin()
            {
                return false;
            }
            let mut other_iter = 0usize;
            for interval in mine {
                while other_iter != theirs.len() && theirs[other_iter].end() <= interval.begin() {
                    other_iter += 1;
                }
                if other_iter == theirs.len() {
                    return false;
                }
                if theirs[other_iter].begin() < interval.end() {
                    return true;
                }
            }
            false
        }

        fn subtract(a: &LiveRange, b: &LiveRange) -> LiveRange {
            let mut result = LiveRange::default();
            let a_all = &a.intervals;
            let b_all = &b.intervals;
            let mut a_iter = 0usize;
            let mut b_iter = 0usize;
            if a_iter == a_all.len() {
                return result;
            }
            let mut interval = a_all[a_iter];
            a_iter += 1;
            loop {
                while b_iter != b_all.len() && b_all[b_iter].end() <= interval.begin() {
                    b_iter += 1;
                }
                if b_iter != b_all.len() && b_all[b_iter].overlaps(&interval) {
                    if interval.begin() < b_all[b_iter].begin() {
                        result.append(Interval::new(interval.begin(), b_all[b_iter].begin()));
                    }
                    if b_all[b_iter].end() < interval.end() {
                        interval = Interval::new(b_all[b_iter].end(), interval.end());
                        continue;
                    }
                } else {
                    result.append(interval);
                }
                if a_iter == a_all.len() {
                    break;
                }
                interval = a_all[a_iter];
                a_iter += 1;
            }
            result.validate();
            result
        }
    }

    impl std::fmt::Display for LiveRange {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{{ ")?;
            for (i, interval) in self.intervals.iter().enumerate() {
                write!(f, "{}{}", if i != 0 { ", " } else { "" }, interval)?;
            }
            write!(f, " }}[{}]", self.size)
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
    #[repr(u8)]
    enum Stage {
        New,
        Unspillable,
        TryAllocate,
        TrySplit,
        Spill,
        Assigned,
        Coalesced,
        Spilled,
        Replaced,
    }

    const STAGE_MAX_IN_QUEUE: Stage = Stage::Spill;

    impl Stage {
        fn from_u64(v: u64) -> Stage {
            match v {
                0 => Stage::New,
                1 => Stage::Unspillable,
                2 => Stage::TryAllocate,
                3 => Stage::TrySplit,
                4 => Stage::Spill,
                5 => Stage::Assigned,
                6 => Stage::Coalesced,
                7 => Stage::Spilled,
                _ => Stage::Replaced,
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct TmpPriority {
        tmp: Tmp,
        priority: u64,
    }

    const STAGE_BITS: u32 = 3;
    const STAGE_SHIFT: u32 = 64 - STAGE_BITS;
    const MAYBE_COALESCABLE_BITS: u32 = 1;
    const MAYBE_COALESCABLE_SHIFT: u32 = STAGE_SHIFT - MAYBE_COALESCABLE_BITS;
    const IS_GLOBAL_BITS: u32 = 1;
    const IS_GLOBAL_SHIFT: u32 = MAYBE_COALESCABLE_SHIFT - IS_GLOBAL_BITS;
    const RANGE_SIZE_BITS: u32 = 39;
    const RANGE_SIZE_SHIFT: u32 = IS_GLOBAL_SHIFT - RANGE_SIZE_BITS;
    const TMP_INDEX_BITS: u32 = 20;
    const TMP_INDEX_SHIFT: u32 = RANGE_SIZE_SHIFT - TMP_INDEX_BITS;
    const _: () = assert!(TMP_INDEX_SHIFT == 0);
    const _: () = assert!((STAGE_MAX_IN_QUEUE as u64) < (1u64 << STAGE_BITS));

    impl TmpPriority {
        fn pack_priority(&mut self, val: u64, num_bits: u32, shift: u32, reverse: bool) {
            let mask = (1u64 << num_bits) - 1;
            let mut val = val & mask;
            if reverse {
                val = mask - val;
            }
            self.priority |= val << shift;
        }

        fn new(tmp: Tmp, stage: Stage, range_size_or_start: usize, maybe_coalescable: bool, is_global: bool) -> TmpPriority {
            debug_assert!(!tmp.is_reg());
            debug_assert!(stage <= STAGE_MAX_IN_QUEUE);
            let mut result = TmpPriority { tmp, priority: 0 };
            result.pack_priority(stage as u64, STAGE_BITS, STAGE_SHIFT, true);
            result.pack_priority(maybe_coalescable as u64, MAYBE_COALESCABLE_BITS, MAYBE_COALESCABLE_SHIFT, false);
            result.pack_priority(is_global as u64, IS_GLOBAL_BITS, IS_GLOBAL_SHIFT, false);
            result.pack_priority(range_size_or_start as u64, RANGE_SIZE_BITS, RANGE_SIZE_SHIFT, !is_global);
            result.pack_priority(tmp.tmp_index() as u64, TMP_INDEX_BITS, TMP_INDEX_SHIFT, true);
            result
        }

        fn tmp(&self) -> Tmp {
            self.tmp
        }

        fn stage(&self) -> Stage {
            let mask = (1u64 << STAGE_BITS) - 1;
            let mut stage_reversed = self.priority >> STAGE_SHIFT;
            stage_reversed &= mask;
            Stage::from_u64(mask - stage_reversed)
        }
    }

    impl PartialOrd for TmpPriority {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }

    impl Ord for TmpPriority {
        fn cmp(&self, other: &Self) -> Ordering {
            self.priority.cmp(&other.priority)
        }
    }

    impl std::fmt::Display for TmpPriority {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<{:?}, {:#x}>", self.tmp, self.priority)
        }
    }

    #[derive(Clone, Copy, Debug)]
    struct AllocatedInterval {
        interval: Interval,
        tmp: Tmp,
    }

    impl AllocatedInterval {
        fn from_pair(pair: (Interval, Tmp)) -> AllocatedInterval {
            AllocatedInterval { interval: pair.0, tmp: pair.1 }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum IterationStatus {
        Continue,
        Done,
    }

    #[derive(Default)]
    struct RegisterRange {
        allocations: IntervalSet,
        allocations_high64: IntervalSet,
    }

    impl RegisterRange {
        fn add(&mut self, tmp: Tmp, range: &LiveRange) {
            debug_assert!(!self.has_conflict(range, Width::W64));
            if self.allocations.is_empty() {
                self.allocations = IntervalSet::from_span(range.intervals(), tmp);
                return;
            }
            for interval in range.intervals() {
                debug_assert!(*interval != Interval::default());
                self.allocations.insert(*interval, tmp);
            }
        }

        fn add_clobber_high64(&mut self, reg: Reg, point: Point) {
            debug_assert!(reg.is_fpr());
            self.allocations_high64.insert(Interval::point(point), Tmp::from_reg(reg));
        }

        fn evict(&mut self, range: &LiveRange) {
            for interval in range.intervals() {
                self.allocations.erase(*interval);
            }
        }

        fn has_conflict(&self, range: &LiveRange, width: Width) -> bool {
            for interval in range.intervals() {
                if self.allocations.has_overlap(*interval) {
                    return true;
                }
            }
            if width <= Width::W64 {
                return false;
            }
            for interval in range.intervals() {
                if self.allocations_high64.has_overlap(*interval) {
                    return true;
                }
            }
            false
        }

        fn for_each_conflict(
            &mut self,
            range: &LiveRange,
            width: Width,
            func: &mut dyn FnMut(&mut RegisterRange, &mut AllocatedInterval) -> IterationStatus,
        ) {
            let status = self.for_each_conflict_impl(false, range, func);
            if width > Width::W64 && status == IterationStatus::Continue {
                self.for_each_conflict_impl(true, range, func);
            }
        }

        fn first_conflict(&self, interval: Interval) -> Option<AllocatedInterval> {
            self.allocations.find(interval).map(AllocatedInterval::from_pair)
        }

        fn for_each_conflict_in_high64(
            &mut self,
            range: &LiveRange,
            func: &mut dyn FnMut(&mut RegisterRange, &mut AllocatedInterval) -> IterationStatus,
        ) {
            self.for_each_conflict_impl(true, range, func);
        }

        fn is_empty(&self) -> bool {
            self.allocations.is_empty() && self.allocations_high64.is_empty()
        }

        fn for_each_conflict_impl(
            &mut self,
            high64: bool,
            range: &LiveRange,
            func: &mut dyn FnMut(&mut RegisterRange, &mut AllocatedInterval) -> IterationStatus,
        ) -> IterationStatus {
            for interval in range.intervals() {
                let mut interval = *interval;
                loop {
                    let set = if high64 { &self.allocations_high64 } else { &self.allocations };
                    let Some(interval_and_tmp) = set.find(interval) else {
                        break;
                    };
                    let mut conflict = AllocatedInterval::from_pair(interval_and_tmp);
                    if func(self, &mut conflict) == IterationStatus::Done {
                        return IterationStatus::Done;
                    }
                    if interval.end() <= conflict.interval.end() {
                        break;
                    }
                    interval = Interval::new(conflict.interval.end(), interval.end());
                }
            }
            IterationStatus::Continue
        }
    }

    impl std::fmt::Display for RegisterRange {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let dump_set = |f: &mut std::fmt::Formatter<'_>, set: &IntervalSet| -> std::fmt::Result {
                write!(f, "[")?;
                for (i, (interval, tmp)) in set.iter().enumerate() {
                    write!(f, "{}{{ {:?} {} }}", if i != 0 { ", " } else { "" }, tmp, interval)?;
                }
                write!(f, "]")
            };
            dump_set(f, &self.allocations)?;
            if !self.allocations_high64.is_empty() {
                write!(f, ", \u{2191}")?;
                dump_set(f, &self.allocations_high64)?;
            }
            Ok(())
        }
    }

    #[derive(Clone, Copy, Debug)]
    struct CoalescableEntry {
        tmp: Tmp,
        move_cost: f32,
    }

    #[derive(Default)]
    struct Coalescables {
        entries: Vec<CoalescableEntry>,
        is_sorted: bool,
    }

    impl Coalescables {
        const MAX_SIZE_WALKED: usize = 16;

        fn add(&mut self, tmp: Tmp, move_cost: f32) {
            debug_assert!(!self.is_sorted);
            debug_assert!(self.entries.is_empty() || self.entries.last().unwrap().tmp.bank() == tmp.bank());
            if self.entries.len() <= Self::MAX_SIZE_WALKED {
                for entry in &mut self.entries {
                    if entry.tmp == tmp {
                        entry.move_cost += move_cost;
                        return;
                    }
                }
            }
            self.entries.push(CoalescableEntry { tmp, move_cost });
        }

        fn merge_duplicates(&mut self) {
            if self.entries.len() <= Self::MAX_SIZE_WALKED {
                return;
            }
            self.entries.sort_by_key(|entry| entry.tmp.internal_value());
            let mut size = 0usize;
            for index in 0..self.entries.len() {
                let entry = self.entries[index];
                if size != 0 && self.entries[size - 1].tmp == entry.tmp {
                    self.entries[size - 1].move_cost += entry.move_cost;
                } else {
                    self.entries[size] = entry;
                    size += 1;
                }
            }
            self.entries.truncate(size);
        }

        fn remove(&mut self, target: Tmp) {
            debug_assert!(!self.is_sorted);
            for i in 0..self.entries.len() {
                if self.entries[i].tmp == target {
                    self.entries.swap_remove(i);
                    return;
                }
            }
            debug_assert!(false);
        }

        fn remove_all_matching(&mut self, mut predicate: impl FnMut(Tmp) -> bool) {
            debug_assert!(!self.is_sorted);
            let mut i = 0;
            while i < self.entries.len() {
                if predicate(self.entries[i].tmp) {
                    self.entries.swap_remove(i);
                } else {
                    i += 1;
                }
            }
        }

        fn sort(&mut self, bank: Bank) {
            debug_assert!(!self.is_sorted);
            self.entries.sort_unstable_by_key(|entry| entry.tmp.tmp_index_for_bank(bank));
            if cfg!(debug_assertions) {
                self.is_sorted = true;
            }
        }

        fn contains(&self, bank: Bank, target: Tmp) -> bool {
            debug_assert!(self.is_sorted || self.entries.is_empty());
            let key = target.tmp_index_for_bank(bank);
            let index = self.entries.partition_point(|entry| entry.tmp.tmp_index_for_bank(bank) < key);
            index != self.entries.len() && self.entries[index].tmp == target
        }

        fn size(&self) -> usize {
            self.entries.len()
        }

        fn is_empty(&self) -> bool {
            self.entries.is_empty()
        }

        fn iter(&self) -> std::slice::Iter<'_, CoalescableEntry> {
            self.entries.iter()
        }
    }

    impl std::fmt::Display for Coalescables {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "[")?;
            for (i, entry) in self.entries.iter().enumerate() {
                write!(f, "{}({:?}, {})", if i != 0 { ", " } else { "" }, entry.tmp, entry.move_cost)?;
            }
            write!(f, "]")
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    #[repr(u8)]
    enum Spillability {
        #[default]
        Spillable,
        FastTmp,
        Unspillable,
    }

    struct TmpData {
        live_range: LiveRange,
        coalescables: Coalescables,
        use_def_cost: UseDefCost,
        cumulative_fixup_cost: UseDefCost,
        spill_slot_table_index: u32,
        allocation_failed_at_epoch: u32,
        eviction_failed_at_epoch: u32,
        clobbered_regs: u64,
        has_clobbered_regs: bool,
        split_around_clobbers_metadata_index: u32,
        has_cold_use: bool,
        pays_for_callee_save: bool,
        spans_stretch: bool,
        is_cluster_over_blocks: bool,
        is_only_read_at_some_clobber: bool,
        is_on_stack_in_some_blocks: bool,
        stage: Stage,
        spillability: Spillability,
        preferred_reg: Reg,
        assigned: Reg,
        split_from: Tmp,
        second_preferred_reg: Reg,
        preferred_weight: f32,
        second_preferred_weight: f32,
        spill_cost_discount: f32,
        neighbours: [Tmp; 2],
        frequency_of_cuts: f32,
    }

    impl Default for TmpData {
        fn default() -> Self {
            TmpData {
                live_range: LiveRange::default(),
                coalescables: Coalescables::default(),
                use_def_cost: UseDefCost::new(0.0),
                cumulative_fixup_cost: UseDefCost::new(0.0),
                spill_slot_table_index: 0,
                allocation_failed_at_epoch: 0,
                eviction_failed_at_epoch: 0,
                clobbered_regs: 0,
                has_clobbered_regs: false,
                split_around_clobbers_metadata_index: 0,
                has_cold_use: false,
                pays_for_callee_save: false,
                spans_stretch: false,
                is_cluster_over_blocks: false,
                is_only_read_at_some_clobber: false,
                is_on_stack_in_some_blocks: false,
                stage: Stage::New,
                spillability: Spillability::Spillable,
                preferred_reg: Reg::default(),
                assigned: Reg::default(),
                split_from: Tmp::none(),
                second_preferred_reg: Reg::default(),
                preferred_weight: 0.0,
                second_preferred_weight: 0.0,
                spill_cost_discount: 0.0,
                neighbours: [Tmp::none(); 2],
                frequency_of_cuts: 0.0,
            }
        }
    }

    impl std::fmt::Display for TmpData {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(
                f,
                "{{stage = {:?} liveRange = {}, preferredReg = {:?}, coalescables = {}, useDefCost = {}, spillability = {:?}, assigned = {:?}, spillSlotTableIndex = {}, splitAroundClobbersMetadataIndex = {}}}",
                self.stage,
                self.live_range,
                self.preferred_reg,
                self.coalescables,
                self.use_def_cost.value(),
                self.spillability,
                self.assigned,
                self.spill_slot_table_index,
                self.split_around_clobbers_metadata_index
            )
        }
    }

    impl TmpData {
        fn spill_cost(&self) -> SpillCost {
            match self.spillability {
                Spillability::Unspillable => return UNSPILLABLE_COST,
                Spillability::FastTmp => return FAST_TMP_SPILL_COST,
                Spillability::Spillable => {}
            }
            debug_assert!(self.live_range.size() != 0);
            let mut weight = self.use_def_cost.value();
            weight = (weight - self.spill_cost_discount).max(weight / 8.0);
            let cost = SpillCost::new(weight / (self.live_range.size() as f32 + SPILL_COST_SIZE_BIAS as f32));
            min_by_lt(cost, MAX_SPILLABLE_SPILL_COST)
        }

        fn validate(&self) {
            debug_assert!(self.assigned.is_set() == (self.stage == Stage::Assigned));
            debug_assert!(self.live_range.intervals().is_empty() == (self.live_range.size() == 0));
            debug_assert!(self.stage != Stage::Spilled || self.spill_cost() != UNSPILLABLE_COST);
        }

        fn set_live_range(&mut self, range: LiveRange) {
            self.live_range = range;
            self.allocation_failed_at_epoch = 0;
            self.eviction_failed_at_epoch = 0;
            self.has_clobbered_regs = false;
        }

        fn set_pays_for_callee_save(&mut self) {
            self.pays_for_callee_save = true;
            self.allocation_failed_at_epoch = 0;
            self.eviction_failed_at_epoch = 0;
        }

        fn prefer(&mut self, reg: Reg, weight: f32) {
            if !reg.is_set() {
                return;
            }
            if !self.preferred_reg.is_set() || self.preferred_reg == reg {
                self.preferred_reg = reg;
                self.preferred_weight += weight;
                return;
            }
            if !self.second_preferred_reg.is_set() || self.second_preferred_reg == reg {
                self.second_preferred_reg = reg;
                self.second_preferred_weight += weight;
            }
        }

        fn wish_for(&self, reg: Reg) -> f32 {
            if reg == self.preferred_reg {
                return self.preferred_weight;
            }
            if reg == self.second_preferred_reg {
                self.second_preferred_weight
            } else {
                0.0
            }
        }

        fn forget_weightless_wish_for(&mut self, reg: Reg) {
            if reg == self.second_preferred_reg && self.second_preferred_weight == 0.0 {
                self.second_preferred_reg = Reg::default();
            }
            if reg != self.preferred_reg || self.preferred_weight != 0.0 {
                return;
            }
            self.preferred_reg = std::mem::take(&mut self.second_preferred_reg);
            self.preferred_weight = std::mem::replace(&mut self.second_preferred_weight, 0.0);
        }

        fn add_neighbor(&mut self, tmp: Tmp) {
            if self.neighbours[0] == tmp || self.neighbours[1] == tmp {
                return;
            }
            if !self.neighbours[0].is_set() {
                self.neighbours[0] = tmp;
            } else if !self.neighbours[1].is_set() {
                self.neighbours[1] = tmp;
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum FailureMemo {
        Allocation,
        Eviction,
        None,
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Clobbers {
        Exclude,
        Ignore,
    }

    #[derive(Clone, Copy)]
    struct Candidates {
        excluded_regs: u64,
        failed_at_epoch: u32,
    }

    impl Candidates {
        fn contains(&self, occupancy: &RegisterOccupancy, reg: Reg) -> bool {
            if (self.excluded_regs >> reg.index()) & 1 != 0 {
                return false;
            }
            !(self.failed_at_epoch != 0 && occupancy.last_removal_epoch[reg.index() as usize] <= self.failed_at_epoch)
        }
    }

    struct ClobberWalk {
        number_of_points: usize,
        next: usize,
        next_point: Point,
    }

    impl ClobberWalk {
        fn new(occupancy: &mut RegisterOccupancy) -> ClobberWalk {
            let number_of_points = occupancy.clobber_points.len();
            occupancy.dead_clobbers_at_point.clear();
            occupancy.dead_clobbers_at_point.resize(number_of_points, 0);
            let mut result = ClobberWalk { number_of_points, next: number_of_points, next_point: 0 };
            result.update_next_point(occupancy);
            result
        }

        fn next_point(&self) -> Point {
            self.next_point
        }

        fn regs_at_next_point(&self, occupancy: &RegisterOccupancy) -> u64 {
            occupancy.clobbered_regs_at_point[self.next - 1]
        }

        fn finish_next_point(&mut self, occupancy: &mut RegisterOccupancy, dead_clobbers: u64) {
            self.next -= 1;
            occupancy.dead_clobbers_at_point[self.next] = dead_clobbers;
            occupancy.regs_with_dead_clobbers |= dead_clobbers;
            self.update_next_point(occupancy);
        }

        fn last_point_has_dead_clobber(&self, occupancy: &RegisterOccupancy, bit: u64, point: Point) -> bool {
            self.next < self.number_of_points
                && occupancy.clobber_points[self.next] == point
                && (occupancy.dead_clobbers_at_point[self.next] & bit) != 0
        }

        fn take_dead_clobber_at_last_point(&mut self, occupancy: &mut RegisterOccupancy, bit: u64, point: Point) -> bool {
            if !self.last_point_has_dead_clobber(occupancy, bit, point) {
                return false;
            }
            occupancy.dead_clobbers_at_point[self.next] &= !bit;
            true
        }

        fn is_done(&self) -> bool {
            self.next == 0
        }

        fn update_next_point(&mut self, occupancy: &RegisterOccupancy) {
            self.next_point = if self.next != 0 { occupancy.clobber_points[self.next - 1] } else { Point::MAX };
        }
    }

    struct PointsClobberingAll {
        regs: u64,
        points: Vec<Point>,
    }

    struct RegisterOccupancy {
        reg_ranges: Vec<RegisterRange>,
        last_removal_epoch: Vec<u32>,
        removal_epoch: u32,
        clobber_points: Vec<Point>,
        clobbered_regs_at_point: Vec<u64>,
        all_clobbered_regs: u64,
        inst_first_clobber: Vec<u32>,
        clobbered_regs_in_chunk: Vec<u64>,
        points_clobbering_all: Vec<PointsClobberingAll>,
        clobber_points_read_for_calls: u64,
        dead_clobbers_at_point: Vec<u64>,
        regs_with_dead_clobbers: u64,
        reg_first_dead_clobber: Vec<u32>,
        reg_dead_clobbers: Vec<u32>,
        cost_in_front_of_dead_clobber: Vec<f64>,
        fresh_callee_saves: u64,
        callee_saves_clobbered_at_suspensions: u64,
        number_of_fresh_callee_saves: [u32; NUM_BANKS],
        number_of_callee_saves: [u32; NUM_BANKS],
    }

    const _: () = assert!((crate::reg::NUMBER_OF_GPRS as u32 + crate::reg::NUMBER_OF_FPRS as u32) <= 64);

    fn bit_of(reg: Reg) -> u64 {
        1u64 << reg.index()
    }

    fn for_each_set_bit(mut bits: u64, mut f: impl FnMut(usize)) {
        while bits != 0 {
            f(bits.trailing_zeros() as usize);
            bits &= bits - 1;
        }
    }

    fn lower_bound<T: PartialOrd>(slice: &[T], value: &T) -> usize {
        slice.partition_point(|x| x < value)
    }

    impl RegisterOccupancy {
        fn new() -> RegisterOccupancy {
            let n = Reg::max_index() as usize + 1;
            RegisterOccupancy {
                reg_ranges: (0..n).map(|_| RegisterRange::default()).collect(),
                last_removal_epoch: vec![0; n],
                removal_epoch: 1,
                clobber_points: Vec::new(),
                clobbered_regs_at_point: Vec::new(),
                all_clobbered_regs: 0,
                inst_first_clobber: Vec::new(),
                clobbered_regs_in_chunk: Vec::new(),
                points_clobbering_all: Vec::new(),
                clobber_points_read_for_calls: 0,
                dead_clobbers_at_point: Vec::new(),
                regs_with_dead_clobbers: 0,
                reg_first_dead_clobber: Vec::new(),
                reg_dead_clobbers: Vec::new(),
                cost_in_front_of_dead_clobber: Vec::new(),
                fresh_callee_saves: 0,
                callee_saves_clobbered_at_suspensions: 0,
                number_of_fresh_callee_saves: [0; NUM_BANKS],
                number_of_callee_saves: [0; NUM_BANKS],
            }
        }

        fn add_fresh_callee_save(&mut self, reg: Reg) {
            self.fresh_callee_saves |= bit_of(reg);
            let bank = if reg.is_gpr() { GP } else { FP };
            self.number_of_fresh_callee_saves[bank as usize] += 1;
            self.number_of_callee_saves[bank as usize] += 1;
        }

        fn set_callee_saves_clobbered_at_suspensions(&mut self, regs: u64) {
            self.callee_saves_clobbered_at_suspensions = regs;
        }

        fn record_clobbers(&mut self, ordinal: u32, early: u64, early_high64: u64, late: u64, late_high64: u64) {
            let position_of_early = ordinal * POINTS_PER_INST + EARLY;
            let position_of_late = ordinal * POINTS_PER_INST + LATE;
            if early != 0 {
                self.clobber_points.push(position_of_early);
                self.clobbered_regs_at_point.push(early);
            }
            if late != 0 {
                self.clobber_points.push(position_of_late);
                self.clobbered_regs_at_point.push(late);
            }
            self.all_clobbered_regs |= early | late;
            if (early_high64 | late_high64) != 0 {
                for_each_set_bit(early_high64, |index| {
                    self.reg_ranges[index].add_clobber_high64(Reg::from_index(index as u32), position_of_early);
                });
                for_each_set_bit(late_high64, |index| {
                    self.reg_ranges[index].add_clobber_high64(Reg::from_index(index as u32), position_of_late);
                });
            }
        }

        fn build_clobber_indices(&mut self, number_of_insts: u32) {
            if self.all_clobbered_regs == 0 {
                return;
            }
            self.inst_first_clobber.resize(number_of_insts as usize, 0);
            let number_of_points = self.clobber_points.len();
            let mut next = 0usize;
            for ordinal in 0..number_of_insts {
                while next < number_of_points && self.clobber_points[next] < ordinal * POINTS_PER_INST {
                    next += 1;
                }
                self.inst_first_clobber[ordinal as usize] = next as u32;
            }
            if number_of_points >= MIN_CLOBBER_POINTS_FOR_CHUNKS as usize {
                let per = CLOBBER_POINTS_PER_CHUNK as usize;
                self.clobbered_regs_in_chunk.clear();
                self.clobbered_regs_in_chunk.resize(number_of_points.div_ceil(per), 0);
                for index in 0..number_of_points {
                    self.clobbered_regs_in_chunk[index / per] |= self.clobbered_regs_at_point[index];
                }
            }
        }

        fn number_of_clobber_points(&self) -> usize {
            self.clobber_points.len()
        }

        fn clobber_points(&self) -> &[Point] {
            &self.clobber_points
        }

        fn has_clobber_at_inst_of(&self, point: Point) -> bool {
            let ordinal = (point / POINTS_PER_INST) as usize;
            if ordinal >= self.inst_first_clobber.len() {
                return false;
            }
            let first = self.inst_first_clobber[ordinal] as usize;
            first < self.clobber_points.len() && (self.clobber_points[first] / POINTS_PER_INST) as usize == ordinal
        }

        fn clobber_points_read_for_calls(&self) -> u64 {
            self.clobber_points_read_for_calls
        }

        fn all_clobbered_regs(&self) -> u64 {
            self.all_clobbered_regs
        }

        fn candidates_for(&self, tmp_data: &mut TmpData, memo: FailureMemo, clobbers: Clobbers) -> Candidates {
            let mut excluded_regs = if tmp_data.pays_for_callee_save { 0 } else { self.fresh_callee_saves };
            if clobbers == Clobbers::Exclude {
                excluded_regs |= self.clobbered_regs(tmp_data);
            }
            Candidates { excluded_regs, failed_at_epoch: Self::failed_at_epoch(tmp_data, memo) }
        }

        fn remember_failure(&self, tmp_data: &mut TmpData, memo: FailureMemo) {
            match memo {
                FailureMemo::Allocation => tmp_data.allocation_failed_at_epoch = self.removal_epoch,
                FailureMemo::Eviction => tmp_data.eviction_failed_at_epoch = self.removal_epoch,
                FailureMemo::None => {}
            }
        }

        fn has_conflict(&self, reg: Reg, tmp_data: &TmpData, width: Width) -> bool {
            self.reg_ranges[reg.index() as usize].has_conflict(&tmp_data.live_range, width)
        }

        fn for_each_tmp_conflict(
            &mut self,
            reg: Reg,
            range: &LiveRange,
            width: Width,
            func: &mut dyn FnMut(&mut RegisterRange, &mut AllocatedInterval) -> IterationStatus,
        ) {
            self.reg_ranges[reg.index() as usize].for_each_conflict(range, width, func);
        }

        fn for_each_conflict(
            &mut self,
            reg: Reg,
            range: &LiveRange,
            width: Width,
            func: &mut dyn FnMut(&mut RegisterRange, &mut AllocatedInterval) -> IterationStatus,
        ) {
            if self.clobber_points.len() > MIN_CLOBBER_POINTS_TO_LEAP {
                self.for_each_conflict_impl(true, reg, range, width, func);
            } else {
                self.for_each_conflict_impl(false, reg, range, width, func);
            }
        }

        fn clobbered_regs(&self, tmp_data: &mut TmpData) -> u64 {
            if tmp_data.has_clobbered_regs {
                return tmp_data.clobbered_regs;
            }
            let mut result = 0u64;
            let points = &self.clobber_points;
            let number_of_points = points.len();
            let per = CLOBBER_POINTS_PER_CHUNK as usize;
            for interval in tmp_data.live_range.intervals() {
                if result == self.all_clobbered_regs {
                    break;
                }
                let mut index = self.inst_first_clobber[(interval.begin() / POINTS_PER_INST) as usize] as usize;
                while index < number_of_points && points[index] < interval.begin() {
                    index += 1;
                }
                while index < number_of_points && points[index] < interval.end() && result != self.all_clobbered_regs {
                    if index % per == 0 && !self.clobbered_regs_in_chunk.is_empty() {
                        while index + per <= number_of_points && points[index + per - 1] < interval.end() {
                            result |= self.clobbered_regs_in_chunk[index / per];
                            index += per;
                        }
                        if index == number_of_points || points[index] >= interval.end() {
                            break;
                        }
                    }
                    result |= self.clobbered_regs_at_point[index];
                    index += 1;
                }
            }
            tmp_data.clobbered_regs = result;
            tmp_data.has_clobbered_regs = true;
            result
        }

        fn number_of_dead_clobbers(&mut self, reg: Reg, range: &LiveRange, enough: usize) -> usize {
            if self.regs_with_dead_clobbers & bit_of(reg) == 0 {
                return 0;
            }
            let (own_start, own_end) = self.dead_clobbers_of(reg);
            let mut count = 0usize;
            for interval in range.intervals() {
                let own = &self.reg_dead_clobbers[own_start..own_end];
                let first = lower_bound(own, &self.first_clobber_not_before(interval.begin()));
                let end = first + lower_bound(&own[first..], &self.first_clobber_not_before(interval.end()));
                count += end - first;
                if count >= enough {
                    break;
                }
            }
            count
        }

        fn cost_of_dead_clobbers(&mut self, reg: Reg, range: &LiveRange, costs: &[f32], enough: f64) -> f64 {
            if self.regs_with_dead_clobbers & bit_of(reg) == 0 {
                return 0.0;
            }
            let (own_start, own_end) = self.dead_clobbers_of(reg);
            if self.cost_in_front_of_dead_clobber.is_empty() {
                self.cost_in_front_of_dead_clobber.resize(self.reg_dead_clobbers.len() + 1, 0.0);
                let mut sum = 0.0f64;
                for i in 0..self.reg_dead_clobbers.len() {
                    self.cost_in_front_of_dead_clobber[i] = sum;
                    sum += costs[self.reg_dead_clobbers[i] as usize] as f64;
                }
                *self.cost_in_front_of_dead_clobber.last_mut().unwrap() = sum;
            }
            let mut sum = 0.0f64;
            for interval in range.intervals() {
                let own = &self.reg_dead_clobbers[own_start..own_end];
                let first = lower_bound(own, &self.first_clobber_not_before(interval.begin()));
                let end = first + lower_bound(&own[first..], &self.first_clobber_not_before(interval.end()));
                sum += self.cost_in_front_of_dead_clobber[own_start + end] - self.cost_in_front_of_dead_clobber[own_start + first];
                if sum >= enough {
                    break;
                }
            }
            sum
        }

        fn has_point_clobbering_all(&mut self, regs: u64, interval: Interval) -> bool {
            if !self.clobbered_regs_in_chunk.is_empty() {
                self.clobber_points_read_for_calls += 1;
                let which = self.points_clobbering_all(regs);
                let points = &self.points_clobbering_all[which].points;
                let first = lower_bound(points, &interval.begin());
                return first != points.len() && points[first] < interval.end();
            }
            let mut index = lower_bound(&self.clobber_points, &interval.begin());
            while index < self.clobber_points.len() && self.clobber_points[index] < interval.end() {
                self.clobber_points_read_for_calls += 1;
                if (self.clobbered_regs_at_point[index] & regs) == regs {
                    return true;
                }
                index += 1;
            }
            false
        }

        fn for_each_point_clobbering_all(&mut self, regs: u64, interval: Interval, mut func: impl FnMut(Point)) {
            if !self.clobbered_regs_in_chunk.is_empty() {
                let which = self.points_clobbering_all(regs);
                let mut point = lower_bound(&self.points_clobbering_all[which].points, &interval.begin());
                while point != self.points_clobbering_all[which].points.len()
                    && self.points_clobbering_all[which].points[point] < interval.end()
                {
                    self.clobber_points_read_for_calls += 1;
                    func(self.points_clobbering_all[which].points[point]);
                    point += 1;
                }
                return;
            }
            let mut index = lower_bound(&self.clobber_points, &interval.begin());
            while index < self.clobber_points.len() && self.clobber_points[index] < interval.end() {
                self.clobber_points_read_for_calls += 1;
                if (self.clobbered_regs_at_point[index] & regs) == regs {
                    func(self.clobber_points[index]);
                }
                index += 1;
            }
        }

        fn add(&mut self, tmp: Tmp, tmp_data: &TmpData, reg: Reg) {
            let bit = bit_of(reg);
            if (self.fresh_callee_saves & bit) != 0
                && (!tmp.is_reg()
                    || tmp_data.live_range.size() != 0
                    || (self.regs_with_dead_clobbers & !self.callee_saves_clobbered_at_suspensions & bit) != 0)
            {
                self.fresh_callee_saves &= !bit;
                self.removal_epoch += 1;
                self.last_removal_epoch[reg.index() as usize] = self.removal_epoch;
                let bank = if reg.is_gpr() { GP } else { FP };
                self.number_of_fresh_callee_saves[bank as usize] -= 1;
            }
            self.reg_ranges[reg.index() as usize].add(tmp, &tmp_data.live_range);
        }

        fn remove(&mut self, tmp_data: &TmpData, reg: Reg) {
            self.reg_ranges[reg.index() as usize].evict(&tmp_data.live_range);
            self.removal_epoch += 1;
            self.last_removal_epoch[reg.index() as usize] = self.removal_epoch;
        }

        fn number_of_fresh_callee_saves(&self, bank: Bank) -> u32 {
            self.number_of_fresh_callee_saves[bank as usize]
        }

        fn number_of_callee_saves(&self, bank: Bank) -> u32 {
            self.number_of_callee_saves[bank as usize]
        }

        fn range_of(&self, reg: Reg) -> &RegisterRange {
            &self.reg_ranges[reg.index() as usize]
        }

        fn failed_at_epoch(tmp_data: &TmpData, memo: FailureMemo) -> u32 {
            match memo {
                FailureMemo::Allocation => tmp_data.allocation_failed_at_epoch,
                FailureMemo::Eviction => tmp_data.eviction_failed_at_epoch,
                FailureMemo::None => 0,
            }
        }

        fn points_clobbering_all(&mut self, regs: u64) -> usize {
            for (i, known) in self.points_clobbering_all.iter().enumerate() {
                if known.regs == regs {
                    return i;
                }
            }
            let mut points = Vec::new();
            self.clobber_points_read_for_calls += self.clobber_points.len() as u64;
            for index in 0..self.clobber_points.len() {
                if (self.clobbered_regs_at_point[index] & regs) == regs {
                    points.push(self.clobber_points[index]);
                }
            }
            self.points_clobbering_all.push(PointsClobberingAll { regs, points });
            self.points_clobbering_all.len() - 1
        }

        fn first_clobber_not_before(&self, point: Point) -> u32 {
            let number_of_points = self.clobber_points.len() as u32;
            let ordinal = (point / POINTS_PER_INST) as usize;
            if ordinal >= self.inst_first_clobber.len() {
                return number_of_points;
            }
            let mut index = self.inst_first_clobber[ordinal];
            while index < number_of_points && self.clobber_points[index as usize] < point {
                index += 1;
            }
            index
        }

        fn dead_clobbers_of(&mut self, reg: Reg) -> (usize, usize) {
            if self.reg_first_dead_clobber.is_empty() {
                let max = Reg::max_index() as usize;
                self.reg_first_dead_clobber.resize(max + 2, 0);
                for &regs in &self.dead_clobbers_at_point {
                    let mut regs = regs;
                    while regs != 0 {
                        self.reg_first_dead_clobber[regs.trailing_zeros() as usize + 1] += 1;
                        regs &= regs - 1;
                    }
                }
                for i in 0..=max {
                    self.reg_first_dead_clobber[i + 1] += self.reg_first_dead_clobber[i];
                }
                self.reg_dead_clobbers.resize(*self.reg_first_dead_clobber.last().unwrap() as usize, 0);
                let mut next = self.reg_first_dead_clobber.clone();
                for clobber in 0..self.dead_clobbers_at_point.len() {
                    let mut regs = self.dead_clobbers_at_point[clobber];
                    while regs != 0 {
                        let r = regs.trailing_zeros() as usize;
                        self.reg_dead_clobbers[next[r] as usize] = clobber as u32;
                        next[r] += 1;
                        regs &= regs - 1;
                    }
                }
            }
            (
                self.reg_first_dead_clobber[reg.index() as usize] as usize,
                self.reg_first_dead_clobber[reg.index() as usize + 1] as usize,
            )
        }

        fn next_dead_clobber_for(&mut self, reg: Reg, from: usize) -> usize {
            let (start, end) = self.dead_clobbers_of(reg);
            let own = &self.reg_dead_clobbers[start..end];
            let iterator = lower_bound(own, &(from as u32));
            if iterator == own.len() {
                self.dead_clobbers_at_point.len()
            } else {
                own[iterator] as usize
            }
        }

        fn for_each_conflict_impl(
            &mut self,
            leaps: bool,
            reg: Reg,
            range: &LiveRange,
            width: Width,
            func: &mut dyn FnMut(&mut RegisterRange, &mut AllocatedInterval) -> IterationStatus,
        ) {
            let r = reg.index() as usize;
            let bit = bit_of(reg);
            if self.regs_with_dead_clobbers & bit == 0 {
                self.reg_ranges[r].for_each_conflict(range, width, func);
                return;
            }
            let number_of_points = self.clobber_points.len();
            for interval in range.intervals() {
                let mut interval = *interval;
                let mut clobber = self.inst_first_clobber[(interval.begin() / POINTS_PER_INST) as usize] as usize;
                while clobber < number_of_points && self.clobber_points[clobber] < interval.begin() {
                    clobber += 1;
                }
                loop {
                    let conflict = self.reg_ranges[r].first_conflict(interval);
                    let limit = match conflict {
                        Some(c) => c.interval.begin(),
                        None => interval.end(),
                    };
                    let mut consecutive_misses = 0u32;
                    while clobber < number_of_points && self.clobber_points[clobber] < limit {
                        if self.dead_clobbers_at_point[clobber] & bit == 0 {
                            if leaps {
                                consecutive_misses += 1;
                                if consecutive_misses > MAX_CONSECUTIVE_CLOBBER_MISSES {
                                    clobber = self.next_dead_clobber_for(reg, clobber) - 1;
                                    consecutive_misses = 0;
                                }
                            }
                            clobber += 1;
                            continue;
                        }
                        consecutive_misses = 0;
                        let mut dead_clobber =
                            AllocatedInterval { interval: Interval::point(self.clobber_points[clobber]), tmp: Tmp::from_reg(reg) };
                        if func(&mut self.reg_ranges[r], &mut dead_clobber) == IterationStatus::Done {
                            return;
                        }
                        clobber += 1;
                    }
                    let Some(mut conflict) = conflict else {
                        break;
                    };
                    if func(&mut self.reg_ranges[r], &mut conflict) == IterationStatus::Done {
                        return;
                    }
                    if interval.end() <= conflict.interval.end() {
                        break;
                    }
                    interval = Interval::new(conflict.interval.end(), interval.end());
                }
            }
            if width > Width::W64 {
                self.reg_ranges[r].for_each_conflict_in_high64(range, func);
            }
        }
    }

    #[derive(Default)]
    struct LoopData {
        range: LiveRange,
        boundary: LiveRange,
        has_exit_with_entry_clobbers: bool,
    }

    #[derive(Default)]
    struct UseDefList {
        inst_points: Vec<Point>,
    }

    impl UseDefList {
        fn add(&mut self, inst_point: Point) {
            if self.inst_points.is_empty() || *self.inst_points.last().unwrap() != inst_point {
                debug_assert!(self.inst_points.is_empty() || *self.inst_points.last().unwrap() < inst_point);
                self.inst_points.push(inst_point);
            }
        }

        fn use_defs(&self) -> &[Point] {
            &self.inst_points
        }
    }

    impl std::fmt::Display for UseDefList {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{:?}", self.inst_points)
        }
    }

    const MAX_ARGS_WALKED_TO_FIND_TMP: u32 = 64;

    pub(super) fn allocate_registers_by_greedy(code: &mut Code) {
        let _ = code;
        unimplemented!("the GreedyAllocator class of AirAllocateRegistersByGreedy is not ported yet")
    }
}
