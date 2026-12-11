// Ported from JavaScriptCore b3/air/AirStackColoring.h, BSD-2-Clause, Copyright Oven, Inc.

use crate::inst::Origin;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct UnitRange {
    pub first: u32,
    pub last: u32,
}

#[derive(Clone, Debug, Default)]
pub struct StackColoring {
    pub units_of_slot: Vec<Option<UnitRange>>,
    pub use_count_of_slot: Vec<u32>,
    pub has_suspensions: bool,
    pub spill_slots_live_across_suspensions: Vec<bool>,
    pub spill_slots_live_across_each_suspension: HashMap<Origin, Vec<bool>>,
    pub number_of_units: u32,
}

impl StackColoring {
    pub const BYTES_PER_UNIT: u32 = 4;
    pub const BYTES_PER_WORD: u32 = 8;
    pub const UNITS_PER_WORD: u32 = Self::BYTES_PER_WORD / Self::BYTES_PER_UNIT;

    pub fn number_of_words(&self) -> u32 {
        self.number_of_units.div_ceil(Self::UNITS_PER_WORD)
    }
}
