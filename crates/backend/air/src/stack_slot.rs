// Ported from JavaScriptCore b3/air/AirStackSlot.h, AirStackSlot.cpp and AirStackSlotKind.h, BSD-2-Clause, Copyright Apple Inc.

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct StackSlotId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StackSlotKind {
    Locked,
    Spill,
}

#[derive(Clone, Debug)]
pub struct StackSlot {
    byte_size: u32,
    kind: StackSlotKind,
    is_dead_at_suspensions: bool,
    index: u32,
    offset_from_fp: isize,
}

impl StackSlot {
    pub(crate) fn new(byte_size: u64, kind: StackSlotKind, index: u32) -> StackSlot {
        assert!(byte_size <= u32::MAX as u64);
        StackSlot { byte_size: byte_size as u32, kind, is_dead_at_suspensions: false, index, offset_from_fp: 0 }
    }

    pub fn byte_size(&self) -> u32 {
        self.byte_size
    }

    pub fn kind(&self) -> StackSlotKind {
        self.kind
    }

    pub fn is_locked(&self) -> bool {
        self.kind == StackSlotKind::Locked
    }

    pub fn is_spill(&self) -> bool {
        self.kind == StackSlotKind::Spill
    }

    pub fn index(&self) -> u32 {
        self.index
    }

    pub fn id(&self) -> StackSlotId {
        StackSlotId(self.index)
    }

    pub fn set_is_dead_at_suspensions(&mut self, v: bool) {
        self.is_dead_at_suspensions = v;
    }

    pub fn is_dead_at_suspensions(&self) -> bool {
        self.is_dead_at_suspensions
    }

    pub fn ensure_size(&mut self, requested: u64) {
        debug_assert!(self.offset_from_fp == 0);
        assert!(requested <= u32::MAX as u64);
        self.byte_size = self.byte_size.max(requested as u32);
    }

    pub fn alignment(&self) -> u32 {
        match self.byte_size {
            0 | 1 => 1,
            2 => 2,
            3 | 4 => 4,
            5..=8 => 8,
            _ => 16,
        }
    }

    pub fn offset_from_fp(&self) -> isize {
        self.offset_from_fp
    }

    pub fn set_offset_from_fp(&mut self, value: isize) {
        self.offset_from_fp = value;
    }

    pub fn js_hash(&self) -> u32 {
        (self.kind as u32).wrapping_add(self.byte_size.wrapping_mul(3)).wrapping_add((self.offset_from_fp as u32).wrapping_mul(7))
    }
}

impl std::fmt::Display for StackSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let prefix = if self.is_spill() { "spill" } else { "stack" };
        write!(f, "{prefix}{}: byteSize = {}, offsetFromFP = {}, kind = {:?}", self.index, self.byte_size, self.offset_from_fp, self.kind)
    }
}
