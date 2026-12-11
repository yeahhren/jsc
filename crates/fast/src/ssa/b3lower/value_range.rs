// Ported from JavaScriptCore ftl/FTLValueRange.h and ftl/FTLValueRange.cpp, BSD-2-Clause, Copyright Apple Inc.
use overture_b3::ValueId;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ValueRange {
    begin: Option<ValueId>,
    end: Option<ValueId>,
}

impl ValueRange {
    pub fn new(begin: ValueId, end: ValueId) -> ValueRange {
        ValueRange { begin: Some(begin), end: Some(end) }
    }
    pub fn begin(&self) -> Option<ValueId> {
        self.begin
    }
    pub fn end(&self) -> Option<ValueId> {
        self.end
    }
    pub fn decorate_instruction(&self, _load_instruction: ValueId, _range_kind: u32) {}
}
