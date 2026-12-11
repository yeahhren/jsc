// Ported from JavaScriptCore b3/B3HeapRange.h, B3HeapSet.h, B3HeapSet.cpp and wtf/Range.h, BSD-2-Clause, Copyright Apple Inc. and Oven, Inc.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct HeapRange {
    begin: u64,
    end: u64,
}

impl HeapRange {
    pub const fn new(begin: u64, end: u64) -> HeapRange {
        HeapRange { begin, end }
    }
    pub const fn single(value: u64) -> HeapRange {
        HeapRange { begin: value, end: value + 1 }
    }
    pub const fn top() -> HeapRange {
        HeapRange { begin: 0, end: u64::MAX }
    }
    pub const fn empty() -> HeapRange {
        HeapRange { begin: 0, end: 0 }
    }
    pub fn begin(&self) -> u64 {
        self.begin
    }
    pub fn end(&self) -> u64 {
        self.end
    }
    pub fn is_empty(&self) -> bool {
        self.begin == self.end
    }
    pub fn is_set(&self) -> bool {
        !self.is_empty()
    }
    pub fn overlaps(&self, other: &HeapRange) -> bool {
        if self.is_empty() || other.is_empty() {
            return false;
        }
        self.begin < other.end && other.begin < self.end
    }
    pub fn contains(&self, other: &HeapRange) -> bool {
        self.begin <= other.begin && other.end <= self.end
    }
    pub fn union(&self, other: &HeapRange) -> HeapRange {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        HeapRange { begin: self.begin.min(other.begin), end: self.end.max(other.end) }
    }
}

impl std::ops::BitOr for HeapRange {
    type Output = HeapRange;
    fn bitor(self, other: HeapRange) -> HeapRange {
        self.union(&other)
    }
}

impl std::ops::BitOrAssign for HeapRange {
    fn bitor_assign(&mut self, other: HeapRange) {
        *self = self.union(&other);
    }
}

impl fmt::Display for HeapRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self == HeapRange::top() {
            write!(f, "Top")
        } else if self.is_empty() {
            write!(f, "Bottom")
        } else if self.end == self.begin + 1 {
            write!(f, "{}", self.begin)
        } else {
            write!(f, "{}...{}", self.begin, self.end)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HeapSet {
    bounds: HeapRange,
    ranges: Option<Arc<[HeapRange]>>,
}

impl From<HeapRange> for HeapSet {
    fn from(range: HeapRange) -> HeapSet {
        HeapSet { bounds: range, ranges: None }
    }
}

fn first_range_ending_after(ranges: &[HeapRange], point: u64) -> usize {
    ranges.partition_point(|range| range.end() <= point)
}

impl HeapSet {
    pub fn top() -> HeapSet {
        HeapSet::from(HeapRange::top())
    }
    pub fn is_set(&self) -> bool {
        self.bounds.is_set()
    }
    pub fn bounds(&self) -> HeapRange {
        self.bounds
    }
    pub fn is_single_range(&self) -> bool {
        self.ranges.is_none()
    }
    pub fn ranges(&self) -> &[HeapRange] {
        match &self.ranges {
            Some(list) => list,
            None if self.bounds.is_empty() => &[],
            None => std::slice::from_ref(&self.bounds),
        }
    }
    pub fn overlaps_range(&self, range: &HeapRange) -> bool {
        if !self.bounds.overlaps(range) {
            return false;
        }
        match &self.ranges {
            None => true,
            Some(list) => {
                let index = first_range_ending_after(list, range.begin());
                index != list.len() && list[index].begin() < range.end()
            }
        }
    }
    pub fn overlaps(&self, other: &HeapSet) -> bool {
        if !self.bounds.overlaps(&other.bounds) {
            return false;
        }
        match (&self.ranges, &other.ranges) {
            (None, _) => other.overlaps_range(&self.bounds),
            (_, None) => self.overlaps_range(&other.bounds),
            (Some(left), Some(right)) => {
                let (mut l, mut r) = (0, 0);
                while l < left.len() && r < right.len() {
                    if left[l].overlaps(&right[r]) {
                        return true;
                    }
                    if left[l].end() <= right[r].end() {
                        l += 1;
                    } else {
                        r += 1;
                    }
                }
                false
            }
        }
    }
    pub fn is_subset_of(&self, other: &HeapSet) -> bool {
        let other_ranges = other.ranges();
        for range in self.ranges() {
            let index = first_range_ending_after(other_ranges, range.begin());
            if index == other_ranges.len() || other_ranges[index].begin() > range.begin() || other_ranges[index].end() < range.end() {
                return false;
            }
        }
        true
    }
}

impl PartialEq for HeapSet {
    fn eq(&self, other: &HeapSet) -> bool {
        self.bounds == other.bounds
            && match (&self.ranges, &other.ranges) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a[..] == b[..],
                _ => false,
            }
    }
}

impl Eq for HeapSet {}

impl PartialEq<HeapRange> for HeapSet {
    fn eq(&self, other: &HeapRange) -> bool {
        self.ranges.is_none() && self.bounds == *other
    }
}

impl fmt::Display for HeapSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.ranges {
            None => write!(f, "{}", self.bounds),
            Some(list) => {
                write!(f, "{{")?;
                for (i, range) in list.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", range)?;
                }
                write!(f, "}}")
            }
        }
    }
}

#[derive(Default)]
pub struct HeapSetTable {
    lists: Vec<Arc<[HeapRange]>>,
    lists_by_hash: HashMap<u64, Vec<usize>>,
}

impl HeapSetTable {
    pub fn new() -> HeapSetTable {
        HeapSetTable::default()
    }
    pub fn number_of_lists(&self) -> usize {
        self.lists.len()
    }
    pub fn create(&mut self, ranges: &[HeapRange]) -> HeapSet {
        let mut sorted: Vec<HeapRange> = ranges.iter().copied().filter(|r| r.is_set()).collect();
        sorted.sort_by_key(|r| r.begin());
        let mut merged: Vec<HeapRange> = Vec::new();
        for range in sorted {
            match merged.last_mut() {
                Some(last) if range.begin() <= last.end() => *last |= range,
                _ => merged.push(range),
            }
        }
        match merged.len() {
            0 => HeapSet::default(),
            1 => HeapSet::from(merged[0]),
            _ => self.intern(merged),
        }
    }
    pub fn unite(&mut self, a: &HeapSet, b: &HeapSet) -> HeapSet {
        if !a.is_set() || a == b {
            return b.clone();
        }
        if !b.is_set() {
            return a.clone();
        }
        let mut ranges = a.ranges().to_vec();
        ranges.extend_from_slice(b.ranges());
        self.create(&ranges)
    }
    fn intern(&mut self, ranges: Vec<HeapRange>) -> HeapSet {
        let mut hash: u64 = 0;
        for range in &ranges {
            hash = hash.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ range.begin().rotate_left(17) ^ range.end();
        }
        let bounds = HeapRange::new(ranges[0].begin(), ranges[ranges.len() - 1].end());
        let candidates = self.lists_by_hash.entry(hash).or_default();
        for &index in candidates.iter() {
            if self.lists[index][..] == ranges[..] {
                return HeapSet { bounds, ranges: Some(self.lists[index].clone()) };
            }
        }
        candidates.push(self.lists.len());
        let list: Arc<[HeapRange]> = ranges.into();
        self.lists.push(list.clone());
        HeapSet { bounds, ranges: Some(list) }
    }
}
