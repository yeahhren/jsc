// Ported from JavaScriptCore b3/air/AirAllocateRegistersByGreedy.cpp and AirAllocateRegistersByGreedy.h, BSD-2-Clause, Copyright Apple Inc.

use crate::code::Code;

pub fn allocate_registers_by_greedy(code: &mut Code) {
    greedy::allocate_registers_by_greedy(code)
}

mod greedy {
    use crate::arg::{is_any_def, is_any_use, is_cold_use, is_early_def, is_early_use, is_late_def, is_late_use, is_warm_use, is_zdef, timing, Arg, ArgKind, Role, Timing};
    use crate::basic_block::FrequentedBlock;
    use crate::bit_matrix_liveness::{BitMatrixLiveness, BitMatrixLivenessStatus};
    use crate::cfg::{BitVector, BlockWorklist};
    use crate::check_spill_slots::{check_spill_slots_are_written, PlacesOfValues, Words};
    use crate::dominators::Dominators;
    use crate::emit_shuffle::{create_shuffle, ShufflePair};
    use crate::ensure_dedicated_loop_entry_exit_blocks::ensure_dedicated_loop_entry_exit_blocks;
    use crate::fix_spills_after_terminals::fix_spills_after_terminals;
    use crate::form_traits::{admits_stack_only_in_extended_form, is_extended_form, Mentions, FORM_BANK_SHIFT, FORM_ROLE_SHIFT, FORM_TRAITS, FORM_WIDTH_SHIFT};
    use crate::insertion_set::{BlockInsertionSet, InsertionSet};
    use crate::liveness::Liveness;
    use crate::masm::V128;
    use crate::natural_loops::NaturalLoops;
    use crate::opcode::is_valid_form_static;
    use crate::phase_insertion_set::{PhaseInsertion, PhaseInsertionSet};
    use crate::policy::{LiveRangeSplitPolicy, RegisterPolicy};
    use crate::procedure::MoveOmittedByRegisterAllocator;
    use crate::reg::{GPRInfo, PreservedWidth};
    use crate::register_allocator_stats::AirAllocateRegistersStats;
    use crate::tmp_boundary_rows::{BlockEnds, BlockFacts, TmpBoundaryRows};
    use crate::tmp_width::TmpWidth;
    use crate::use_counts::UseCounts;
    use crate::width::conservative_width_without_vectors;
    use std::rc::Rc;
    use crate::basic_block::BlockId;
    use crate::code::Code;
    use crate::inst::Inst;
    use crate::limits::*;
    use crate::opcode::Opcode;
    use crate::reg::{Reg, RegisterSet, IGNORE_VECTORS};
    use crate::stack_slot::{StackSlotId, StackSlotKind};
    use crate::tmp::Tmp;
    use crate::width::{bytes_for_width, conservative_width, Bank, Width, FP, GP, NUM_BANKS};
    use std::cmp::Ordering;
    use std::collections::{BTreeMap, BinaryHeap};
    use crate::fx::{HashMap, HashSet};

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
            self.begin != self.end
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

    struct IntervalSet<V: Copy = Tmp> {
        map: BTreeMap<Point, (Point, V)>,
    }

    impl<V: Copy> Default for IntervalSet<V> {
        fn default() -> Self {
            IntervalSet { map: BTreeMap::new() }
        }
    }

    impl<V: Copy> IntervalSet<V> {
        fn from_span(intervals: &[Interval], tmp: V) -> IntervalSet<V> {
            let mut map = BTreeMap::new();
            for interval in intervals {
                map.insert(interval.begin, (interval.end, tmp));
            }
            IntervalSet { map }
        }

        fn is_empty(&self) -> bool {
            self.map.is_empty()
        }

        fn insert(&mut self, interval: Interval, tmp: V) {
            debug_assert!(!self.has_overlap(interval));
            self.map.insert(interval.begin, (interval.end, tmp));
        }

        fn erase(&mut self, interval: Interval) {
            let removed = self.map.remove(&interval.begin);
            debug_assert!(removed.map(|(end, _)| end) == Some(interval.end));
        }

        fn find(&self, interval: Interval) -> Option<(Interval, V)> {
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

        fn iter(&self) -> impl Iterator<Item = (Interval, V)> + '_ {
            self.map.iter().map(|(&begin, &(end, tmp))| (Interval::new(begin, end), tmp))
        }
    }

    #[derive(Default, Clone)]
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
            let take = |a: &mut usize, b: &mut usize| -> Interval {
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


    #[derive(Clone, Copy, Default)]
    struct MentionInLargeInst {
        is_known: bool,
        is_followed_by_others: bool,
        role_bits: u8,
        arg_index: u32,
        tmp_in_arg: u32,
    }

    impl MentionInLargeInst {
        fn new(arg_index: u32, tmp_in_arg: u32, role: Role) -> MentionInLargeInst {
            MentionInLargeInst { is_known: true, is_followed_by_others: false, role_bits: role as u8, arg_index, tmp_in_arg }
        }

        fn tmp_in(&self, inst: &Inst) -> Tmp {
            let mut result = Tmp::none();
            let mut i = 0u32;
            inst.args[self.arg_index as usize].for_each_tmp_fast_ref(|tmp| {
                if i == self.tmp_in_arg {
                    result = tmp;
                }
                i += 1;
            });
            result
        }

        fn set_tmp_in(&self, inst: &mut Inst, new_tmp: Tmp) {
            let mut i = 0u32;
            let target = self.tmp_in_arg;
            inst.args[self.arg_index as usize].for_each_tmp_fast(|tmp| {
                if i == target {
                    *tmp = new_tmp;
                }
                i += 1;
            });
        }

        fn role(&self) -> Role {
            Role::from_u8(self.role_bits)
        }

        fn is_only_cold_use(&self) -> bool {
            self.is_known && !self.is_followed_by_others && is_cold_use(self.role())
        }
    }

    #[derive(Clone, Copy, Default)]
    struct AroundClobbersSplit {
        tmp: Tmp,
    }

    #[derive(Default)]
    struct AroundClobbersSplitMetadata {
        original_tmp: Tmp,
        splits: Vec<AroundClobbersSplit>,
    }

    #[derive(Clone, Copy, Default)]
    struct IntraBlockSplit {
        tmp: Tmp,
        last_def_point: Point,
    }

    struct IntraBlockSplitMetadata {
        original_tmp: Tmp,
        splits: Vec<IntraBlockSplit>,
    }

    struct AroundLoopSplitMetadata {
        original_tmp: Tmp,
        loop_tmp: Tmp,
        loop_has_def: bool,
        loop_index: usize,
    }

    fn validate_form_traits() {
        for i in 0..Mentions::NUMBER_OF_ROLES {
            let role = Role::from_u8(i as u8);
            let traits = (if is_early_use(role) { Mentions::EARLY_USE } else { 0 })
                | (if is_late_use(role) { Mentions::LATE_USE } else { 0 })
                | (if is_early_def(role) { Mentions::EARLY_DEF } else { 0 })
                | (if is_late_def(role) { Mentions::LATE_DEF } else { 0 })
                | (if is_any_use(role) { Mentions::ANY_USE } else { 0 })
                | (if is_zdef(role) { Mentions::Z_DEF } else { 0 })
                | (if is_any_def(role) { Mentions::ANY_DEF } else { 0 })
                | (if is_warm_use(role) || is_any_def(role) { Mentions::WARM_USE_OR_DEF } else { 0 })
                | (if is_cold_use(role) { Mentions::COLD_USE } else { 0 });
            assert_eq!(traits, Mentions::traits_of_role(role));
            for width in [Width::W8, Width::W16, Width::W32, Width::W64, Width::W128] {
                for bank in [GP, FP] {
                    let form = (role as u32) << FORM_ROLE_SHIFT | (bank as u32) << FORM_BANK_SHIFT | (width as u32 + 1) << FORM_WIDTH_SHIFT;
                    assert_eq!(FORM_TRAITS[form as usize] as u32, Mentions::traits_of(role, bank, width));
                }
            }
        }
    }

    const NO_PIECE: u32 = u32::MAX;

    #[derive(Clone, Copy, Default)]
    struct Piece {
        begin: Point,
        end: Point,
        higher: u32,
    }

    #[derive(Clone, Copy)]
    struct RangeState {
        active_end: Point,
        lowest_piece: u32,
    }

    #[derive(Clone, Copy)]
    struct Widths {
        use_: Width,
        def: Width,
    }

    #[derive(Default)]
    struct TmpWidths {
        gp: Vec<Widths>,
        fp: Vec<Widths>,
    }

    impl TmpWidths {
        fn prepare(&mut self, code: &Code) {
            let gp_end = code.absolute_index_end(GP) as usize;
            let fp_end = code.absolute_index_end(FP) as usize;
            let gp_min = Widths { use_: minimum_width(GP), def: minimum_width(GP) };
            let fp_min = Widths { use_: minimum_width(FP), def: minimum_width(FP) };
            self.gp.clear();
            self.gp.resize(gp_end, gp_min);
            self.gp.resize(gp_end + fp_end, fp_min);
        }

        fn finish(&mut self, gp_end: u32) {
            self.fp = self.gp.split_off(gp_end as usize);
        }

        fn use_width(&self, tmp: Tmp) -> Width {
            self.widths(tmp).use_
        }

        fn def_width(&self, tmp: Tmp) -> Width {
            self.widths(tmp).def
        }

        fn required_width(&self, tmp: Tmp) -> Width {
            let w = self.widths(tmp);
            w.use_.max(w.def)
        }

        fn set_widths(&mut self, tmp: Tmp, use_width: Width, def_width: Width) {
            let vector = if tmp.is_gp() { &mut self.gp } else { &mut self.fp };
            let index = tmp.absolute_index() as usize;
            if index >= vector.len() {
                vector.resize(index + 1, Widths { use_: Width::W8, def: Width::W8 });
            }
            vector[index] = Widths { use_: use_width, def: def_width };
        }

        fn widths(&self, tmp: Tmp) -> Widths {
            if tmp.is_gp() {
                self.gp[tmp.absolute_index() as usize]
            } else {
                self.fp[tmp.absolute_index() as usize]
            }
        }
    }

    fn minimum_width(bank: Bank) -> Width {
        if bank == GP {
            Width::W8
        } else {
            Width::W32
        }
    }

    #[derive(Default)]
    struct TmpCounts {
        counts: Vec<f32>,
        def_kinds: Vec<u8>,
        gp_constants: Vec<i64>,
        fp_constants: Vec<V128>,
        fp_constant_widths: Vec<Width>,
        absolute_index_ends: [u32; NUM_BANKS],
    }

    impl TmpCounts {
        const HAS_CONST_DEF: u8 = 1;
        const HAS_OTHER_DEF: u8 = 2;

        fn prepare(&mut self, code: &Code) {
            self.absolute_index_ends[GP as usize] = code.absolute_index_end(GP);
            self.absolute_index_ends[FP as usize] = code.absolute_index_end(FP);
            let total = (self.absolute_index_ends[0] + self.absolute_index_ends[1]) as usize;
            self.counts = vec![0.0; total];
            self.def_kinds = vec![0; total];
            self.gp_constants = vec![0; self.absolute_index_ends[0] as usize];
            self.fp_constants = vec![V128::default(); self.absolute_index_ends[1] as usize];
            self.fp_constant_widths = vec![Width::W8; self.absolute_index_ends[1] as usize];
        }

        fn is_const_def(&self, bank: Bank, absolute_index: u32) -> bool {
            if absolute_index >= self.absolute_index_ends[bank as usize] {
                return false;
            }
            self.def_kinds[self.linear_index(bank, absolute_index)] == Self::HAS_CONST_DEF
        }

        fn gp_constant(&self, absolute_index: u32) -> i64 {
            self.gp_constants[absolute_index as usize]
        }

        fn fp_constant(&self, absolute_index: u32) -> V128 {
            self.fp_constants[absolute_index as usize]
        }

        fn num_warm_uses_and_defs(&self, bank: Bank, absolute_index: u32) -> f32 {
            self.counts[self.linear_index(bank, absolute_index)]
        }

        fn constant_width(&self, absolute_index: u32) -> Width {
            self.fp_constant_widths[absolute_index as usize]
        }

        fn linear_index(&self, bank: Bank, absolute_index: u32) -> usize {
            if bank == GP {
                absolute_index as usize
            } else {
                (self.absolute_index_ends[GP as usize] + absolute_index) as usize
            }
        }
    }

    struct TmpDataMap {
        gp: Vec<TmpData>,
        fp: Vec<TmpData>,
    }

    impl TmpDataMap {
        fn new(code: &Code) -> TmpDataMap {
            let fill = |size: usize| {
                let mut v = Vec::with_capacity(size + size / 2 + 16);
                v.resize_with(size, TmpData::default);
                v
            };
            TmpDataMap { gp: fill(code.absolute_index_end(GP) as usize), fp: fill(code.absolute_index_end(FP) as usize) }
        }

        fn append(&mut self, tmp: Tmp, data: TmpData) {
            if tmp.is_gp() {
                assert_eq!(tmp.absolute_index() as usize, self.gp.len());
                self.gp.push(data);
            } else {
                assert_eq!(tmp.absolute_index() as usize, self.fp.len());
                self.fp.push(data);
            }
        }
    }

    impl std::ops::Index<Tmp> for TmpDataMap {
        type Output = TmpData;
        fn index(&self, tmp: Tmp) -> &TmpData {
            if tmp.is_gp() {
                &self.gp[tmp.absolute_index() as usize]
            } else {
                &self.fp[tmp.absolute_index() as usize]
            }
        }
    }

    impl std::ops::IndexMut<Tmp> for TmpDataMap {
        fn index_mut(&mut self, tmp: Tmp) -> &mut TmpData {
            if tmp.is_gp() {
                &mut self.gp[tmp.absolute_index() as usize]
            } else {
                &mut self.fp[tmp.absolute_index() as usize]
            }
        }
    }

    #[derive(Clone, Copy)]
    struct PaddingSite {
        block_index: u32,
        inst_index: u32,
    }

    #[derive(Default)]
    struct ClobberSet {
        set: Option<RegisterSet>,
        whole: u64,
        high64: u64,
    }

    impl ClobberSet {
        fn update(&mut self, new_set: RegisterSet) {
            if self.set == Some(new_set) {
                return;
            }
            self.set = Some(new_set);
            self.whole = 0;
            self.high64 = 0;
            let (whole, high64) = (&mut self.whole, &mut self.high64);
            new_set.for_each_with_width_and_preserved(|reg, _, preserved| {
                let bit = 1u64 << reg.index();
                if preserved == PreservedWidth::PreservesNothing {
                    *whole |= bit;
                } else {
                    *high64 |= bit;
                }
            });
        }
    }

    #[derive(Clone, Copy)]
    struct DefSetAside {
        tmp: Tmp,
        mov_src: Tmp,
        point: Point,
    }

    #[derive(Clone, Copy)]
    struct RemovalSetAside {
        from: Tmp,
        partner: Tmp,
    }

    #[derive(Clone, Copy)]
    struct SmallConstantDef {
        index: u32,
        value: i64,
    }

    #[derive(Clone, Copy)]
    struct MoveAroundClobber {
        block_index: u32,
        index: u32,
        is_after_clobber: bool,
        source: Reg,
        destination: Reg,
    }

    const MAX_VALIDATION_FAILURES_LISTED: usize = 8;

    fn validates() -> bool {
        std::env::var_os("JSC_airValidateGreedRegAlloc").is_some()
    }

    impl<'a> GreedyAllocator<'a> {
        fn new(code: &'a mut Code) -> GreedyAllocator<'a> {
            let register_policy = code.policy().registers.clone();
            let split_policy = code.policy().splitting.clone();
            let uses_extended_forms = code.proc().policy().selection.extends_instruction_selection;
            let discounts = cfg!(target_arch = "x86_64") && register_policy.discounts_preferred_register_moves;
            let size = code.size();
            let map = TmpDataMap::new(code);
            let name = code.proc().name();
            let mut result = GreedyAllocator {
                register_policy,
                split_policy,
                uses_extended_forms,
                discounts_preferred_register_moves: discounts,
                allowed_registers_in_priority_order: [Vec::new(), Vec::new()],
                all_allowed_registers: RegisterSet::default(),
                callee_save_cost: UseDefCost::new(0.0),
                block_to_head_point: vec![0; size],
                tail_points: vec![0; size],
                inst_block_index: Vec::new(),
                mentions: Mentions::default(),
                tmp_moves: Vec::new(),
                tmps_with_coalescables: Vec::new(),
                defs_set_aside: Vec::new(),
                removals_set_aside: Vec::new(),
                insts_that_name_neighbors: Vec::new(),
                gp_indices_end: 0,
                number_of_linear_indices: 0,
                small_constant_defs: Vec::new(),
                remat_defs: HashMap::default(),
                block_ends: Vec::new(),
                exposed_uses: Vec::new(),
                defs_in_blocks: Vec::new(),
                uses_at_tails: Vec::new(),
                crosses_boundary: Vec::new(),
                column_to_index: Vec::new(),
                counts_gaps_as_live: false,
                map,
                first_use_def: Vec::new(),
                number_of_gap_tmps: [0; NUM_BANKS],
                use_defs_end: Vec::new(),
                use_defs: Vec::new(),
                large_insts: Vec::new(),
                mentions_in_large_insts: Vec::new(),
                further_mentions_in_large_insts: Vec::new(),
                gp_use_def_lists_end: 0,
                new_tmp_use_def_lists: HashMap::default(),
                newly_spilled_tmps: Vec::new(),
                representatives: Vec::new(),
                around_clobbers_metadata: vec![AroundClobbersSplitMetadata::default()],
                moves_around_clobbers: Vec::new(),
                intra_block_metadata: Vec::new(),
                around_loop_metadata: Vec::new(),
                blocks_on_stack: Vec::new(),
                moves_at_borders_of_loops: Vec::new(),
                cycles: None,
                blocks_visited_to_pass_tmps_on_stack: 0,
                borders_of_cycles: Vec::new(),
                costs_of_spill: [Vec::new(), Vec::new()],
                frequency_if_spilled_in_cycle: HashMap::default(),
                spill_slot_table: vec![None],
                occupancy: RegisterOccupancy::new(),
                visited: GenerationalSet::default(),
                queue: BinaryHeap::new(),
                queue_at_start: Vec::new(),
                next_in_queue_at_start: 0,
                is_filling_queue_at_start: false,
                insertions: Vec::new(),
                insertion_block: Vec::new(),
                fast_blocks: BlockWorklist::new(),
                use_counts: TmpCounts::default(),
                tmp_width: TmpWidths::default(),
                stats: [AirAllocateRegistersStats::new(GP, &name), AirAllocateRegistersStats::new(FP, &name)],
                did_spill: [false; NUM_BANKS],
                needs_emit_spill_code: false,
                frequency_of_all_insts: 0.0,
                has_use_def_lists: false,
                dominators: None,
                natural_loops: None,
                loop_data: Vec::new(),
                is_evicting_holder: false,
                least_costs_of_clobber_points: None,
                code,
            };
            result.decode();
            if validates() {
                validate_form_traits();
                result.validate_fused_analyses();
                for b in result.code.blocks() {
                    for inst in &result.code.block(b).insts {
                        Self::validate_fast_tmp_enumeration(inst);
                    }
                }
            }
            result
        }

        fn block_at(&self, index: usize) -> Option<BlockId> {
            if index < self.code.size() {
                self.code.at(index)
            } else {
                None
            }
        }

        fn decode(&mut self) {
            self.gp_indices_end = self.code.absolute_index_end(GP);
            self.number_of_linear_indices = Tmp::linear_index_end(self.code);
            self.use_counts.prepare(self.code);
            self.block_ends = vec![BlockEnds::default(); self.code.size()];

            if let Some(root) = self.block_at(0) {
                self.fast_blocks.push(root);
            }
            while let Some(block) = self.fast_blocks.pop() {
                let successors: Vec<_> = self.code.block(block).successors.clone();
                for successor in successors {
                    if !successor.is_rare() {
                        self.fast_blocks.push(successor.block());
                    }
                }
            }

            let mut moves_for_widths = Vec::new();
            let mut padding_sites = Vec::new();
            self.record_mentions(&mut moves_for_widths, &mut padding_sites);
            self.find_widths(&mut moves_for_widths);
            self.count_uses_and_defs();
            self.find_block_exposed_uses_and_defs();

            let mut i = 0;
            while i < padding_sites.len() {
                let block_index = padding_sites[i].block_index;
                let block = self.code.at(block_index as usize).unwrap();
                let mut insertion_set = InsertionSet::new();
                while i < padding_sites.len() && padding_sites[i].block_index == block_index {
                    let inst_index = padding_sites[i].inst_index as usize;
                    let origin = self.code.block(block).at(inst_index).origin;
                    insertion_set.insert(inst_index, Inst::new(Opcode::Padding, origin, &[]));
                    i += 1;
                }
                insertion_set.execute(self.code, block);
            }
        }

        fn record_mentions(&mut self, moves_for_widths: &mut Vec<u32>, padding_sites: &mut Vec<PaddingSite>) {
            let gp_indices_end = self.gp_indices_end;
            let mut preceding_inst_count = 0usize;
            for b in self.code.blocks() {
                preceding_inst_count += self.code.block(b).size();
            }
            self.mentions.inst_first_mention = vec![0; preceding_inst_count * 2 + 1];
            self.mentions.inst_timings = vec![0; preceding_inst_count * 2 + 1];
            self.mentions.tmps = Vec::with_capacity(preceding_inst_count * 2 + 64);
            self.mentions.traits = Vec::with_capacity(preceding_inst_count * 2 + 64);
            let mut ordinal = 0u32;
            let mut whole_copies_of_shuffles: Vec<u32> = Vec::new();
            self.tmp_moves.clear();
            moves_for_widths.clear();

            let mut early = ClobberSet::default();
            let mut late = ClobberSet::default();
            let records_neighbors = cfg!(target_arch = "x86_64") && self.register_policy.hints_two_address_operands;

            for block_index in 0..self.code.size() {
                self.block_ends[block_index].first_inst = ordinal;
                let Some(block) = self.code.at(block_index) else {
                    continue;
                };
                let mut previous_has_late_use_or_def = false;
                let old_insts = std::mem::take(&mut self.code.block_mut(block).insts);
                let mut new_insts: Vec<Inst> = Vec::with_capacity(old_insts.len());
                for inst in old_insts {
                    if inst.kind.opcode == Opcode::Padding {
                        continue;
                    }
                    let inst_index = new_insts.len() as u32;
                    let number_of_args = inst.args.len();
                    let opcode = inst.kind.opcode;

                    let mut all_mention_traits = 0u32;
                    let mut is_tmp_move = false;
                    let mut names_neighbors = false;
                    match opcode {
                        Opcode::Move | Opcode::Move32 | Opcode::MoveFloat | Opcode::MoveDouble | Opcode::MoveVector => {
                            if inst.args[1].is_tmp() {
                                if inst.args[0].is_tmp() {
                                    is_tmp_move = number_of_args == 2;
                                    if opcode == Opcode::Move {
                                        moves_for_widths.push(self.mentions.tmps.len() as u32);
                                        all_mention_traits = Mentions::HAS_NO_WIDTH_INFORMATION;
                                    }
                                } else if inst.args[0].is_some_imm() {
                                    all_mention_traits = self.record_constant_move(opcode, &inst.args[0], inst.args[1].tmp());
                                }
                            }
                        }
                        Opcode::Lea32 | Opcode::Lea64 | Opcode::Patch => {
                            if let Some(tmp) = self.rematerializable_def(&inst) {
                                all_mention_traits = self.record_rematerializable_def(&inst, tmp);
                            }
                        }
                        Opcode::MoveConditionally32
                        | Opcode::MoveConditionally64
                        | Opcode::MoveConditionallyTest32
                        | Opcode::MoveConditionallyTest64
                        | Opcode::MoveConditionallyDouble
                        | Opcode::MoveConditionallyFloat => {
                            names_neighbors = records_neighbors && number_of_args == 6;
                        }
                        Opcode::Shuffle => names_neighbors = true,
                        _ => {}
                    }

                    let first_mention = self.mentions.tmps.len() as u32;
                    let mut inst_traits = 0u32;
                    let mut arg_traits = 0u32;
                    {
                        let tmps = &mut self.mentions.tmps;
                        let traits_out = &mut self.mentions.traits;
                        inst.for_each_arg_ref(|arg, arg_role, arg_bank, arg_width| {
                            arg_traits |= Mentions::traits_of_role(arg_role);
                            let mut arg = arg.clone();
                            arg.for_each_tmp(arg_role, arg_bank, arg_width, |tmp, role, bank, width| {
                                let traits = Mentions::traits_of(role, bank, width);
                                let tmp = *tmp;
                                let index = if tmp.is_gp() { tmp.absolute_index() } else { gp_indices_end + tmp.absolute_index() };
                                tmps.push(index);
                                traits_out.push((traits | all_mention_traits) as u16);
                                inst_traits |= traits;
                            });
                        });
                    }
                    let was_decoded_slowly = Mentions::WAS_DECODED_SLOWLY;
                    if opcode == Opcode::Shuffle {
                        Self::record_whole_copies_of_shuffle(&inst, first_mention, &mut self.mentions.traits, &mut whole_copies_of_shuffles);
                    }

                    let mut has_early_def = arg_traits & Mentions::EARLY_DEF != 0;
                    let mut has_late_use_or_def = arg_traits & (Mentions::LATE_USE | Mentions::LATE_DEF) != 0;
                    if opcode == Opcode::Patch {
                        early.update(inst.extra_early_clobbered_regs());
                        late.update(inst.extra_clobbered_regs());
                        has_early_def |= early.whole != 0 || early.high64 != 0;
                        has_late_use_or_def |= late.whole != 0 || late.high64 != 0;
                    }

                    if previous_has_late_use_or_def && has_early_def {
                        padding_sites.push(PaddingSite { block_index: block_index as u32, inst_index });
                        self.mentions.inst_first_mention[ordinal as usize] = first_mention;
                        self.mentions.inst_timings[ordinal as usize] = 0;
                        ordinal += 1;
                    }
                    previous_has_late_use_or_def = has_late_use_or_def;

                    self.mentions.inst_first_mention[ordinal as usize] = first_mention;
                    self.mentions.inst_timings[ordinal as usize] = ((inst_traits & Mentions::TIMING_MASK) | was_decoded_slowly) as u8;

                    if is_tmp_move {
                        self.tmp_moves.push(ordinal);
                    } else if opcode == Opcode::Patch || names_neighbors || (inst_traits & Mentions::COLD_USE) != 0 {
                        if names_neighbors {
                            self.insts_that_name_neighbors.push(ordinal);
                        }
                        if inst_traits & Mentions::COLD_USE != 0 {
                            for i in first_mention as usize..self.mentions.tmps.len() {
                                if self.mentions.traits[i] as u32 & Mentions::COLD_USE != 0 {
                                    let tmp = self.tmp_for_linear_index(self.mentions.tmps[i]);
                                    self.map[tmp].has_cold_use = true;
                                }
                            }
                        }
                        if opcode == Opcode::Patch {
                            self.occupancy.record_clobbers(ordinal, early.whole, early.high64, late.whole, late.high64);
                            if number_of_args as u32 > MAX_ARGS_WALKED_TO_FIND_TMP {
                                self.large_insts.push(ordinal);
                            }
                        }
                    }
                    ordinal += 1;
                    new_insts.push(inst);
                }
                self.code.block_mut(block).insts = new_insts;
            }
            let number_of_mentions = self.mentions.tmps.len() as u32;
            if self.mentions.inst_first_mention.len() <= ordinal as usize {
                self.mentions.inst_first_mention.resize(ordinal as usize + 1, 0);
                self.mentions.inst_timings.resize(ordinal as usize + 1, 0);
            }
            self.mentions.inst_first_mention[ordinal as usize] = number_of_mentions;
            self.mentions.inst_first_mention.truncate(ordinal as usize + 1);
            self.mentions.inst_timings.truncate(ordinal as usize + 1);
            self.mentions.number_of_insts = ordinal;
            moves_for_widths.extend_from_slice(&whole_copies_of_shuffles);
        }

        fn record_constant_move(&mut self, opcode: Opcode, constant: &Arg, tmp: Tmp) -> u32 {
            let mut traits = 0u32;
            let index = self.linear_index(tmp);
            if opcode == Opcode::Move && constant.is_imm() && constant.value() >= 0 {
                self.small_constant_defs.push(SmallConstantDef { index, value: constant.value() });
                traits = Mentions::HAS_NO_WIDTH_INFORMATION;
            }
            let is_gp_move = opcode == Opcode::Move || opcode == Opcode::Move32;
            if is_gp_move != tmp.is_gp() {
                return traits;
            }
            let has_rematerializable_def = self.remat_defs.contains_key(&index);
            let def_kinds = &mut self.use_counts.def_kinds[index as usize];
            if has_rematerializable_def {
                *def_kinds |= TmpCounts::HAS_OTHER_DEF;
            }
            if *def_kinds & TmpCounts::HAS_CONST_DEF != 0 {
                *def_kinds |= TmpCounts::HAS_OTHER_DEF;
                return traits | Mentions::IS_DEF_BY_CONSTANT;
            }
            *def_kinds |= TmpCounts::HAS_CONST_DEF;
            if is_gp_move {
                self.use_counts.gp_constants[index as usize] = if opcode == Opcode::Move32 { constant.value() as u32 as u64 as i64 } else { constant.value() };
            } else {
                let fp_index = (index - self.gp_indices_end) as usize;
                if constant.is_fp_imm128() {
                    self.use_counts.fp_constants[fp_index] = constant.as_v128();
                } else {
                    let mut value = V128::default();
                    value.u64x2[0] = constant.value() as u64;
                    self.use_counts.fp_constants[fp_index] = value;
                }
                self.use_counts.fp_constant_widths[fp_index] = match opcode {
                    Opcode::MoveFloat => Width::W32,
                    Opcode::MoveDouble => Width::W64,
                    _ => Width::W128,
                };
            }
            traits | Mentions::IS_DEF_BY_CONSTANT
        }

        fn record_whole_copies_of_shuffle(inst: &Inst, mut mention: u32, mention_traits: &mut [u16], copies: &mut Vec<u32>) {
            let number_of_tmps_in = |arg: &Arg| {
                let mut result = 0u32;
                arg.for_each_tmp_fast_ref(|_| result += 1);
                result
            };
            let mut i = 0;
            while i + 2 < inst.args.len() {
                let source = &inst.args[i];
                let destination = &inst.args[i + 1];
                if TmpWidth::is_copy_of_whole_general_register(source, destination, inst.args[i + 2].width()) {
                    copies.push(mention);
                    mention_traits[mention as usize + 1] |= Mentions::HAS_NO_WIDTH_INFORMATION as u16;
                }
                mention += number_of_tmps_in(source) + number_of_tmps_in(destination);
                i += 3;
            }
        }

        fn find_widths(&mut self, moves_for_widths: &mut Vec<u32>) {
            self.tmp_width.prepare(self.code);
            let uses_simd = self.code.uses_simd();
            let conservative_widths = [
                if uses_simd { conservative_width(GP) } else { conservative_width_without_vectors(GP) },
                if uses_simd { conservative_width(FP) } else { conservative_width_without_vectors(FP) },
            ];
            let gp_indices_end = self.gp_indices_end;
            let linear = |tmp: Tmp| if tmp.is_gp() { tmp.absolute_index() } else { gp_indices_end + tmp.absolute_index() };
            {
                let widths = &mut self.tmp_width.gp;
                RegisterSet::all_registers().for_each(|reg| {
                    let conservative = conservative_widths[reg.bank() as usize];
                    widths[linear(Tmp::from_reg(reg)) as usize] = Widths { use_: conservative, def: conservative };
                });
            }

            let tmps = &self.mentions.tmps;
            let mention_traits = &self.mentions.traits;
            let widths = &mut self.tmp_width.gp;
            let number_of_mentions = self.mentions.inst_first_mention[self.mentions.number_of_insts as usize] as usize;
            for i in 0..number_of_mentions {
                let traits = mention_traits[i] as u32;
                if traits & Mentions::HAS_NO_WIDTH_INFORMATION != 0 {
                    continue;
                }
                let tmp_widths = &mut widths[tmps[i] as usize];
                let width = Mentions::width_from_u32((traits >> Mentions::WIDTH_SHIFT) & Mentions::WIDTH_MASK);
                if traits & Mentions::ANY_USE != 0 {
                    tmp_widths.use_ = tmp_widths.use_.max(width);
                }
                if traits & Mentions::Z_DEF != 0 {
                    tmp_widths.def = tmp_widths.def.max(width);
                } else if traits & Mentions::ANY_DEF != 0 {
                    tmp_widths.def = conservative_widths[if traits & Mentions::IS_FP != 0 { 1 } else { 0 }];
                }
            }
            for def in &self.small_constant_defs {
                let max_width = if def.value <= i8::MAX as i64 {
                    Width::W8
                } else if def.value <= i16::MAX as i64 {
                    Width::W16
                } else if def.value <= i32::MAX as i64 {
                    Width::W32
                } else {
                    Width::W64
                };
                let w = &mut widths[def.index as usize];
                w.def = w.def.max(max_width);
            }
            self.small_constant_defs.clear();

            let mut changed = true;
            let mut goes_down = false;
            let mut number_of_moves = moves_for_widths.len();
            let widest = conservative_widths[0];
            let mut moves_read = 0u64;
            let mut sweep = 0;
            while changed && sweep < 4 {
                changed = false;
                goes_down = !goes_down;
                moves_read += number_of_moves as u64;
                let mut kept_move_count = 0;
                for step in 0..number_of_moves {
                    let mention = moves_for_widths[if goes_down { step } else { number_of_moves - 1 - step }] as usize;
                    let src = tmps[mention] as usize;
                    let dst = tmps[mention + 1] as usize;
                    if widths[dst].def < widths[src].def {
                        widths[dst].def = widths[src].def;
                        changed = true;
                    }
                    if widths[src].use_ < widths[dst].use_ {
                        widths[src].use_ = widths[dst].use_;
                        changed = true;
                    }
                    if goes_down && (widths[dst].def != widest || widths[src].use_ != widest) {
                        moves_for_widths[kept_move_count] = mention as u32;
                        kept_move_count += 1;
                    }
                }
                if goes_down {
                    number_of_moves = kept_move_count;
                }
                sweep += 1;
            }
            if changed {
                let number_of_tmps = (self.gp_indices_end + self.code.absolute_index_end(FP)) as usize;
                moves_read += Self::follow_moves_for_widths(tmps, widths, number_of_tmps, &moves_for_widths[..number_of_moves]);
            }
            let _ = moves_read;
            self.tmp_width.finish(self.gp_indices_end);
        }

        fn follow_moves_for_widths(tmps: &[u32], widths: &mut [Widths], number_of_tmps: usize, moves: &[u32]) -> u64 {
            let mut first_move_from = vec![0u32; number_of_tmps + 2];
            let mut first_move_into = vec![0u32; number_of_tmps + 2];
            for &mention in moves {
                first_move_from[tmps[mention as usize] as usize + 2] += 1;
                first_move_into[tmps[mention as usize + 1] as usize + 2] += 1;
            }
            for index in 3..number_of_tmps + 2 {
                first_move_from[index] += first_move_from[index - 1];
                first_move_into[index] += first_move_into[index - 1];
            }
            let mut moves_from = vec![0u32; moves.len()];
            let mut moves_into = vec![0u32; moves.len()];
            let mut pending: Vec<u32> = vec![0u32; moves.len()];
            let mut is_pending = vec![1u8; moves.len()];
            for index in 0..moves.len() {
                let f = &mut first_move_from[tmps[moves[index] as usize] as usize + 1];
                moves_from[*f as usize] = index as u32;
                *f += 1;
                let t = &mut first_move_into[tmps[moves[index] as usize + 1] as usize + 1];
                moves_into[*t as usize] = index as u32;
                *t += 1;
                pending[index] = index as u32;
            }
            let look_again_at = |moves_of_tmps: &[u32], first_move: &[u32], tmp: usize, is_pending: &mut [u8], pending: &mut Vec<u32>| {
                for at in first_move[tmp]..first_move[tmp + 1] {
                    let index = moves_of_tmps[at as usize] as usize;
                    if std::mem::replace(&mut is_pending[index], 1) == 0 {
                        pending.push(index as u32);
                    }
                }
            };
            let mut moves_read = 0u64;
            while let Some(index) = pending.pop() {
                let index = index as usize;
                is_pending[index] = 0;
                moves_read += 1;
                let source = tmps[moves[index] as usize] as usize;
                let destination = tmps[moves[index] as usize + 1] as usize;
                if widths[destination].def < widths[source].def {
                    widths[destination].def = widths[source].def;
                    look_again_at(&moves_from, &first_move_from, destination, &mut is_pending, &mut pending);
                }
                if widths[source].use_ < widths[destination].use_ {
                    widths[source].use_ = widths[destination].use_;
                    look_again_at(&moves_into, &first_move_into, source, &mut is_pending, &mut pending);
                }
            }
            moves_read
        }

        fn insts_end_of_block(&self, block_index: usize) -> u32 {
            if block_index + 1 < self.code.size() {
                self.block_ends[block_index + 1].first_inst
            } else {
                self.mentions.number_of_insts
            }
        }

        fn count_uses_and_defs(&mut self) {
            for block_index in 0..self.code.size() {
                let Some(block) = self.code.at(block_index) else {
                    continue;
                };
                let mut frequency = self.code.block(block).frequency();
                if !self.fast_blocks.saw(block) {
                    frequency *= self.register_policy.rare_block_penalty;
                }
                let end = self.mentions.inst_first_mention[self.insts_end_of_block(block_index) as usize];
                let begin = self.mentions.inst_first_mention[self.block_ends[block_index].first_inst as usize];
                for i in begin..end {
                    let traits = self.mentions.traits[i as usize] as u32;
                    if traits & Mentions::WARM_USE_OR_DEF == 0 {
                        continue;
                    }
                    let index = self.mentions.tmps[i as usize] as usize;
                    self.use_counts.counts[index] += frequency as f32;
                    if traits & (Mentions::ANY_DEF | Mentions::IS_DEF_BY_CONSTANT) == Mentions::ANY_DEF {
                        self.use_counts.def_kinds[index] |= TmpCounts::HAS_OTHER_DEF;
                    }
                }
            }
        }

        fn find_block_exposed_uses_and_defs(&mut self) {
            let number_of_linear_indices = self.number_of_linear_indices as usize;
            let mut tmp_stamp = vec![0u32; number_of_linear_indices];
            self.crosses_boundary = vec![0u8; number_of_linear_indices];
            self.exposed_uses.clear();
            self.defs_in_blocks.clear();
            self.uses_at_tails.clear();
            for block_index in 0..self.code.size() {
                let use_stamp = ((block_index as u32) + 1) << 1;
                let def_stamp = use_stamp | 1;
                let insts_end = self.insts_end_of_block(block_index);
                let tmps = &self.mentions.tmps;
                let mention_traits = &self.mentions.traits;
                let inst_first_mention = &self.mentions.inst_first_mention;
                let crosses_boundary = &mut self.crosses_boundary;
                let exposed_uses = &mut self.exposed_uses;
                let defs_in_blocks = &mut self.defs_in_blocks;
                let uses_at_tails = &mut self.uses_at_tails;
                let mut note_use = |index: u32, tmp_stamp: &mut [u32], crosses_boundary: &mut [u8]| {
                    if (tmp_stamp[index as usize] | 1) == def_stamp {
                        return;
                    }
                    tmp_stamp[index as usize] = use_stamp;
                    crosses_boundary[index as usize] = 1;
                    exposed_uses.push(index);
                };
                let mut record_def = |index: u32, tmp_stamp: &mut [u32]| {
                    if tmp_stamp[index as usize] == def_stamp {
                        return;
                    }
                    tmp_stamp[index as usize] = def_stamp;
                    defs_in_blocks.push(index);
                };
                for ordinal in self.block_ends[block_index].first_inst..insts_end {
                    let timings = self.mentions.inst_timings[ordinal as usize] as u32;
                    let begin = inst_first_mention[ordinal as usize] as usize;
                    let end = inst_first_mention[ordinal as usize + 1] as usize;
                    if timings & Mentions::EARLY_DEF != 0 {
                        for i in begin..end {
                            if mention_traits[i] as u32 & Mentions::EARLY_DEF != 0 {
                                record_def(tmps[i], &mut tmp_stamp);
                            }
                        }
                    }
                    if timings & Mentions::EARLY_USE != 0 {
                        for i in begin..end {
                            if mention_traits[i] as u32 & Mentions::EARLY_USE != 0 {
                                note_use(tmps[i], &mut tmp_stamp, crosses_boundary);
                            }
                        }
                    }
                    if timings & Mentions::LATE_DEF != 0 {
                        for i in begin..end {
                            if mention_traits[i] as u32 & Mentions::LATE_DEF != 0 {
                                record_def(tmps[i], &mut tmp_stamp);
                            }
                        }
                    }
                    if timings & Mentions::LATE_USE != 0 {
                        for i in begin..end {
                            if mention_traits[i] as u32 & Mentions::LATE_USE == 0 {
                                continue;
                            }
                            if ordinal + 1 < insts_end {
                                note_use(tmps[i], &mut tmp_stamp, crosses_boundary);
                                continue;
                            }
                            crosses_boundary[tmps[i] as usize] = 1;
                            uses_at_tails.push(tmps[i]);
                        }
                    }
                }
                self.block_ends[block_index].exposed_uses = self.exposed_uses.len() as u32;
                self.block_ends[block_index].defs = self.defs_in_blocks.len() as u32;
                self.block_ends[block_index].uses_at_tail = self.uses_at_tails.len() as u32;
            }
        }

        fn linear_index(&self, tmp: Tmp) -> u32 {
            if tmp.is_gp() {
                tmp.absolute_index()
            } else {
                self.gp_indices_end + tmp.absolute_index()
            }
        }

        fn tmp_for_linear_index(&self, index: u32) -> Tmp {
            if index < self.gp_indices_end {
                Tmp::tmp_for_absolute_index(GP, index)
            } else {
                Tmp::tmp_for_absolute_index(FP, index - self.gp_indices_end)
            }
        }

        fn validate_fused_analyses(&mut self) {
            let reference_width = TmpWidth::new(self.code);
            let reference_use_counts = UseCounts::new(self.code);
            let mut tmps = Vec::new();
            self.code.for_each_tmp(|tmp| tmps.push(tmp));
            RegisterSet::all_registers().for_each(|reg| tmps.push(Tmp::from_reg(reg)));
            for tmp in tmps {
                assert!(self.tmp_width.use_width(tmp) == reference_width.use_width(tmp));
                assert!(self.tmp_width.def_width(tmp) == reference_width.def_width(tmp));
            }
            let is_same_count = |count: f32, reference: f32| count == reference || (count.is_nan() && reference.is_nan());
            for bank in [GP, FP] {
                let end = Tmp::absolute_index_for_tmp_index(bank, self.code.num_tmps(bank));
                for i in 0..end {
                    assert!(is_same_count(self.use_counts.num_warm_uses_and_defs(bank, i), reference_use_counts.num_warm_uses_and_defs(bank, i)));
                    assert!(self.use_counts.is_const_def(bank, i) == reference_use_counts.is_const_def(bank, i));
                    if self.use_counts.is_const_def(bank, i) {
                        if bank == GP {
                            assert!(self.use_counts.gp_constant(i) == reference_use_counts.gp_constant(i));
                        } else {
                            assert!(self.use_counts.fp_constant(i) == reference_use_counts.fp_constant(i));
                            assert!(self.use_counts.constant_width(i) == reference_use_counts.constant_width(i));
                        }
                    }
                }
            }
        }

        fn run(&mut self) {
            self.stats[0].counters.num_tmps_in = self.code.num_tmps(GP) as u64;
            self.stats[1].counters.num_tmps_in = self.code.num_tmps(FP) as u64;
            let has_fp_tmps = self.code.num_tmps(FP) != 0;
            if verbose() {
                eprintln!("Air before greedy register allocation:\n{}", self.code.proc().name());
            }
            self.build_register_sets();
            self.build_indices();
            self.build_live_ranges(has_fp_tmps);
            self.init_spill_costs(GP);
            if has_fp_tmps {
                self.init_spill_costs(FP);
            }
            self.coalesce_with_pinned_registers();
            self.coalesce_tmps(GP);
            if has_fp_tmps {
                self.coalesce_tmps(FP);
            }
            self.rewrite_coalesced_tmps();
            self.record_neighbors();
            self.allocate_registers(GP);
            if has_fp_tmps {
                self.allocate_registers(FP);
            }
            self.insert_fixup_code();
            self.validate_assignments(GP);
            if has_fp_tmps {
                self.validate_assignments(FP);
            }
            let validation = &self.code.proc().policy().validation;
            if validation.checks_spill_slots || validation.checks_allocated_registers {
                self.check_places_of_values();
            }
            self.assign_registers();
            fix_spills_after_terminals(self.code);
            let clobber_points_read = self.occupancy.clobber_points_read_for_calls().min(u32::MAX as u64) as u32;
            self.code.proc_mut().count_by("ClobberPointsVisitedForCalls", clobber_points_read);
            let blocks_visited = self.blocks_visited_to_pass_tmps_on_stack.min(u32::MAX as u64) as u32;
            self.code.proc_mut().count_by("BlocksVisitedToPassTmpsOnStack", blocks_visited);
            for bank in [GP, FP] {
                let b = bank as usize;
                self.stats[b].counters.did_spill += self.did_spill[b] as u64;
                self.stats[b].counters.num_tmps_out = self.code.num_tmps(bank) as u64;
            }
        }

        fn check_places_of_values(&mut self) {
            let checks_slots = self.code.proc().policy().validation.checks_spill_slots;
            let checks_registers = self.code.proc().policy().validation.checks_allocated_registers;
            if self.split_policy.splits_around_loops {
                if checks_slots {
                    check_spill_slots_are_written(self.code, Words::OfSlots, "behind register allocation");
                }
                return;
            }
            let mut places = PlacesOfValues::new(self.code, Words::OfSlots);
            for block in self.code.blocks() {
                places.begin_block(self.code.block(block).index());
                for inst_index in 0..self.code.block(block).size() {
                    let inst = self.code.block(block).at(inst_index);
                    let ii = inst_index as u32;
                    let is_patch = inst.kind.opcode == Opcode::Patch;
                    if checks_slots {
                        places.add_reads_of_slots(self.code, inst, ii);
                    }
                    if checks_registers {
                        let add_reads = |places: &mut PlacesOfValues, is_read: fn(Role) -> bool| {
                            inst.for_each_tmp_ref(|tmp, role, _, _| {
                                if !tmp.is_reg() && is_read(role) {
                                    places.add_read(self.map[tmp].assigned, tmp, ii);
                                }
                            });
                        };
                        let add_writes = |places: &mut PlacesOfValues, is_write: fn(Role) -> bool, clobbered: RegisterSet| {
                            clobbered.for_each(|reg| places.add_clobber(reg, ii));
                            inst.for_each_tmp_ref(|tmp, role, _, _| {
                                if !is_write(role) {
                                    return;
                                }
                                if tmp.is_reg() {
                                    places.add_clobber(tmp.reg(), ii);
                                } else {
                                    places.add_write(self.map[tmp].assigned, tmp, ii);
                                }
                            });
                        };
                        if !self.saves_value_that_may_be_dead(inst) {
                            add_reads(&mut places, is_early_use);
                        }
                        add_writes(&mut places, is_early_def, if is_patch { inst.extra_early_clobbered_regs() } else { RegisterSet::default() });
                        add_reads(&mut places, is_late_use);
                        add_writes(&mut places, is_late_def, if is_patch { inst.extra_clobbered_regs() } else { RegisterSet::default() });
                    }
                    if !checks_slots {
                        continue;
                    }
                    let mut changes = Vec::new();
                    inst.for_each_tmp_ref(|tmp, role, _, _| {
                        if !is_any_def(role) {
                            return;
                        }
                        let Some(slot) = self.slot_of(tmp) else {
                            return;
                        };
                        if inst.args.len() == 2 && inst.args[1] == Arg::tmp_arg(tmp) && inst.kind.opcode == self.move_opcode(tmp) {
                            let source = &inst.args[0];
                            if (source.is_stack() && source.stack_slot() == slot) || (source.is_tmp() && self.slot_of(source.tmp()) == Some(slot)) {
                                return;
                            }
                        }
                        changes.push(slot);
                    });
                    for slot in changes {
                        places.add_change_of_value(self.code, slot, ii);
                    }
                    places.add_writes_of_slots(self.code, inst, ii);
                }
            }
            places.check(self.code, "behind register allocation");
        }

        fn slot_of(&self, tmp: Tmp) -> Option<StackSlotId> {
            if tmp.is_reg() {
                None
            } else {
                self.spill_slot_table[self.map[tmp].spill_slot_table_index as usize]
            }
        }

        fn saves_value_that_may_be_dead(&self, inst: &Inst) -> bool {
            if !self.counts_gaps_as_live || inst.args.len() != 2 || !inst.args[0].is_tmp() || inst.args[0].is_reg() {
                return false;
            }
            let tmp = inst.args[0].tmp();
            let slot_index = self.map[tmp].spill_slot_table_index;
            if slot_index == 0 || inst.kind.opcode != self.move_opcode(tmp) {
                return false;
            }
            let target = &inst.args[1];
            if target.is_stack() {
                return Some(target.stack_slot()) == self.spill_slot_table[slot_index as usize];
            }
            target.is_tmp() && !target.is_reg() && self.map[target.tmp()].spill_slot_table_index == slot_index
        }

        fn leaves_out(&self, mv: MoveOmittedByRegisterAllocator) -> bool {
            self.code.proc().policy().validation.move_omitted_by_register_allocator == mv
        }

        fn should_spill_everything(&self) -> bool {
            self.register_policy.spills_everything
        }

        fn build_register_sets(&mut self) {
            for bank in [GP, FP] {
                let regs = self.code.regs_in_priority_order(bank).to_vec();
                for &r in &regs {
                    self.all_allowed_registers.add(r, IGNORE_VECTORS);
                    debug_assert!(!self.code.is_pinned(r));
                }
                self.allowed_registers_in_priority_order[bank as usize] = regs;
            }
            if self.register_policy.charges_for_callee_saves {
                let mut callee_saves = RegisterSet::callee_save_registers();
                callee_saves.exclude(self.code.unsaved_callee_saves());
                callee_saves.merge(&self.register_policy.saved_by_callee);
                let occupancy = &mut self.occupancy;
                self.all_allowed_registers.for_each(|reg| {
                    if callee_saves.contains(reg, IGNORE_VECTORS) {
                        occupancy.add_fresh_callee_save(reg);
                    }
                });
                let mut clobbered_at_suspensions = 0u64;
                self.code.callee_saves_clobbered_at_suspensions().for_each(|reg| clobbered_at_suspensions |= 1u64 << reg.index());
                self.occupancy.set_callee_saves_clobbered_at_suspensions(clobbered_at_suspensions);
            }
        }

        fn build_indices(&mut self) {
            let mut head_position: Point = 0;
            let mut tail_position: Point = 0;
            self.inst_block_index = Vec::with_capacity(self.mentions.number_of_insts as usize);
            for i in 0..self.code.size() {
                let Some(block) = self.code.at(i) else {
                    self.tail_points[i] = tail_position;
                    continue;
                };
                let size = self.code.block(block).size() as Point;
                tail_position = head_position + size * POINTS_PER_INST - 1;
                self.block_to_head_point[i] = head_position;
                self.tail_points[i] = tail_position;
                head_position += size * POINTS_PER_INST;
                for _ in 0..size {
                    self.inst_block_index.push(i as u32);
                }
            }
            assert_eq!(self.inst_block_index.len(), self.mentions.number_of_insts as usize);
            self.occupancy.build_clobber_indices(self.mentions.number_of_insts);
            self.stats[0].counters.num_insts += ((tail_position + 1) / POINTS_PER_INST) as u64;
        }

        fn for_each_block_in_live_range(&self, live_range: &LiveRange, mut func: impl FnMut(BlockId) -> IterationStatus) {
            for interval in live_range.intervals() {
                let mut block_idx = self.find_block_index_containing_point(interval.begin());
                loop {
                    let block = self.code.at(block_idx).unwrap();
                    if func(block) == IterationStatus::Done {
                        return;
                    }
                    let next_head = self.tail_points[block_idx] + 1;
                    if next_head >= interval.end() {
                        break;
                    }
                    loop {
                        block_idx += 1;
                        if self.code.at(block_idx).is_some() {
                            break;
                        }
                    }
                }
            }
        }

        fn find_block_index_containing_point(&self, point: Point) -> usize {
            self.inst_block_index[(point / POINTS_PER_INST) as usize] as usize
        }

        fn find_block_containing_point(&self, point: Point) -> BlockId {
            self.code.at(self.find_block_index_containing_point(point)).unwrap()
        }

        fn position_of_head(&self, block: BlockId) -> Point {
            self.block_to_head_point[self.code.block(block).index() as usize]
        }

        fn position_of_tail(&self, block: BlockId) -> Point {
            self.position_of_head(block) + self.code.block(block).size() as Point * POINTS_PER_INST - 1
        }

        fn inst_index(position_of_head: Point, point: Point) -> usize {
            ((point - position_of_head) / POINTS_PER_INST) as usize
        }

        fn point_at_offset(point: Point, offset: u32) -> Point {
            (point & !(POINTS_PER_INST - 1)) + offset
        }

        fn position_of_early(position_of_head: Point, inst_index: usize) -> Point {
            position_of_head + inst_index as Point * POINTS_PER_INST + EARLY
        }

        fn position_of_late(position_of_head: Point, inst_index: usize) -> Point {
            position_of_head + inst_index as Point * POINTS_PER_INST + LATE
        }

        fn position_of_early_in(interval: Interval) -> Point {
            Self::point_at_offset(interval.begin(), EARLY)
        }

        fn early_interval(position_of_early: Point) -> Interval {
            debug_assert_eq!(position_of_early % POINTS_PER_INST, EARLY);
            Interval::point(position_of_early)
        }

        fn late_interval(position_of_early: Point) -> Interval {
            debug_assert_eq!(position_of_early % POINTS_PER_INST, EARLY);
            Interval::point(position_of_early + (LATE - EARLY))
        }

        fn early_and_late_interval(position_of_early: Point) -> Interval {
            let mut result = Self::early_interval(position_of_early);
            result.union_with(Self::late_interval(position_of_early));
            result
        }

        fn interval_for_timing(position_of_early: Point, timing: Timing) -> Interval {
            match timing {
                Timing::OnlyEarly => Self::early_interval(position_of_early),
                Timing::OnlyLate => Self::late_interval(position_of_early),
                Timing::EarlyAndLate => Self::early_and_late_interval(position_of_early),
            }
        }

        fn interval_for_spill(position_of_early: Point, role: Role) -> Interval {
            match timing(role) {
                Timing::OnlyEarly => {
                    if is_any_def(role) {
                        Self::early_and_late_interval(position_of_early)
                    } else {
                        Self::early_interval(position_of_early)
                    }
                }
                Timing::OnlyLate => {
                    if is_any_use(role) {
                        Self::early_and_late_interval(position_of_early)
                    } else {
                        Self::late_interval(position_of_early)
                    }
                }
                Timing::EarlyAndLate => Self::early_and_late_interval(position_of_early),
            }
        }

        fn is_const_def(&self, tmp: Tmp) -> bool {
            self.use_counts.is_const_def(tmp.bank(), tmp.absolute_index()) || self.remat_def(tmp).is_some()
        }

        fn remat_def(&self, tmp: Tmp) -> Option<&Inst> {
            if self.remat_defs.is_empty() || tmp.is_reg() || tmp.absolute_index() >= self.use_counts.absolute_index_ends[tmp.bank() as usize] {
                return None;
            }
            let index = self.linear_index(tmp);
            if self.use_counts.def_kinds[index as usize] != 0 {
                return None;
            }
            self.remat_defs.get(&index)
        }

        fn may_rematerialize_frame_addresses(&self) -> bool {
            let frame = &self.code.policy().frame;
            !(frame.emits_frame && frame.shrink_wraps)
        }

        fn rematerializable_def(&self, inst: &Inst) -> Option<Tmp> {
            if inst.args.len() != 2 || !inst.args[1].is_tmp() || inst.args[1].is_reg() {
                return None;
            }
            let address = &inst.args[0];
            let is_cheap = match inst.kind.opcode {
                Opcode::Lea32 | Opcode::Lea64 => {
                    if address.is_stack() {
                        !address.stack_slot_is_spill() && self.may_rematerialize_frame_addresses()
                    } else if address.is_addr() && address.base().is_reg() {
                        let base = address.base().reg();
                        let is_frame_register = base == Reg::from(crate::reg::FRAME_POINTER_REGISTER) || base == Reg::from(crate::reg::STACK_POINTER_REGISTER);
                        self.code.is_pinned(base) && (!is_frame_register || self.may_rematerialize_frame_addresses())
                    } else {
                        false
                    }
                }
                Opcode::Patch => {
                    inst.origin.is_set()
                        && !inst.kind.effects
                        && self.code.proc().is_rematerializable_patch(inst.origin)
                        && inst.extra_clobbered_regs().is_empty()
                        && inst.extra_early_clobbered_regs().is_empty()
                }
                _ => false,
            };
            if is_cheap {
                Some(inst.args[1].tmp())
            } else {
                None
            }
        }

        fn record_rematerializable_def(&mut self, inst: &Inst, tmp: Tmp) -> u32 {
            let index = self.linear_index(tmp);
            let def_kinds = &mut self.use_counts.def_kinds[index as usize];
            if *def_kinds != 0 || self.remat_defs.contains_key(&index) {
                *def_kinds |= TmpCounts::HAS_OTHER_DEF;
                return Mentions::IS_DEF_BY_CONSTANT;
            }
            self.remat_defs.insert(index, inst.clone());
            Mentions::IS_DEF_BY_CONSTANT
        }

        fn rematerialize_at(&self, tmp: Tmp, into: Tmp, origin: crate::inst::Origin) -> Option<Inst> {
            let mut inst = self.remat_def(tmp)?.clone();
            inst.args[1] = Arg::tmp_arg(into);
            if inst.kind.opcode != Opcode::Patch {
                inst.origin = origin;
            }
            Some(inst)
        }

        fn assigned_reg(&self, tmp: Tmp) -> Reg {
            self.map[tmp].assigned
        }

        fn spill_slot(&self, tmp: Tmp) -> Option<StackSlotId> {
            let tmp_data = &self.map[tmp];
            if tmp_data.stage == Stage::Spilled {
                let slot = self.spill_slot_table[tmp_data.spill_slot_table_index as usize];
                debug_assert!(slot.is_some());
                return slot;
            }
            None
        }

        fn ensure_spill_slot_table_entry(&mut self, tmp: Tmp) {
            if self.map[tmp].spill_slot_table_index != 0 {
                return;
            }
            self.spill_slot_table.push(None);
            self.map[tmp].spill_slot_table_index = (self.spill_slot_table.len() - 1) as u32;
        }

        fn adjusted_block_frequency(&self, block: BlockId) -> f32 {
            let mut freq = self.code.block(block).frequency() as f32;
            if !self.fast_blocks.saw(block) {
                freq *= self.register_policy.rare_block_penalty as f32;
            }
            freq
        }

        fn width_for_conflicts(&self, tmp: Tmp) -> Width {
            if tmp.bank() == GP {
                return Width::W64;
            }
            self.tmp_width.use_width(tmp)
        }

        fn validate_assignments(&mut self, bank: Bank) {
            if !validates() {
                return;
            }
            if !self.leaves_out(MoveOmittedByRegisterAllocator::None) {
                return;
            }
            let mut failure_count = 0usize;
            let liveness = Liveness::tmp(self.code, bank);
            let code = &*self.code;
            let sits_in_clobbered_register = |this: &Self, tmp: Tmp, clobbered_regs: &RegisterSet| -> bool {
                let reg = this.assigned_reg(tmp);
                if !reg.is_set() {
                    return false;
                }
                let mut result = false;
                clobbered_regs.for_each_with_width_and_preserved(|clobbered_reg, _, preserved| {
                    if clobbered_reg == reg {
                        result = preserved == PreservedWidth::PreservesNothing || this.width_for_conflicts(tmp) > Width::W64;
                    }
                });
                result
            };
            let check_conflicts = |this: &Self, live: &[Tmp], failure_count: &mut usize| {
                for &a in live {
                    let a_reg = this.assigned_reg(a);
                    if !a_reg.is_set() {
                        continue;
                    }
                    for &b in live {
                        if a == b {
                            continue;
                        }
                        let b_reg = this.assigned_reg(b);
                        if !b_reg.is_set() || a_reg != b_reg {
                            continue;
                        }
                        if code.is_pinned(a_reg) {
                            let reg_data = &this.map[Tmp::from_reg(a_reg)];
                            let found_a = reg_data.coalescables.iter().any(|w| w.tmp == a);
                            let found_b = reg_data.coalescables.iter().any(|w| w.tmp == b);
                            if found_a && found_b {
                                continue;
                            }
                        }
                        if *failure_count < MAX_VALIDATION_FAILURES_LISTED {
                            eprintln!("Validation failure: {:?} and {:?} are live at the same time in {:?}", a, b, a_reg);
                        }
                        *failure_count += 1;
                    }
                }
            };
            let this = &*self;
            for block in code.blocks() {
                let b = code.block(block);
                let mut inst_index = b.size();
                while inst_index > 0 {
                    inst_index -= 1;
                    if b.at(inst_index).is_terminal() {
                        break;
                    }
                    for successor in b.successor_blocks() {
                        let inst = b.at(inst_index);
                        let first = code.block(successor).at(0);
                        if !first.clobbers_at_block_entry() {
                            continue;
                        }
                        let live_at_head = liveness.live_at_head_tmps(code, successor);
                        let mut defines_live_tmp = false;
                        inst.for_each_tmp_ref(|tmp, role, tmp_bank, _| {
                            defines_live_tmp |= tmp_bank == bank && is_any_def(role) && live_at_head.contains(&tmp);
                        });
                        if !defines_live_tmp {
                            continue;
                        }
                        let clobbered_regs = first.extra_early_clobbered_regs();
                        inst.for_each_tmp_ref(|tmp, role, tmp_bank, _| {
                            if tmp_bank == bank && is_any_use(role) && sits_in_clobbered_register(this, tmp, &clobbered_regs) {
                                failure_count += 1;
                            }
                        });
                    }
                }
                let mut local_calc = liveness.local_calc(code, block);
                for inst_index in (0..b.size()).rev() {
                    check_conflicts(this, &local_calc.live_tmps(), &mut failure_count);
                    let inst = b.at(inst_index);
                    if inst.kind.opcode != Opcode::Patch {
                        local_calc.execute(inst_index);
                        continue;
                    }
                    let live_after_patch: Vec<Tmp> = local_calc.live_tmps().into_iter().filter(|t| !t.is_reg()).collect();
                    local_calc.execute(inst_index);
                    let early_clobbered = inst.extra_early_clobbered_regs();
                    let late_clobbered = inst.extra_clobbered_regs();
                    for tmp in local_calc.live_tmps() {
                        if !tmp.is_reg() && sits_in_clobbered_register(this, tmp, &early_clobbered) {
                            failure_count += 1;
                        }
                    }
                    for &tmp in &live_after_patch {
                        if local_calc.is_live_tmp(tmp) && sits_in_clobbered_register(this, tmp, &late_clobbered) {
                            failure_count += 1;
                        }
                    }
                }
                check_conflicts(this, &local_calc.live_tmps(), &mut failure_count);
            }
            if failure_count != 0 {
                panic!("greedy register allocation validation failed with {} failures", failure_count);
            }
        }

        fn build_live_ranges(&mut self, has_fp_tmps: bool) {
            let number_of_linear_indices = self.number_of_linear_indices as usize;
            let mut index_to_column = vec![0u32; number_of_linear_indices];
            self.column_to_index.clear();
            for index in 0..number_of_linear_indices {
                if self.crosses_boundary[index] == 0 {
                    continue;
                }
                index_to_column[index] = self.column_to_index.len() as u32;
                self.column_to_index.push(index as u32);
            }
            let facts = BlockFacts {
                block_ends: Rc::from(std::mem::take(&mut self.block_ends).into_boxed_slice()),
                exposed_uses: Rc::from(std::mem::take(&mut self.exposed_uses).into_boxed_slice()),
                defs_in_blocks: Rc::from(std::mem::take(&mut self.defs_in_blocks).into_boxed_slice()),
                uses_at_tails: Rc::from(std::mem::take(&mut self.uses_at_tails).into_boxed_slice()),
                crosses_boundary: Rc::from(std::mem::take(&mut self.crosses_boundary).into_boxed_slice()),
                index_to_column: Rc::from(index_to_column.into_boxed_slice()),
                number_of_columns: self.column_to_index.len() as u32,
            };
            let mut liveness = BitMatrixLiveness::new(TmpBoundaryRows::new(facts));
            let last_tail = self.tail_points[self.code.size() - 1];
            liveness.count_gaps_as_live_past((last_tail / POINTS_PER_INST) as usize * MAX_BOUNDARY_INDICES_PER_INST);
            liveness.compute(self.code);
            assert!(liveness.status() == BitMatrixLivenessStatus::Solved);
            self.counts_gaps_as_live = liveness.has_counted_gaps_as_live();

            let piece_capacity = number_of_linear_indices + number_of_linear_indices / 2 + 8 * self.occupancy.number_of_clobber_points() + 16;
            let mut pieces: Vec<Piece> = Vec::with_capacity(piece_capacity);
            let mut states = vec![RangeState { active_end: 0, lowest_piece: NO_PIECE }; number_of_linear_indices];
            const IS_PINNED_FLAG: u8 = 1;
            const MAY_BE_COALESCED_FLAG: u8 = 2;
            const IS_REG_FLAG: u8 = 4;
            let mut flags = vec![0u8; number_of_linear_indices];

            let tmp_moves = std::mem::take(&mut self.tmp_moves);
            for &ordinal in &tmp_moves {
                let block = self.code.at(self.inst_block_index[ordinal as usize] as usize).unwrap();
                let inst_index = (ordinal - self.position_of_head(block) / POINTS_PER_INST) as usize;
                let inst = self.code.block(block).at(inst_index);
                if !self.may_be_coalescable(inst) {
                    continue;
                }
                let (a0, a1) = (inst.args[0].clone(), inst.args[1].clone());
                if a0.is_reg() || a1.is_reg() {
                    let reg_idx = if a0.is_reg() { 0 } else { 1 };
                    let reg = if reg_idx == 0 { a0.reg() } else { a1.reg() };
                    let other = if reg_idx == 0 { a1.tmp() } else { a0.tmp() };
                    if other.is_reg() {
                        continue;
                    }
                    if self.all_allowed_registers.contains(reg, IGNORE_VECTORS) {
                        let freq = self.adjusted_block_frequency(block);
                        self.prefer(other, reg, freq);
                        continue;
                    }
                    if !self.code.is_pinned(reg) {
                        continue;
                    }
                }
                let (a, b) = (a0.tmp(), a1.tmp());
                if a == b {
                    continue;
                }
                let freq = self.adjusted_block_frequency(block);
                self.map[a].coalescables.add(b, freq);
                self.map[b].coalescables.add(a, freq);
                for tmp in [a, b] {
                    let li = self.linear_index(tmp) as usize;
                    if flags[li] & MAY_BE_COALESCED_FLAG == 0 {
                        self.tmps_with_coalescables.push(tmp);
                    }
                    flags[li] |= MAY_BE_COALESCED_FLAG;
                }
            }
            self.tmp_moves = tmp_moves;
            for i in 0..self.tmps_with_coalescables.len() {
                let tmp = self.tmps_with_coalescables[i];
                self.map[tmp].coalescables.merge_duplicates();
            }

            let mut reg_linear_index = vec![0u32; Reg::max_index() as usize + 1];
            for i in 0..=Reg::max_index() {
                reg_linear_index[i as usize] = self.linear_index(Tmp::from_reg(Reg::from_index(i)));
                flags[reg_linear_index[i as usize] as usize] |= IS_REG_FLAG;
            }

            struct Builder<'b> {
                states: &'b mut Vec<RangeState>,
                pieces: &'b mut Vec<Piece>,
                flags: &'b mut Vec<u8>,
                active_regs: u64,
                walk: ClobberWalk,
            }

            let gp_indices_end = self.gp_indices_end;
            let reg_bit = move |index: u32| -> u64 {
                let tmp = if index < gp_indices_end { Tmp::tmp_for_absolute_index(GP, index) } else { Tmp::tmp_for_absolute_index(FP, index - gp_indices_end) };
                1u64 << tmp.reg().index()
            };

            let walk = ClobberWalk::new(&mut self.occupancy);
            let mut bld = Builder { states: &mut states, pieces: &mut pieces, flags: &mut flags, active_regs: 0, walk };

            fn mark_use(bld: &mut Builder<'_>, occupancy: &mut RegisterOccupancy, reg_bit: &dyn Fn(u32) -> u64, index: u32, point: Point) {
                let end = bld.states[index as usize].active_end;
                debug_assert!(end == 0 || point < end);
                if end == 0 {
                    bld.states[index as usize].active_end = point + 1;
                    if bld.flags[index as usize] & IS_REG_FLAG != 0 {
                        let bit = reg_bit(index);
                        bld.active_regs |= bit;
                        if bld.walk.take_dead_clobber_at_last_point(occupancy, bit, point + 1) {
                            bld.states[index as usize].active_end = point + 2;
                        }
                    }
                }
            }

            fn close_range(bld: &mut Builder<'_>, index: u32, point: Point) {
                let state = &mut bld.states[index as usize];
                let mut end = state.active_end;
                if end == 0 {
                    end = point + 1;
                }
                state.active_end = 0;
                let lowest = state.lowest_piece;
                if lowest != NO_PIECE && bld.pieces[lowest as usize].begin == end {
                    bld.pieces[lowest as usize].begin = point;
                    return;
                }
                debug_assert!(lowest == NO_PIECE || end < bld.pieces[lowest as usize].begin);
                state.lowest_piece = bld.pieces.len() as u32;
                bld.pieces.push(Piece { begin: point, end, higher: lowest });
            }

            let mut deferred_prunes: Vec<(BlockId, usize, u32, Point)> = Vec::new();
            let mark_def = |bld: &mut Builder<'_>, occupancy: &mut RegisterOccupancy, block: BlockId, inst_index: usize, index: u32, point: Point, prunes: &mut Vec<(BlockId, usize, u32, Point)>| {
                let tmp_flags = bld.flags[index as usize];
                if tmp_flags & (IS_REG_FLAG | IS_PINNED_FLAG) == IS_REG_FLAG {
                    let bit = reg_bit(index);
                    bld.active_regs &= !bit;
                    if bld.states[index as usize].active_end == 0 && bld.walk.take_dead_clobber_at_last_point(occupancy, bit, point + 1) {
                        bld.states[index as usize].active_end = point + 2;
                    }
                }
                if tmp_flags & IS_PINNED_FLAG == 0 {
                    close_range(bld, index, point);
                }
                if tmp_flags & MAY_BE_COALESCED_FLAG != 0 {
                    prunes.push((block, inst_index, index, point));
                }
            };

            let func_end_point = self.tail_points[self.code.size() - 1];
            let pinned = self.code.pinned_registers();
            let mut pinned_regs = Vec::new();
            pinned.for_each(|reg| pinned_regs.push(reg));
            for &reg in &pinned_regs {
                let index = self.linear_index(Tmp::from_reg(reg));
                bld.flags[index as usize] |= IS_PINNED_FLAG;
                mark_use(&mut bld, &mut self.occupancy, &reg_bit, index, func_end_point);
            }

            let mut regs_to_mark = !0u64;
            if !has_fp_tmps {
                regs_to_mark = (1u64 << crate::reg::NUMBER_OF_GPRS) - 1;
            }

            let mut block_after: Option<BlockId> = None;
            for block_index in (0..self.code.size()).rev() {
                let Some(block) = self.code.at(block_index) else {
                    continue;
                };
                let position_of_head = self.position_of_head(block);
                let position_of_tail = self.position_of_tail(block);
                if let Some(after) = block_after {
                    let after_head = self.position_of_head(after);
                    let column_to_index = &self.column_to_index;
                    let mut to_close = Vec::new();
                    liveness.for_each_live_only_at_head_of_next_block(self.code, block, |column| {
                        to_close.push(column_to_index[column as usize]);
                    });
                    for index in to_close {
                        if bld.states[index as usize].active_end != 0 && bld.flags[index as usize] & IS_PINNED_FLAG == 0 {
                            close_range(&mut bld, index, after_head);
                        }
                    }
                }
                {
                    let column_to_index = &self.column_to_index;
                    let mut to_mark = Vec::new();
                    liveness.for_each_live_only_at_tail(self.code, block, |column| to_mark.push(column_to_index[column as usize]));
                    for index in to_mark {
                        mark_use(&mut bld, &mut self.occupancy, &reg_bit, index, position_of_tail);
                    }
                }

                let head_ordinal = (position_of_head / POINTS_PER_INST) as usize;
                for inst_index in (0..self.code.block(block).size()).rev() {
                    let position_of_early = Self::position_of_early(position_of_head, inst_index);
                    let position_of_late = Self::position_of_late(position_of_head, inst_index);
                    let begin = self.mentions.inst_first_mention[head_ordinal + inst_index] as usize;
                    let end = self.mentions.inst_first_mention[head_ordinal + inst_index + 1] as usize;
                    let inst_timings = self.mentions.inst_timings[head_ordinal + inst_index] as u32;
                    macro_rules! flush {
                        () => {
                            for (pblock, pinst, pindex, ppoint) in std::mem::take(&mut deferred_prunes) {
                                let def = self.tmp_for_linear_index(pindex);
                                self.prune_coalescables(pblock, pinst, def, ppoint, bld.states, bld.pieces);
                            }
                        };
                    }

                    if inst_timings & Mentions::LATE_USE != 0 {
                        for i in begin..end {
                            if self.mentions.traits[i] as u32 & Mentions::LATE_USE != 0 {
                                mark_use(&mut bld, &mut self.occupancy, &reg_bit, self.mentions.tmps[i], position_of_late);
                            }
                        }
                    }
                    if inst_timings & Mentions::LATE_DEF != 0 {
                        for i in begin..end {
                            if self.mentions.traits[i] as u32 & Mentions::LATE_DEF != 0 {
                                let ti = self.mentions.tmps[i];
                                mark_def(&mut bld, &mut self.occupancy, block, inst_index, ti, position_of_late, &mut deferred_prunes);
                                flush!();
                            }
                        }
                    }
                    if bld.walk.next_point() == position_of_late {
                        let mut regs = bld.walk.regs_at_next_point(&self.occupancy) & regs_to_mark;
                        let dead = regs & !bld.active_regs;
                        bld.walk.finish_next_point(&mut self.occupancy, dead);
                        regs &= bld.active_regs;
                        while regs != 0 {
                            let index = reg_linear_index[regs.trailing_zeros() as usize];
                            mark_def(&mut bld, &mut self.occupancy, block, inst_index, index, position_of_late, &mut deferred_prunes);
                            flush!();
                            regs &= regs - 1;
                        }
                    }
                    if inst_timings & Mentions::EARLY_USE != 0 {
                        for i in begin..end {
                            if self.mentions.traits[i] as u32 & Mentions::EARLY_USE != 0 {
                                mark_use(&mut bld, &mut self.occupancy, &reg_bit, self.mentions.tmps[i], position_of_early);
                            }
                        }
                    }
                    if inst_timings & Mentions::EARLY_DEF != 0 {
                        for i in begin..end {
                            if self.mentions.traits[i] as u32 & Mentions::EARLY_DEF != 0 {
                                let ti = self.mentions.tmps[i];
                                mark_def(&mut bld, &mut self.occupancy, block, inst_index, ti, position_of_early, &mut deferred_prunes);
                                flush!();
                            }
                        }
                    }
                    if bld.walk.next_point() == position_of_early {
                        let mut regs = bld.walk.regs_at_next_point(&self.occupancy) & regs_to_mark;
                        let mut dead_clobbers = 0u64;
                        while regs != 0 {
                            let index = reg_linear_index[regs.trailing_zeros() as usize];
                            let state = bld.states[index as usize];
                            let bit = regs & regs.wrapping_neg();
                            let reaches_upper_piece = bld.walk.last_point_has_dead_clobber(&self.occupancy, bit, position_of_late)
                                || (state.lowest_piece != NO_PIECE && bld.pieces[state.lowest_piece as usize].begin == position_of_late);
                            if bld.active_regs & bit == 0 && !reaches_upper_piece {
                                dead_clobbers |= bit;
                            } else {
                                mark_def(&mut bld, &mut self.occupancy, block, inst_index, index, position_of_early, &mut deferred_prunes);
                                flush!();
                            }
                            regs &= regs - 1;
                        }
                        bld.walk.finish_next_point(&mut self.occupancy, dead_clobbers);
                    }
                }
                block_after = Some(block);
            }
            assert!(bld.walk.is_done());
            if let Some(first) = block_after {
                let first_head = self.position_of_head(first);
                let column_to_index = &self.column_to_index;
                let mut to_close = Vec::new();
                liveness.for_each_live_at_head_of_first_block(self.code, |column| to_close.push(column_to_index[column as usize]));
                for index in to_close {
                    if bld.flags[index as usize] & IS_PINNED_FLAG == 0 {
                        close_range(&mut bld, index, first_head);
                    }
                }
            }
            for &reg in &pinned_regs {
                let index = self.linear_index(Tmp::from_reg(reg)) as usize;
                debug_assert!(bld.states[index].active_end == func_end_point + 1 && bld.states[index].lowest_piece == NO_PIECE);
                bld.states[index].lowest_piece = bld.pieces.len() as u32;
                let end = bld.states[index].active_end;
                bld.pieces.push(Piece { begin: 0, end, higher: NO_PIECE });
            }

            for index in 0..number_of_linear_indices {
                let mut piece = states[index].lowest_piece;
                if piece == NO_PIECE {
                    continue;
                }
                let mut intervals = Vec::new();
                let mut size = 0usize;
                loop {
                    let current = pieces[piece as usize];
                    intervals.push(Interval::new(current.begin, current.end));
                    size += (current.end - current.begin) as usize;
                    piece = current.higher;
                    if piece == NO_PIECE {
                        break;
                    }
                }
                let tmp = self.tmp_for_linear_index(index as u32);
                self.map[tmp].live_range = LiveRange::from_parts(intervals, size);
            }
            self.prune_coalescables_at_defs_set_aside();

            self.column_to_index.clear();
            self.validate_live_ranges();
        }

        fn validate_live_ranges(&self) {
            if !validates() {
                return;
            }
            let liveness = Liveness::unified_tmp(self.code);
            for block in self.code.blocks() {
                let head = self.position_of_head(block);
                for tmp in liveness.live_at_head_tmps(self.code, block) {
                    if tmp.is_reg() && self.code.is_pinned(tmp.reg()) {
                        continue;
                    }
                    assert!(self.map[tmp].live_range.contains(head));
                }
            }
            if self.counts_gaps_as_live {
                return;
            }
            let mut tmps = Vec::new();
            self.code.for_each_tmp(|tmp| tmps.push(tmp));
            for tmp in tmps {
                let live_range = &self.map[tmp].live_range;
                self.for_each_block_in_live_range(live_range, |block| {
                    if live_range.contains(self.position_of_head(block)) {
                        assert!(liveness.live_at_head_tmps(self.code, block).contains(&tmp));
                    }
                    IterationStatus::Continue
                });
            }
        }

        fn prune_coalescables(&mut self, block: BlockId, inst_index: usize, def: Tmp, point: Point, states: &[RangeState], pieces: &[Piece]) {
            if self.map[def].coalescables.is_empty() {
                return;
            }
            let inst = self.code.block(block).at(inst_index);
            let mov_src = if self.may_be_coalescable(inst) { inst.args[0].tmp() } else { Tmp::none() };
            if self.map[def].coalescables.size() > Coalescables::MAX_SIZE_WALKED {
                self.defs_set_aside.push(DefSetAside { tmp: def, mov_src, point });
                return;
            }
            let mut coalescables = std::mem::take(&mut self.map[def].coalescables);
            let gp_indices_end = self.gp_indices_end;
            let linear = |tmp: Tmp| if tmp.is_gp() { tmp.absolute_index() } else { gp_indices_end + tmp.absolute_index() };
            let mut removed = Vec::new();
            coalescables.remove_all_matching(|tmp| {
                debug_assert!(tmp != def);
                if tmp == mov_src {
                    return false;
                }
                let state = states[linear(tmp) as usize];
                if state.active_end == 0 {
                    if state.lowest_piece == NO_PIECE {
                        return false;
                    }
                    let piece = pieces[state.lowest_piece as usize];
                    if point < piece.begin || point >= piece.end {
                        return false;
                    }
                }
                removed.push(tmp);
                true
            });
            self.map[def].coalescables = coalescables;
            for tmp in removed {
                if self.map[tmp].coalescables.size() > Coalescables::MAX_SIZE_WALKED {
                    self.removals_set_aside.push(RemovalSetAside { from: tmp, partner: def });
                } else {
                    self.map[tmp].coalescables.remove(def);
                }
            }
        }

        fn remove_coalescables_set_aside(&mut self) {
            let mut removals = std::mem::take(&mut self.removals_set_aside);
            removals.sort_by_key(|r| (r.from.internal_value(), r.partner.internal_value()));
            let mut rest = &removals[..];
            while !rest.is_empty() {
                let from = rest[0].from;
                let count = rest.iter().position(|o| o.from != from).unwrap_or(rest.len());
                let group = &rest[..count];
                rest = &rest[count..];
                self.map[from].coalescables.remove_all_matching(|tmp| group.binary_search_by_key(&tmp.internal_value(), |r| r.partner.internal_value()).is_ok());
            }
        }

        fn prune_coalescables_at_defs_set_aside(&mut self) {
            self.remove_coalescables_set_aside();
            let mut defs_set_aside = std::mem::take(&mut self.defs_set_aside);
            defs_set_aside.sort_by_key(|d| (d.tmp.internal_value(), d.point));
            let mut rest = &defs_set_aside[..];
            while !rest.is_empty() {
                let def = rest[0].tmp;
                let count = rest.iter().position(|o| o.tmp != def).unwrap_or(rest.len());
                let defs = &rest[..count];
                rest = &rest[count..];
                let mut coalescables = std::mem::take(&mut self.map[def].coalescables);
                let map = &self.map;
                let removals = &mut self.removals_set_aside;
                coalescables.remove_all_matching(|tmp| {
                    for interval in map[tmp].live_range.intervals() {
                        let mut at = defs.partition_point(|d| d.point < interval.begin());
                        while at < defs.len() && defs[at].point < interval.end() {
                            if defs[at].mov_src == tmp {
                                at += 1;
                                continue;
                            }
                            removals.push(RemovalSetAside { from: tmp, partner: def });
                            return true;
                        }
                    }
                    false
                });
                self.map[def].coalescables = coalescables;
            }
            self.remove_coalescables_set_aside();
        }

        fn inst_at_ordinal(&self, ordinal: u32) -> (BlockId, usize) {
            let block = self.code.at(self.inst_block_index[ordinal as usize] as usize).unwrap();
            (block, (ordinal - self.position_of_head(block) / POINTS_PER_INST) as usize)
        }

        fn admits_stack(&self, inst: &Inst, arg_index: usize) -> bool {
            if !inst.admits_stack(arg_index) {
                return false;
            }
            self.uses_extended_forms || !admits_stack_only_in_extended_form(inst, arg_index)
        }

        fn cannot_spill_in_place(&self, tmp: Tmp, interval: Interval) -> bool {
            let last = (interval.end() - 1) / POINTS_PER_INST;
            for ordinal in interval.begin() / POINTS_PER_INST..=last {
                let (block, index) = self.inst_at_ordinal(ordinal);
                let inst = self.code.block(block).at(index);
                for (arg_index, arg) in inst.args.iter().enumerate() {
                    if arg.is_tmp() {
                        if arg.tmp() == tmp && !self.admits_stack(inst, arg_index) {
                            return true;
                        }
                        continue;
                    }
                    let mut mentions_tmp = false;
                    arg.for_each_tmp_fast_ref(|named| mentions_tmp |= named == tmp);
                    if mentions_tmp {
                        return true;
                    }
                }
            }
            false
        }

        fn coalesce_with_pinned_registers(&mut self) {
            let mut pinned = Vec::new();
            self.code.pinned_registers().for_each(|reg| pinned.push(reg));
            for reg in pinned {
                let tmp = Tmp::from_reg(reg);
                let withs: Vec<Tmp> = self.map[tmp].coalescables.iter().map(|w| w.tmp).collect();
                for with in withs {
                    debug_assert!(!with.is_reg());
                    self.coalesce_with_pinned(with, reg);
                    self.stats[with.bank() as usize].counters.num_coalesced_pinned += 1;
                }
            }
        }
    }

    const IS_INDEX_BIT: u32 = 1 << 31;
    const INDEX_MASK: u32 = IS_INDEX_BIT - 1;

    struct LivenessMap {
        bank: Bank,
        intervals: IntervalSet<u32>,
        tmp_lists: Vec<Vec<Tmp>>,
        num_intervals: usize,
    }

    impl LivenessMap {
        fn new(bank: Bank) -> LivenessMap {
            LivenessMap { bank, intervals: IntervalSet::default(), tmp_lists: Vec::new(), num_intervals: 0 }
        }

        fn add(&mut self, tmp: Tmp, range: &LiveRange) {
            let encoded = Self::encode_singleton(tmp);
            for interval in range.intervals() {
                self.add_interval(*interval, encoded);
            }
        }

        fn merge(&mut self, mut other: LivenessMap) {
            if other.num_intervals > self.num_intervals {
                std::mem::swap(self, &mut other);
            }
            let base_index = self.tmp_lists.len();
            self.tmp_lists.append(&mut other.tmp_lists);
            let entries: Vec<(Interval, u32)> = other.intervals.iter().collect();
            for (interval, encoded) in entries {
                let translated = if Self::is_singleton(encoded) { encoded } else { Self::encode_index(Self::decode_index(encoded) as usize + base_index) };
                self.add_interval(interval, translated);
            }
        }

        fn for_each_overlap(&self, range: &LiveRange, mut func: impl FnMut(&[Tmp]) -> IterationStatus) -> IterationStatus {
            for interval in range.intervals() {
                let mut interval = *interval;
                loop {
                    let Some((overlapping_interval, overlapping_list)) = self.intervals.find(interval) else {
                        break;
                    };
                    if func(&self.decode_tmp_list(overlapping_list)) == IterationStatus::Done {
                        return IterationStatus::Done;
                    }
                    if interval.end() <= overlapping_interval.end() {
                        break;
                    }
                    interval = Interval::new(overlapping_interval.end(), interval.end());
                }
            }
            IterationStatus::Continue
        }

        fn for_each_pairwise_overlap(a: &LivenessMap, b: &LivenessMap, mut func: impl FnMut(&[Tmp], &[Tmp]) -> IterationStatus) -> IterationStatus {
            let (smaller, larger) = if a.num_intervals > b.num_intervals { (b, a) } else { (a, b) };
            for (interval, encoded) in smaller.intervals.iter() {
                let outer = smaller.decode_tmp_list(encoded);
                let mut interval = interval;
                loop {
                    let Some((overlap_interval, overlap_encoded)) = larger.intervals.find(interval) else {
                        break;
                    };
                    let inner = larger.decode_tmp_list(overlap_encoded);
                    if func(&outer, &inner) == IterationStatus::Done {
                        return IterationStatus::Done;
                    }
                    if interval.end() <= overlap_interval.end() {
                        break;
                    }
                    interval = Interval::new(overlap_interval.end(), interval.end());
                }
            }
            IterationStatus::Continue
        }

        fn build_live_range(&self) -> LiveRange {
            let mut result = LiveRange::default();
            let mut current = Interval::default();
            for (interval, _) in self.intervals.iter() {
                if !current.is_set() {
                    current = interval;
                } else if interval.begin() <= current.end() {
                    current.union_with(interval);
                } else {
                    result.append(current);
                    current = interval;
                }
            }
            if current.is_set() {
                result.append(current);
            }
            result
        }

        fn is_singleton(encoded: u32) -> bool {
            encoded & IS_INDEX_BIT == 0
        }

        fn encode_singleton(tmp: Tmp) -> u32 {
            let index = tmp.tmp_index();
            debug_assert!(index < IS_INDEX_BIT);
            index
        }

        fn decode_singleton(&self, encoded: u32) -> Tmp {
            Tmp::tmp_for_index(self.bank, encoded)
        }

        fn encode_index(index: usize) -> u32 {
            debug_assert!(index as u32 <= INDEX_MASK);
            IS_INDEX_BIT | index as u32
        }

        fn decode_index(encoded: u32) -> u32 {
            encoded & INDEX_MASK
        }

        fn decode_tmp_list(&self, encoded: u32) -> Vec<Tmp> {
            if Self::is_singleton(encoded) {
                return vec![self.decode_singleton(encoded)];
            }
            self.tmp_lists[Self::decode_index(encoded) as usize].clone()
        }

        fn insert_interval(&mut self, interval: Interval, list: u32) {
            self.intervals.insert(interval, list);
            self.num_intervals += 1;
        }

        fn erase_interval(&mut self, interval: Interval) {
            self.intervals.erase(interval);
            self.num_intervals -= 1;
        }

        fn add_interval(&mut self, mut interval: Interval, tmp_list: u32) {
            loop {
                let Some((overlap_interval, overlap_list)) = self.intervals.find(interval) else {
                    self.insert_interval(interval, tmp_list);
                    break;
                };
                if interval.begin() < overlap_interval.begin() {
                    self.insert_interval(Interval::new(interval.begin(), overlap_interval.begin()), tmp_list);
                }
                self.erase_interval(overlap_interval);
                if overlap_interval.begin() < interval.begin() {
                    self.insert_interval(Interval::new(overlap_interval.begin(), interval.begin()), overlap_list);
                }
                let combined = Interval::new(interval.begin().max(overlap_interval.begin()), interval.end().min(overlap_interval.end()));
                let concatenated = self.concat_lists(overlap_list, tmp_list);
                self.insert_interval(combined, concatenated);
                if interval.end() <= overlap_interval.end() {
                    if interval.end() < overlap_interval.end() {
                        self.insert_interval(Interval::new(interval.end(), overlap_interval.end()), overlap_list);
                    }
                    break;
                }
                interval = Interval::new(overlap_interval.end(), interval.end());
            }
        }

        fn concat_lists(&mut self, a: u32, b: u32) -> u32 {
            let mut new_list = self.decode_tmp_list(a);
            if Self::is_singleton(b) {
                new_list.push(self.decode_singleton(b));
            } else {
                new_list.extend_from_slice(&self.tmp_lists[Self::decode_index(b) as usize]);
            }
            let result = Self::encode_index(self.tmp_lists.len());
            self.tmp_lists.push(new_list);
            result
        }
    }

    struct AffinityGroup {
        bank: Bank,
        members: Vec<Tmp>,
        range: LiveRange,
        liveness: Option<Box<LivenessMap>>,
        representative: Tmp,
    }

    impl AffinityGroup {
        fn new(map: &TmpDataMap, bank: Bank, tmp0: Tmp, tmp1: Tmp) -> AffinityGroup {
            let range = LiveRange::union_of(&map[tmp0].live_range, &map[tmp1].live_range);
            let mut members = Vec::with_capacity(4);
            members.push(tmp0);
            members.push(tmp1);
            AffinityGroup { bank, members, range, liveness: None, representative: Tmp::none() }
        }

        fn add_member(&mut self, map: &TmpDataMap, tmp: Tmp) {
            self.members.push(tmp);
            let range = &map[tmp].live_range;
            if let Some(liveness) = &mut self.liveness {
                liveness.add(tmp, range);
                return;
            }
            self.range = LiveRange::union_of(&self.range, range);
            self.make_map_if_large(map);
        }

        fn merge(&mut self, map: &TmpDataMap, other: &mut AffinityGroup) {
            if self.liveness.is_some() && other.liveness.is_some() {
                let other_liveness = other.liveness.take().unwrap();
                self.liveness.as_mut().unwrap().merge(*other_liveness);
            } else if self.liveness.is_some() {
                let other_members = other.members.clone();
                self.add_to_map(map, &other_members);
            } else if other.liveness.is_some() {
                self.liveness = other.liveness.take();
                let members = self.members.clone();
                self.add_to_map(map, &members);
                self.range = LiveRange::default();
            } else {
                self.range = LiveRange::union_of(&self.range, &other.range);
            }
            other.range = LiveRange::default();
            self.members.append(&mut other.members);
            if self.liveness.is_none() {
                self.make_map_if_large(map);
            }
        }

        fn size(&self) -> usize {
            self.members.len()
        }

        fn is_empty(&self) -> bool {
            self.members.is_empty()
        }

        fn has_map(&self) -> bool {
            self.liveness.is_some()
        }

        fn range(&self) -> &LiveRange {
            debug_assert!(!self.has_map());
            &self.range
        }

        fn build_live_range(&mut self) -> LiveRange {
            if let Some(liveness) = &self.liveness {
                return liveness.build_live_range();
            }
            std::mem::take(&mut self.range)
        }

        fn ensure_map(&mut self, map: &TmpDataMap) {
            if self.liveness.is_some() {
                return;
            }
            self.liveness = Some(Box::new(LivenessMap::new(self.bank)));
            let members = self.members.clone();
            self.add_to_map(map, &members);
            self.range = LiveRange::default();
        }

        fn for_each_overlap(&self, range: &LiveRange, func: impl FnMut(&[Tmp]) -> IterationStatus) -> IterationStatus {
            self.liveness.as_ref().unwrap().for_each_overlap(range, func)
        }

        fn add_to_map(&mut self, map: &TmpDataMap, tmps: &[Tmp]) {
            let liveness = self.liveness.as_mut().unwrap();
            for &tmp in tmps {
                liveness.add(tmp, &map[tmp].live_range);
            }
        }

        fn make_map_if_large(&mut self, map: &TmpDataMap) {
            if self.members.len() > MAX_AFFINITY_GROUP_SIZE_WITHOUT_MAP as usize || self.range.intervals().len() > MAX_AFFINITY_GROUP_SIZE_WITHOUT_MAP as usize {
                self.ensure_map(map);
            }
        }
    }

    type GroupIndex = u32;
    const NO_GROUP: GroupIndex = u32::MAX;

    struct TmpGroupMap {
        bank: Bank,
        labels: Vec<GroupIndex>,
        group_of_label: Vec<GroupIndex>,
        label_of_group: Vec<GroupIndex>,
    }

    impl TmpGroupMap {
        fn new(bank: Bank, number_of_tmps: u32) -> TmpGroupMap {
            TmpGroupMap { bank, labels: vec![NO_GROUP; number_of_tmps as usize], group_of_label: Vec::new(), label_of_group: Vec::new() }
        }

        fn get(&self, tmp: Tmp) -> GroupIndex {
            let label = self.labels[tmp.tmp_index_for_bank(self.bank) as usize];
            if label == NO_GROUP {
                NO_GROUP
            } else {
                self.group_of_label[label as usize]
            }
        }

        fn add_group(&mut self, group: GroupIndex) {
            debug_assert_eq!(group as usize, self.group_of_label.len());
            self.group_of_label.push(group);
            self.label_of_group.push(group);
        }

        fn add_member(&mut self, group: GroupIndex, tmp: Tmp) {
            self.labels[tmp.tmp_index_for_bank(self.bank) as usize] = self.label_of_group[group as usize];
        }

        fn merge(&mut self, group: GroupIndex, members: &[Tmp], merged_group: GroupIndex, merged_members: &[Tmp]) {
            if merged_members.len() <= members.len() {
                for &member in merged_members {
                    self.labels[member.tmp_index_for_bank(self.bank) as usize] = self.label_of_group[group as usize];
                }
                return;
            }
            let label = self.label_of_group[merged_group as usize];
            for &member in members {
                self.labels[member.tmp_index_for_bank(self.bank) as usize] = label;
            }
            self.label_of_group[group as usize] = label;
            self.group_of_label[label as usize] = group;
        }
    }

    const RARE_EDGE_SHARE: f64 = 1.0 / 64.0;

    #[derive(Clone, Copy)]
    struct Edge {
        from: BlockId,
        to: BlockId,
        cost_of_move: f32,
    }

    #[derive(Clone, Copy, Default)]
    struct AboutTmpInCycle {
        cost_of_spill: f32,
        is_mentioned: bool,
        is_written: bool,
        is_written_in_likely_block: bool,
        is_in_taken_cycle: bool,
    }

    #[derive(Default)]
    struct BordersOfCycle {
        entries: Vec<Edge>,
        exits: Vec<Edge>,
        range: LiveRange,
        cost_of_calls: [Option<f32>; NUM_BANKS],
        has_likely_call: [bool; NUM_BANKS],
        number_of_loop_tmps_live_at_header: [u32; NUM_BANKS],
        is_known: bool,
        tmp: AboutTmpInCycle,
    }

    #[derive(Clone, Copy)]
    struct MoveAtBorderOfLoop {
        loop_tmp: Tmp,
        edge: Edge,
        is_store: bool,
    }

    struct BlocksOnStack {
        tmp: Tmp,
        blocks: Vec<u32>,
    }

    struct BlocksOfCycleAndLiveRange {
        blocks_of_cycle: Vec<u32>,
        is_in_cycle: BitVector,
        live_range: Option<LiveRange>,
    }

    const NO_CYCLE: u32 = u32::MAX;

    struct CycleNode {
        header: BlockId,
        parent: u32,
        members: BitVector,
    }

    struct CycleForest {
        nodes: Vec<CycleNode>,
        innermost: Vec<u32>,
    }

    impl CycleForest {
        fn new(code: &Code) -> CycleForest {
            let mut forest = CycleForest { nodes: Vec::new(), innermost: vec![NO_CYCLE; code.size()] };
            let all: Vec<u32> = (0..code.size() as u32).filter(|&i| code.at(i as usize).is_some()).collect();
            forest.find(code, &all, None, NO_CYCLE);
            forest
        }

        fn find(&mut self, code: &Code, members: &[u32], excluded_header: Option<u32>, parent: u32) {
            let size = code.size();
            let mut in_set = vec![false; size];
            for &m in members {
                in_set[m as usize] = true;
            }
            let successors = |b: u32| -> Vec<u32> {
                let block = code.at(b as usize).unwrap();
                code.block(block)
                    .successor_blocks()
                    .map(|s| code.block(s).index())
                    .filter(|&s| in_set[s as usize] && Some(s) != excluded_header)
                    .collect()
            };
            let mut index = vec![u32::MAX; size];
            let mut lowlink = vec![0u32; size];
            let mut on_stack = vec![false; size];
            let mut stack: Vec<u32> = Vec::new();
            let mut next_index = 0u32;
            let mut sccs: Vec<Vec<u32>> = Vec::new();
            for &root in members {
                if index[root as usize] != u32::MAX {
                    continue;
                }
                let mut call_stack: Vec<(u32, Vec<u32>, usize)> = Vec::new();
                index[root as usize] = next_index;
                lowlink[root as usize] = next_index;
                next_index += 1;
                stack.push(root);
                on_stack[root as usize] = true;
                call_stack.push((root, successors(root), 0));
                while let Some(frame) = call_stack.last_mut() {
                    let v = frame.0;
                    if frame.2 < frame.1.len() {
                        let w = frame.1[frame.2];
                        frame.2 += 1;
                        if index[w as usize] == u32::MAX {
                            index[w as usize] = next_index;
                            lowlink[w as usize] = next_index;
                            next_index += 1;
                            stack.push(w);
                            on_stack[w as usize] = true;
                            call_stack.push((w, successors(w), 0));
                        } else if on_stack[w as usize] {
                            lowlink[v as usize] = lowlink[v as usize].min(index[w as usize]);
                        }
                        continue;
                    }
                    call_stack.pop();
                    if let Some(caller) = call_stack.last() {
                        let u = caller.0;
                        lowlink[u as usize] = lowlink[u as usize].min(lowlink[v as usize]);
                    }
                    if lowlink[v as usize] == index[v as usize] {
                        let mut scc = Vec::new();
                        loop {
                            let w = stack.pop().unwrap();
                            on_stack[w as usize] = false;
                            scc.push(w);
                            if w == v {
                                break;
                            }
                        }
                        sccs.push(scc);
                    }
                }
            }
            sccs.reverse();
            for mut scc in sccs {
                scc.sort_unstable();
                let is_cycle = scc.len() > 1 || successors(scc[0]).contains(&scc[0]);
                if !is_cycle {
                    continue;
                }
                let header_index = scc[0];
                let id = self.nodes.len() as u32;
                let mut bits = BitVector::new(size);
                for &b in &scc {
                    bits.quick_set(b as usize);
                    self.innermost[b as usize] = id;
                }
                self.nodes.push(CycleNode { header: code.at(header_index as usize).unwrap(), parent, members: bits });
                self.find(code, &scc, Some(header_index), id);
            }
        }

        fn size(&self) -> usize {
            self.nodes.len()
        }

        fn innermost(&self, code: &Code, block: BlockId) -> u32 {
            self.innermost[code.block(block).index() as usize]
        }

        fn contains(&self, code: &Code, cycle: u32, block: BlockId) -> bool {
            if cycle == NO_CYCLE {
                return false;
            }
            self.nodes[cycle as usize].members.quick_get(code.block(block).index() as usize)
        }
    }

    #[derive(Default)]
    struct NamedTmps {
        tmps: [BitVector; NUM_BANKS],
        number_of_tmps: [u32; NUM_BANKS],
    }

    struct Cycles {
        forest: CycleForest,
        blocks: Vec<Vec<u32>>,
        bits_of_blocks: Vec<Option<BitVector>>,
        number_of_blocks_before: Vec<u32>,
        named_tmps: Vec<NamedTmps>,
        likely_blocks: Vec<Vec<u32>>,
        has_likely_blocks: Vec<bool>,
        is_reached: BitVector,
    }

    impl Cycles {
        fn new(code: &Code) -> Cycles {
            let forest = CycleForest::new(code);
            let size = forest.size();
            let mut number_of_blocks_before = Vec::with_capacity(code.size() + 1);
            number_of_blocks_before.push(0u32);
            for index in 0..code.size() {
                let last = *number_of_blocks_before.last().unwrap();
                number_of_blocks_before.push(last + code.at(index).is_some() as u32);
            }
            let mut blocks = vec![Vec::new(); size];
            for block in code.blocks() {
                let mut cycle = forest.innermost(code, block);
                while cycle != NO_CYCLE {
                    blocks[cycle as usize].push(code.block(block).index());
                    cycle = forest.nodes[cycle as usize].parent;
                }
            }
            Cycles {
                forest,
                blocks,
                bits_of_blocks: Vec::new(),
                number_of_blocks_before,
                named_tmps: (0..size).map(|_| NamedTmps::default()).collect(),
                likely_blocks: vec![Vec::new(); size],
                has_likely_blocks: vec![false; size],
                is_reached: BitVector::new(code.size()),
            }
        }

        fn bits_of(&mut self, cycle: u32) -> &BitVector {
            if self.bits_of_blocks.is_empty() {
                self.bits_of_blocks.resize_with(self.blocks.len(), || None);
            }
            let size = self.number_of_blocks_before.len();
            let blocks = &self.blocks[cycle as usize];
            self.bits_of_blocks[cycle as usize].get_or_insert_with(|| {
                let mut bits = BitVector::new(size);
                for &b in blocks {
                    bits.quick_set(b as usize);
                }
                bits
            })
        }

        fn holds_every_block_between(&self, cycle: u32, first: u32, last: u32) -> bool {
            let members = &self.blocks[cycle as usize];
            let upper = members.partition_point(|&m| m <= last);
            let lower = members.partition_point(|&m| m < first);
            (upper - lower) as u32 == self.number_of_blocks_before[last as usize + 1] - self.number_of_blocks_before[first as usize]
        }

        fn names(&mut self, code: &Code, cycle: u32, tmp: Tmp) -> bool {
            let named = &mut self.named_tmps[cycle as usize];
            if named.number_of_tmps[0] == 0 && named.number_of_tmps[1] == 0 {
                for bank in [GP, FP] {
                    named.number_of_tmps[bank as usize] = code.num_tmps(bank);
                    named.tmps[bank as usize].ensure_size(code.num_tmps(bank) as usize);
                }
                for &block_index in &self.blocks[cycle as usize] {
                    let block = code.at(block_index as usize).unwrap();
                    for inst in &code.block(block).insts {
                        inst.for_each_tmp_fast_ref(|mentioned| {
                            if !mentioned.is_reg() {
                                named.tmps[mentioned.bank() as usize].quick_set(mentioned.tmp_index() as usize);
                            }
                        });
                    }
                }
            }
            tmp.tmp_index() >= named.number_of_tmps[tmp.bank() as usize] || named.tmps[tmp.bank() as usize].quick_get(tmp.tmp_index() as usize)
        }

        fn is_likely_in(&mut self, code: &Code, cycle: u32, block: BlockId) -> bool {
            if !self.has_likely_blocks[cycle as usize] {
                self.has_likely_blocks[cycle as usize] = true;
                self.is_reached.ensure_size(code.size());
                let header = self.forest.nodes[cycle as usize].header;
                let mut worklist = vec![header];
                self.is_reached.quick_set(code.block(header).index() as usize);
                let mut likely = Vec::new();
                while let Some(from) = worklist.pop() {
                    likely.push(code.block(from).index());
                    let inner = self.forest.innermost(code, from);
                    let successors = &code.block(from).successors;
                    let every_edge_is_rare = successors.iter().all(|s| s.is_rare());
                    for successor in successors {
                        let leaves_cycle_inside = inner != cycle && !self.forest.contains(code, inner, successor.block());
                        if (!successor.is_rare() || every_edge_is_rare || leaves_cycle_inside)
                            && self.forest.contains(code, cycle, successor.block())
                            && !self.is_reached.quick_set(code.block(successor.block()).index() as usize)
                        {
                            worklist.push(successor.block());
                        }
                    }
                }
                for &index in &likely {
                    self.is_reached.quick_clear(index as usize);
                }
                likely.sort_unstable();
                self.likely_blocks[cycle as usize] = likely;
            }
            self.likely_blocks[cycle as usize].binary_search(&code.block(block).index()).is_ok()
        }
    }

    #[derive(Default)]
    struct GenerationalSet {
        stamps: Vec<u32>,
        generation: u32,
    }

    impl GenerationalSet {
        fn resize(&mut self, size: u32) {
            if self.stamps.len() < size as usize {
                self.stamps.resize(size as usize, 0);
            }
        }

        fn clear(&mut self) {
            self.generation = self.generation.wrapping_add(1);
            if self.generation == 0 {
                self.stamps.iter_mut().for_each(|s| *s = 0);
                self.generation = 1;
            }
        }

        fn contains(&self, index: u32) -> bool {
            self.stamps[index as usize] == self.generation
        }

        fn add(&mut self, index: u32) {
            self.stamps[index as usize] = self.generation;
        }
    }

    #[derive(Clone, Copy)]
    struct CoalescingMove {
        tmp0: Tmp,
        tmp1: Tmp,
        cost: f32,
    }

    fn contains_point(range: &LiveRange, point: Point) -> bool {
        let intervals = range.intervals();
        let next = intervals.partition_point(|interval| interval.begin() <= point);
        next != 0 && point < intervals[next - 1].end()
    }

    impl<'a> GreedyAllocator<'a> {
        fn coalesce_singletons(&mut self, bank: Bank, tmp0: Tmp, tmp1: Tmp, groups: &mut Vec<AffinityGroup>, tmp_to_group: &mut TmpGroupMap) {
            let new_index = groups.len() as GroupIndex;
            groups.push(AffinityGroup::new(&self.map, bank, tmp0, tmp1));
            tmp_to_group.add_group(new_index);
            tmp_to_group.add_member(new_index, tmp0);
            tmp_to_group.add_member(new_index, tmp1);
        }

        fn interferes_with_map(&self, bank: Bank, tmp: Tmp, group: &AffinityGroup) -> bool {
            debug_assert!(group.has_map());
            let data = &self.map[tmp];
            let mut interferes = false;
            group.for_each_overlap(&data.live_range, |tmp_list| {
                interferes = tmp_list.len() > data.coalescables.size() || tmp_list.iter().any(|&member| !data.coalescables.contains(bank, member));
                if interferes {
                    IterationStatus::Done
                } else {
                    IterationStatus::Continue
                }
            });
            interferes
        }

        fn try_coalesce_singleton_with_group(&mut self, bank: Bank, singleton: Tmp, group_index: GroupIndex, groups: &mut [AffinityGroup], tmp_to_group: &mut TmpGroupMap) -> bool {
            let group = &groups[group_index as usize];
            let singleton_data = &self.map[singleton];
            let conflict = if !group.has_map() {
                let mut conflict = false;
                if group.range().overlaps(&singleton_data.live_range) {
                    for &member in &group.members {
                        if self.map[member].live_range.overlaps(&singleton_data.live_range) && !singleton_data.coalescables.contains(bank, member) {
                            conflict = true;
                            break;
                        }
                    }
                }
                conflict
            } else {
                self.interferes_with_map(bank, singleton, group)
            };
            if conflict {
                return false;
            }
            groups[group_index as usize].add_member(&self.map, singleton);
            tmp_to_group.add_member(group_index, singleton);
            true
        }

        fn try_coalesce_groups(&mut self, bank: Bank, group_index0: GroupIndex, group_index1: GroupIndex, groups: &mut [AffinityGroup], tmp_to_group: &mut TmpGroupMap) -> bool {
            let group0 = &groups[group_index0 as usize];
            let group1 = &groups[group_index1 as usize];
            let mut conflict = false;
            if !group0.has_map() && !group1.has_map() {
                if group0.range().overlaps(group1.range()) {
                    'outer: for &tmp_a in &group0.members {
                        let data_a = &self.map[tmp_a];
                        if !data_a.live_range.overlaps(group1.range()) {
                            continue;
                        }
                        for &tmp_b in &group1.members {
                            if data_a.live_range.overlaps(&self.map[tmp_b].live_range) && !data_a.coalescables.contains(bank, tmp_b) {
                                conflict = true;
                                break 'outer;
                            }
                        }
                    }
                }
            } else if !group0.has_map() || !group1.has_map() {
                let (group_with_map, other) = if group0.has_map() { (group0, group1) } else { (group1, group0) };
                conflict = other.members.iter().any(|&member| self.interferes_with_map(bank, member, group_with_map));
            } else {
                LivenessMap::for_each_pairwise_overlap(group0.liveness.as_ref().unwrap(), group1.liveness.as_ref().unwrap(), |list_a, list_b| {
                    for &tmp_a in list_a {
                        let coalescables = &self.map[tmp_a].coalescables;
                        if list_b.len() > coalescables.size() {
                            conflict = true;
                            return IterationStatus::Done;
                        }
                        for &tmp_b in list_b {
                            if !coalescables.contains(bank, tmp_b) {
                                conflict = true;
                                return IterationStatus::Done;
                            }
                        }
                    }
                    IterationStatus::Continue
                });
            }
            if conflict {
                return false;
            }
            tmp_to_group.merge(group_index0, &groups[group_index0 as usize].members, group_index1, &groups[group_index1 as usize].members);
            let mut other = std::mem::replace(
                &mut groups[group_index1 as usize],
                AffinityGroup { bank, members: Vec::new(), range: LiveRange::default(), liveness: None, representative: Tmp::none() },
            );
            groups[group_index0 as usize].merge(&self.map, &mut other);
            groups[group_index1 as usize] = other;
            true
        }

        fn coalesce_tmps(&mut self, bank: Bank) {
            let mut groups: Vec<AffinityGroup> = Vec::new();
            let mut tmp_to_group = TmpGroupMap::new(bank, Tmp::index_end(self.code, bank));
            self.build_coalescing_groups(bank, &mut groups, &mut tmp_to_group);
            self.validate_coalescing(bank, &groups, &tmp_to_group);
            self.create_group_representatives(bank, &mut groups);
            if self.representatives.is_empty() {
                self.representatives = vec![0; self.number_of_linear_indices as usize];
            }
            for group in &groups {
                for &member in &group.members {
                    let li = self.linear_index(member) as usize;
                    self.representatives[li] = group.representative.internal_value();
                }
            }
        }

        fn build_coalescing_groups(&mut self, bank: Bank, groups: &mut Vec<AffinityGroup>, tmp_to_group: &mut TmpGroupMap) {
            let mut moves: Vec<CoalescingMove> = Vec::new();
            for i in 0..self.tmps_with_coalescables.len() {
                let tmp = self.tmps_with_coalescables[i];
                if tmp.is_reg() || tmp.bank() != bank {
                    continue;
                }
                if self.map[tmp].stage != Stage::New {
                    continue;
                }
                self.map[tmp].coalescables.sort(bank);
                let data = &self.map[tmp];
                for with in data.coalescables.iter() {
                    if tmp.tmp_index_for_bank(bank) < with.tmp.tmp_index_for_bank(bank) && self.map[with.tmp].stage == Stage::New {
                        moves.push(CoalescingMove { tmp0: tmp, tmp1: with.tmp, cost: with.move_cost });
                    }
                }
            }
            moves.sort_by(|a, b| {
                if a.cost != b.cost {
                    return b.cost.partial_cmp(&a.cost).unwrap_or(Ordering::Equal);
                }
                let (a0, b0) = (a.tmp0.tmp_index_for_bank(bank), b.tmp0.tmp_index_for_bank(bank));
                if a0 != b0 {
                    return a0.cmp(&b0);
                }
                a.tmp1.tmp_index_for_bank(bank).cmp(&b.tmp1.tmp_index_for_bank(bank))
            });
            let mut interfering_groups: HashSet<(GroupIndex, GroupIndex)> = HashSet::default();
            for mv in &moves {
                let group_index0 = tmp_to_group.get(mv.tmp0);
                let group_index1 = tmp_to_group.get(mv.tmp1);
                if group_index0 != NO_GROUP && group_index0 == group_index1 {
                    continue;
                }
                if group_index0 == NO_GROUP && group_index1 == NO_GROUP {
                    self.coalesce_singletons(bank, mv.tmp0, mv.tmp1, groups, tmp_to_group);
                } else if group_index0 != NO_GROUP && group_index1 != NO_GROUP {
                    let pair = (group_index0.min(group_index1), group_index0.max(group_index1));
                    if interfering_groups.contains(&pair) {
                        continue;
                    }
                    if !self.try_coalesce_groups(bank, group_index0, group_index1, groups, tmp_to_group)
                        && (groups[group_index0 as usize].has_map() || groups[group_index1 as usize].has_map())
                    {
                        interfering_groups.insert(pair);
                    }
                } else {
                    let group_index = if group_index0 != NO_GROUP { group_index0 } else { group_index1 };
                    let singleton = if group_index0 != NO_GROUP { mv.tmp1 } else { mv.tmp0 };
                    self.try_coalesce_singleton_with_group(bank, singleton, group_index, groups, tmp_to_group);
                }
            }
        }

        fn validate_coalescing(&self, bank: Bank, _groups: &[AffinityGroup], tmp_to_group: &TmpGroupMap) {
            if !validates() {
                return;
            }
            let mut failure_count = 0usize;
            let liveness = Liveness::tmp(self.code, bank);
            for block in self.code.blocks() {
                let mut local_calc = liveness.local_calc(self.code, block);
                for inst_index in (0..self.code.block(block).size()).rev() {
                    let inst = self.code.block(block).at(inst_index);
                    let is_same_group_move = self.may_be_coalescable(inst) && {
                        let src = inst.args[0].tmp();
                        let dst = inst.args[1].tmp();
                        !(src.is_reg() || dst.is_reg() || src.bank() != bank || dst.bank() != bank) && {
                            let src_group = tmp_to_group.get(src);
                            src_group != NO_GROUP && src_group == tmp_to_group.get(dst)
                        }
                    };
                    for early_defs in [false, true] {
                        if early_defs {
                            local_calc.execute(inst_index);
                        }
                        if is_same_group_move {
                            continue;
                        }
                        let live = local_calc.live_tmps();
                        inst.for_each_tmp_ref(|tmp, role, b, _| {
                            if b != bank || tmp.is_reg() || !is_any_def(role) {
                                return;
                            }
                            if if early_defs { !is_early_def(role) } else { !is_late_def(role) } {
                                return;
                            }
                            let group_idx = tmp_to_group.get(tmp);
                            if group_idx == NO_GROUP {
                                return;
                            }
                            for &l in &live {
                                if l == tmp || l.is_reg() {
                                    continue;
                                }
                                if tmp_to_group.get(l) == group_idx {
                                    failure_count += 1;
                                }
                            }
                        });
                    }
                }
            }
            if failure_count != 0 {
                panic!("greedy coalescing validation failed with {} failures", failure_count);
            }
        }

        fn create_group_representatives(&mut self, bank: Bank, groups: &mut [AffinityGroup]) {
            for group in groups.iter_mut() {
                if group.is_empty() {
                    continue;
                }
                let b = bank as usize;
                self.stats[b].counters.num_groups_created += 1;
                self.stats[b].counters.max_group_size = self.stats[b].counters.max_group_size.max(group.size() as u64);
                let representative = self.code.new_tmp(bank);
                let mut use_width = Width::W8;
                let mut def_width = Width::W8;
                let mut cost = UseDefCost::new(0.0);
                let mut preferred = Reg::default();
                let mut has_cold_use = false;
                let mut preferences = TmpData::default();
                for &member in &group.members {
                    self.stats[b].counters.num_group_tmps_coalesced += 1;
                    if self.is_const_def(member) {
                        self.stats[b].counters.num_group_const_def_merged += 1;
                    }
                    use_width = use_width.max(self.tmp_width.use_width(member));
                    def_width = def_width.max(self.tmp_width.def_width(member));
                    let member_data = &mut self.map[member];
                    cost += member_data.use_def_cost;
                    if !preferred.is_set() {
                        preferred = member_data.preferred_reg;
                    }
                    has_cold_use |= member_data.has_cold_use;
                    let (p, pw, s, sw) = (member_data.preferred_reg, member_data.preferred_weight, member_data.second_preferred_reg, member_data.second_preferred_weight);
                    member_data.stage = Stage::Coalesced;
                    self.prefer_data(&mut preferences, p, pw);
                    self.prefer_data(&mut preferences, s, sw);
                }
                self.tmp_width.set_widths(representative, use_width, def_width);
                self.map.append(representative, TmpData::default());
                let live_range = group.build_live_range();
                let representative_data = &mut self.map[representative];
                representative_data.use_def_cost = cost;
                representative_data.live_range = live_range;
                representative_data.preferred_reg = preferred;
                representative_data.has_cold_use = has_cold_use;
                debug_assert!(preferences.preferred_reg == preferred);
                representative_data.preferred_weight = preferences.preferred_weight;
                representative_data.second_preferred_reg = preferences.second_preferred_reg;
                representative_data.second_preferred_weight = preferences.second_preferred_weight;
                representative_data.spill_cost_discount = preferences.spill_cost_discount;
                representative_data.validate();
                group.representative = representative;
            }
        }

        fn rewrite_coalesced_tmps(&mut self) {
            let gp_indices_end = self.gp_indices_end;
            for block in self.code.blocks() {
                let head_ordinal = (self.position_of_head(block) / POINTS_PER_INST) as usize;
                let block_size = self.code.block(block).size();
                for inst_index in 0..block_size {
                    let begin = self.mentions.inst_first_mention[head_ordinal + inst_index] as usize;
                    let end = self.mentions.inst_first_mention[head_ordinal + inst_index + 1] as usize;
                    let mut needs_visit = end - begin == 2 && self.mentions.tmps[begin] == self.mentions.tmps[begin + 1];
                    for i in begin..end {
                        let index = self.mentions.tmps[i];
                        let representative = if self.representatives.is_empty() { 0 } else { self.representatives[index as usize] };
                        if representative != 0 {
                            self.mentions.tmps[i] = representative;
                            needs_visit = true;
                        } else if index >= gp_indices_end {
                            self.mentions.tmps[i] = Tmp::tmp_for_absolute_index(FP, index - gp_indices_end).internal_value();
                        }
                    }
                    if !needs_visit {
                        continue;
                    }
                    let was_decoded_slowly = self.mentions.inst_timings[head_ordinal + inst_index] as u32 & Mentions::WAS_DECODED_SLOWLY != 0;
                    let maybe_coalescable = self.may_be_coalescable(self.code.block(block).at(inst_index));
                    {
                        let representatives = &self.representatives;
                        let tmps = &self.mentions.tmps;
                        let inst = self.code.block_mut(block).at_mut(inst_index);
                        if was_decoded_slowly {
                            inst.for_each_tmp_fast(|tmp| {
                                let li = if tmp.is_gp() { tmp.absolute_index() } else { gp_indices_end + tmp.absolute_index() };
                                let representative = if representatives.is_empty() { 0 } else { representatives[li as usize] };
                                if representative != 0 {
                                    *tmp = Tmp::tmp_for_internal_value(representative);
                                }
                            });
                        } else {
                            let mut next = begin;
                            inst.for_each_tmp_fast(|tmp| {
                                *tmp = Tmp::tmp_for_internal_value(tmps[next]);
                                next += 1;
                            });
                            debug_assert_eq!(next, end);
                        }
                    }
                    let inst = self.code.block(block).at(inst_index);
                    if maybe_coalescable && inst.args[0].tmp() == inst.args[1].tmp() {
                        let tmp = inst.args[0].tmp();
                        if tmp.is_reg() {
                            continue;
                        }
                        *self.code.block_mut(block).at_mut(inst_index) = Inst::default();
                        for i in begin..end {
                            self.mentions.tmps[i] = 0;
                        }
                        self.stats[tmp.bank() as usize].counters.num_group_moves_coalesced += 1;
                        let freq = self.adjusted_block_frequency(block);
                        let tmp_data = &mut self.map[tmp];
                        tmp_data.use_def_cost.subtract_saturating(UseDefCost::new(freq));
                        tmp_data.use_def_cost.subtract_saturating(UseDefCost::new(freq));
                    }
                }
            }
            self.representatives.clear();
        }

        fn for_each_tmp_of_bank(&self, bank: Bank) -> Vec<Tmp> {
            (0..self.code.num_tmps(bank)).map(|i| Tmp::tmp_for_index(bank, i)).collect()
        }

        fn init_spill_costs(&mut self, bank: Bank) {
            for &reg in &self.allowed_registers_in_priority_order[bank as usize] {
                self.map[Tmp::from_reg(reg)].spillability = Spillability::Unspillable;
            }
            for tmp in self.for_each_tmp_of_bank(bank) {
                let index = tmp.absolute_index();
                let mut use_def_cost = UseDefCost::new(self.use_counts.num_warm_uses_and_defs(bank, index));
                if self.is_const_def(tmp) {
                    use_def_cost *= 0.1;
                }
                self.map[tmp].use_def_cost = use_def_cost;
                let unspillable = {
                    let data = &self.map[tmp];
                    data.live_range.intervals().len() == 1
                        && data.live_range.size() <= POINTS_PER_INST as usize
                        && self.cannot_spill_in_place(tmp, data.live_range.intervals()[0])
                };
                if unspillable {
                    self.map[tmp].spillability = Spillability::Unspillable;
                    self.stats[bank as usize].counters.num_unspillable_tmps += 1;
                }
                self.map[tmp].validate();
            }
            let mut fast = Vec::new();
            self.code.for_each_fast_tmp(|tmp| fast.push(tmp));
            for tmp in fast {
                if tmp.bank() != bank {
                    continue;
                }
                self.map[tmp].spillability = Spillability::FastTmp;
                self.stats[bank as usize].counters.num_fast_tmps += 1;
            }
        }

        fn add_tmp_impl(&mut self, from: Tmp, use_def_cost: UseDefCost, interval: Interval) -> Tmp {
            let tmp = self.code.new_tmp(from.bank());
            self.tmp_width.set_widths(tmp, self.tmp_width.use_width(from), self.tmp_width.def_width(from));
            self.map.append(tmp, TmpData::default());
            let tmp_data = &mut self.map[tmp];
            if interval.is_set() {
                tmp_data.live_range.append(interval);
            }
            tmp_data.use_def_cost = use_def_cost;
            tmp_data.validate();
            tmp
        }

        fn add_spill_tmp_with_interval(&mut self, spilled_tmp: Tmp, interval: Interval) -> Tmp {
            let tmp = self.add_tmp_impl(spilled_tmp, UseDefCost::new(0.0), interval);
            self.map[tmp].spillability = Spillability::Unspillable;
            self.set_stage_and_enqueue(tmp, Stage::Unspillable);
            self.stats[tmp.bank() as usize].counters.num_spill_tmps += 1;
            tmp
        }

        fn add_split_tmp(&mut self, original_tmp: Tmp, use_def_cost: UseDefCost, interval: Interval) -> Tmp {
            let split_tmp = self.add_tmp_impl(original_tmp, use_def_cost, interval);
            self.ensure_spill_slot_table_entry(original_tmp);
            let original = &self.map[original_tmp];
            let (index, split_from) = (original.spill_slot_table_index, if original.split_from.is_set() { original.split_from } else { original_tmp });
            self.map[split_tmp].spill_slot_table_index = index;
            self.map[split_tmp].split_from = split_from;
            split_tmp
        }

        fn set_stage_and_enqueue(&mut self, tmp: Tmp, stage: Stage) {
            debug_assert!(!tmp.is_reg());
            debug_assert!(self.map[tmp].live_range.size() != 0);
            self.map[tmp].validate();
            self.map[tmp].stage = stage;
            let mut is_local = false;
            let mut range_size_or_start = self.map[tmp].live_range.size();
            if self.map[tmp].live_range.intervals().len() == 1 {
                let interval = self.map[tmp].live_range.intervals()[0];
                let block = self.find_block_containing_point(interval.begin());
                let block_tail = self.position_of_tail(block);
                if interval.end() - 1 <= block_tail {
                    is_local = true;
                    range_size_or_start = interval.begin() as usize;
                }
            }
            let data = &self.map[tmp];
            let entry = TmpPriority::new(tmp, stage, range_size_or_start, data.preferred_reg.is_set() || !data.coalescables.is_empty(), !is_local);
            if self.is_filling_queue_at_start {
                self.queue_at_start.push(entry);
            } else {
                self.queue.push(entry);
            }
        }

        fn is_queue_empty(&self) -> bool {
            self.queue.is_empty() && self.next_in_queue_at_start == self.queue_at_start.len()
        }

        fn dequeue(&mut self) -> TmpPriority {
            if self.next_in_queue_at_start < self.queue_at_start.len()
                && (self.queue.is_empty() || *self.queue.peek().unwrap() < self.queue_at_start[self.next_in_queue_at_start])
            {
                self.next_in_queue_at_start += 1;
                return self.queue_at_start[self.next_in_queue_at_start - 1];
            }
            self.queue.pop().unwrap()
        }

        fn allocate_registers(&mut self, bank: Bank) {
            let root = self.code.at(0).unwrap();
            self.callee_save_cost = UseDefCost::new(2.0 * self.adjusted_block_frequency(root));
            for reg in self.allowed_registers_in_priority_order[bank as usize].clone() {
                self.assign(Tmp::from_reg(reg), reg);
            }
            debug_assert!(self.is_queue_empty());
            self.queue_at_start.clear();
            self.next_in_queue_at_start = 0;
            self.is_filling_queue_at_start = true;
            for tmp in self.for_each_tmp_of_bank(bank) {
                let data = &self.map[tmp];
                if data.stage == Stage::Coalesced || data.live_range.intervals().is_empty() {
                    continue;
                }
                if data.stage != Stage::New {
                    continue;
                }
                let b = bank as usize;
                self.stats[b].counters.max_live_range_size = self.stats[b].counters.max_live_range_size.max(data.live_range.size() as u64);
                self.stats[b].counters.max_live_range_intervals = self.stats[b].counters.max_live_range_intervals.max(data.live_range.intervals().len() as u64);
                let initial_stage = if self.should_spill_everything() { Stage::Spill } else { Stage::TryAllocate };
                self.set_stage_and_enqueue(tmp, initial_stage);
            }
            self.is_filling_queue_at_start = false;
            self.queue_at_start.sort_by(|left, right| right.cmp(left));

            loop {
                while !self.is_queue_empty() {
                    let entry = self.dequeue();
                    let tmp = entry.tmp();
                    debug_assert!(tmp.is_set() && tmp.bank() == bank);
                    match self.map[tmp].stage {
                        Stage::Unspillable | Stage::TryAllocate => self.do_stage_try_allocate(tmp),
                        Stage::TrySplit => self.do_stage_try_split(tmp),
                        Stage::Spill => self.do_stage_spill(tmp),
                        Stage::Replaced => continue,
                        stage => panic!("unexpected stage {:?} for {:?} in the greedy allocation queue", stage, tmp),
                    }
                }
                if self.needs_emit_spill_code {
                    self.emit_spill_code_and_enqueue_new_tmps(bank);
                    self.needs_emit_spill_code = false;
                    self.did_spill[bank as usize] = true;
                }
                if self.is_queue_empty() {
                    break;
                }
            }
        }

        fn do_stage_try_allocate(&mut self, tmp: Tmp) {
            if self.map[tmp].spillability != Spillability::Spillable && !self.map[tmp].pays_for_callee_save {
                self.map[tmp].set_pays_for_callee_save();
            }
            if self.try_allocate(tmp) {
                return;
            }
            if self.try_evict(tmp) {
                return;
            }
            assert!(self.map[tmp].stage == Stage::TryAllocate);
            if self.split_policy.splits_around_clobbers_early {
                if self.next_callee_save_is_free(tmp.bank()) && self.try_allocate_fresh_callee_save(tmp) {
                    return;
                }
                if self.try_split_around_clobbers(tmp, true, ClobbersThatRead::StopSplit) {
                    return;
                }
                if self.try_allocate_fresh_callee_save(tmp) {
                    return;
                }
            }
            let mut next_stage = Stage::TrySplit;
            if self.map[tmp].live_range.size() < SPLIT_MIN_RANGE_SIZE {
                next_stage = Stage::Spill;
            }
            self.set_stage_and_enqueue(tmp, next_stage);
        }

        fn do_stage_try_split(&mut self, tmp: Tmp) {
            if self.try_allocate(tmp) {
                return;
            }
            if self.try_split(tmp) {
                return;
            }
            self.set_stage_and_enqueue(tmp, Stage::Spill);
        }

        fn do_stage_spill(&mut self, tmp: Tmp) {
            if self.try_allocate(tmp) {
                return;
            }
            if self.try_evict(tmp) {
                return;
            }
            if self.try_allocate_fresh_callee_save(tmp) {
                return;
            }
            if self.try_take_register_of_tmps_cheaper_on_stack(tmp) {
                return;
            }
            if self.try_take_register_of_unused_tmps(tmp) {
                return;
            }
            debug_assert!(self.queue_contains_only_spills());
            self.spill(tmp);
        }

        fn next_callee_save_is_free(&self, bank: Bank) -> bool {
            cfg!(target_arch = "aarch64") && bank == GP && ((self.occupancy.number_of_callee_saves(GP) - self.occupancy.number_of_fresh_callee_saves(GP)) & 1) != 0
        }

        fn try_allocate_fresh_callee_save(&mut self, tmp: Tmp) -> bool {
            let bank = tmp.bank();
            let data = &self.map[tmp];
            let mut worth = data.use_def_cost;
            worth.subtract_saturating(UseDefCost::new(data.spill_cost_discount));
            if self.occupancy.number_of_fresh_callee_saves(bank) == 0 || data.pays_for_callee_save || (worth <= self.callee_save_cost && !self.next_callee_save_is_free(bank)) {
                return false;
            }
            self.map[tmp].set_pays_for_callee_save();
            self.try_allocate(tmp)
        }

        fn prefer_data(&self, tmp_data: &mut TmpData, reg: Reg, weight: f32) {
            tmp_data.prefer(reg, weight);
            if self.discounts_preferred_register_moves {
                tmp_data.spill_cost_discount = tmp_data.preferred_weight + tmp_data.second_preferred_weight;
            }
        }

        fn prefer(&mut self, tmp: Tmp, reg: Reg, weight: f32) {
            let discounts = self.discounts_preferred_register_moves;
            let tmp_data = &mut self.map[tmp];
            tmp_data.prefer(reg, weight);
            if discounts {
                tmp_data.spill_cost_discount = tmp_data.preferred_weight + tmp_data.second_preferred_weight;
            }
        }

        fn is_saved_by_frame(&self, reg: Reg) -> bool {
            (RegisterSet::callee_save_registers().contains(reg, IGNORE_VECTORS) && !self.code.unsaved_callee_saves().contains(reg, IGNORE_VECTORS))
                || self.register_policy.saved_by_callee.contains(reg, IGNORE_VECTORS)
        }

        fn record_neighbors(&mut self) {
            for i in 0..self.insts_that_name_neighbors.len() {
                let ordinal = self.insts_that_name_neighbors[i];
                let (block, index) = self.inst_at_ordinal(ordinal);
                let inst = self.code.block(block).at(index).clone();
                if inst.kind.opcode == Opcode::Shuffle {
                    let mut i = 0;
                    while i + 2 < inst.args.len() {
                        let source = &inst.args[i];
                        let destination = &inst.args[i + 1];
                        i += 3;
                        if !source.is_tmp() || source.is_reg() || !destination.is_tmp() || destination.is_reg() || source.tmp() == destination.tmp() || source.tmp().bank() != destination.tmp().bank() {
                            continue;
                        }
                        let (s, d) = (source.tmp(), destination.tmp());
                        self.map[s].add_neighbor(d);
                        self.map[d].add_neighbor(s);
                        let frequency = self.adjusted_block_frequency(self.code.at(self.inst_block_index[ordinal as usize] as usize).unwrap());
                        self.map[s].frequency_of_cuts += frequency;
                        self.map[d].frequency_of_cuts += frequency;
                        let sp = self.map[s].preferred_reg;
                        self.prefer(d, sp, 0.0);
                        let dp = self.map[d].preferred_reg;
                        self.prefer(s, dp, 0.0);
                    }
                    continue;
                }
                let yielded = &inst.args[5];
                if !yielded.is_tmp() || yielded.is_reg() || yielded.tmp().bank() != GP {
                    continue;
                }
                for i in 3..5 {
                    let taken = &inst.args[i];
                    if !taken.is_tmp() || taken.is_reg() || taken.tmp().bank() != GP || taken.tmp() == yielded.tmp() {
                        continue;
                    }
                    self.map[yielded.tmp()].add_neighbor(taken.tmp());
                    self.map[taken.tmp()].add_neighbor(yielded.tmp());
                }
            }
        }

        fn notify_neighbors(&mut self, tmp: Tmp, reg: Reg) {
            let data = &self.map[tmp];
            let needs_frame = data.frequency_of_cuts != 0.0 && self.is_saved_by_frame(reg);
            for neighbour in data.neighbours {
                if !neighbour.is_set() {
                    continue;
                }
                let neighbour_data = &self.map[neighbour];
                if needs_frame && neighbour_data.use_def_cost.value() > 2.0 * neighbour_data.frequency_of_cuts {
                    continue;
                }
                self.prefer(neighbour, reg, 0.0);
            }
        }

        fn take_back_from_neighbors(&mut self, tmp: Tmp, reg: Reg) {
            for neighbour in self.map[tmp].neighbours {
                if !neighbour.is_set() {
                    continue;
                }
                let mut is_named_by_another = false;
                for other in self.map[neighbour].neighbours {
                    is_named_by_another |= other.is_set() && other != tmp && self.map[other].assigned == reg;
                }
                if !is_named_by_another {
                    self.map[neighbour].forget_weightless_wish_for(reg);
                }
            }
        }

        fn wish_for(&self, tmp: Tmp, reg: Reg) -> f32 {
            let data = &self.map[tmp];
            let wish = data.wish_for(reg);
            if data.frequency_of_cuts == 0.0 {
                return wish;
            }
            for neighbour in data.neighbours {
                if neighbour.is_set() && self.map[neighbour].assigned == reg {
                    return wish + data.frequency_of_cuts;
                }
            }
            wish
        }

        fn tmp_conflicts(&mut self, reg: Reg, tmp: Tmp, width: Width) -> Vec<AllocatedInterval> {
            let mut result = Vec::new();
            let range = &self.map[tmp].live_range;
            self.occupancy.for_each_tmp_conflict(reg, range, width, &mut |_, conflict| {
                result.push(*conflict);
                IterationStatus::Continue
            });
            result
        }

        fn try_allocate(&mut self, tmp: Tmp) -> bool {
            debug_assert!(!self.assigned_reg(tmp).is_set());
            let bank = tmp.bank();
            let width = self.width_for_conflicts(tmp);
            let candidates = self.occupancy.candidates_for(&mut self.map[tmp], FailureMemo::Allocation, Clobbers::Exclude);

            let try_allocate_to_reg = |this: &mut Self, r: Reg| -> bool {
                if !candidates.contains(&this.occupancy, r) {
                    return false;
                }
                if !this.occupancy.has_conflict(r, &this.map[tmp], width) {
                    this.assign(tmp, r);
                    return true;
                }
                false
            };

            let preferred_reg = self.map[tmp].preferred_reg;
            if preferred_reg.is_set() && try_allocate_to_reg(self, preferred_reg) {
                return true;
            }
            let second_preferred_reg = if self.register_policy.uses_second_preferred_register { self.map[tmp].second_preferred_reg } else { Reg::default() };
            if second_preferred_reg.is_set() && try_allocate_to_reg(self, second_preferred_reg) {
                return true;
            }
            if self.register_policy.evicts_holder_of_preferred_register && !self.is_evicting_holder && self.map[tmp].spillability != Spillability::Unspillable {
                let holder_candidates = self.occupancy.candidates_for(&mut self.map[tmp], FailureMemo::None, Clobbers::Exclude);
                let try_evict_holder = |this: &mut Self, r: Reg| -> bool {
                    let wish = if r.is_set() { this.wish_for(tmp, r) } else { 0.0 };
                    if !r.is_set() || !(wish > 0.0) || !holder_candidates.contains(&this.occupancy, r) {
                        return false;
                    }
                    let mut holder = Tmp::none();
                    let mut is_possible = true;
                    for conflict in this.tmp_conflicts(r, tmp, width) {
                        if conflict.tmp.is_reg() || (holder.is_set() && holder != conflict.tmp) {
                            is_possible = false;
                            break;
                        }
                        holder = conflict.tmp;
                    }
                    if !is_possible || !holder.is_set() {
                        return false;
                    }
                    let holder_data = &this.map[holder];
                    if holder_data.spillability == Spillability::Unspillable || holder_data.stage != Stage::Assigned || this.wish_for(holder, r) >= wish {
                        return false;
                    }
                    if !(this.map[tmp].wish_for(r) > 0.0) && this.wish_for(holder, r) > 0.0 {
                        return false;
                    }
                    let stage = this.map[tmp].stage;
                    let holder_failed_at_epoch = this.map[holder].allocation_failed_at_epoch;
                    this.evict(holder, r);
                    this.take_back_from_neighbors(holder, r);
                    this.assign(tmp, r);
                    this.is_evicting_holder = true;
                    let is_moved = this.try_allocate(holder);
                    this.is_evicting_holder = false;
                    if is_moved {
                        return true;
                    }
                    this.evict(tmp, r);
                    this.map[tmp].stage = stage;
                    this.map[holder].allocation_failed_at_epoch = holder_failed_at_epoch;
                    this.assign(holder, r);
                    false
                };
                if try_evict_holder(self, preferred_reg) || try_evict_holder(self, second_preferred_reg) {
                    return true;
                }
            }
            for r in self.allowed_registers_in_priority_order[bank as usize].clone() {
                if r == preferred_reg || r == second_preferred_reg {
                    continue;
                }
                if try_allocate_to_reg(self, r) {
                    return true;
                }
            }
            self.occupancy.remember_failure(&mut self.map[tmp], FailureMemo::Allocation);
            false
        }

        fn fail_out_of_registers(&mut self, tmp: Tmp) -> ! {
            let bank = tmp.bank();
            let mut message = format!("FATAL: no register for {:?}\n", tmp);
            let clobbered = self.occupancy.clobbered_regs(&mut self.map[tmp]);
            for r in self.allowed_registers_in_priority_order[bank as usize].clone() {
                message += &format!("  {:?}:", r);
                if (clobbered >> r.index()) & 1 != 0 {
                    message += " clobbered";
                }
                let width = self.width_for_conflicts(tmp);
                for conflict in self.tmp_conflicts(r, tmp, width) {
                    if !conflict.tmp.is_reg() && self.map[conflict.tmp].spill_cost() == UNSPILLABLE_COST {
                        message += &format!(" {:?}(unspillable)", conflict.tmp);
                    }
                }
                message += "\n";
            }
            panic!("{}", message);
        }

        fn try_evict(&mut self, tmp: Tmp) -> bool {
            let bank = tmp.bank();
            let mut best_evict_reg = Reg::default();
            let mut min_spill_cost = self.map[tmp].spill_cost();
            self.visited.resize(self.code.num_tmps(bank));
            let width = self.width_for_conflicts(tmp);
            let candidates = self.occupancy.candidates_for(&mut self.map[tmp], FailureMemo::Eviction, Clobbers::Exclude);
            for r in self.allowed_registers_in_priority_order[bank as usize].clone() {
                if !candidates.contains(&self.occupancy, r) {
                    continue;
                }
                let mut conflicts_spill_cost = SpillCost::new(0.0);
                self.visited.clear();
                let map = &self.map;
                let visited = &mut self.visited;
                let range = &map[tmp].live_range;
                self.occupancy.for_each_tmp_conflict(r, range, width, &mut |_, conflict| {
                    if conflict.tmp.is_reg() {
                        conflicts_spill_cost = UNSPILLABLE_COST;
                        return IterationStatus::Done;
                    }
                    let conflict_tmp_index = conflict.tmp.tmp_index_for_bank(bank);
                    if visited.contains(conflict_tmp_index) {
                        return IterationStatus::Continue;
                    }
                    visited.add(conflict_tmp_index);
                    let cost = map[conflict.tmp].spill_cost();
                    if cost == UNSPILLABLE_COST {
                        conflicts_spill_cost = UNSPILLABLE_COST;
                        return IterationStatus::Done;
                    }
                    if cost == MAX_SPILLABLE_SPILL_COST || conflicts_spill_cost == MAX_SPILLABLE_SPILL_COST {
                        conflicts_spill_cost = MAX_SPILLABLE_SPILL_COST;
                    } else {
                        conflicts_spill_cost += cost;
                    }
                    if conflicts_spill_cost >= min_spill_cost {
                        IterationStatus::Done
                    } else {
                        IterationStatus::Continue
                    }
                });
                if conflicts_spill_cost < min_spill_cost {
                    min_spill_cost = conflicts_spill_cost;
                    best_evict_reg = r;
                }
            }
            if min_spill_cost >= self.map[tmp].spill_cost() {
                if self.map[tmp].spill_cost() == UNSPILLABLE_COST {
                    self.fail_out_of_registers(tmp);
                }
                self.occupancy.remember_failure(&mut self.map[tmp], FailureMemo::Eviction);
                return false;
            }
            let mut seen: Vec<Tmp> = Vec::new();
            for conflict in self.tmp_conflicts(best_evict_reg, tmp, width) {
                if seen.contains(&conflict.tmp) {
                    continue;
                }
                seen.push(conflict.tmp);
                self.evict(conflict.tmp, best_evict_reg);
                self.set_stage_and_enqueue(conflict.tmp, Stage::TryAllocate);
            }
            self.assign(tmp, best_evict_reg);
            true
        }

        fn assign_impl(&mut self, tmp: Tmp, reg: Reg) {
            let data = &mut self.map[tmp];
            debug_assert!(data.stage != Stage::Assigned && data.stage != Stage::Spilled);
            data.stage = Stage::Assigned;
            data.assigned = reg;
            data.validate();
        }

        fn coalesce_with_pinned(&mut self, tmp: Tmp, reg: Reg) {
            debug_assert!(self.code.is_pinned(reg));
            self.assign_impl(tmp, reg);
        }

        fn assign(&mut self, tmp: Tmp, reg: Reg) {
            debug_assert!(self.all_allowed_registers.contains(reg, IGNORE_VECTORS));
            self.occupancy.add(tmp, &self.map[tmp], reg);
            self.assign_impl(tmp, reg);
            if self.map[tmp].neighbours[0].is_set() {
                self.notify_neighbors(tmp, reg);
            }
        }

        fn evict(&mut self, tmp: Tmp, reg: Reg) {
            debug_assert!(self.map[tmp].stage == Stage::Assigned);
            debug_assert!(self.map[tmp].assigned == reg);
            self.occupancy.remove(&self.map[tmp], reg);
            let data = &mut self.map[tmp];
            data.stage = Stage::New;
            data.assigned = Reg::default();
            data.validate();
        }

        fn is_live_range_block_local(&self, live_range: &LiveRange) -> bool {
            let start_block = self.find_block_containing_point(live_range.intervals()[0].begin());
            let last = live_range.intervals().last().unwrap().end() - 1;
            last <= self.position_of_tail(start_block)
        }

        fn try_split(&mut self, tmp: Tmp) -> bool {
            debug_assert!(self.map[tmp].spill_cost() != UNSPILLABLE_COST);
            if !self.split_policy.splits_around_clobbers_early {
                if self.try_split_around_clobbers(tmp, false, ClobbersThatRead::StopSplit) {
                    return true;
                }
                if self.try_allocate_fresh_callee_save(tmp) {
                    return true;
                }
            }
            if self.map[tmp].is_only_read_at_some_clobber && self.try_split_around_clobbers(tmp, true, ClobbersThatRead::AreSplitAround) {
                return true;
            }
            let rest_goes_to_stack = !self.is_const_def(tmp) && self.try_keep_register_in_loops_that_write(tmp);
            if !rest_goes_to_stack {
                if self.try_split_around_loop(tmp) {
                    return true;
                }
                if self.try_take_register_of_tmps_cheaper_on_stack(tmp) {
                    return true;
                }
                if self.try_take_register_of_unused_tmps(tmp) {
                    return true;
                }
            }
            if self.try_split_intra_block(tmp) {
                return true;
            }
            if rest_goes_to_stack {
                self.spill(tmp);
            }
            rest_goes_to_stack
        }

        fn sort_by_begin(intervals: &mut [Interval]) {
            intervals.sort_by_key(|interval| interval.begin());
        }

        fn analyze_loop(&mut self, loop_index: usize) {
            let loops = self.natural_loops.as_ref().unwrap();
            let natural_loop = loops.loop_at(loop_index);
            let mut boundary_points: Vec<Point> = Vec::new();
            let header = natural_loop.header();
            for &pred in &self.code.block(header).predecessors {
                if loops.belongs_to(pred, natural_loop) {
                    continue;
                }
                boundary_points.push(self.position_of_tail(pred));
            }
            let mut has_exit_with_entry_clobbers = false;
            for i in 0..natural_loop.size() {
                let loop_block = natural_loop.at(i);
                for succ in self.code.block(loop_block).successor_blocks() {
                    if loops.belongs_to(succ, natural_loop) {
                        continue;
                    }
                    boundary_points.push(self.position_of_head(succ));
                    has_exit_with_entry_clobbers |= self.code.block(succ).at(0).clobbers_at_block_entry();
                }
            }
            boundary_points.sort_unstable();
            boundary_points.dedup();
            let mut boundary = LiveRange::default();
            for point in boundary_points {
                boundary.append(Interval::point(point));
            }
            let mut loop_intervals: Vec<Interval> = Vec::new();
            for i in 0..natural_loop.size() {
                let block = natural_loop.at(i);
                loop_intervals.push(Interval::new(self.position_of_head(block), self.position_of_tail(block) + 1));
            }
            Self::sort_by_begin(&mut loop_intervals);
            let mut range = LiveRange::default();
            for interval in loop_intervals {
                range.append(interval);
            }
            let index = natural_loop.index() as usize;
            let loop_data = &mut self.loop_data[index];
            debug_assert!(loop_data.range.size() == 0 && loop_data.boundary.size() == 0);
            loop_data.has_exit_with_entry_clobbers = has_exit_with_entry_clobbers;
            loop_data.boundary = boundary;
            loop_data.range = range;
        }

        fn ensure_loop_analysis(&mut self) {
            if self.natural_loops.is_some() {
                return;
            }
            let dominators = Dominators::new(self.code);
            let natural_loops = NaturalLoops::new(self.code, &dominators);
            self.dominators = Some(dominators);
            let num_loops = natural_loops.num_loops();
            self.natural_loops = Some(natural_loops);
            self.loop_data = (0..num_loops).map(|_| LoopData::default()).collect();
            for i in 0..num_loops {
                self.analyze_loop(i);
            }
        }

        fn choose_loop_for_split(&self, live_range: &LiveRange) -> (Option<usize>, LiveRange) {
            let loops = self.natural_loops.as_ref().unwrap();
            let mut result_loop = None;
            let mut result_non_loop_range = LiveRange::default();
            let mut visited_loops = BitVector::new(loops.num_loops());
            let mut nested_loops: Vec<usize> = Vec::new();
            self.for_each_block_in_live_range(live_range, |block| {
                nested_loops.clear();
                let mut current = loops.inner_most_loop_of(block);
                while let Some(l) = current {
                    if visited_loops.get(l.index() as usize) {
                        break;
                    }
                    nested_loops.push(l.index() as usize);
                    current = loops.inner_most_outer_loop(l);
                }
                for &loop_index in nested_loops.iter().rev() {
                    visited_loops.set(loop_index);
                    let loop_data = &self.loop_data[loop_index];
                    if live_range.overlaps(&loop_data.boundary) {
                        if loop_data.has_exit_with_entry_clobbers {
                            continue;
                        }
                        if loop_data.range.size() as f64 > live_range.size() as f64 * self.split_policy.max_loop_fraction_of_live_range {
                            continue;
                        }
                        result_loop = Some(loop_index);
                        result_non_loop_range = LiveRange::subtract(live_range, &loop_data.range);
                        return IterationStatus::Done;
                    }
                }
                IterationStatus::Continue
            });
            (result_loop, result_non_loop_range)
        }

        fn rename_mentions_in_live_range_of(&mut self, loop_tmp: Tmp, tmp: Tmp) -> bool {
            let mut loop_use_defs = self.new_tmp_use_def_lists.remove(&loop_tmp).unwrap_or_default();
            let mut loop_has_def = false;
            let intervals: Vec<Interval> = self.map[loop_tmp].live_range.intervals().to_vec();
            for mut interval in intervals {
                let begin_point = Self::point_at_offset(interval.begin(), PRE);
                let mut cursor = self.use_defs_of(tmp).partition_point(|&p| p < begin_point);
                loop {
                    let mut visits: Vec<(Point, BlockId, usize)> = Vec::new();
                    interval = self.for_each_use_def_within(tmp, interval, &mut cursor, |point, block, inst_index| visits.push((point, block, inst_index)));
                    for (point, block, inst_index) in visits {
                        let frequency = self.code.block(block).frequency();
                        let mut roles = Vec::new();
                        self.for_each_mention(tmp, point, block, inst_index, |t, role| {
                            *t = loop_tmp;
                            roles.push(role);
                        });
                        for role in roles {
                            if is_any_def(role) {
                                loop_has_def = true;
                            }
                            if is_cold_use(role) {
                                self.map[loop_tmp].has_cold_use = true;
                            } else {
                                self.map[loop_tmp].use_def_cost += UseDefCost::new(frequency as f32);
                            }
                            loop_use_defs.add(point);
                        }
                    }
                    if !interval.is_set() {
                        break;
                    }
                }
            }
            self.new_tmp_use_def_lists.insert(loop_tmp, loop_use_defs);
            loop_has_def
        }

        fn try_split_around_loop(&mut self, tmp: Tmp) -> bool {
            if !self.split_policy.splits_around_loops {
                return false;
            }
            let bank = tmp.bank();
            if self.map[tmp].split_around_clobbers_metadata_index != 0 {
                return false;
            }
            if self.map[tmp].live_range.size() < SPLIT_MIN_RANGE_SIZE {
                return false;
            }
            if self.is_const_def(tmp) {
                return false;
            }
            if self.is_live_range_block_local(&self.map[tmp].live_range) {
                return false;
            }
            self.ensure_loop_analysis();
            if self.natural_loops.as_ref().unwrap().num_loops() == 0 {
                return false;
            }
            let (loop_index, non_loop_range) = self.choose_loop_for_split(&self.map[tmp].live_range);
            let Some(loop_index) = loop_index else {
                return false;
            };
            let loops = self.natural_loops.as_ref().unwrap();
            let natural_loop = loops.loop_at(loop_index);
            if loops.loop_depth(natural_loop.header()) > MAX_LOOP_SPLIT_DEPTH {
                return false;
            }
            let header = natural_loop.header();
            let entry_block = *self.code.block(header).predecessors.iter().find(|&&pred| !loops.belongs_to(pred, natural_loop)).unwrap();
            let fixup_cost = UseDefCost::new(2.0 * self.adjusted_block_frequency(entry_block));
            let mut total_fixup_cost = self.map[tmp].cumulative_fixup_cost;
            total_fixup_cost += fixup_cost;
            if total_fixup_cost > self.map[tmp].use_def_cost {
                return false;
            }
            self.map[tmp].cumulative_fixup_cost += fixup_cost;
            self.ensure_use_def_lists();

            let loop_tmp = self.add_split_tmp(tmp, UseDefCost::new(0.0), Interval::default());
            let loop_range = LiveRange::subtract(&self.map[tmp].live_range, &non_loop_range);
            self.map[loop_tmp].set_live_range(loop_range);
            debug_assert!(self.map[loop_tmp].live_range.size() != 0);
            let loop_has_def = self.rename_mentions_in_live_range_of(loop_tmp, tmp);
            self.map[tmp].set_live_range(non_loop_range);
            let loop_cost = self.map[loop_tmp].use_def_cost;
            self.map[tmp].use_def_cost.subtract_saturating(loop_cost);
            self.around_loop_metadata.push(AroundLoopSplitMetadata { original_tmp: tmp, loop_tmp, loop_has_def, loop_index });

            for t in [loop_tmp, tmp] {
                if self.map[t].use_def_cost < ZERO_COST_EPSILON {
                    self.spill(t);
                    self.stats[bank as usize].counters.num_split_around_loop_zero_cost_spilled += 1;
                } else {
                    self.set_stage_and_enqueue(t, Stage::TryAllocate);
                }
            }
            self.stats[bank as usize].counters.num_split_around_loop += 1;
            true
        }

        fn can_place_moves_between(&self, from: BlockId, to: BlockId) -> bool {
            self.code.block(from).last().kind.opcode != Opcode::Patch && !self.code.block(to).at(0).clobbers_at_block_entry()
        }

        fn ends_in_lone_jump(&self, block: BlockId) -> bool {
            let b = self.code.block(block);
            b.num_successors() == 1 && b.last().kind.opcode == Opcode::Jump
        }

        fn share_of_frequency(&self, from: BlockId, to: BlockId) -> f64 {
            let mut all = 0.0;
            let mut taken = 0.0;
            for edge in &self.code.block(from).successors {
                let share = if edge.is_rare() { RARE_EDGE_SHARE } else { 1.0 };
                all += share;
                if edge.block() == to {
                    taken += share;
                }
            }
            taken / all
        }

        fn cost_of_move_between(&self, from: BlockId, to: BlockId) -> f32 {
            if !self.can_place_moves_between(from, to) {
                return f32::INFINITY;
            }
            let frequency = ((self.adjusted_block_frequency(from) as f64 * self.share_of_frequency(from, to)) as f32).min(self.adjusted_block_frequency(to));
            if self.ends_in_lone_jump(from) || self.code.block(to).num_predecessors() == 1 {
                frequency
            } else {
                2.0 * frequency
            }
        }

        fn blocks_contain(&self, blocks: &BlocksOfCycleAndLiveRange, block_index: u32) -> bool {
            if blocks.is_in_cycle.quick_get(block_index as usize) {
                return true;
            }
            let Some(live_range) = &blocks.live_range else {
                return false;
            };
            let intervals = live_range.intervals();
            let head = self.position_of_head(self.code.at(block_index as usize).unwrap());
            let first = intervals.partition_point(|interval| interval.end() <= head);
            first != intervals.len() && intervals[first].begin() <= self.tail_points[block_index as usize]
        }

        fn for_each_block_in_code_order(&self, blocks: &BlocksOfCycleAndLiveRange, mut func: impl FnMut(&Self, u32) -> IterationStatus) {
            let mut next_in_cycle = 0usize;
            let mut visit_blocks_of_cycle_below = |this: &Self, end: u64, func: &mut dyn FnMut(&Self, u32) -> IterationStatus| {
                while next_in_cycle < blocks.blocks_of_cycle.len() && (blocks.blocks_of_cycle[next_in_cycle] as u64) < end {
                    next_in_cycle += 1;
                    if func(this, blocks.blocks_of_cycle[next_in_cycle - 1]) == IterationStatus::Done {
                        return IterationStatus::Done;
                    }
                }
                IterationStatus::Continue
            };
            if let Some(live_range) = &blocks.live_range {
                let mut is_done = false;
                let mut last_outside_cycle = u32::MAX;
                self.for_each_block_in_live_range(live_range, |block| {
                    let block_index = self.code.block(block).index();
                    let is_in_cycle = blocks.is_in_cycle.quick_get(block_index as usize);
                    is_done = visit_blocks_of_cycle_below(self, block_index as u64 + is_in_cycle as u64, &mut func) == IterationStatus::Done;
                    if !is_done && !is_in_cycle && std::mem::replace(&mut last_outside_cycle, block_index) != block_index {
                        is_done = func(self, block_index) == IterationStatus::Done;
                    }
                    if is_done {
                        IterationStatus::Done
                    } else {
                        IterationStatus::Continue
                    }
                });
                if is_done {
                    return;
                }
            }
            visit_blocks_of_cycle_below(self, u64::MAX, &mut func);
        }

        fn find_blocks_to_pass_on_stack(&mut self, other: Tmp, blocks: &BlocksOfCycleAndLiveRange, limit: f32, cost: &mut f32) -> Option<Vec<u32>> {
            let use_defs: Vec<Point> = self.use_defs_of(other).to_vec();
            let mut visited_count = 0u64;
            let mut interval_index = 0usize;
            let mut use_def_index = 0usize;
            let mut result: Vec<u32> = Vec::new();
            let mut is_possible = true;
            let this = &*self;
            let other_range = &this.map[other].live_range;
            let intervals = other_range.intervals();
            this.for_each_block_in_code_order(blocks, |this, block_index| {
                visited_count += 1;
                let block = this.code.at(block_index as usize).unwrap();
                let head = this.position_of_head(block);
                let tail = this.position_of_tail(block);
                while interval_index < intervals.len() && intervals[interval_index].end() <= head {
                    interval_index += 1;
                }
                if interval_index == intervals.len() {
                    return IterationStatus::Done;
                }
                if intervals[interval_index].begin() > tail {
                    return IterationStatus::Continue;
                }
                if intervals[interval_index].begin() > head || intervals[interval_index].end() <= tail {
                    is_possible = false;
                    return IterationStatus::Done;
                }
                while use_def_index < use_defs.len() && use_defs[use_def_index] < head {
                    use_def_index += 1;
                }
                if use_def_index < use_defs.len() && use_defs[use_def_index] <= tail {
                    is_possible = false;
                    return IterationStatus::Done;
                }
                result.push(block_index);
                for &predecessor in &this.code.block(block).predecessors {
                    if !this.blocks_contain(blocks, this.code.block(predecessor).index()) {
                        *cost += this.cost_of_move_between(predecessor, block);
                    }
                }
                let mut previous: Option<BlockId> = None;
                for successor in this.code.block(block).successor_blocks() {
                    if Some(successor) != std::mem::replace(&mut previous, Some(successor))
                        && !this.blocks_contain(blocks, this.code.block(successor).index())
                        && contains_point(other_range, this.position_of_head(successor))
                    {
                        *cost += this.cost_of_move_between(block, successor);
                    }
                }
                if *cost >= limit {
                    is_possible = false;
                    return IterationStatus::Done;
                }
                IterationStatus::Continue
            });
            self.blocks_visited_to_pass_tmps_on_stack += visited_count;
            if !is_possible {
                return None;
            }
            Some(result)
        }

        fn ensure_cycles(&mut self) {
            if self.cycles.is_none() {
                self.cycles = Some(Cycles::new(self.code));
            }
        }

        fn try_take_register_of_unused_tmps(&mut self, tmp: Tmp) -> bool {
            if !self.split_policy.keeps_unused_tmps_on_stack_through_loops || self.is_const_def(tmp) {
                return false;
            }
            let bank = tmp.bank();
            let spill = self.cost_of_spill(tmp, None);
            let Some(most_frequent_block) = spill.most_frequent_block else {
                return false;
            };
            self.ensure_cycles();
            let cycle = self.cycles.as_ref().unwrap().forest.innermost(self.code, most_frequent_block);
            if cycle == NO_CYCLE {
                return false;
            }
            self.ensure_use_def_lists();

            let mut blocks: Option<BlocksOfCycleAndLiveRange> = None;
            let split_multiplier = self.split_policy.split_multiplier as f32;
            let mut least_cost = spill.frequency;
            if split_multiplier > 0.0 {
                least_cost /= split_multiplier;
            }
            let mut best_reg = Reg::default();
            let mut best: Vec<BlocksOnStack> = Vec::new();
            let width = self.width_for_conflicts(tmp);
            self.visited.resize(self.code.num_tmps(bank));
            let candidates = self.occupancy.candidates_for(&mut self.map[tmp], FailureMemo::None, Clobbers::Exclude);
            for reg in self.allowed_registers_in_priority_order[bank as usize].clone() {
                if !candidates.contains(&self.occupancy, reg) {
                    continue;
                }
                let mut cost = 0.0f32;
                let mut is_possible = true;
                let mut others: Vec<BlocksOnStack> = Vec::new();
                self.visited.clear();
                for conflict in self.tmp_conflicts(reg, tmp, width) {
                    let mut handled = false;
                    if !conflict.tmp.is_reg() && !self.cycles.as_mut().unwrap().names(self.code, cycle, conflict.tmp) {
                        let index = conflict.tmp.tmp_index_for_bank(bank);
                        if self.visited.contains(index) {
                            continue;
                        }
                        self.visited.add(index);
                        if self.passes_through_block_where_they_meet(tmp, conflict.tmp, conflict.interval) {
                            if blocks.is_none() {
                                let lives_only_in_cycle = self.map[tmp].live_range.intervals().iter().all(|interval| {
                                    self.cycles.as_ref().unwrap().holds_every_block_between(
                                        cycle,
                                        self.find_block_index_containing_point(interval.begin()) as u32,
                                        self.find_block_index_containing_point(interval.end() - 1) as u32,
                                    )
                                });
                                let cycles = self.cycles.as_mut().unwrap();
                                let is_in_cycle = cycles.bits_of(cycle).clone();
                                blocks = Some(BlocksOfCycleAndLiveRange {
                                    blocks_of_cycle: cycles.blocks[cycle as usize].clone(),
                                    is_in_cycle,
                                    live_range: if lives_only_in_cycle { None } else { Some(self.map[tmp].live_range.clone()) },
                                });
                            }
                            if let Some(blocks_on_stack) = self.find_blocks_to_pass_on_stack(conflict.tmp, blocks.as_ref().unwrap(), least_cost, &mut cost) {
                                others.push(BlocksOnStack { tmp: conflict.tmp, blocks: blocks_on_stack });
                                handled = true;
                            }
                        }
                    }
                    if !handled {
                        is_possible = false;
                        break;
                    }
                }
                if !is_possible || others.is_empty() || cost >= least_cost {
                    continue;
                }
                least_cost = cost;
                best_reg = reg;
                best = others;
            }
            if !best_reg.is_set() {
                return false;
            }
            for other in best {
                let mut range_on_stack = LiveRange::default();
                for &block_index in &other.blocks {
                    let block = self.code.at(block_index as usize).unwrap();
                    range_on_stack.append(Interval::new(self.position_of_head(block), self.position_of_tail(block) + 1));
                }
                self.evict(other.tmp, best_reg);
                let new_range = LiveRange::subtract(&self.map[other.tmp].live_range, &range_on_stack);
                self.map[other.tmp].set_live_range(new_range);
                self.map[other.tmp].is_on_stack_in_some_blocks = true;
                self.ensure_spill_slot_table_entry(other.tmp);
                self.assign(other.tmp, best_reg);
                self.blocks_on_stack.push(other);
            }
            self.assign(tmp, best_reg);
            true
        }

        fn passes_through_block_where_they_meet(&self, tmp: Tmp, other: Tmp, interval_of_other: Interval) -> bool {
            let other_data = &self.map[other];
            if other_data.stage != Stage::Assigned || other_data.spillability != Spillability::Spillable || other_data.split_from.is_set() || self.is_const_def(other) {
                return false;
            }
            let intervals = self.map[tmp].live_range.intervals();
            let first = intervals.partition_point(|interval| interval.end() <= interval_of_other.begin());
            debug_assert!(first != intervals.len() && intervals[first].begin() < interval_of_other.end());
            let block = self.find_block_containing_point(intervals[first].begin().max(interval_of_other.begin()));
            let head = self.position_of_head(block);
            let tail = self.position_of_tail(block);
            if interval_of_other.begin() > head || interval_of_other.end() <= tail {
                return false;
            }
            let use_defs = self.use_defs_of(other);
            let next = use_defs.partition_point(|&p| p < head);
            next == use_defs.len() || use_defs[next] > tail
        }

        fn borders_of(&mut self, cycle: u32, bank: Bank, clobbered_at_calls: u64) {
            if !std::mem::replace(&mut self.borders_of_cycles[cycle as usize].is_known, true) {
                let cycles = self.cycles.as_ref().unwrap();
                let mut blocks_behind_exits: Vec<u32> = Vec::new();
                let mut range = LiveRange::default();
                let mut entries = Vec::new();
                for &block_index in &cycles.blocks[cycle as usize] {
                    let block = self.code.at(block_index as usize).unwrap();
                    range.append(Interval::new(self.position_of_head(block), self.position_of_tail(block) + 1));
                    for &predecessor in &self.code.block(block).predecessors {
                        if !cycles.forest.contains(self.code, cycle, predecessor) {
                            entries.push(Edge { from: predecessor, to: block, cost_of_move: self.cost_of_move_between(predecessor, block) });
                        }
                    }
                    for successor in self.code.block(block).successor_blocks() {
                        if !cycles.forest.contains(self.code, cycle, successor) {
                            blocks_behind_exits.push(self.code.block(successor).index());
                        }
                    }
                }
                blocks_behind_exits.sort_unstable();
                blocks_behind_exits.dedup();
                let mut exits = Vec::new();
                for block_index in blocks_behind_exits {
                    let block = self.code.at(block_index as usize).unwrap();
                    for &predecessor in &self.code.block(block).predecessors {
                        if cycles.forest.contains(self.code, cycle, predecessor) {
                            exits.push(Edge { from: predecessor, to: block, cost_of_move: self.cost_of_move_between(predecessor, block) });
                        }
                    }
                }
                let borders = &mut self.borders_of_cycles[cycle as usize];
                borders.range = range;
                borders.entries = entries;
                borders.exits = exits;
            }
            if self.borders_of_cycles[cycle as usize].cost_of_calls[bank as usize].is_none() {
                let mut cost = 0.0f32;
                let mut has_likely_call = self.borders_of_cycles[cycle as usize].has_likely_call[bank as usize];
                let intervals: Vec<Interval> = self.borders_of_cycles[cycle as usize].range.intervals().to_vec();
                let mut points = Vec::new();
                for interval in intervals {
                    self.occupancy.for_each_point_clobbering_all(clobbered_at_calls, interval, |point| points.push(point));
                }
                for point in points {
                    let block = self.find_block_containing_point(point);
                    cost += 2.0 * self.adjusted_block_frequency(block);
                    has_likely_call = has_likely_call || self.cycles.as_mut().unwrap().is_likely_in(self.code, cycle, block);
                }
                let borders = &mut self.borders_of_cycles[cycle as usize];
                borders.has_likely_call[bank as usize] = has_likely_call;
                borders.cost_of_calls[bank as usize] = Some(cost);
            }
        }

        fn for_each_edge_to_where_live(&self, edges: &[Edge], range: &LiveRange, mut func: impl FnMut(&Edge) -> IterationStatus) {
            if edges.len() <= range.intervals().len() {
                for edge in edges {
                    if contains_point(range, self.position_of_head(edge.to)) && func(edge) == IterationStatus::Done {
                        return;
                    }
                }
                return;
            }
            for interval in range.intervals() {
                let mut at = edges.partition_point(|candidate| self.position_of_head(candidate.to) < interval.begin());
                while at < edges.len() && self.position_of_head(edges[at].to) < interval.end() {
                    if func(&edges[at]) == IterationStatus::Done {
                        return;
                    }
                    at += 1;
                }
            }
        }

        fn part_within(range: &LiveRange, bounds: &LiveRange) -> LiveRange {
            let mut result = LiveRange::default();
            let intervals = range.intervals();
            let mut next = 0usize;
            for bound in bounds.intervals() {
                next += intervals[next..].partition_point(|interval| interval.end() <= bound.begin());
                let mut at = next;
                while at < intervals.len() && intervals[at].begin() < bound.end() {
                    result.append(Interval::new(intervals[at].begin().max(bound.begin()), intervals[at].end().min(bound.end())));
                    at += 1;
                }
            }
            result
        }

        fn try_keep_register_in_loops_that_write(&mut self, tmp: Tmp) -> bool {
            let bank = tmp.bank();
            {
                let data = &self.map[tmp];
                if !self.split_policy.keeps_unused_tmps_on_stack_through_loops || data.spillability != Spillability::Spillable {
                    return false;
                }
                if data.is_on_stack_in_some_blocks || data.split_around_clobbers_metadata_index != 0 || data.split_from.is_set() || data.spans_stretch {
                    return false;
                }
            }
            let clobbered_at_calls = self.regs_clobbered_at_calls(bank);
            let mut allowed_registers = 0u64;
            for reg in &self.allowed_registers_in_priority_order[bank as usize] {
                allowed_registers |= 1u64 << reg.index();
            }
            if clobbered_at_calls == 0 || clobbered_at_calls != allowed_registers {
                return false;
            }
            let intervals: Vec<Interval> = self.map[tmp].live_range.intervals().to_vec();
            if !intervals.iter().any(|&interval| self.occupancy.has_point_clobbering_all(clobbered_at_calls, interval)) {
                return false;
            }
            self.ensure_use_def_lists();
            self.ensure_cycles();
            if self.borders_of_cycles.is_empty() {
                let size = self.cycles.as_ref().unwrap().forest.size();
                self.borders_of_cycles.resize_with(size, BordersOfCycle::default);
            }

            let mut cycles: Vec<u32> = Vec::new();
            let use_defs: Vec<Point> = self.use_defs_of(tmp).to_vec();
            for point in use_defs {
                let block = self.find_block_containing_point(point);
                let innermost = self.cycles.as_ref().unwrap().forest.innermost(self.code, block);
                if innermost == NO_CYCLE {
                    continue;
                }
                let inst = self.code.block(block).at(Self::inst_index(self.position_of_head(block), point));
                if Self::is_large_inst(inst) {
                    continue;
                }
                let mut loads_and_stores = 0u32;
                let mut is_written = false;
                inst.for_each_arg_ref(|arg, role, _, _| {
                    if !arg.is_tmp() {
                        loads_and_stores |= arg.uses_tmp(tmp) as u32;
                    } else if arg.tmp() == tmp && !is_cold_use(role) {
                        is_written |= is_any_def(role);
                        let arg_index = inst.args.iter().position(|a| std::ptr::eq(a, arg)).unwrap();
                        if !self.admits_stack(inst, arg_index) {
                            loads_and_stores |= (if is_any_use(role) { 1 } else { 0 }) | (if is_any_def(role) { 2 } else { 0 });
                        }
                    }
                });
                let cost = loads_and_stores.count_ones() as f32 * self.adjusted_block_frequency(block);
                let mut cycle = innermost;
                while cycle != NO_CYCLE {
                    let likely = is_written && self.cycles.as_mut().unwrap().is_likely_in(self.code, cycle, block);
                    let about = &mut self.borders_of_cycles[cycle as usize].tmp;
                    if !std::mem::replace(&mut about.is_mentioned, true) {
                        cycles.push(cycle);
                    }
                    about.cost_of_spill += cost;
                    about.is_written |= is_written;
                    about.is_written_in_likely_block = about.is_written_in_likely_block || likely;
                    cycle = self.cycles.as_ref().unwrap().forest.nodes[cycle as usize].parent;
                }
            }
            cycles.sort_unstable();

            let mut taken: Vec<(u32, usize)> = Vec::new();
            let mut moves: Vec<MoveAtBorderOfLoop> = Vec::new();
            for &cycle in &cycles {
                let parent = self.cycles.as_ref().unwrap().forest.nodes[cycle as usize].parent;
                let in_taken = parent != NO_CYCLE && self.borders_of_cycles[parent as usize].tmp.is_in_taken_cycle;
                self.borders_of_cycles[cycle as usize].tmp.is_in_taken_cycle = in_taken;
                let about = self.borders_of_cycles[cycle as usize].tmp;
                if about.is_in_taken_cycle || !about.is_written {
                    continue;
                }
                self.borders_of(cycle, bank, clobbered_at_calls);
                let header = self.cycles.as_ref().unwrap().forest.nodes[cycle as usize].header;
                let is_live_at_header = contains_point(&self.map[tmp].live_range, self.position_of_head(header));
                let borders = &self.borders_of_cycles[cycle as usize];
                if is_live_at_header && borders.number_of_loop_tmps_live_at_header[bank as usize] as usize >= self.allowed_registers_in_priority_order[bank as usize].len() {
                    continue;
                }
                let pays_in_every_turn = about.is_written_in_likely_block && !borders.has_likely_call[bank as usize];
                let mut cost = borders.cost_of_calls[bank as usize].unwrap();
                if !pays_in_every_turn && cost >= about.cost_of_spill {
                    continue;
                }
                let number_of_moves_before = moves.len();
                let costs_too_much = |cost: f32| cost == f32::INFINITY || (!pays_in_every_turn && cost >= about.cost_of_spill);
                for is_store in [false, true] {
                    let edges = if is_store { &borders.exits } else { &borders.entries };
                    self.for_each_edge_to_where_live(edges, &self.map[tmp].live_range, |edge| {
                        cost += edge.cost_of_move;
                        moves.push(MoveAtBorderOfLoop { loop_tmp: Tmp::none(), edge: *edge, is_store });
                        if costs_too_much(cost) {
                            IterationStatus::Done
                        } else {
                            IterationStatus::Continue
                        }
                    });
                    if costs_too_much(cost) {
                        break;
                    }
                }
                if moves.len() == number_of_moves_before || costs_too_much(cost) {
                    moves.truncate(number_of_moves_before);
                    continue;
                }
                let borders = &mut self.borders_of_cycles[cycle as usize];
                borders.tmp.is_in_taken_cycle = true;
                borders.number_of_loop_tmps_live_at_header[bank as usize] += is_live_at_header as u32;
                taken.push((cycle, moves.len()));
            }
            for &cycle in &cycles {
                self.borders_of_cycles[cycle as usize].tmp = AboutTmpInCycle::default();
            }
            if taken.is_empty() {
                return false;
            }

            let mut intervals_in_loops: Vec<Interval> = Vec::new();
            let mut next_move = 0usize;
            for &(cycle, end_of_moves) in &taken {
                let loop_tmp = self.add_split_tmp(tmp, UseDefCost::new(0.0), Interval::default());
                let range = Self::part_within(&self.map[tmp].live_range, &self.borders_of_cycles[cycle as usize].range);
                self.map[loop_tmp].set_live_range(range);
                intervals_in_loops.extend_from_slice(self.map[loop_tmp].live_range.intervals());
                self.rename_mentions_in_live_range_of(loop_tmp, tmp);
                let loop_cost = self.map[loop_tmp].use_def_cost;
                self.map[tmp].use_def_cost.subtract_saturating(loop_cost);
                while next_move < end_of_moves {
                    moves[next_move].loop_tmp = loop_tmp;
                    next_move += 1;
                }
                self.set_stage_and_enqueue(loop_tmp, Stage::TryAllocate);
            }
            self.moves_at_borders_of_loops.extend_from_slice(&moves);
            Self::sort_by_begin(&mut intervals_in_loops);
            let mut range_in_loops = LiveRange::default();
            for interval in intervals_in_loops {
                range_in_loops.append(interval);
            }
            let rest = LiveRange::subtract(&self.map[tmp].live_range, &range_in_loops);
            if rest.size() != 0 {
                self.map[tmp].set_live_range(rest);
            }
            true
        }

        fn insert_moves_of_tmps_on_stack(&mut self, block_insertion_set: &mut BlockInsertionSet) {
            if self.blocks_on_stack.is_empty() && self.moves_at_borders_of_loops.is_empty() {
                return;
            }
            struct MoveOnEdge {
                from: BlockId,
                to: BlockId,
                mv: Inst,
            }
            let mut stores: Vec<MoveOnEdge> = Vec::new();
            let mut loads: Vec<MoveOnEdge> = Vec::new();
            let mut blocks_on_stack = std::mem::take(&mut self.blocks_on_stack);
            blocks_on_stack.sort_by_key(|entry| entry.tmp.internal_value());
            let mut first = 0usize;
            while first < blocks_on_stack.len() {
                let tmp = blocks_on_stack[first].tmp;
                let mut blocks: Vec<u32> = Vec::new();
                while first < blocks_on_stack.len() && blocks_on_stack[first].tmp == tmp {
                    blocks.extend_from_slice(&blocks_on_stack[first].blocks);
                    first += 1;
                }
                if self.map[tmp].stage == Stage::Spilled {
                    continue;
                }
                assert!(self.map[tmp].stage == Stage::Assigned);
                let table_index = self.map[tmp].spill_slot_table_index as usize;
                if self.spill_slot_table[table_index].is_none() {
                    let size = Self::stack_slot_minimum_width(self.tmp_width.required_width(tmp));
                    self.spill_slot_table[table_index] = Some(self.code.add_stack_slot(size as u64, StackSlotKind::Spill));
                }
                let slot = self.spill_slot_table[table_index].unwrap();
                let mv = self.move_opcode(tmp);
                blocks.sort_unstable();
                let is_on_stack_in = |code: &Code, block: BlockId| blocks.binary_search(&code.block(block).index()).is_ok();
                for &block_index in &blocks {
                    let block = self.code.at(block_index as usize).unwrap();
                    for &predecessor in &self.code.block(block).predecessors {
                        if !is_on_stack_in(self.code, predecessor) {
                            let origin = self.code.block(predecessor).last().origin;
                            stores.push(MoveOnEdge { from: predecessor, to: block, mv: Inst::new(mv, origin, &[Arg::tmp_arg(tmp), Arg::stack_id(slot, true, 0)]) });
                        }
                    }
                    let mut successors: Vec<BlockId> = Vec::new();
                    for successor in self.code.block(block).successor_blocks() {
                        if successors.contains(&successor) || is_on_stack_in(self.code, successor) || !contains_point(&self.map[tmp].live_range, self.position_of_head(successor)) {
                            continue;
                        }
                        successors.push(successor);
                        let origin = self.code.block(block).last().origin;
                        loads.push(MoveOnEdge { from: block, to: successor, mv: Inst::new(mv, origin, &[Arg::stack_id(slot, true, 0), Arg::tmp_arg(tmp)]) });
                    }
                }
            }
            self.blocks_on_stack = blocks_on_stack;
            for entry in self.moves_at_borders_of_loops.clone() {
                let data = &self.map[entry.loop_tmp];
                if data.stage == Stage::Spilled {
                    continue;
                }
                assert!(data.stage == Stage::Assigned && self.spill_slot_table[data.spill_slot_table_index as usize].is_some());
                let slot = Arg::stack_id(self.spill_slot_table[data.spill_slot_table_index as usize].unwrap(), true, 0);
                let tmp = Arg::tmp_arg(entry.loop_tmp);
                let origin = self.code.block(entry.edge.from).last().origin;
                let mv = MoveOnEdge {
                    from: entry.edge.from,
                    to: entry.edge.to,
                    mv: Inst::new(self.move_opcode(entry.loop_tmp), origin, &if entry.is_store { [tmp, slot] } else { [slot, tmp] }),
                };
                if entry.is_store {
                    stores.push(mv);
                } else {
                    loads.push(mv);
                }
            }

            let mut blocks_on_edges: HashMap<(u32, u32), BlockId> = HashMap::default();
            let root = self.code.at(0).unwrap();
            let mut place = |this: &mut Self, entry: MoveOnEdge, phase_at_tail: InsertionPhase, phase_at_head: InsertionPhase| {
                let MoveOnEdge { from, to, mv } = entry;
                if this.ends_in_lone_jump(from) {
                    let index = this.code.block(from).size() - 1;
                    this.insert_inst(from, index, phase_at_tail as u32, mv);
                    return;
                }
                if this.code.block(to).num_predecessors() == 1 {
                    this.insert_inst(to, 0, phase_at_head as u32, mv);
                    return;
                }
                let key = (this.code.block(from).index() + 1, this.code.block(to).index() + 1);
                let block = match blocks_on_edges.get(&key) {
                    Some(&b) => b,
                    None => {
                        let frequency = (this.code.block(from).frequency() * this.share_of_frequency(from, to)).min(this.code.block(to).frequency());
                        let added = if to == root { block_insertion_set.insert_after(this.code, from, frequency) } else { block_insertion_set.insert_before(this.code, to, frequency) };
                        this.code.block_mut(added).append(Inst::new(Opcode::Jump, mv.origin, &[]));
                        this.code.block_mut(added).set_successors(&[FrequentedBlock::new(to)]);
                        for edge in &mut this.code.block_mut(from).successors {
                            if edge.block == to {
                                edge.block = added;
                            }
                        }
                        blocks_on_edges.insert(key, added);
                        added
                    }
                };
                let b = this.code.block_mut(block);
                let at = b.insts.len() - 1;
                b.insts.insert(at, mv);
            };
            for store in stores {
                place(self, store, InsertionPhase::ClobberMoveFrom, InsertionPhase::SpillMoveTo);
            }
            for load in loads {
                place(self, load, InsertionPhase::AroundLoopEntryFixup, InsertionPhase::AroundLoopExitFixup);
            }
        }

        fn is_live_into_block_entry_clobbers(&self, block: BlockId, live_range: &LiveRange) -> bool {
            for successor in self.code.block(block).successor_blocks() {
                if self.code.block(successor).at(0).clobbers_at_block_entry() && live_range.contains(self.position_of_head(successor)) {
                    return true;
                }
            }
            false
        }
    }

    #[derive(Clone, Copy, Default)]
    struct CostOfSpill {
        insts: usize,
        frequency: f32,
        frequency_of_loads_and_stores: f32,
        costs_in_likely_block_of_cycle: bool,
        most_frequent_block: Option<BlockId>,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ClobbersThatRead {
        StopSplit,
        AreSplitAround,
    }

    #[derive(Clone, Copy)]
    struct ClobberSite {
        point: Point,
        cost: f32,
        uses_or_defs_tmp: bool,
    }

    fn interval_union(a: Interval, b: Interval) -> Interval {
        let mut result = a;
        result.union_with(b);
        result
    }

    impl Cycles {
        fn is_likely_in_its_cycle(&mut self, code: &Code, block: BlockId) -> bool {
            let cycle = self.forest.innermost(code, block);
            cycle != NO_CYCLE && self.is_likely_in(code, cycle, block)
        }
    }

    impl<'a> GreedyAllocator<'a> {
        fn frequency_of_all_insts(&mut self) -> f32 {
            if self.frequency_of_all_insts == 0.0 {
                let mut total = 0.0;
                for block in self.code.blocks() {
                    total += self.adjusted_block_frequency(block) * self.code.block(block).size() as f32;
                }
                self.frequency_of_all_insts = total;
            }
            self.frequency_of_all_insts
        }

        fn regs_clobbered_at_calls(&self, bank: Bank) -> u64 {
            let mut callee_saves = RegisterSet::callee_save_registers();
            callee_saves.exclude(&self.code.unsaved_callee_saves());
            let mut result = 0u64;
            for &reg in &self.allowed_registers_in_priority_order[bank as usize] {
                if !callee_saves.contains(reg, IGNORE_VECTORS) {
                    result |= 1u64 << reg.index();
                }
            }
            result & self.occupancy.all_clobbered_regs()
        }

        fn needs_register_in(&self, tmp: Tmp, inst: &Inst) -> bool {
            if Self::is_large_inst(inst) {
                return false;
            }
            let mut result = false;
            inst.for_each_arg_index(&mut |arg_index, role, _, _| {
                let arg = &inst.args[arg_index];
                if arg.is_tmp() {
                    result |= arg.tmp() == tmp && !is_cold_use(role) && !self.admits_stack(inst, arg_index);
                } else {
                    result |= arg.uses_tmp(tmp);
                }
            });
            result
        }

        fn is_only_read_in_place_by(&self, tmp: Tmp, inst: &Inst) -> bool {
            if Self::is_large_inst(inst) {
                return true;
            }
            let opcode = inst.kind.opcode;
            let is_move = opcode == Opcode::Move || opcode == Opcode::Move32 || opcode == Opcode::MoveFloat || opcode == Opcode::MoveDouble;
            let mut result = true;
            inst.for_each_arg_index(&mut |arg_index, role, _, _| {
                let arg = &inst.args[arg_index];
                if !arg.is_tmp() {
                    result &= !arg.uses_tmp(tmp);
                } else if arg.tmp() == tmp && !is_cold_use(role) {
                    result &= !is_move && !is_any_def(role) && self.admits_stack(inst, arg_index);
                }
            });
            result
        }

        fn is_in_cycle(&self, block: BlockId, cycle: u32) -> bool {
            let forest = &self.cycles.as_ref().unwrap().forest;
            let mut inner = forest.innermost(self.code, block);
            while inner != NO_CYCLE {
                if inner == cycle {
                    return true;
                }
                inner = forest.nodes[inner as usize].parent;
            }
            false
        }

        fn cost_of_spill(&mut self, tmp: Tmp, cycle: Option<u32>) -> CostOfSpill {
            self.ensure_use_def_lists();
            let clobbered_at_calls = self.regs_clobbered_at_calls(tmp.bank());
            let mut result = CostOfSpill::default();
            let mut previous_block: Option<BlockId> = None;
            let mut previous_point: Point = 0;
            let mut is_stored_in_stretch = false;
            let use_defs: Vec<Point> = self.use_defs_of(tmp).to_vec();
            for point in use_defs {
                let block = self.find_block_containing_point(point);
                if let Some(cycle) = cycle {
                    if !self.is_in_cycle(block, cycle) {
                        continue;
                    }
                }
                let inst_index = Self::inst_index(self.position_of_head(block), point);
                if self.cycles.is_some() && !result.costs_in_likely_block_of_cycle && self.cycles.as_mut().unwrap().is_likely_in_its_cycle(self.code, block) {
                    result.costs_in_likely_block_of_cycle = !self.is_only_read_in_place_by(tmp, self.code.block(block).at(inst_index));
                }
                let inst = self.code.block(block).at(inst_index);
                if !self.needs_register_in(tmp, inst) {
                    continue;
                }
                let is_in_same_stretch = previous_block == Some(block)
                    && (clobbered_at_calls == 0 || !self.occupancy.has_point_clobbering_all(clobbered_at_calls, Interval::new(previous_point, point)));
                previous_block = Some(block);
                previous_point = point;
                let inst = self.code.block(block).at(inst_index);
                let mut reads = false;
                let mut writes = false;
                inst.for_each_arg_index(&mut |arg_index, role, _, _| {
                    let arg = &inst.args[arg_index];
                    if !arg.is_tmp() {
                        reads |= arg.uses_tmp(tmp);
                    } else if arg.tmp() == tmp && !is_cold_use(role) && !self.admits_stack(inst, arg_index) {
                        reads |= is_any_use(role);
                        writes |= is_any_def(role);
                    }
                });
                let frequency = self.adjusted_block_frequency(block);
                if !is_in_same_stretch {
                    is_stored_in_stretch = false;
                    if reads {
                        result.frequency_of_loads_and_stores += frequency;
                    }
                }
                if writes && !std::mem::replace(&mut is_stored_in_stretch, true) {
                    result.frequency_of_loads_and_stores += frequency;
                }
                if is_in_same_stretch {
                    continue;
                }
                result.insts += 1;
                result.frequency += frequency;
                if result.most_frequent_block.map_or(true, |most| self.code.block(block).frequency() > self.code.block(most).frequency()) {
                    result.most_frequent_block = Some(block);
                }
            }
            result
        }

        fn known_cost_of_spill(&mut self, tmp: Tmp) -> CostOfSpill {
            let bank = tmp.bank() as usize;
            let index = tmp.tmp_index_for_bank(tmp.bank()) as usize;
            if index >= self.costs_of_spill[bank].len() {
                if !self.costs_of_spill[bank].is_empty() {
                    return self.cost_of_spill(tmp, None);
                }
                let size = self.code.num_tmps(tmp.bank()) as usize;
                self.costs_of_spill[bank].resize(size, None);
            }
            if let Some(known) = self.costs_of_spill[bank][index] {
                return known;
            }
            let cost = self.cost_of_spill(tmp, None);
            self.costs_of_spill[bank][index] = Some(cost);
            cost
        }

        fn frequency_of_loads_and_stores_if_spilled_in_cycle(&mut self, tmp: Tmp, cycle: u32) -> f32 {
            let key = (tmp.internal_value(), cycle + 1);
            if let Some(&known) = self.frequency_if_spilled_in_cycle.get(&key) {
                return known;
            }
            let value = self.cost_of_spill(tmp, Some(cycle)).frequency_of_loads_and_stores;
            self.frequency_if_spilled_in_cycle.insert(key, value);
            value
        }

        fn conflicts(&mut self, reg: Reg, tmp: Tmp, width: Width) -> Vec<AllocatedInterval> {
            let mut result = Vec::new();
            let range = &self.map[tmp].live_range;
            self.occupancy.for_each_conflict(reg, range, width, &mut |_, conflict| {
                result.push(*conflict);
                IterationStatus::Continue
            });
            result
        }

        fn try_take_register_of_tmps_cheaper_on_stack(&mut self, tmp: Tmp) -> bool {
            if !self.split_policy.spills_tmps_read_in_place_first || self.is_const_def(tmp) {
                return false;
            }
            let bank = tmp.bank();
            let if_spilled = self.cost_of_spill(tmp, None);
            let Some(most_frequent_block) = if_spilled.most_frequent_block else {
                return false;
            };
            self.ensure_cycles();
            let cycle = self.cycles.as_ref().unwrap().forest.innermost(self.code, most_frequent_block);
            if cycle == NO_CYCLE {
                return false;
            }
            let mut least_cost_in_cycle = self.cost_of_spill(tmp, Some(cycle)).frequency_of_loads_and_stores;
            let mut best_reg = Reg::default();
            let width = self.width_for_conflicts(tmp);
            self.visited.resize(self.code.num_tmps(bank));
            let candidates = self.occupancy.candidates_for(&mut self.map[tmp], FailureMemo::None, Clobbers::Exclude);
            for reg in self.allowed_registers_in_priority_order[bank as usize].clone() {
                if !candidates.contains(&self.occupancy, reg) {
                    continue;
                }
                let mut cost = 0.0f32;
                let mut cost_in_cycle = 0.0f32;
                let mut is_possible = true;
                self.visited.clear();
                for conflict in self.tmp_conflicts(reg, tmp, width) {
                    if !conflict.tmp.is_reg() && self.visited.contains(conflict.tmp.tmp_index_for_bank(bank)) {
                        continue;
                    }
                    is_possible = false;
                    if conflict.tmp.is_reg() {
                        break;
                    }
                    self.visited.add(conflict.tmp.tmp_index_for_bank(bank));
                    let other_data = &self.map[conflict.tmp];
                    if other_data.stage != Stage::Assigned || other_data.spillability != Spillability::Spillable || other_data.split_from.is_set() || other_data.is_on_stack_in_some_blocks || self.is_const_def(conflict.tmp) {
                        break;
                    }
                    let other_if_spilled = self.known_cost_of_spill(conflict.tmp);
                    if other_if_spilled.costs_in_likely_block_of_cycle {
                        break;
                    }
                    cost += other_if_spilled.frequency_of_loads_and_stores;
                    if cost >= if_spilled.frequency_of_loads_and_stores {
                        break;
                    }
                    cost_in_cycle += self.frequency_of_loads_and_stores_if_spilled_in_cycle(conflict.tmp, cycle);
                    if cost_in_cycle >= least_cost_in_cycle {
                        break;
                    }
                    let cycle_of_other = match other_if_spilled.most_frequent_block {
                        Some(block) => self.cycles.as_ref().unwrap().forest.innermost(self.code, block),
                        None => cycle,
                    };
                    if cycle_of_other != cycle
                        && cycle_of_other != NO_CYCLE
                        && self.frequency_of_loads_and_stores_if_spilled_in_cycle(conflict.tmp, cycle_of_other) >= self.frequency_of_loads_and_stores_if_spilled_in_cycle(tmp, cycle_of_other)
                    {
                        break;
                    }
                    is_possible = true;
                }
                if !is_possible {
                    continue;
                }
                least_cost_in_cycle = cost_in_cycle;
                best_reg = reg;
            }
            if !best_reg.is_set() {
                return false;
            }
            let mut others: Vec<Tmp> = Vec::new();
            for conflict in self.tmp_conflicts(best_reg, tmp, width) {
                if !others.contains(&conflict.tmp) {
                    others.push(conflict.tmp);
                }
            }
            for &other in &others {
                self.evict(other, best_reg);
            }
            self.assign(tmp, best_reg);
            for other in others {
                if !self.try_allocate(other) {
                    self.spill(other);
                }
            }
            true
        }

        fn least_costs_of_clobber_points(&mut self) -> Vec<f32> {
            if self.least_costs_of_clobber_points.is_none() {
                let points = self.occupancy.clobber_points().to_vec();
                let mut costs = vec![0.0f32; points.len()];
                let mut index = 0usize;
                while index < points.len() {
                    let block = self.find_block_containing_point(points[index]);
                    let cost = (self.adjusted_block_frequency(block) * 2.0).max(self.split_policy.least_cost_of_split_around_clobber as f32);
                    let tail = self.position_of_tail(block);
                    while index < points.len() && points[index] <= tail {
                        costs[index] = cost;
                        index += 1;
                    }
                }
                self.least_costs_of_clobber_points = Some(costs);
            }
            self.least_costs_of_clobber_points.clone().unwrap()
        }

        fn use_def_list_index(&self, tmp: Tmp) -> Option<usize> {
            let list = if tmp.is_gp() { tmp.absolute_index() } else { self.gp_use_def_lists_end + tmp.absolute_index() };
            if (tmp.is_gp() && list >= self.gp_use_def_lists_end) || list as usize >= self.use_defs_end.len() {
                return None;
            }
            Some(list as usize)
        }

        fn may_be_named_at_some_clobber(&self, tmp: Tmp) -> bool {
            if !self.has_use_def_lists {
                return true;
            }
            if self.use_def_list_index(tmp).is_none() {
                return true;
            }
            self.use_defs_of(tmp).iter().any(|&point| self.occupancy.has_clobber_at_inst_of(point))
        }

        fn split_is_worth_its_size(&mut self, tmp: Tmp, split_cost: UseDefCost, number_of_sites: usize) -> bool {
            let if_spilled = self.cost_of_spill(tmp, None);
            let insts_if_spilled = if_spilled.insts;
            let frequency_if_spilled = if_spilled.frequency;
            if frequency_if_spilled <= split_cost.value() {
                return false;
            }
            let insts_if_split = 2 * number_of_sites;
            if insts_if_split <= insts_if_spilled {
                return true;
            }
            let shorter_run = (frequency_if_spilled - split_cost.value()) / self.frequency_of_all_insts();
            let growth = (insts_if_split - insts_if_spilled) as f32 / self.mentions.number_of_insts as f32;
            shorter_run > growth
        }

        fn clobber_site_at(&mut self, tmp: Tmp, clobber_sites: &mut Vec<ClobberSite>, next_clobber_site: &mut usize, point: Point, clobbers_that_read: ClobbersThatRead) -> ClobberSite {
            while *next_clobber_site < clobber_sites.len() && clobber_sites[*next_clobber_site].point < point {
                *next_clobber_site += 1;
            }
            if *next_clobber_site < clobber_sites.len() && clobber_sites[*next_clobber_site].point == point {
                return clobber_sites[*next_clobber_site];
            }
            let block = self.find_block_containing_point(point);
            let inst_index = Self::inst_index(self.position_of_head(block), point);
            let mut uses_or_defs_tmp = false;
            self.code.block(block).at(inst_index).for_each_tmp_fast_ref(|use_or_def| uses_or_defs_tmp |= use_or_def == tmp);
            if uses_or_defs_tmp && self.split_policy.splits_around_clobbers_that_read && Self::point_at_offset(point, LATE) == point {
                let mut is_only_read_early = true;
                if Self::is_large_inst(self.code.block(block).at(inst_index)) {
                    self.ensure_use_def_lists();
                }
                self.for_each_mention(tmp, Self::point_at_offset(point, PRE), block, inst_index, |_, role| {
                    is_only_read_early &= !is_any_def(role) && !is_late_use(role);
                });
                if is_only_read_early {
                    self.map[tmp].is_only_read_at_some_clobber = true;
                    uses_or_defs_tmp = clobbers_that_read == ClobbersThatRead::StopSplit;
                }
            }
            let inst = self.code.block(block).at(inst_index);
            uses_or_defs_tmp |= inst.clobbers_at_block_entry();
            uses_or_defs_tmp |= inst.is_terminal() && self.is_live_into_block_entry_clobbers(block, &self.map[tmp].live_range);
            let site = ClobberSite { point, cost: self.adjusted_block_frequency(block) * 2.0, uses_or_defs_tmp };
            clobber_sites.insert(*next_clobber_site, site);
            site
        }

        fn hole_around(conflict: Interval) -> Interval {
            let early_begin = Self::position_of_early_in(conflict);
            let early_last = Self::position_of_early_in(Interval::point(conflict.end() - 1));
            interval_union(interval_union(conflict, Self::late_interval(early_begin)), Self::late_interval(early_last))
        }

        fn try_split_around_clobbers(&mut self, tmp: Tmp, may_evict: bool, clobbers_that_read: ClobbersThatRead) -> bool {
            let bank = tmp.bank();
            {
                let data = &self.map[tmp];
                if data.split_around_clobbers_metadata_index != 0 || data.spans_stretch || data.live_range.size() < SPLIT_MIN_RANGE_SIZE {
                    return false;
                }
            }
            let least_cost_of_site = self.split_policy.least_cost_of_split_around_clobber as f32;
            let mut sites_left = usize::MAX;
            if least_cost_of_site > 0.0 && self.occupancy.number_of_clobber_points() != 0 {
                let most_gap_tmps = self.allowed_registers_in_priority_order[bank as usize].len() * self.occupancy.number_of_clobber_points();
                if self.number_of_gap_tmps[bank as usize] >= most_gap_tmps {
                    return false;
                }
                sites_left = most_gap_tmps - self.number_of_gap_tmps[bank as usize];
            }
            let mut clobber_sites: Vec<ClobberSite> = Vec::new();
            let mut next_clobber_site: usize;
            debug_assert!(self.map[tmp].spill_cost() != UNSPILLABLE_COST);
            let spans_stretches = self.split_policy.spans_stretches_of_clobbers;

            let mut best_split_reg = Reg::default();
            let invalid_split_cost = UseDefCost::new(f32::INFINITY);
            let split_multiplier = self.split_policy.split_multiplier as f32;
            let mut split_cost_limit = if split_multiplier > 0.0 { UseDefCost::new(self.map[tmp].use_def_cost.value() / split_multiplier) } else { invalid_split_cost };
            if self.occupancy.number_of_fresh_callee_saves(bank) != 0 && !self.map[tmp].pays_for_callee_save && self.callee_save_cost < split_cost_limit {
                split_cost_limit = self.callee_save_cost;
            }
            let mut min_split_cost = split_cost_limit;
            let mut best_split_reg_with_eviction = Reg::default();
            let mut min_split_cost_with_eviction = split_cost_limit;
            let mut number_of_sites_of_best = 0usize;
            let mut number_of_sites_of_best_with_eviction = 0usize;
            let width = self.width_for_conflicts(tmp);
            let candidates = self.occupancy.candidates_for(&mut self.map[tmp], FailureMemo::None, Clobbers::Ignore);
            let is_named_at_no_clobber = self.occupancy.number_of_clobber_points() >= MIN_CLOBBER_POINTS_TO_COUNT_PER_REGISTER as usize && !self.may_be_named_at_some_clobber(tmp);
            let tmp_spill_cost = self.map[tmp].spill_cost();
            for r in self.allowed_registers_in_priority_order[bank as usize].clone() {
                if !candidates.contains(&self.occupancy, r) {
                    continue;
                }
                let is_held = |this: &mut Self| -> bool {
                    let mut is_held = false;
                    let mut conflicts_looked_at = 0u32;
                    let map = &this.map;
                    let range = &map[tmp].live_range;
                    this.occupancy.for_each_tmp_conflict(r, range, width, &mut |_, conflict| {
                        if conflict.tmp.is_reg() {
                            is_held = conflict.interval.distance() != 1;
                        } else if !may_evict {
                            is_held = true;
                        } else {
                            let cost = map[conflict.tmp].spill_cost();
                            is_held = cost == UNSPILLABLE_COST || cost == MAX_SPILLABLE_SPILL_COST || !(cost < tmp_spill_cost);
                        }
                        conflicts_looked_at += 1;
                        if is_held || conflicts_looked_at == MAX_CONFLICTS_LOOKED_AT_FOR_HELD_REGISTER as u32 {
                            IterationStatus::Done
                        } else {
                            IterationStatus::Continue
                        }
                    });
                    is_held
                };
                if least_cost_of_site > 0.0 && self.occupancy.number_of_clobber_points() >= MIN_CLOBBER_POINTS_TO_COUNT_PER_REGISTER as usize {
                    let worst = if min_split_cost < min_split_cost_with_eviction { min_split_cost_with_eviction } else { min_split_cost };
                    let most_sites = worst.value() as f64 / least_cost_of_site as f64;
                    let too_many_sites = if most_sites < sites_left as f64 {
                        ((most_sites * 1.01) as usize + 2 + CLOBBER_SITES_WITHOUT_LEAST_COST as usize).min(sites_left.saturating_add(1))
                    } else {
                        sites_left.saturating_add(1)
                    };
                    if self.occupancy.number_of_dead_clobbers(r, &self.map[tmp].live_range, too_many_sites) >= too_many_sites {
                        continue;
                    }
                    if is_named_at_no_clobber && most_sites <= MAX_CLOBBER_SITES_JUDGED_BY_SUM as f64 {
                        let too_much = (most_sites * 1.01 + CLOBBER_SITES_WITHOUT_LEAST_COST as f64) * least_cost_of_site as f64;
                        let costs = self.least_costs_of_clobber_points();
                        if self.occupancy.cost_of_dead_clobbers(r, &self.map[tmp].live_range, &costs, too_much) >= too_much {
                            continue;
                        }
                    }
                }
                let mut split_cost = UseDefCost::new(0.0);
                let mut number_of_sites = 0usize;
                next_clobber_site = 0;
                let mut eviction_cost = SpillCost::new(0.0);
                let mut evicts = false;
                if may_evict {
                    self.visited.resize(self.code.num_tmps(bank));
                    self.visited.clear();
                }
                for conflict in self.conflicts(r, tmp, width) {
                    if conflict.tmp.is_reg() && conflict.interval.distance() == 1 {
                        let site = self.clobber_site_at(tmp, &mut clobber_sites, &mut next_clobber_site, conflict.interval.begin(), clobbers_that_read);
                        number_of_sites += 1;
                        if site.uses_or_defs_tmp
                            || number_of_sites > sites_left
                            || (number_of_sites == CLOBBER_SITES_WALKED_BEFORE_ASKING_WHETHER_HELD as usize && is_named_at_no_clobber && is_held(self))
                        {
                            split_cost = invalid_split_cost;
                            break;
                        }
                        split_cost += UseDefCost::new(if number_of_sites > CLOBBER_SITES_WITHOUT_LEAST_COST as usize { site.cost.max(least_cost_of_site) } else { site.cost });
                        let bound = if evicts {
                            min_split_cost_with_eviction
                        } else if may_evict {
                            if min_split_cost < min_split_cost_with_eviction { min_split_cost_with_eviction } else { min_split_cost }
                        } else {
                            min_split_cost
                        };
                        if split_cost >= bound {
                            break;
                        }
                        continue;
                    }
                    if may_evict && !conflict.tmp.is_reg() {
                        evicts = true;
                        let conflict_tmp_index = conflict.tmp.tmp_index_for_bank(bank);
                        if self.visited.contains(conflict_tmp_index) {
                            continue;
                        }
                        self.visited.add(conflict_tmp_index);
                        let cost = self.map[conflict.tmp].spill_cost();
                        if cost != UNSPILLABLE_COST && cost != MAX_SPILLABLE_SPILL_COST {
                            eviction_cost += cost;
                            if eviction_cost < tmp_spill_cost {
                                continue;
                            }
                        }
                    }
                    split_cost = invalid_split_cost;
                    break;
                }
                if evicts {
                    if UseDefCost::new(0.0) < split_cost && split_cost < min_split_cost_with_eviction {
                        min_split_cost_with_eviction = split_cost;
                        best_split_reg_with_eviction = r;
                        number_of_sites_of_best_with_eviction = number_of_sites;
                    }
                    continue;
                }
                if split_cost < min_split_cost {
                    min_split_cost = split_cost;
                    best_split_reg = r;
                    number_of_sites_of_best = number_of_sites;
                }
            }
            if spans_stretches && min_split_cost < split_cost_limit {
                let (preferred, second) = (self.map[tmp].preferred_reg, self.map[tmp].second_preferred_reg);
                for r in [preferred, second] {
                    if !r.is_set() || r == best_split_reg || !candidates.contains(&self.occupancy, r) || min_split_cost >= UseDefCost::new(self.map[tmp].wish_for(r)) {
                        continue;
                    }
                    let mut split_cost = UseDefCost::new(0.0);
                    let mut number_of_sites = 0usize;
                    let mut number_of_moves_kept = 0u32;
                    let mut is_held = false;
                    let mut live_index = 0usize;
                    let live_intervals: Vec<Interval> = self.map[tmp].live_range.intervals().to_vec();
                    next_clobber_site = 0;
                    for conflict in self.conflicts(r, tmp, width) {
                        let mut stops_split = !conflict.tmp.is_reg() || {
                            number_of_sites += 1;
                            number_of_sites > number_of_sites_of_best
                        };
                        let mut cost = 0.0f32;
                        if !stops_split && conflict.interval.distance() == 1 {
                            let site = self.clobber_site_at(tmp, &mut clobber_sites, &mut next_clobber_site, conflict.interval.begin(), clobbers_that_read);
                            stops_split = site.uses_or_defs_tmp;
                            cost = site.cost;
                        } else if !stops_split {
                            is_held = true;
                            let hole = Self::hole_around(conflict.interval);
                            let block = self.find_block_containing_point(hole.begin());
                            while live_index < live_intervals.len() && live_intervals[live_index].end() <= hole.begin() {
                                live_index += 1;
                            }
                            stops_split = hole.end() - 1 > self.position_of_tail(block)
                                || live_index == live_intervals.len()
                                || live_intervals[live_index].begin() > Self::point_at_offset(hole.begin(), PRE)
                                || live_intervals[live_index].end() <= Self::point_at_offset(hole.end() - 1, POST);
                            if !stops_split {
                                let head = self.position_of_head(block);
                                let first = Self::inst_index(head, hole.begin());
                                let last = Self::inst_index(head, hole.end() - 1);
                                let b = self.code.block(block);
                                stops_split = b.at(last).is_terminal();
                                for index in first..=last {
                                    let inst = b.at(index);
                                    inst.for_each_tmp_fast_ref(|use_or_def| stops_split |= use_or_def == tmp);
                                    stops_split |= inst.clobbers_at_block_entry();
                                }
                                let mv = b.at(first);
                                if self.may_be_coalescable(mv) && mv.args[1].tmp() == Tmp::from_reg(r) && !mv.args[0].tmp().is_reg() {
                                    let source = &self.map[mv.args[0].tmp()];
                                    number_of_moves_kept += (!source.assigned.is_set() && source.preferred_reg == r) as u32;
                                }
                                cost = self.adjusted_block_frequency(block) * 2.0;
                            }
                        }
                        split_cost += UseDefCost::new(if number_of_sites > CLOBBER_SITES_WITHOUT_LEAST_COST as usize { cost.max(least_cost_of_site) } else { cost });
                        if stops_split || number_of_moves_kept > 1 || min_split_cost < split_cost {
                            split_cost = invalid_split_cost;
                            break;
                        }
                    }
                    if !is_held || min_split_cost < split_cost {
                        continue;
                    }
                    min_split_cost = split_cost;
                    best_split_reg = r;
                    number_of_sites_of_best = number_of_sites;
                }
            }
            if min_split_cost >= split_cost_limit && best_split_reg_with_eviction.is_set() {
                min_split_cost = min_split_cost_with_eviction;
                best_split_reg = best_split_reg_with_eviction;
                number_of_sites_of_best = number_of_sites_of_best_with_eviction;
            }
            if min_split_cost >= split_cost_limit {
                return false;
            }
            debug_assert!(best_split_reg.is_set());
            if clobbers_that_read == ClobbersThatRead::AreSplitAround && !self.split_is_worth_its_size(tmp, min_split_cost, number_of_sites_of_best) {
                return false;
            }

            let mut hole_range = LiveRange::default();
            let mut last_hole = Interval::default();
            for conflict in self.conflicts(best_split_reg, tmp, width) {
                if !conflict.tmp.is_reg() {
                    continue;
                }
                debug_assert!(spans_stretches || conflict.interval.distance() == 1);
                let hole = Self::hole_around(conflict.interval);
                if last_hole.is_set() && hole.begin() <= last_hole.end() {
                    last_hole.union_with(hole);
                    continue;
                }
                if last_hole.is_set() {
                    hole_range.append(last_hole);
                }
                last_hole = hole;
            }
            if last_hole.is_set() {
                hole_range.append(last_hole);
            }
            if spans_stretches && hole_range.intervals().len() > 1 {
                let mut stretches = LiveRange::default();
                let mut stretch = Interval::default();
                let mut sites_in_stretch = 0u32;
                let mut live_index = 0usize;
                let live_intervals: Vec<Interval> = self.map[tmp].live_range.intervals().to_vec();
                let holes: Vec<Interval> = hole_range.intervals().to_vec();
                for hole in holes {
                    if sites_in_stretch != 0 {
                        let joins = (|| {
                            let block = self.find_block_containing_point(stretch.begin());
                            if hole.end() - 1 > self.position_of_tail(block) {
                                return false;
                            }
                            while live_index < live_intervals.len() && live_intervals[live_index].end() <= stretch.begin() {
                                live_index += 1;
                            }
                            if live_index == live_intervals.len() || live_intervals[live_index].begin() > stretch.begin() || live_intervals[live_index].end() < hole.end() {
                                return false;
                            }
                            let head = self.position_of_head(block);
                            let site = Self::inst_index(head, hole.begin());
                            let end = if clobbers_that_read == ClobbersThatRead::AreSplitAround { site + 1 } else { site };
                            for index in Self::inst_index(head, stretch.end() - 1) + 1..end {
                                let mut mentions_tmp = false;
                                self.code.block(block).at(index).for_each_tmp_fast_ref(|named| mentions_tmp |= named == tmp);
                                if mentions_tmp {
                                    return false;
                                }
                            }
                            true
                        })();
                        if joins {
                            stretch.union_with(hole);
                            sites_in_stretch += 1;
                            continue;
                        }
                        stretches.append(stretch);
                        if sites_in_stretch > 1 {
                            self.stats[bank as usize].counters.num_split_around_clobber_stretches += 1;
                            self.stats[bank as usize].counters.num_split_around_clobber_sites_in_stretches += sites_in_stretch as u64;
                        }
                    }
                    stretch = hole;
                    sites_in_stretch = 1;
                }
                stretches.append(stretch);
                if sites_in_stretch > 1 {
                    self.stats[bank as usize].counters.num_split_around_clobber_stretches += 1;
                    self.stats[bank as usize].counters.num_split_around_clobber_sites_in_stretches += sites_in_stretch as u64;
                }
                hole_range = stretches;
            }

            let new_range = LiveRange::subtract(&self.map[tmp].live_range, &hole_range);
            self.map[tmp].set_live_range(new_range);
            self.map[tmp].split_around_clobbers_metadata_index = self.around_clobbers_metadata.len() as u32;
            self.set_stage_and_enqueue(tmp, Stage::TryAllocate);

            let mut metadata = AroundClobbersSplitMetadata { original_tmp: tmp, splits: Vec::new() };
            for &hole in hole_range.intervals() {
                let block = self.find_block_containing_point(hole.begin());
                let freq = UseDefCost::new(2.0 * self.adjusted_block_frequency(block));
                debug_assert!(hole.begin() > self.position_of_head(block));
                let mut gap_interval = interval_union(hole, Interval::point(Self::point_at_offset(hole.begin(), PRE)));
                if spans_stretches {
                    gap_interval = Interval::new(Self::point_at_offset(hole.begin(), PRE), Self::point_at_offset(hole.end() - 1, POST) + 1);
                }
                let gap_tmp = self.add_split_tmp(tmp, freq, gap_interval);
                metadata.splits.push(AroundClobbersSplit { tmp: gap_tmp });
                self.number_of_gap_tmps[bank as usize] += 1;
                self.map[gap_tmp].spans_stretch = hole.distance() > 2;
                self.set_stage_and_enqueue(gap_tmp, Stage::TryAllocate);
            }
            self.around_clobbers_metadata.push(metadata);
            self.stats[bank as usize].counters.num_split_around_clobbers += 1;
            true
        }

        fn validate_fast_tmp_enumeration(inst: &Inst) {
            let mut fast: Vec<u32> = Vec::new();
            inst.for_each_tmp_fast_ref(|tmp| fast.push(tmp.internal_value()));
            let mut via_args: Vec<u32> = Vec::new();
            inst.for_each_arg_ref(|arg, _, _, _| arg.for_each_tmp_fast_ref(|tmp| via_args.push(tmp.internal_value())));
            fast.sort_unstable();
            fast.dedup();
            via_args.sort_unstable();
            via_args.dedup();
            assert!(fast == via_args, "{} {}", fast.len(), via_args.len());
        }

        fn list_of(gp_end: u32, value: u32) -> usize {
            let signed_value = value as i32;
            if signed_value > 0 {
                value as usize
            } else {
                (gp_end as i64 - signed_value as i64) as usize
            }
        }

        fn add_insts_to_use_def_lists(&mut self, mut ordinal: u32, ordinals_end: u32) {
            let gp_end = self.gp_use_def_lists_end;
            while ordinal < ordinals_end {
                let inst_point = ordinal * POINTS_PER_INST;
                for i in self.mentions.inst_first_mention[ordinal as usize]..self.mentions.inst_first_mention[ordinal as usize + 1] {
                    let value = self.mentions.tmps[i as usize];
                    if value == 0 || Tmp::tmp_for_internal_value(value).is_reg() {
                        continue;
                    }
                    let list = Self::list_of(gp_end, value);
                    let end = self.use_defs_end[list];
                    if end != self.first_use_def[list] && self.use_defs[end as usize - 1] == inst_point {
                        continue;
                    }
                    self.use_defs[end as usize] = inst_point;
                    self.use_defs_end[list] = end + 1;
                }
                ordinal += 1;
            }
        }

        fn ensure_use_def_lists(&mut self) {
            if self.has_use_def_lists {
                return;
            }
            self.has_use_def_lists = true;
            let number_of_insts = self.mentions.number_of_insts;
            let number_of_mentions = self.mentions.inst_first_mention[number_of_insts as usize];
            self.gp_use_def_lists_end = self.code.absolute_index_end(GP);
            let gp_end = self.gp_use_def_lists_end;
            let number_of_lists = (gp_end + self.code.absolute_index_end(FP)) as usize;
            self.first_use_def = vec![0; number_of_lists + 1];
            for i in 0..number_of_mentions as usize {
                let value = self.mentions.tmps[i];
                if value != 0 && !Tmp::tmp_for_internal_value(value).is_reg() {
                    self.first_use_def[Self::list_of(gp_end, value) + 1] += 1;
                }
            }
            for list in 0..number_of_lists {
                self.first_use_def[list + 1] += self.first_use_def[list];
            }
            self.use_defs = vec![0; self.first_use_def[number_of_lists] as usize];
            self.use_defs_end = self.first_use_def[..number_of_lists].to_vec();
            if self.large_insts.is_empty() {
                self.add_insts_to_use_def_lists(0, number_of_insts);
                return;
            }
            self.add_insts_and_mentions_in_large_insts(number_of_insts);
        }

        fn add_insts_and_mentions_in_large_insts(&mut self, number_of_insts: u32) {
            self.mentions_in_large_insts = vec![MentionInLargeInst::default(); self.use_defs.len()];
            let gp_end = self.gp_use_def_lists_end;
            let mut ordinal = 0u32;
            for large_inst in self.large_insts.clone() {
                self.add_insts_to_use_def_lists(ordinal, large_inst);
                let inst_point = large_inst * POINTS_PER_INST;
                let (block, index) = self.inst_at_ordinal(large_inst);
                let inst = self.code.block(block).at(index);
                let mut found: Vec<(Tmp, MentionInLargeInst)> = Vec::new();
                inst.for_each_arg_index(&mut |arg_index, role, bank, width| {
                    let mut arg = inst.args[arg_index];
                    let mut tmp_in_arg = 0u32;
                    arg.for_each_tmp(role, bank, width, |tmp, tmp_role, _, _| {
                        if !tmp.is_reg() {
                            found.push((*tmp, MentionInLargeInst::new(arg_index as u32, tmp_in_arg, tmp_role)));
                        }
                        tmp_in_arg += 1;
                    });
                });
                for (tmp, mention) in found {
                    let list = Self::list_of(gp_end, tmp.internal_value());
                    let end = self.use_defs_end[list];
                    if end != self.first_use_def[list] && self.use_defs[end as usize - 1] == inst_point {
                        self.mentions_in_large_insts[end as usize - 1].is_followed_by_others = true;
                        self.further_mentions_in_large_insts.push((end - 1, mention));
                        continue;
                    }
                    self.use_defs[end as usize] = inst_point;
                    self.mentions_in_large_insts[end as usize] = mention;
                    self.use_defs_end[list] = end + 1;
                }
                ordinal = large_inst + 1;
            }
            self.add_insts_to_use_def_lists(ordinal, number_of_insts);
            self.further_mentions_in_large_insts.sort_by_key(|entry| entry.0);
        }

        fn mentions_in_large_insts_of(&self, tmp: Tmp) -> Option<usize> {
            if self.mentions_in_large_insts.is_empty() {
                return None;
            }
            let list = self.use_def_list_index(tmp)?;
            Some(self.first_use_def[list] as usize)
        }

        fn is_large_inst(inst: &Inst) -> bool {
            inst.args.len() > MAX_ARGS_WALKED_TO_FIND_TMP as usize && inst.kind.opcode == Opcode::Patch
        }

        fn for_each_mention(&mut self, tmp: Tmp, inst_point: Point, block: BlockId, inst_index: usize, mut func: impl FnMut(&mut Tmp, Role)) {
            if Self::is_large_inst(self.code.block(block).at(inst_index)) && self.for_each_mention_in_large_inst(tmp, inst_point, block, inst_index, &mut func) {
                return;
            }
            self.code.block_mut(block).at_mut(inst_index).for_each_tmp(|mentioned, role, _, _| {
                if *mentioned == tmp {
                    func(mentioned, role);
                }
            });
        }

        fn for_each_mention_in_large_inst(&mut self, tmp: Tmp, inst_point: Point, block: BlockId, inst_index: usize, func: &mut dyn FnMut(&mut Tmp, Role)) -> bool {
            let listed = if self.map[tmp].split_from.is_set() { self.map[tmp].split_from } else { tmp };
            if self.mentions_in_large_insts.is_empty() {
                return false;
            }
            let Some(list) = self.use_def_list_index(listed) else {
                return false;
            };
            let first = self.first_use_def[list] as usize;
            let use_defs = &self.use_defs[first..self.use_defs_end[list] as usize];
            let at = use_defs.partition_point(|&p| p < inst_point);
            if at == use_defs.len() || use_defs[at] != inst_point {
                return false;
            }
            let index = first + at;
            if !self.mentions_in_large_insts[index].is_known {
                return false;
            }
            let mut mentions = vec![self.mentions_in_large_insts[index]];
            if self.mentions_in_large_insts[index].is_followed_by_others {
                let start = self.further_mentions_in_large_insts.partition_point(|entry| (entry.0 as usize) < index);
                let mut further = start;
                while further < self.further_mentions_in_large_insts.len() && self.further_mentions_in_large_insts[further].0 as usize == index {
                    mentions.push(self.further_mentions_in_large_insts[further].1);
                    further += 1;
                }
            }
            let inst = self.code.block_mut(block).at_mut(inst_index);
            for mention in mentions {
                let mut mentioned = mention.tmp_in(inst);
                if mentioned.is_set() && mentioned == tmp {
                    func(&mut mentioned, mention.role());
                    if mentioned != tmp {
                        mention.set_tmp_in(inst, mentioned);
                    }
                }
            }
            true
        }

        fn use_defs_of(&self, tmp: Tmp) -> &[Point] {
            debug_assert!(self.has_use_def_lists && !tmp.is_reg());
            match self.use_def_list_index(tmp) {
                Some(list) => &self.use_defs[self.first_use_def[list] as usize..self.use_defs_end[list] as usize],
                None => match self.new_tmp_use_def_lists.get(&tmp) {
                    Some(list) => list.use_defs(),
                    None => &[],
                },
            }
        }

        fn for_each_use_def_within(&self, tmp: Tmp, interval: Interval, cursor: &mut usize, mut func: impl FnMut(Point, BlockId, usize)) -> Interval {
            let use_defs = self.use_defs_of(tmp);
            let start = Self::point_at_offset(interval.begin(), PRE);
            let end = interval.end();
            let mut i = *cursor;
            while i < use_defs.len() {
                if start <= use_defs[i] {
                    break;
                }
                i += 1;
            }
            if i == use_defs.len() || end <= use_defs[i] {
                *cursor = i;
                return Interval::default();
            }
            let block = self.find_block_containing_point(use_defs[i]);
            let head = self.position_of_head(block);
            let last = self.position_of_tail(block).min(end - 1);
            loop {
                func(use_defs[i], block, Self::inst_index(head, use_defs[i]));
                i += 1;
                if !(i < use_defs.len() && use_defs[i] <= last) {
                    break;
                }
            }
            *cursor = i - 1;
            Interval::new(last + 1, end)
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ClusterReach {
        WithinBlock,
        OverBlocks,
    }

    #[derive(Clone, Copy)]
    struct MentionSite {
        block: BlockId,
        inst_index: usize,
        mention: MentionInLargeInst,
    }

    #[derive(Clone, Copy)]
    struct ClusterGroup {
        block: Option<BlockId>,
        cluster: Interval,
        first_def_point: Point,
        last_def_point: Point,
        ptrs_end: u32,
        cold_use_ptrs_end: u32,
        points_end: u32,
        root: u32,
        number_of_ptrs_in_cluster: u32,
        number_of_groups_in_cluster: u32,
        weight: f32,
        is_live_in: bool,
        cluster_tmp: Tmp,
    }

    impl Default for ClusterGroup {
        fn default() -> ClusterGroup {
            ClusterGroup {
                block: None,
                cluster: Interval::default(),
                first_def_point: 0,
                last_def_point: 0,
                ptrs_end: 0,
                cold_use_ptrs_end: 0,
                points_end: 0,
                root: 0,
                number_of_ptrs_in_cluster: 0,
                number_of_groups_in_cluster: 1,
                weight: 0.0,
                is_live_in: false,
                cluster_tmp: Tmp::none(),
            }
        }
    }

    #[derive(Default)]
    struct ClusterMentions {
        ptrs: Vec<MentionSite>,
        cold_use_ptrs: Vec<(MentionSite, Point)>,
        points: Vec<Point>,
    }

    struct SetOfOrdinals {
        list: Vec<u32>,
        bits: BitVector,
        number_of_insts: u32,
        has_bits: bool,
    }

    impl SetOfOrdinals {
        fn new(number_of_insts: u32) -> SetOfOrdinals {
            SetOfOrdinals { list: Vec::new(), bits: BitVector::default(), number_of_insts, has_bits: false }
        }

        fn add(&mut self, ordinal: u32) {
            if self.has_bits {
                self.bits.quick_set(ordinal as usize);
                return;
            }
            self.list.push(ordinal);
            if self.list.len() as u32 >= self.number_of_insts / 8 {
                self.has_bits = true;
                self.bits.ensure_size(self.number_of_insts as usize);
                for &ordinal in &self.list {
                    self.bits.quick_set(ordinal as usize);
                }
                self.list.clear();
            }
        }

        fn take_in_order(mut self) -> Vec<u32> {
            if self.has_bits {
                for ordinal in 0..self.number_of_insts {
                    if self.bits.quick_get(ordinal as usize) {
                        self.list.push(ordinal);
                    }
                }
                return self.list;
            }
            self.list.sort_unstable();
            self.list.dedup();
            self.list
        }
    }

    fn canonical_width(width: Width) -> Width {
        width.max(Width::W32)
    }

    impl<'a> GreedyAllocator<'a> {
        fn mention_sites(&mut self, tmp: Tmp, inst_point: Point, block: BlockId, inst_index: usize) -> Vec<MentionInLargeInst> {
            let inst = self.code.block(block).at(inst_index);
            if Self::is_large_inst(inst) && !self.mentions_in_large_insts.is_empty() {
                let listed = if self.map[tmp].split_from.is_set() { self.map[tmp].split_from } else { tmp };
                if let Some(list) = self.use_def_list_index(listed) {
                    let first = self.first_use_def[list] as usize;
                    let use_defs = &self.use_defs[first..self.use_defs_end[list] as usize];
                    let at = use_defs.partition_point(|&p| p < inst_point);
                    if at != use_defs.len() && use_defs[at] == inst_point && self.mentions_in_large_insts[first + at].is_known {
                        let index = first + at;
                        let mut candidates = vec![self.mentions_in_large_insts[index]];
                        if candidates[0].is_followed_by_others {
                            let mut further = self.further_mentions_in_large_insts.partition_point(|entry| (entry.0 as usize) < index);
                            while further < self.further_mentions_in_large_insts.len() && self.further_mentions_in_large_insts[further].0 as usize == index {
                                candidates.push(self.further_mentions_in_large_insts[further].1);
                                further += 1;
                            }
                        }
                        return candidates.into_iter().filter(|mention| mention.tmp_in(inst) == tmp).collect();
                    }
                }
            }
            let mut result = Vec::new();
            inst.for_each_arg_index(&mut |arg_index, role, bank, width| {
                let mut arg = inst.args[arg_index];
                let mut tmp_in_arg = 0u32;
                arg.for_each_tmp(role, bank, width, |mentioned, tmp_role, _, _| {
                    if *mentioned == tmp {
                        result.push(MentionInLargeInst::new(arg_index as u32, tmp_in_arg, tmp_role));
                    }
                    tmp_in_arg += 1;
                });
            });
            result
        }

        fn set_mention(&mut self, site: MentionSite, tmp: Tmp) {
            let inst = self.code.block_mut(site.block).at_mut(site.inst_index);
            site.mention.set_tmp_in(inst, tmp);
        }

        fn collect_cluster_groups(&mut self, tmp: Tmp, mentions: &mut ClusterMentions) -> Vec<ClusterGroup> {
            let mut groups: Vec<ClusterGroup> = Vec::new();
            let mut cursor = 0usize;
            let use_defs: Vec<Point> = self.use_defs_of(tmp).to_vec();
            let large_base = self.mentions_in_large_insts_of(tmp);
            let intervals: Vec<Interval> = self.map[tmp].live_range.intervals().to_vec();
            for interval in intervals {
                let mut remaining = interval;
                loop {
                    if let Some(base) = large_base {
                        let start = Self::point_at_offset(remaining.begin(), PRE);
                        let mut first = cursor;
                        while first < use_defs.len() && use_defs[first] < start {
                            first += 1;
                        }
                        let skips = (|| {
                            if first == use_defs.len() || remaining.end() <= use_defs[first] || !self.mentions_in_large_insts[base + first].is_only_cold_use() {
                                return None;
                            }
                            let last = self.position_of_tail(self.find_block_containing_point(use_defs[first])).min(remaining.end() - 1);
                            let mut next = first + 1;
                            while next < use_defs.len() && use_defs[next] <= last && self.mentions_in_large_insts[base + next].is_only_cold_use() {
                                next += 1;
                            }
                            if next < use_defs.len() && use_defs[next] <= last {
                                return None;
                            }
                            Some((next - 1, Interval::new(last + 1, remaining.end())))
                        })();
                        if let Some((new_cursor, new_remaining)) = skips {
                            cursor = new_cursor;
                            remaining = new_remaining;
                            if !remaining.is_set() || remaining.begin() >= remaining.end() {
                                break;
                            }
                            continue;
                        }
                    }
                    let mut group = ClusterGroup::default();
                    let mut visits: Vec<(Point, BlockId, usize)> = Vec::new();
                    remaining = self.for_each_use_def_within(tmp, remaining, &mut cursor, |point, block, inst_index| visits.push((point, block, inst_index)));
                    for (point, block, inst_index) in visits {
                        for mention in self.mention_sites(tmp, point, block, inst_index) {
                            let role = mention.role();
                            let early = point + EARLY;
                            let timing_interval = Self::interval_for_timing(early, timing(role));
                            let site = MentionSite { block, inst_index, mention };
                            if is_cold_use(role) {
                                mentions.cold_use_ptrs.push((site, timing_interval.begin()));
                                continue;
                            }
                            mentions.ptrs.push(site);
                            mentions.points.push(point);
                            if is_any_def(role) {
                                if group.first_def_point == 0 {
                                    group.first_def_point = early;
                                }
                                group.last_def_point = early;
                            }
                            group.cluster = if group.cluster.is_set() { interval_union(group.cluster, timing_interval) } else { timing_interval };
                            group.block = Some(block);
                        }
                    }
                    if let Some(block) = group.block {
                        group.is_live_in = interval.contains(Self::point_at_offset(group.cluster.begin(), PRE));
                        group.ptrs_end = mentions.ptrs.len() as u32;
                        group.cold_use_ptrs_end = mentions.cold_use_ptrs.len() as u32;
                        group.points_end = mentions.points.len() as u32;
                        group.root = groups.len() as u32;
                        group.number_of_ptrs_in_cluster = mentions.ptrs.len() as u32 - groups.last().map_or(0, |last| last.ptrs_end);
                        group.weight = group.number_of_ptrs_in_cluster as f32 * self.adjusted_block_frequency(block);
                        groups.push(group);
                    } else {
                        let keep = groups.last().map_or(0, |last| last.cold_use_ptrs_end) as usize;
                        mentions.cold_use_ptrs.truncate(keep);
                    }
                    if !remaining.is_set() {
                        break;
                    }
                }
            }
            groups
        }

        fn join_cluster_groups(&mut self, tmp: Tmp, groups: &mut [ClusterGroup], pieces: &mut [Vec<Interval>]) {
            let regs_clobbered_at_calls = self.regs_clobbered_at_calls(tmp.bank());
            if regs_clobbered_at_calls == 0 {
                return;
            }
            for i in 0..groups.len() {
                let group = groups[i];
                let block = group.block.unwrap();
                if group.last_def_point != 0 || !group.is_live_in || (i != 0 && groups[i - 1].block == group.block) {
                    continue;
                }
                let mut path_intervals: Vec<Interval> = vec![Interval::new(self.position_of_head(block), group.cluster.end())];
                let mut seen: Vec<BlockId> = vec![block];
                let mut paths_root = i as u32;
                let mut is_open = true;
                let mut next = 0usize;
                while is_open && next < seen.len() {
                    let current = seen[next];
                    next += 1;
                    is_open = self.code.block(current).num_predecessors() != 0;
                    let predecessors = self.code.block(current).predecessors.clone();
                    for predecessor in predecessors {
                        let predecessor_index = self.code.block(predecessor).index();
                        if predecessor_index >= self.code.block(current).index() {
                            is_open = false;
                            break;
                        }
                        if seen.contains(&predecessor) {
                            continue;
                        }
                        let candidate = groups[..i].partition_point(|other| self.code.block(other.block.unwrap()).index() <= predecessor_index);
                        if candidate != 0 && groups[candidate - 1].block == Some(predecessor) {
                            let above = groups[candidate - 1];
                            if (paths_root != i as u32 && paths_root != above.root) || self.occupancy.has_point_clobbering_all(regs_clobbered_at_calls, above.cluster) {
                                is_open = false;
                                break;
                            }
                            paths_root = above.root;
                            path_intervals.push(Interval::new(above.cluster.end() - 1, self.position_of_tail(predecessor) + 1));
                            continue;
                        }
                        if seen.len() > MAX_BLOCKS_ON_CLUSTER_PATHS as usize {
                            is_open = false;
                            break;
                        }
                        path_intervals.push(Interval::new(self.position_of_head(predecessor), self.position_of_tail(predecessor) + 1));
                        seen.push(predecessor);
                    }
                }
                if !is_open || paths_root == i as u32 {
                    continue;
                }
                for &interval in &path_intervals {
                    let intervals = self.map[tmp].live_range.intervals();
                    let live = intervals.partition_point(|candidate| candidate.end() <= interval.begin());
                    let is_live_throughout = live != intervals.len() && intervals[live].begin() <= interval.begin() && interval.end() <= intervals[live].end();
                    is_open &= is_live_throughout && !self.occupancy.has_point_clobbering_all(regs_clobbered_at_calls, interval);
                }
                if !is_open {
                    continue;
                }
                let root = groups[paths_root as usize];
                let root_block = root.block.unwrap();
                if self.split_policy.keeps_unused_tmps_on_stack_through_loops
                    && root.number_of_ptrs_in_cluster == 1
                    && self.adjusted_block_frequency(block) * (self.split_policy.split_multiplier as f32) < self.adjusted_block_frequency(root_block)
                    && !self.needs_register_in(tmp, self.code.block(root_block).at(Self::inst_index(self.position_of_head(root_block), root.cluster.begin())))
                {
                    continue;
                }
                groups[i].root = paths_root;
                let root = &mut groups[paths_root as usize];
                root.number_of_ptrs_in_cluster += group.number_of_ptrs_in_cluster;
                root.number_of_groups_in_cluster += 1;
                root.weight += group.weight;
                pieces[paths_root as usize].extend_from_slice(&path_intervals);
            }
        }

        fn try_split_into_clusters(&mut self, tmp: Tmp, reach: ClusterReach) -> bool {
            let bank = tmp.bank() as usize;
            let is_second_split = self.map[tmp].is_cluster_over_blocks;
            let mut mentions = ClusterMentions::default();
            let mut groups = self.collect_cluster_groups(tmp, &mut mentions);
            let mut pieces: Vec<Vec<Interval>> = groups.iter().map(|group| vec![group.cluster]).collect();
            if reach == ClusterReach::OverBlocks {
                self.join_cluster_groups(tmp, &mut groups, &mut pieces);
            }
            let mut metadata: Option<IntraBlockSplitMetadata> = None;
            for i in 0..groups.len() {
                if groups[i].root != i as u32 || groups[i].number_of_ptrs_in_cluster < 2 {
                    continue;
                }
                if metadata.is_none() {
                    metadata = Some(IntraBlockSplitMetadata { original_tmp: tmp, splits: Vec::new() });
                }
                if groups[i].is_live_in {
                    pieces[i][0].union_with(Interval::point(Self::point_at_offset(groups[i].cluster.begin(), PRE)));
                }
                if groups[i].last_def_point != 0 {
                    pieces[i][0].union_with(Interval::point(Self::point_at_offset(groups[i].last_def_point, POST)));
                }
                Self::sort_by_begin(&mut pieces[i]);
                let cluster_tmp = self.add_split_tmp(tmp, UseDefCost::new(groups[i].weight), Interval::default());
                let mut current = pieces[i][0];
                let mut range = LiveRange::default();
                for &interval in &pieces[i] {
                    if interval.begin() <= current.end() {
                        current.union_with(interval);
                        continue;
                    }
                    range.append(current);
                    current = interval;
                }
                range.append(current);
                let cluster_data = &mut self.map[cluster_tmp];
                cluster_data.live_range = range;
                cluster_data.is_cluster_over_blocks = groups[i].number_of_groups_in_cluster > 1;
                groups[i].cluster_tmp = cluster_tmp;
                self.stats[bank].counters.num_split_intra_block_cluster_tmps += 1;
                metadata.as_mut().unwrap().splits.push(IntraBlockSplit { tmp: cluster_tmp, last_def_point: groups[i].last_def_point });
            }
            let Some(metadata) = metadata else {
                self.stats[bank].counters.num_split_intra_block_no_cluster += 1;
                return false;
            };
            self.intra_block_metadata.push(metadata);
            let ignores_cold_uses = self.code.proc().policy().validation.ignores_cold_uses_of_cross_block_clusters;
            for i in 0..groups.len() {
                let cluster_tmp = groups[groups[i].root as usize].cluster_tmp;
                if !cluster_tmp.is_set() {
                    continue;
                }
                let ptrs_begin = if i != 0 { groups[i - 1].ptrs_end } else { 0 } as usize;
                for k in ptrs_begin..groups[i].ptrs_end as usize {
                    self.set_mention(mentions.ptrs[k], cluster_tmp);
                }
                let mut cold_use_points_in_cluster: Vec<Point> = Vec::new();
                let cold_begin = if i != 0 { groups[i - 1].cold_use_ptrs_end } else { 0 } as usize;
                for k in cold_begin..groups[i].cold_use_ptrs_end as usize {
                    let (site, point) = mentions.cold_use_ptrs[k];
                    if !self.map[cluster_tmp].live_range.contains(point) {
                        continue;
                    }
                    self.set_mention(site, cluster_tmp);
                    self.map[cluster_tmp].has_cold_use = true;
                    let cold_use_point = Self::point_at_offset(point, PRE);
                    if !ignores_cold_uses {
                        cold_use_points_in_cluster.push(cold_use_point);
                    }
                    if is_second_split {
                        self.stats[bank].counters.num_cold_uses_kept_through_second_split += 1;
                        self.code.proc_mut().count("ColdUsesKeptThroughSecondSplit");
                        let root = groups[groups[i].root as usize];
                        if root.first_def_point != 0
                            && Self::point_at_offset(root.first_def_point, PRE) < cold_use_point
                            && cold_use_point <= Self::point_at_offset(root.last_def_point, PRE)
                        {
                            self.stats[bank].counters.num_cold_uses_kept_through_second_split_between_defs += 1;
                            self.code.proc_mut().count("ColdUsesKeptThroughSecondSplitBetweenDefs");
                        }
                    }
                }
                if self.map[cluster_tmp].is_cluster_over_blocks {
                    let list = self.new_tmp_use_def_lists.entry(cluster_tmp).or_default();
                    let mut next_cold_use = 0usize;
                    let points_begin = if i != 0 { groups[i - 1].points_end } else { 0 } as usize;
                    for k in points_begin..groups[i].points_end as usize {
                        while next_cold_use < cold_use_points_in_cluster.len() && cold_use_points_in_cluster[next_cold_use] < mentions.points[k] {
                            list.add(cold_use_points_in_cluster[next_cold_use]);
                            next_cold_use += 1;
                        }
                        list.add(mentions.points[k]);
                    }
                    while next_cold_use < cold_use_points_in_cluster.len() {
                        list.add(cold_use_points_in_cluster[next_cold_use]);
                        next_cold_use += 1;
                    }
                }
            }
            for group in &groups {
                if group.cluster_tmp.is_set() {
                    self.set_stage_and_enqueue(group.cluster_tmp, Stage::TryAllocate);
                }
            }
            self.spill(tmp);
            self.stats[bank].counters.num_split_intra_block += 1;
            true
        }

        fn try_split_intra_block(&mut self, tmp: Tmp) -> bool {
            let data = &self.map[tmp];
            if data.split_around_clobbers_metadata_index != 0 || data.spans_stretch {
                return false;
            }
            if self.is_const_def(tmp) {
                return false;
            }
            if self.is_live_range_block_local(&self.map[tmp].live_range) {
                return false;
            }
            self.ensure_use_def_lists();
            let data = &self.map[tmp];
            let reach = if self.split_policy.splits_into_clusters_over_blocks && !data.is_cluster_over_blocks && !data.is_on_stack_in_some_blocks {
                ClusterReach::OverBlocks
            } else {
                ClusterReach::WithinBlock
            };
            self.try_split_into_clusters(tmp, reach)
        }

        fn stack_slot_minimum_width(width: Width) -> u32 {
            if width <= Width::W32 {
                return 4;
            }
            if width <= Width::W64 {
                return 8;
            }
            debug_assert!(width == Width::W128);
            16
        }

        fn spill(&mut self, tmp: Tmp) {
            assert!(self.map[tmp].spill_cost() != UNSPILLABLE_COST);
            debug_assert!(!self.map[tmp].assigned.is_set());
            self.map[tmp].stage = Stage::Spilled;
            self.newly_spilled_tmps.push(tmp);
            self.stats[tmp.bank() as usize].counters.num_spilled_tmps += 1;
            let metadata_index = self.map[tmp].split_around_clobbers_metadata_index as usize;
            if metadata_index != 0 {
                debug_assert!(self.around_clobbers_metadata[metadata_index].original_tmp == tmp);
                let gap_tmps: Vec<Tmp> = self.around_clobbers_metadata[metadata_index].splits.iter().map(|split| split.tmp).collect();
                for gap_tmp in gap_tmps {
                    let reg = self.map[gap_tmp].assigned;
                    if reg.is_set() {
                        self.evict(gap_tmp, reg);
                    }
                    self.map[gap_tmp].stage = Stage::Replaced;
                }
            }
            self.needs_emit_spill_code = true;
            self.map[tmp].validate();
        }

        fn queue_contains_only_spills(&self) -> bool {
            if self.queue.iter().any(|entry| entry.stage() != Stage::Spill) {
                return false;
            }
            self.queue_at_start[self.next_in_queue_at_start..].iter().all(|entry| entry.stage() == Stage::Spill)
        }

        fn move_opcode(&self, tmp: Tmp) -> Opcode {
            match Self::stack_slot_minimum_width(self.tmp_width.required_width(tmp)) {
                4 => {
                    if tmp.bank() == GP {
                        Opcode::Move32
                    } else {
                        Opcode::MoveFloat
                    }
                }
                8 => {
                    if tmp.bank() == GP {
                        Opcode::Move
                    } else {
                        Opcode::MoveDouble
                    }
                }
                16 => {
                    debug_assert!(tmp.bank() == FP);
                    Opcode::MoveVector
                }
                _ => unreachable!(),
            }
        }

        fn emit_spill_code_and_enqueue_new_tmps(&mut self, bank: Bank) {
            self.ensure_use_def_lists();
            let mut newly_spilled = std::mem::take(&mut self.newly_spilled_tmps);
            newly_spilled.sort_by_key(|tmp| tmp.tmp_index_for_bank(bank));
            let mut mentioning_insts = SetOfOrdinals::new(self.mentions.number_of_insts);
            for &tmp in &newly_spilled {
                debug_assert!(tmp.bank() == bank);
                if self.map[tmp].stage != Stage::Spilled {
                    continue;
                }
                self.ensure_spill_slot_table_entry(tmp);
                let table_index = self.map[tmp].spill_slot_table_index as usize;
                if self.spill_slot_table[table_index].is_none() {
                    let size = Self::stack_slot_minimum_width(self.tmp_width.required_width(tmp));
                    self.spill_slot_table[table_index] = Some(self.code.add_stack_slot(size as u64, StackSlotKind::Spill));
                    self.stats[bank as usize].counters.num_spill_stack_slots += 1;
                }
                debug_assert!(self.spill_slot(tmp).is_some());
                let split_from = self.map[tmp].split_from;
                if !split_from.is_set() {
                    for &point in self.use_defs_of(tmp) {
                        mentioning_insts.add(point / POINTS_PER_INST);
                    }
                    continue;
                }
                let use_defs = self.use_defs_of(split_from);
                let mut iterator = 0usize;
                for interval in self.map[tmp].live_range.intervals() {
                    let start = Self::point_at_offset(interval.begin(), PRE);
                    iterator += use_defs[iterator..].partition_point(|&p| p < start);
                    while iterator < use_defs.len() && use_defs[iterator] < interval.end() {
                        mentioning_insts.add(use_defs[iterator] / POINTS_PER_INST);
                        iterator += 1;
                    }
                }
            }
            newly_spilled.clear();
            self.newly_spilled_tmps = newly_spilled;

            let features = self.code.target_features();
            for ordinal in mentioning_insts.take_in_order() {
                let block = self.code.at(self.inst_block_index[ordinal as usize] as usize).unwrap();
                let position_of_head = self.position_of_head(block);
                let inst_index = (ordinal - position_of_head / POINTS_PER_INST) as usize;
                let mut inst = self.code.block(block).at(inst_index).clone();

                let mut may_mention_spilled_tmp = false;
                inst.for_each_tmp_fast_ref(|tmp| {
                    if !may_mention_spilled_tmp && tmp.bank() == bank && !tmp.is_reg() && self.spill_slot(tmp).is_some() {
                        may_mention_spilled_tmp = true;
                    }
                });
                if !may_mention_spilled_tmp {
                    continue;
                }
                let index_of_early = Self::position_of_early(position_of_head, inst_index);
                let mut use_move32_if_did_spill = false;
                let mut did_spill = false;
                let mut need_scratch = false;
                let mut scratch_for_tmp = Tmp::none();
                if bank == GP && inst.kind.opcode == Opcode::Move {
                    let (src, dst) = (inst.args[0], inst.args[1]);
                    if dst.is_tmp() && !dst.is_reg() && self.spill_slot(dst.tmp()).is_some() {
                        use_move32_if_did_spill = self.code.stack_slot(self.spill_slot(dst.tmp()).unwrap()).byte_size() == 4;
                    } else if src.is_tmp() && !src.is_reg() && self.spill_slot(src.tmp()).is_some() {
                        use_move32_if_did_spill = self.code.stack_slot(self.spill_slot(src.tmp()).unwrap()).byte_size() == 4;
                    }
                }
                let maybe_coalescable = self.may_be_coalescable(&inst);

                let mut arg_roles: Vec<(usize, Role, Bank, Width)> = Vec::new();
                inst.for_each_arg_index(&mut |i, role, b, w| arg_roles.push((i, role, b, w)));
                for (arg_index, role, arg_bank, width) in arg_roles {
                    let arg = inst.args[arg_index];
                    if !arg.is_tmp() || arg_bank != bank || arg.is_reg() {
                        continue;
                    }
                    let Some(spilled) = self.spill_slot(arg.tmp()) else {
                        continue;
                    };
                    let mut need_scratch_if_spilled_in_place = false;
                    if !self.admits_stack(&inst, arg_index) {
                        match inst.kind.opcode {
                            Opcode::Move | Opcode::Move32 | Opcode::MoveDouble | Opcode::MoveFloat | Opcode::MoveVector => {
                                let other_arg = inst.args[arg_index ^ 1];
                                if inst.args.len() == 2 && other_arg.is_stack() && self.code.stack_slot(other_arg.stack_slot()).is_spill() {
                                    need_scratch_if_spilled_in_place = true;
                                } else {
                                    continue;
                                }
                            }
                            _ => continue,
                        }
                    }
                    let tmp_index = arg.tmp().absolute_index();
                    debug_assert!(!is_cold_use(role) || self.map[arg.tmp()].has_cold_use);
                    if !is_cold_use(role) && self.is_const_def(arg.tmp()) {
                        if bank == GP && self.use_counts.is_const_def(bank, tmp_index) {
                            let value = self.use_counts.gp_constant(tmp_index);
                            let old_arg = inst.args[arg_index];
                            inst.args[arg_index] = if Arg::is_valid_imm_form(value) { Arg::imm(value) } else { Arg::big_imm(value) };
                            if inst.kind.opcode == Opcode::Shuffle && arg_index % 3 == 0 {
                                self.stats[bank as usize].counters.num_rematerialize_const += 1;
                                continue;
                            }
                            let kinds: Vec<ArgKind> = inst.args.iter().map(|a| a.kind()).collect();
                            let is_in_extended_form = (kinds.len() == 2 || kinds.len() == 3) && is_extended_form(inst.kind.opcode, &kinds);
                            if inst.is_valid_form(features) && (self.uses_extended_forms || !is_in_extended_form) {
                                self.stats[bank as usize].counters.num_rematerialize_const += 1;
                                continue;
                            }
                            inst.args[arg_index] = old_arg;
                        }
                        continue;
                    }
                    let spilled_arg = Arg::stack_id(spilled, true, 0);
                    if is_zdef(role) && bytes_for_width(width) < self.code.stack_slot(spilled).byte_size() {
                        debug_assert!(!maybe_coalescable || arg_index == 1);
                        if !maybe_coalescable || spilled_arg != inst.args[0] {
                            self.stats[bank as usize].counters.num_in_place_spill_give_up_spill_width += 1;
                            continue;
                        }
                    }
                    let size = if use_move32_if_did_spill { 4 } else { bytes_for_width(width) };
                    self.code.stack_slot_mut(spilled).ensure_size(size as u64);
                    did_spill = true;
                    if need_scratch_if_spilled_in_place {
                        need_scratch = true;
                        scratch_for_tmp = arg.tmp();
                    }
                    inst.args[arg_index] = spilled_arg;
                    self.stats[bank as usize].counters.num_in_place_spill += 1;
                }

                if did_spill && use_move32_if_did_spill {
                    inst.kind.opcode = Opcode::Move32;
                }

                if need_scratch {
                    debug_assert!(scratch_for_tmp.is_set());
                    if maybe_coalescable && inst.args[0] == inst.args[1] {
                        self.stats[bank as usize].counters.num_coalesced_stack_slot_moves += 1;
                        *self.code.block_mut(block).at_mut(inst_index) = Inst::default();
                        continue;
                    }
                    let tmp = self.add_spill_tmp_with_interval(scratch_for_tmp, Self::interval_for_spill(index_of_early, Role::Scratch));
                    debug_assert!(inst.args.len() == 2);
                    inst.args.push(Arg::tmp_arg(tmp));
                    self.stats[bank as usize].counters.num_move_spill_spill_insts += 1;
                    let origin = inst.origin;
                    *self.code.block_mut(block).at_mut(inst_index) = inst;
                    self.insert_inst(block, inst_index, InsertionPhase::SpillMoveFrom as u32, Inst::new(Opcode::Padding, origin, &[]));
                    continue;
                }

                let mut do_kill_inst = false;
                let mut tmp_roles: Vec<(usize, Role)> = Vec::new();
                {
                    let mut position = 0usize;
                    inst.for_each_tmp_ref(|tmp, role, tmp_bank, _| {
                        if !tmp.is_reg() && tmp_bank == bank {
                            tmp_roles.push((position, role));
                        }
                        position += 1;
                    });
                }
                let mut replacements: Vec<(usize, Tmp)> = Vec::new();
                {
                    let mut position = 0usize;
                    let mut snapshot: Vec<Tmp> = Vec::new();
                    inst.for_each_tmp_ref(|tmp, _, _, _| {
                        snapshot.push(tmp);
                        position += 1;
                    });
                    for &(position, role) in &tmp_roles {
                        let original_tmp = snapshot[position];
                        let Some(spilled) = self.spill_slot(original_tmp) else {
                            continue;
                        };
                        let mv = self.move_opcode(original_tmp);
                        let tmp_index = original_tmp.absolute_index();
                        let can_rematerialize_constant = self.use_counts.is_const_def(bank, tmp_index);
                        let can_rematerialize_inst = !can_rematerialize_constant && self.remat_def(original_tmp).is_some();
                        let can_rematerialize_constant = can_rematerialize_constant || can_rematerialize_inst;
                        let can_kill_def = can_rematerialize_constant && !self.map[original_tmp].has_cold_use;
                        let mut tmp = original_tmp;
                        if is_any_use(role) || (!can_kill_def && is_any_def(role)) {
                            tmp = self.add_spill_tmp_with_interval(original_tmp, Self::interval_for_spill(index_of_early, role));
                            if self.code.proc().policy().validation.checks_spill_slots && is_any_def(role) && role != Role::Scratch {
                                let index = self.map[original_tmp].spill_slot_table_index;
                                self.map[tmp].spill_slot_table_index = index;
                            }
                            replacements.push((position, tmp));
                        }
                        if role == Role::Scratch {
                            continue;
                        }
                        let arg = Arg::stack_id(spilled, true, 0);
                        let origin = inst.origin;
                        if is_any_use(role) {
                            let rematerialized = can_rematerialize_constant && {
                                if can_rematerialize_inst {
                                    let remat = self.rematerialize_at(original_tmp, tmp, origin).unwrap();
                                    self.insert_inst(block, inst_index, InsertionPhase::SpillMoveFrom as u32, remat);
                                    self.stats[bank as usize].counters.num_rematerialize_inst += 1;
                                    true
                                } else if bank == GP {
                                    let value = self.use_counts.gp_constant(tmp_index);
                                    let imm = if Arg::is_valid_imm_form(value) && is_valid_form_static(features, Opcode::Move, &[ArgKind::Imm, ArgKind::Tmp]) {
                                        Arg::imm(value)
                                    } else {
                                        assert!(is_valid_form_static(features, Opcode::Move, &[ArgKind::BigImm, ArgKind::Tmp]));
                                        Arg::big_imm(value)
                                    };
                                    self.insert_inst(block, inst_index, InsertionPhase::SpillMoveFrom as u32, Inst::new(Opcode::Move, origin, &[imm, Arg::tmp_arg(tmp)]));
                                    self.stats[bank as usize].counters.num_rematerialize_const += 1;
                                    true
                                } else {
                                    let constant = self.use_counts.fp_constant(tmp_index);
                                    let const_width = self.use_counts.constant_width(tmp_index);
                                    let low = constant.u64x2[0] as i64;
                                    let (imm, const_move) = match const_width {
                                        Width::W32 => (if Arg::is_valid_fp_imm32_form(low) { Some(Arg::fp_imm32(low)) } else { None }, Opcode::MoveFloat),
                                        Width::W64 => (if Arg::is_valid_fp_imm64_form(low) { Some(Arg::fp_imm64(low)) } else { None }, Opcode::MoveDouble),
                                        Width::W128 => (if Arg::is_valid_fp_imm128_form(constant) { Some(Arg::fp_imm128(constant)) } else { None }, Opcode::MoveVector),
                                        _ => unreachable!(),
                                    };
                                    match imm {
                                        Some(imm) if is_valid_form_static(features, const_move, &[imm.kind(), ArgKind::Tmp]) => {
                                            self.insert_inst(block, inst_index, InsertionPhase::SpillMoveFrom as u32, Inst::new(const_move, origin, &[imm, Arg::tmp_arg(tmp)]));
                                            self.stats[bank as usize].counters.num_rematerialize_const += 1;
                                            true
                                        }
                                        _ => false,
                                    }
                                }
                            };
                            if !rematerialized {
                                self.insert_inst(block, inst_index, InsertionPhase::SpillMoveFrom as u32, Inst::new(mv, origin, &[arg, Arg::tmp_arg(tmp)]));
                                self.stats[bank as usize].counters.num_load_spill += 1;
                            }
                        }
                        if is_any_def(role) {
                            if can_kill_def {
                                do_kill_inst = true;
                            } else {
                                debug_assert!(!do_kill_inst);
                                if !self.leaves_out(MoveOmittedByRegisterAllocator::StoreAfterSpilledDefinition) {
                                    self.insert_inst(block, inst_index + 1, InsertionPhase::SpillMoveTo as u32, Inst::new(mv, origin, &[Arg::tmp_arg(tmp), arg]));
                                }
                                self.stats[bank as usize].counters.num_store_spill += 1;
                            }
                        }
                    }
                }
                if !replacements.is_empty() {
                    let mut position = 0usize;
                    let mut next = 0usize;
                    inst.for_each_tmp(|tmp, _, _, _| {
                        if next < replacements.len() && replacements[next].0 == position {
                            *tmp = replacements[next].1;
                            next += 1;
                        }
                        position += 1;
                    });
                }
                *self.code.block_mut(block).at_mut(inst_index) = if do_kill_inst { Inst::default() } else { inst };
            }

            if validates() {
                for b in self.code.blocks() {
                    for inst in &self.code.block(b).insts {
                        inst.for_each_tmp_fast_ref(|tmp| {
                            assert!(tmp.bank() != bank || tmp.is_reg() || self.spill_slot(tmp).is_none());
                        });
                    }
                }
            }
        }

        fn validate_moves_around_clobbers(&mut self) {
            let moves = &mut self.moves_around_clobbers;
            moves.sort_by_key(|m| (m.block_index, m.index, m.is_after_clobber));
            let mut failure_count = 0usize;
            let mut begin = 0usize;
            while begin < moves.len() {
                let mut end = begin + 1;
                while end < moves.len() && moves[end].block_index == moves[begin].block_index && moves[end].index == moves[begin].index && moves[end].is_after_clobber == moves[begin].is_after_clobber {
                    end += 1;
                }
                for i in begin..end {
                    for j in begin..end {
                        if i == j || !moves[i].source.is_set() || moves[i].source != moves[j].destination {
                            continue;
                        }
                        failure_count += 1;
                    }
                }
                begin = end;
            }
            if failure_count != 0 {
                panic!("greedy moves around clobbers overwrite each other: {} failures", failure_count);
            }
        }

        fn insert_fixup_code(&mut self) {
            for i in 1..self.around_clobbers_metadata.len() {
                self.insert_split_around_clobbers_fixup_code(i);
            }
            self.validate_moves_around_clobbers();
            for i in 0..self.intra_block_metadata.len() {
                self.insert_split_intra_block_fixup_code(i);
            }
            if self.split_policy.splits_around_loops {
                let mut loop_tmp_to_metadata_index: HashMap<Tmp, usize> = HashMap::default();
                for (index, metadata) in self.around_loop_metadata.iter().enumerate() {
                    loop_tmp_to_metadata_index.entry(metadata.loop_tmp).or_insert(index);
                }
                let mut loop_entry_fixups: Vec<(BlockId, Vec<ShufflePair>)> = Vec::new();
                let mut loop_exit_fixups: Vec<(BlockId, Vec<ShufflePair>)> = Vec::new();
                for i in 0..self.around_loop_metadata.len() {
                    self.insert_split_around_loop_fixup_code(i, &loop_tmp_to_metadata_index, &mut loop_entry_fixups, &mut loop_exit_fixups);
                }
                if !loop_entry_fixups.is_empty() || !loop_exit_fixups.is_empty() {
                    self.code.proc_mut().set_uses_shuffle(true);
                }
                for (block, pairs) in loop_entry_fixups {
                    let index = self.code.block(block).size() - 1;
                    let origin = self.code.block(block).at(index).origin;
                    self.insert_inst(block, index, InsertionPhase::AroundLoopEntryFixup as u32, create_shuffle(origin, &pairs));
                }
                for (block, pairs) in loop_exit_fixups {
                    let origin = self.code.block(block).at(0).origin;
                    self.insert_inst(block, 0, InsertionPhase::AroundLoopExitFixup as u32, create_shuffle(origin, &pairs));
                }
            }
            let mut block_insertion_set = BlockInsertionSet::new();
            self.insert_moves_of_tmps_on_stack(&mut block_insertion_set);
            self.execute_insertions();
            if block_insertion_set.execute(self.code) {
                self.code.reset_reachability();
            }
        }

        fn insert_inst(&mut self, block: BlockId, index: usize, phase: u32, inst: Inst) {
            self.insertions.push(PhaseInsertion::new(index, phase, inst));
            self.insertion_block.push(self.code.block(block).index());
        }

        fn execute_insertions(&mut self) {
            if self.insertions.is_empty() {
                return;
            }
            let mut end_of_block = vec![0u32; self.code.size()];
            for &block_index in &self.insertion_block {
                end_of_block[block_index as usize] += 1;
            }
            let mut sum = 0u32;
            for end in end_of_block.iter_mut() {
                let count = *end;
                *end = sum;
                sum += count;
            }
            let mut order = vec![0usize; self.insertions.len()];
            for i in 0..self.insertions.len() {
                let slot = &mut end_of_block[self.insertion_block[i] as usize];
                order[*slot as usize] = i;
                *slot += 1;
            }
            let mut insertions: Vec<Option<PhaseInsertion>> = std::mem::take(&mut self.insertions).into_iter().map(Some).collect();
            let mut begin = 0usize;
            for block_index in 0..end_of_block.len() {
                let end = end_of_block[block_index] as usize;
                if begin == end {
                    continue;
                }
                if (end - begin) as u32 >= MIN_INSERTIONS_PER_BLOCK_TO_SORT {
                    order[begin..end].sort_by_key(|&i| {
                        let insertion = insertions[i].as_ref().unwrap();
                        (insertion.index(), insertion.phase())
                    });
                }
                let mut insertion_set = PhaseInsertionSet::new();
                while begin < end {
                    insertion_set.append_insertion(insertions[order[begin]].take().unwrap());
                    begin += 1;
                }
                let block = self.code.at(block_index).unwrap();
                insertion_set.execute(self.code.block_mut(block));
            }
            self.insertion_block.clear();
        }

        fn insert_split_around_clobbers_fixup_code(&mut self, metadata_index: usize) {
            let original_tmp = self.around_clobbers_metadata[metadata_index].original_tmp;
            debug_assert!(original_tmp.is_set());
            if self.map[original_tmp].stage == Stage::Spilled {
                self.stats[original_tmp.bank() as usize].counters.num_split_around_clobber_spilled += 1;
                return;
            }
            debug_assert!(self.assigned_reg(original_tmp).is_set());
            let gap_tmps: Vec<Tmp> = self.around_clobbers_metadata[metadata_index].splits.iter().map(|split| split.tmp).collect();
            for gap_tmp in gap_tmps {
                let intervals: Vec<Interval> = self.map[gap_tmp].live_range.intervals().to_vec();
                for interval in intervals {
                    debug_assert!(interval.distance() >= 2);
                    let last_point = interval.end() - 1;
                    let block = self.find_block_containing_point(last_point);
                    let head = self.position_of_head(block);
                    let inst_index = Self::inst_index(head, last_point);
                    let origin = self.code.block(block).at(inst_index).origin;
                    let spilled = self.spill_slot(gap_tmp);
                    let arg = match spilled {
                        Some(slot) => Arg::stack_id(slot, true, 0),
                        None => Arg::tmp_arg(gap_tmp),
                    };
                    let mv = self.move_opcode(gap_tmp);
                    let preceding_index = Self::inst_index(head, interval.begin());
                    if validates() {
                        let home = self.assigned_reg(original_tmp);
                        let away = if spilled.is_some() { Reg::default() } else { self.assigned_reg(gap_tmp) };
                        let block_index = self.code.block(block).index();
                        self.moves_around_clobbers.push(MoveAroundClobber { block_index, index: preceding_index as u32, is_after_clobber: false, source: home, destination: away });
                        self.moves_around_clobbers.push(MoveAroundClobber { block_index, index: inst_index as u32 + 1, is_after_clobber: true, source: away, destination: home });
                    }
                    if spilled.is_none() || !self.leaves_out(MoveOmittedByRegisterAllocator::StoreBeforeClobber) {
                        self.insert_inst(block, preceding_index, InsertionPhase::ClobberMoveFrom as u32, Inst::new(mv, origin, &[Arg::tmp_arg(original_tmp), arg]));
                    }
                    if spilled.is_none() || !self.leaves_out(MoveOmittedByRegisterAllocator::LoadAfterClobber) {
                        self.insert_inst(block, inst_index + 1, InsertionPhase::ClobberMoveTo as u32, Inst::new(mv, origin, &[arg, Arg::tmp_arg(original_tmp)]));
                    }
                    let counters = &mut self.stats[gap_tmp.bank() as usize].counters;
                    if spilled.is_some() {
                        counters.num_split_around_clobber_stack_moves += 2;
                    } else {
                        counters.num_split_around_clobber_register_moves += 2;
                    }
                }
            }
        }

        fn insert_split_intra_block_fixup_code(&mut self, metadata_index: usize) {
            let original_tmp = self.intra_block_metadata[metadata_index].original_tmp;
            let bank = original_tmp.bank() as usize;
            let mv = self.move_opcode(original_tmp);
            let spilled = self.spill_slot(original_tmp).expect("intra block split of a tmp that was not spilled");
            let splits = self.intra_block_metadata[metadata_index].splits.clone();
            for split in splits {
                let cluster_tmp = split.tmp;
                if self.spill_slot(cluster_tmp).is_some() {
                    debug_assert!(self.spill_slot(cluster_tmp) == Some(spilled));
                    self.stats[bank].counters.num_split_intra_block_cluster_tmps_spilled += 1;
                    continue;
                }
                let cluster_begin = self.map[cluster_tmp].live_range.intervals()[0].begin();
                let block = self.find_block_containing_point(cluster_begin);
                let head = self.position_of_head(block);
                if Self::point_at_offset(cluster_begin, PRE) == cluster_begin {
                    let inst_index = Self::inst_index(head, cluster_begin);
                    if !self.leaves_out(MoveOmittedByRegisterAllocator::LoadBeforeCluster) {
                        let origin = self.code.block(block).at(inst_index).origin;
                        self.insert_inst(block, inst_index, InsertionPhase::IntraBlockMoveFrom as u32, Inst::new(mv, origin, &[Arg::stack_id(spilled, true, 0), Arg::tmp_arg(cluster_tmp)]));
                    }
                    self.stats[bank].counters.num_split_intra_block_load += 1;
                } else {
                    debug_assert!(split.last_def_point != 0);
                }
                if split.last_def_point != 0 {
                    let inst_index = Self::inst_index(head, split.last_def_point);
                    if !self.leaves_out(MoveOmittedByRegisterAllocator::StoreAfterCluster) {
                        let origin = self.code.block(block).at(inst_index).origin;
                        self.insert_inst(block, inst_index + 1, InsertionPhase::IntraBlockMoveTo as u32, Inst::new(mv, origin, &[Arg::tmp_arg(cluster_tmp), Arg::stack_id(spilled, true, 0)]));
                    }
                    self.stats[bank].counters.num_split_intra_block_store += 1;
                }
            }
        }

        fn arg_for(&self, tmp: Tmp) -> Arg {
            match self.spill_slot(tmp) {
                Some(slot) => Arg::stack_id(slot, true, 0),
                None => Arg::tmp_arg(tmp),
            }
        }

        fn insert_split_around_loop_fixup_code(
            &mut self,
            metadata_index: usize,
            loop_tmp_to_metadata_index: &HashMap<Tmp, usize>,
            entry_fixups: &mut Vec<(BlockId, Vec<ShufflePair>)>,
            exit_fixups: &mut Vec<(BlockId, Vec<ShufflePair>)>,
        ) {
            let non_loop_tmp = self.around_loop_metadata[metadata_index].original_tmp;
            let loop_tmp = self.around_loop_metadata[metadata_index].loop_tmp;
            let loop_index = self.around_loop_metadata[metadata_index].loop_index;
            let bank = non_loop_tmp.bank() as usize;
            let loop_spilled = self.spill_slot(loop_tmp).is_some();
            let non_loop_spilled = self.spill_slot(non_loop_tmp).is_some();
            if loop_spilled {
                self.stats[bank].counters.num_split_around_loop_loop_spilled += 1;
            }
            if non_loop_spilled {
                self.stats[bank].counters.num_split_around_loop_non_loop_spilled += 1;
            }
            if loop_spilled && non_loop_spilled {
                self.stats[bank].counters.num_split_around_loop_both_spilled += 1;
            }
            let non_loop_arg = self.arg_for(non_loop_tmp);
            let loop_arg = self.arg_for(loop_tmp);
            let width = canonical_width(self.tmp_width.required_width(non_loop_tmp));
            let loops = self.natural_loops.as_ref().unwrap();
            let natural_loop = loops.loop_at(loop_index);
            let header = natural_loop.header();
            let push = |fixups: &mut Vec<(BlockId, Vec<ShufflePair>)>, block: BlockId, pair: ShufflePair| match fixups.iter_mut().find(|entry| entry.0 == block) {
                Some(entry) => entry.1.push(pair),
                None => fixups.push((block, vec![pair])),
            };
            let loop_live_range = &self.map[loop_tmp].live_range;
            if non_loop_arg != loop_arg && loop_live_range.contains(self.position_of_head(header)) {
                for &pred in &self.code.block(header).predecessors {
                    if loops.belongs_to(pred, natural_loop) {
                        continue;
                    }
                    debug_assert!(!non_loop_arg.is_stack() || !loop_arg.is_stack());
                    push(entry_fixups, pred, ShufflePair::new(non_loop_arg, loop_arg, width));
                }
            }
            let mut visited_exit_successors: HashSet<BlockId> = HashSet::default();
            for i in 0..natural_loop.size() {
                let loop_block = natural_loop.at(i);
                if !loop_live_range.contains(self.position_of_tail(loop_block)) {
                    continue;
                }
                for succ in self.code.block(loop_block).successor_blocks() {
                    if loops.belongs_to(succ, natural_loop) {
                        continue;
                    }
                    if !visited_exit_successors.insert(succ) {
                        continue;
                    }
                    let exit_head = self.position_of_head(succ);
                    let mut traverse_loop_tmp = loop_tmp;
                    let mut dest_split_index: Option<usize>;
                    let mut any_defs_to_registers = false;
                    loop {
                        let Some(&index) = loop_tmp_to_metadata_index.get(&traverse_loop_tmp) else {
                            debug_assert!(traverse_loop_tmp != loop_tmp);
                            dest_split_index = None;
                            break;
                        };
                        dest_split_index = Some(index);
                        let split_metadata = &self.around_loop_metadata[index];
                        any_defs_to_registers |= self.map[traverse_loop_tmp].assigned.is_set() && split_metadata.loop_has_def;
                        if self.map[split_metadata.original_tmp].live_range.contains(exit_head) {
                            break;
                        }
                        traverse_loop_tmp = split_metadata.original_tmp;
                    }
                    if let Some(index) = dest_split_index {
                        let dest_arg = self.arg_for(self.around_loop_metadata[index].original_tmp);
                        let spill_slot_already_coherent = dest_arg.is_stack() && !any_defs_to_registers;
                        if loop_arg != dest_arg && !spill_slot_already_coherent {
                            debug_assert!(!loop_arg.is_stack() || !dest_arg.is_stack());
                            push(exit_fixups, succ, ShufflePair::new(loop_arg, dest_arg, width));
                        }
                    }
                }
            }
        }

        fn may_be_coalescable(&self, inst: &Inst) -> bool {
            match inst.kind.opcode {
                Opcode::Move | Opcode::Move32 | Opcode::MoveFloat | Opcode::MoveDouble | Opcode::MoveVector => {}
                _ => return false,
            }
            if inst.args.len() != 2 {
                return false;
            }
            if !inst.args[0].is_tmp() || !inst.args[1].is_tmp() {
                return false;
            }
            let source = inst.args[0].tmp();
            let is_zero_filled_register = source.is_reg() && self.register_policy.zero_extended.contains(source.reg(), IGNORE_VECTORS);
            if inst.kind.opcode == Opcode::Move32 && !is_zero_filled_register && self.tmp_width.def_width(source) > Width::W32 {
                return false;
            }
            true
        }

        fn assign_registers(&mut self) {
            for block in self.code.blocks() {
                let size = self.code.block(block).size();
                for inst_index in 0..size {
                    let maybe_coalescable = self.may_be_coalescable(self.code.block(block).at(inst_index));
                    let mut inst = std::mem::take(self.code.block_mut(block).at_mut(inst_index));
                    if cfg!(target_arch = "x86_64") && inst.kind.opcode == Opcode::Move && inst.args[0].is_tmp() && inst.args[1].is_tmp() {
                        if self.tmp_width.use_width(inst.args[1].tmp()) <= Width::W32 || self.tmp_width.def_width(inst.args[0].tmp()) <= Width::W32 {
                            inst.kind.opcode = Opcode::Move32;
                        }
                    }
                    if cfg!(target_arch = "aarch64") && inst.kind.opcode == Opcode::Move32 && inst.args[0].is_tmp() && inst.args[1].is_tmp() {
                        if self.tmp_width.def_width(inst.args[0].tmp()) <= Width::W32 {
                            inst.kind.opcode = Opcode::Move;
                        }
                    }
                    inst.for_each_tmp_fast(|tmp| {
                        if tmp.is_reg() {
                            return;
                        }
                        let reg = self.map[*tmp].assigned;
                        if !reg.is_set() {
                            panic!("greedy allocator did not assign {:?}", *tmp);
                        }
                        *tmp = Tmp::from_reg(reg);
                    });
                    if maybe_coalescable && inst.args[0].is_tmp() && inst.args[1].is_tmp() && inst.args[0].tmp() == inst.args[1].tmp() {
                        self.stats[inst.args[0].tmp().bank() as usize].counters.num_coalesced_register_moves += 1;
                        inst = Inst::default();
                    }
                    *self.code.block_mut(block).at_mut(inst_index) = inst;
                }
                self.code.block_mut(block).insts.retain(|inst| inst.is_set());
            }
        }
    }

    pub(super) struct GreedyAllocator<'a> {
        code: &'a mut Code,
        register_policy: RegisterPolicy,
        split_policy: LiveRangeSplitPolicy,
        uses_extended_forms: bool,
        discounts_preferred_register_moves: bool,
        allowed_registers_in_priority_order: [Vec<Reg>; NUM_BANKS],
        all_allowed_registers: RegisterSet,
        callee_save_cost: UseDefCost,
        block_to_head_point: Vec<Point>,
        tail_points: Vec<Point>,
        inst_block_index: Vec<u32>,
        mentions: Mentions,
        tmp_moves: Vec<u32>,
        tmps_with_coalescables: Vec<Tmp>,
        defs_set_aside: Vec<DefSetAside>,
        removals_set_aside: Vec<RemovalSetAside>,
        insts_that_name_neighbors: Vec<u32>,
        gp_indices_end: u32,
        number_of_linear_indices: u32,
        small_constant_defs: Vec<SmallConstantDef>,
        remat_defs: HashMap<u32, Inst>,
        block_ends: Vec<BlockEnds>,
        exposed_uses: Vec<u32>,
        defs_in_blocks: Vec<u32>,
        uses_at_tails: Vec<u32>,
        crosses_boundary: Vec<u8>,
        column_to_index: Vec<u32>,
        counts_gaps_as_live: bool,
        map: TmpDataMap,
        first_use_def: Vec<u32>,
        number_of_gap_tmps: [usize; NUM_BANKS],
        use_defs_end: Vec<u32>,
        use_defs: Vec<Point>,
        large_insts: Vec<u32>,
        mentions_in_large_insts: Vec<MentionInLargeInst>,
        further_mentions_in_large_insts: Vec<(u32, MentionInLargeInst)>,
        gp_use_def_lists_end: u32,
        new_tmp_use_def_lists: HashMap<Tmp, UseDefList>,
        newly_spilled_tmps: Vec<Tmp>,
        representatives: Vec<u32>,
        around_clobbers_metadata: Vec<AroundClobbersSplitMetadata>,
        moves_around_clobbers: Vec<MoveAroundClobber>,
        intra_block_metadata: Vec<IntraBlockSplitMetadata>,
        around_loop_metadata: Vec<AroundLoopSplitMetadata>,
        blocks_on_stack: Vec<BlocksOnStack>,
        moves_at_borders_of_loops: Vec<MoveAtBorderOfLoop>,
        cycles: Option<Cycles>,
        blocks_visited_to_pass_tmps_on_stack: u64,
        borders_of_cycles: Vec<BordersOfCycle>,
        costs_of_spill: [Vec<Option<CostOfSpill>>; NUM_BANKS],
        frequency_if_spilled_in_cycle: HashMap<(u32, u32), f32>,
        spill_slot_table: Vec<Option<StackSlotId>>,
        occupancy: RegisterOccupancy,
        visited: GenerationalSet,
        queue: BinaryHeap<TmpPriority>,
        queue_at_start: Vec<TmpPriority>,
        next_in_queue_at_start: usize,
        is_filling_queue_at_start: bool,
        insertions: Vec<PhaseInsertion>,
        insertion_block: Vec<u32>,
        fast_blocks: BlockWorklist,
        use_counts: TmpCounts,
        tmp_width: TmpWidths,
        stats: [AirAllocateRegistersStats; NUM_BANKS],
        did_spill: [bool; NUM_BANKS],
        needs_emit_spill_code: bool,
        frequency_of_all_insts: f32,
        has_use_def_lists: bool,
        dominators: Option<Dominators>,
        natural_loops: Option<NaturalLoops>,
        loop_data: Vec<LoopData>,
        is_evicting_holder: bool,
        least_costs_of_clobber_points: Option<Vec<f32>>,
    }

    fn order_moves_into_registers(code: &mut Code) {
        let mut fast_blocks = BlockWorklist::new();
        fast_blocks.push(code.at(0).unwrap());
        while let Some(block) = fast_blocks.pop() {
            for successor in code.block(block).successors.clone() {
                if !successor.is_rare() {
                    fast_blocks.push(successor.block());
                }
            }
        }
        let mut came_in: HashMap<Tmp, Reg> = HashMap::default();
        let is_move = |inst: &Inst| (inst.kind.opcode == Opcode::Move || inst.kind.opcode == Opcode::MoveDouble) && inst.args.len() == 2;
        for block in code.blocks() {
            if !fast_blocks.saw(block) {
                continue;
            }
            let mut is_behind_call = false;
            for inst in &code.block(block).insts {
                if inst.kind.opcode == Opcode::Patch {
                    is_behind_call = true;
                    continue;
                }
                is_behind_call &= is_move(inst) && inst.args[0].is_reg();
                if !is_behind_call || !inst.args[1].is_tmp() || inst.args[1].is_reg() || code.is_pinned(inst.args[0].reg()) {
                    continue;
                }
                came_in.insert(inst.args[1].tmp(), inst.args[0].reg());
            }
        }
        if came_in.is_empty() {
            return;
        }
        let fills_register = |code: &Code, inst: &Inst| {
            if !is_move(inst) || !inst.args[1].is_reg() || code.is_pinned(inst.args[1].reg()) {
                return false;
            }
            let source = &inst.args[0];
            source.is_some_imm() || (source.is_tmp() && (!source.is_reg() || code.is_pinned(source.reg())))
        };
        let is_still_read = |moves: &[Inst], reg: Reg, except: usize| {
            moves.iter().enumerate().any(|(i, mv)| {
                let source = &mv.args[0];
                i != except && source.is_tmp() && !source.is_reg() && came_in.get(&source.tmp()) == Some(&reg)
            })
        };
        for block in code.blocks() {
            if fast_blocks.saw(block) {
                continue;
            }
            let mut begin = 0usize;
            while begin < code.block(block).size() {
                let mut end = begin;
                let mut filled = RegisterSet::default();
                while end < code.block(block).size() && fills_register(code, code.block(block).at(end)) && !filled.contains(code.block(block).at(end).args[1].reg(), IGNORE_VECTORS) {
                    filled.add(code.block(block).at(end).args[1].reg(), IGNORE_VECTORS);
                    end += 1;
                }
                if end - begin < 2 {
                    begin = end.max(begin + 1);
                    continue;
                }
                let mut moves: Vec<Inst> = code.block(block).insts[begin..end].to_vec();
                let mut ordered: Vec<Inst> = Vec::new();
                while !moves.is_empty() {
                    let mut next = 0usize;
                    for i in 0..moves.len() {
                        if !is_still_read(&moves, moves[i].args[1].reg(), i) {
                            next = i;
                            break;
                        }
                    }
                    ordered.push(moves.remove(next));
                }
                for (i, inst) in ordered.into_iter().enumerate() {
                    *code.block_mut(block).at_mut(begin + i) = inst;
                }
                begin = end;
            }
        }
    }

    pub(super) fn allocate_registers_by_greedy(code: &mut Code) {
        if code.policy().splitting.splits_around_loops {
            ensure_dedicated_loop_entry_exit_blocks(code);
        }
        if code.policy().registers.evicts_holder_of_preferred_register && GPRInfo::RETURN_VALUE_GPR == GPRInfo::ARGUMENT_GPRS[0] {
            order_moves_into_registers(code);
        }
        let mut allocator = GreedyAllocator::new(code);
        allocator.run();
    }
}
